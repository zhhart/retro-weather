//! Win32 controls for page leaves: creation, updates, measurement, page
//! painting (cards and text), and the custom drawing that gives buttons,
//! check boxes and sliders the Windows 11 look in light and dark mode.

use super::super::canvas::Input;
use super::super::ui::*;
use super::gfx::*;
use super::{hinst, push, with_view, PItem, View, ST};
use eframe::egui::{Pos2, Rect, Vec2};
use std::cell::{Cell, RefCell};
use std::ptr::{null, null_mut};
use std::rc::Rc;
use windows_sys::core::PCWSTR;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// GWLP_USERDATA markers for controls that are drawn by the app.
pub const UD_PRIMARY: isize = 1;
pub const UD_LINK: isize = 2;
pub const UD_CHECK: isize = 3;
pub const UD_SLIDER: isize = 4;
pub const UD_TOOLBAR: isize = 5;

const TBM_GETPOS_: u32 = WM_USER;
const MK_CONTROL_: u32 = 0x0008;

pub const CANVAS_CLASS: PCWSTR = windows_sys::core::w!("WxCanvas");

#[derive(Clone)]
pub struct H {
    pub hwnd: isize,
    pub extra: Rc<Extra>,
}

pub enum Extra {
    None,
    /// Drawn by the page itself (text, images, cards, level bars).
    Painted {
        rect: Cell<RECT>,
        tool: usize,
    },
    Table {
        iml: Cell<isize>,
        data: RefCell<Rc<TableData>>,
        width: Cell<f32>,
    },
    Canvas {
        id: CanvasId,
        size: Cell<Vec2>,
        stale: Cell<bool>,
    },
}

/// What the page needs to answer list view queries without the app state.
pub struct TableView {
    pub data: Rc<TableData>,
    pub icons: Vec<i32>,
}

static NEXT_TOOL: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0x10000);

pub struct Ops {
    pub page: HWND,
    pub tip: HWND,
    pub scale: f32,
    pub font: HFONT,
    pub pal: Pal,
}

pub fn child(parent: HWND, class: PCWSTR, text: &str, style: u32, ex: u32, font: HFONT) -> HWND {
    let t = wide(text);
    unsafe {
        let h = CreateWindowExW(
            ex,
            class,
            t.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS | style,
            0,
            0,
            10,
            10,
            parent,
            null_mut(),
            hinst(),
            null(),
        );
        if !font.is_null() {
            SendMessageW(h, WM_SETFONT, font as usize, 0);
        }
        h
    }
}

pub fn set_text(h: HWND, s: &str) {
    let w = wide(s);
    unsafe { SetWindowTextW(h, w.as_ptr()) };
}

pub fn get_text(h: HWND) -> String {
    unsafe {
        let n = GetWindowTextLengthW(h);
        let mut buf = vec![0u16; n as usize + 1];
        let got = GetWindowTextW(h, buf.as_mut_ptr(), buf.len() as i32);
        String::from_utf16_lossy(&buf[..got.max(0) as usize])
    }
}

fn combo_items(h: HWND, items: &[String], sel: usize) {
    unsafe {
        SendMessageW(h, CB_RESETCONTENT, 0, 0);
        for it in items {
            let w = wide(it);
            SendMessageW(h, CB_ADDSTRING, 0, w.as_ptr() as isize);
        }
        SendMessageW(h, CB_SETCURSEL, sel, 0);
    }
}

pub fn tool(tip: HWND, owner: HWND, id: usize, by_hwnd: bool, r: RECT, text: Option<&str>) {
    unsafe {
        let mut ti: TTTOOLINFOW = std::mem::zeroed();
        ti.cbSize = std::mem::size_of::<TTTOOLINFOW>() as u32;
        ti.hwnd = owner;
        ti.uId = id;
        SendMessageW(tip, TTM_DELTOOLW, 0, &ti as *const _ as isize);
        if let Some(t) = text {
            let mut w = wide(t);
            ti.uFlags = TTF_SUBCLASS | if by_hwnd { TTF_IDISHWND } else { 0 };
            ti.rect = r;
            ti.lpszText = w.as_mut_ptr();
            SendMessageW(tip, TTM_ADDTOOLW, 0, &ti as *const _ as isize);
        }
    }
}

fn tool_rect(tip: HWND, owner: HWND, id: usize, r: RECT) {
    unsafe {
        let mut ti: TTTOOLINFOW = std::mem::zeroed();
        ti.cbSize = std::mem::size_of::<TTTOOLINFOW>() as u32;
        ti.hwnd = owner;
        ti.uId = id;
        ti.rect = r;
        SendMessageW(tip, TTM_NEWTOOLRECTW, 0, &ti as *const _ as isize);
    }
}

impl Ops {
    pub fn px(&self, r: Rect) -> RECT {
        let s = self.scale;
        rect(
            (r.left() * s).round() as i32,
            (r.top() * s).round() as i32,
            (r.right() * s).round() as i32,
            (r.bottom() * s).round() as i32,
        )
    }

    fn reg(&self, key: &str, h: HWND) -> H {
        ST.with(|st| {
            st.keys.borrow_mut().insert(h as isize, key.to_string());
        });
        H {
            hwnd: h as isize,
            extra: Rc::new(Extra::None),
        }
    }

    fn table(&self, key: &str, data: &Rc<TableData>, sel: Option<usize>) -> H {
        let style =
            (LVS_REPORT | LVS_OWNERDATA | LVS_SINGLESEL | LVS_SHOWSELALWAYS | LVS_NOSORTHEADER)
                as u32
                | WS_TABSTOP;
        let h = child(self.page, WC_LISTVIEWW, "", style, 0, self.font);
        unsafe {
            let ex = LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER;
            SendMessageW(h, LVM_SETEXTENDEDLISTVIEWSTYLE, ex as usize, ex as isize);
            theme_control(h, ThemeKind::Explorer, self.pal.dark);
            let header = SendMessageW(h, LVM_GETHEADER, 0, 0) as HWND;
            if !header.is_null() {
                allow_dark(header, self.pal.dark);
                if self.pal.dark {
                    let w = wide("DarkMode_ItemsView");
                    SetWindowTheme(header, w.as_ptr(), null());
                }
            }
            SendMessageW(h, LVM_SETBKCOLOR, 0, self.pal.card as isize);
            SendMessageW(h, LVM_SETTEXTBKCOLOR, 0, self.pal.card as isize);
            SendMessageW(h, LVM_SETTEXTCOLOR, 0, self.pal.text as isize);
            SetWindowSubclass(h, Some(list_proc), 1, 0);
        }
        let hd = self.reg(key, h);
        let hd = H {
            hwnd: hd.hwnd,
            extra: Rc::new(Extra::Table {
                iml: Cell::new(0),
                data: RefCell::new(data.clone()),
                width: Cell::new(0.0),
            }),
        };
        self.table_columns(h, data);
        self.table_rows(&hd, data);
        select_row(h, sel);
        hd
    }

    fn table_columns(&self, h: HWND, data: &TableData) {
        unsafe {
            while SendMessageW(h, LVM_DELETECOLUMN, 0, 0) != 0 {}
            for (i, c) in data.cols.iter().enumerate() {
                let mut t = wide(&c.title);
                let mut col: LVCOLUMNW = std::mem::zeroed();
                col.mask = LVCF_TEXT | LVCF_WIDTH | LVCF_FMT;
                col.fmt = if c.right && i > 0 {
                    LVCFMT_RIGHT
                } else {
                    LVCFMT_LEFT
                };
                col.cx = (c.width * self.scale) as i32;
                col.pszText = t.as_mut_ptr();
                SendMessageW(h, LVM_INSERTCOLUMNW, i, &col as *const _ as isize);
            }
        }
    }

    /// Load rows: icons go into an image list whose height sets the row height.
    fn table_rows(&self, hd: &H, data: &Rc<TableData>) {
        let Extra::Table { iml, .. } = &*hd.extra else {
            return;
        };
        let h = hd.hwnd as HWND;
        let s = self.scale;
        let icon_px = (data.icon * s).round() as i32;
        let row_h = ((28.0f32).max(data.icon + 8.0) * s).round() as i32;
        let mut icons = vec![I_IMAGENONE; data.rows.len()];
        unsafe {
            let w = icon_px.max(1);
            let list = ImageList_Create(w, row_h, ILC_COLOR32, 8, 8);
            if icon_px > 0 {
                let mut seen: std::collections::HashMap<u64, i32> = Default::default();
                for (i, r) in data.rows.iter().enumerate() {
                    let Some(img) = &r.icon else { continue };
                    let idx = *seen.entry(img.id).or_insert_with(|| {
                        let b = bitmap(img, Some(row_h));
                        let n = if b.w == w {
                            ImageList_Add(list, b.h, null_mut())
                        } else {
                            -1
                        };
                        drop(b);
                        n
                    });
                    icons[i] = idx;
                }
            } else {
                let (b, bits) = dib(1, row_h);
                if !bits.is_null() {
                    std::ptr::write_bytes(bits, 0, (row_h * 4) as usize);
                }
                ImageList_Add(list, b, null_mut());
                DeleteObject(b);
            }
            let old = SendMessageW(h, LVM_SETIMAGELIST, LVSIL_SMALL as usize, list);
            if old != 0 {
                ImageList_Destroy(old);
            }
            iml.set(list);
            with_view(|v| {
                v.tables.insert(
                    h as isize,
                    TableView {
                        data: data.clone(),
                        icons,
                    },
                );
            });
            SendMessageW(h, LVM_SETITEMCOUNT, data.rows.len(), 0);
            InvalidateRect(h, null(), 1);
        }
    }

    fn fit_columns(&self, h: HWND, data: &TableData, width_px: i32) {
        let s = self.scale;
        let icon = if data.icon > 0.0 {
            data.icon + 6.0
        } else {
            0.0
        };
        let want: f32 = data.cols.iter().map(|c| c.width).sum::<f32>() + icon;
        let avail = width_px as f32 / s - 24.0;
        let k = if want > avail && want > 0.0 {
            (avail / want).max(0.5)
        } else {
            1.0
        };
        let n = data.cols.len();
        for (i, c) in data.cols.iter().enumerate() {
            let extra = if i == 0 { icon } else { 0.0 };
            let w = if i + 1 == n && k >= 1.0 {
                LVSCW_AUTOSIZE_USEHEADER as isize
            } else {
                (((c.width + extra) * k).max(36.0) * s) as isize
            };
            unsafe { SendMessageW(h, LVM_SETCOLUMNWIDTH, i, w) };
        }
    }
}

pub fn select_row(h: HWND, sel: Option<usize>) {
    unsafe {
        let mut it: LVITEMW = std::mem::zeroed();
        it.stateMask = LVIS_SELECTED | LVIS_FOCUSED;
        it.state = 0;
        SendMessageW(h, LVM_SETITEMSTATE, usize::MAX, &it as *const _ as isize);
        if let Some(i) = sel {
            it.state = LVIS_SELECTED | LVIS_FOCUSED;
            SendMessageW(h, LVM_SETITEMSTATE, i, &it as *const _ as isize);
            SendMessageW(h, LVM_ENSUREVISIBLE, i, 0);
        }
    }
}

impl Controls for Ops {
    type Handle = H;

    fn create(&mut self, key: &str, leaf: &Leaf) -> H {
        let btn = windows_sys::core::w!("BUTTON");
        match leaf {
            Leaf::Text { .. } | Leaf::Image(_) | Leaf::Level { .. } | Leaf::Panel(_) => H {
                hwnd: 0,
                extra: Rc::new(Extra::Painted {
                    rect: Cell::new(rect(0, 0, 0, 0)),
                    tool: NEXT_TOOL.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
                }),
            },
            Leaf::Button {
                label,
                kind,
                enabled,
            } => {
                let (style, ud) = match kind {
                    BtnKind::Normal => (BS_PUSHBUTTON as u32, 0),
                    BtnKind::Primary => (BS_OWNERDRAW as u32, UD_PRIMARY),
                    BtnKind::Link => (BS_OWNERDRAW as u32, UD_LINK),
                };
                let h = child(self.page, btn, label, style | WS_TABSTOP, 0, self.font);
                unsafe {
                    SetWindowLongPtrW(h, GWLP_USERDATA, ud);
                    EnableWindow(h, *enabled as BOOL);
                }
                theme_control(h, ThemeKind::Explorer, self.pal.dark);
                self.reg(key, h)
            }
            Leaf::Check { label, on, enabled } => {
                let h = child(
                    self.page,
                    btn,
                    label,
                    BS_AUTOCHECKBOX as u32 | WS_TABSTOP,
                    0,
                    self.font,
                );
                unsafe {
                    SetWindowLongPtrW(h, GWLP_USERDATA, UD_CHECK);
                    SendMessageW(h, BM_SETCHECK, *on as usize, 0);
                    EnableWindow(h, *enabled as BOOL);
                }
                theme_control(h, ThemeKind::Explorer, self.pal.dark);
                self.reg(key, h)
            }
            Leaf::Choice {
                items,
                sel,
                enabled,
            } => {
                let h = child(
                    self.page,
                    windows_sys::core::w!("COMBOBOX"),
                    "",
                    CBS_DROPDOWNLIST as u32 | WS_VSCROLL | WS_TABSTOP,
                    0,
                    self.font,
                );
                combo_items(h, items, *sel);
                unsafe { EnableWindow(h, *enabled as BOOL) };
                theme_control(h, ThemeKind::Field, self.pal.dark);
                self.reg(key, h)
            }
            Leaf::Entry { text, hint, .. } => {
                let h = new_edit(self.page, text, hint, self.font, self.pal.dark);
                self.reg(key, h)
            }
            Leaf::Slider { value } => {
                let h = child(
                    self.page,
                    TRACKBAR_CLASSW,
                    "",
                    (TBS_HORZ | TBS_NOTICKS | TBS_BOTH | TBS_FIXEDLENGTH) as u32 | WS_TABSTOP,
                    0,
                    null_mut(),
                );
                unsafe {
                    SetWindowLongPtrW(h, GWLP_USERDATA, UD_SLIDER);
                    SendMessageW(h, TBM_SETRANGEMIN, 0, 0);
                    SendMessageW(h, TBM_SETRANGEMAX, 0, 100);
                    SendMessageW(h, TBM_SETTHUMBLENGTH, (20.0 * self.scale) as usize, 0);
                    SendMessageW(h, TBM_SETPOS, 1, (value * 100.0).round() as isize);
                }
                self.reg(key, h)
            }
            Leaf::Canvas(id) => {
                let h = child(self.page, CANVAS_CLASS, "", 0, 0, null_mut());
                let hd = self.reg(key, h);
                H {
                    hwnd: hd.hwnd,
                    extra: Rc::new(Extra::Canvas {
                        id: *id,
                        size: Cell::new(Vec2::ZERO),
                        stale: Cell::new(true),
                    }),
                }
            }
            Leaf::Table { data, sel } => self.table(key, data, *sel),
        }
    }

    fn update(&mut self, h: &H, old: &Leaf, new: &Leaf) {
        let w = h.hwnd as HWND;
        unsafe {
            match (new, &*h.extra) {
                (Leaf::Button { label, enabled, .. }, _) => {
                    set_text(w, label);
                    EnableWindow(w, *enabled as BOOL);
                    InvalidateRect(w, null(), 1);
                }
                (Leaf::Check { label, on, enabled }, _) => {
                    set_text(w, label);
                    SendMessageW(w, BM_SETCHECK, *on as usize, 0);
                    EnableWindow(w, *enabled as BOOL);
                }
                (
                    Leaf::Choice {
                        items,
                        sel,
                        enabled,
                    },
                    _,
                ) => {
                    if !matches!(old, Leaf::Choice { items: o, .. } if o == items) {
                        combo_items(w, items, *sel);
                    } else {
                        SendMessageW(w, CB_SETCURSEL, *sel, 0);
                    }
                    EnableWindow(w, *enabled as BOOL);
                }
                (Leaf::Entry { text, hint, .. }, _) => {
                    if get_text(w) != *text {
                        set_text(w, text);
                    }
                    let hw = wide(hint);
                    SendMessageW(w, EM_SETCUEBANNER, 1, hw.as_ptr() as isize);
                }
                (Leaf::Slider { value }, _) => {
                    let pos = (value * 100.0).round() as isize;
                    if SendMessageW(w, TBM_GETPOS_, 0, 0) != pos {
                        SendMessageW(w, TBM_SETPOS, 1, pos);
                    }
                }
                (
                    Leaf::Table { data, sel },
                    Extra::Table {
                        data: cur, width, ..
                    },
                ) => {
                    let old_data = cur.borrow().clone();
                    if old_data.version != data.version || old_data.rows.len() != data.rows.len() {
                        *cur.borrow_mut() = data.clone();
                        if old_data.cols != data.cols {
                            self.table_columns(w, data);
                            self.fit_columns(w, data, (width.get() * self.scale) as i32);
                        }
                        self.table_rows(h, data);
                    }
                    let now = SendMessageW(w, LVM_GETNEXTITEM, usize::MAX, LVNI_SELECTED as isize);
                    let want = sel.map(|s| s as isize).unwrap_or(-1);
                    if now != want {
                        select_row(w, *sel);
                    }
                }
                _ => {}
            }
        }
    }

    fn place(&mut self, h: &H, r: Rect) {
        let px = self.px(r);
        match &*h.extra {
            Extra::Painted { rect: cell, tool } => {
                cell.set(px);
                tool_rect(self.tip, self.page, *tool, px);
                return;
            }
            Extra::Canvas { size, stale, .. } => {
                if size.get() != r.size() {
                    size.set(r.size());
                    stale.set(true);
                }
            }
            _ => {}
        }
        let w = h.hwnd as HWND;
        let mut height = px.bottom - px.top;
        let mut class = [0u16; 16];
        unsafe {
            GetClassNameW(w, class.as_mut_ptr(), 16);
            let cls = String::from_utf16_lossy(&class);
            if cls.starts_with("ComboBox") {
                SendMessageW(
                    w,
                    CB_SETITEMHEIGHT,
                    usize::MAX,
                    (height - 6).max(12) as isize,
                );
                let n = SendMessageW(w, CB_GETCOUNT, 0, 0).clamp(1, 12) as i32;
                let item = SendMessageW(w, CB_GETITEMHEIGHT, 0, 0) as i32;
                height += n * item + 4;
            }
            SetWindowPos(
                w,
                null_mut(),
                px.left,
                px.top,
                px.right - px.left,
                height,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        if let Extra::Table { data, width, .. } = &*h.extra {
            width.set(r.width());
            self.fit_columns(w, &data.borrow(), px.right - px.left);
        }
    }

    fn set_tip(&mut self, h: &H, tip: Option<&str>) {
        match &*h.extra {
            Extra::Painted { rect, tool: id } => {
                tool(self.tip, self.page, *id, false, rect.get(), tip)
            }
            _ => tool(
                self.tip,
                self.page,
                h.hwnd as usize,
                true,
                rect(0, 0, 0, 0),
                tip,
            ),
        }
    }

    fn destroy(&mut self, h: H) {
        match &*h.extra {
            Extra::Painted { tool: id, .. } => {
                tool(self.tip, self.page, *id, false, rect(0, 0, 0, 0), None);
                return;
            }
            Extra::Table { iml, .. } => {
                let _ = iml;
            }
            _ => {}
        }
        tool(
            self.tip,
            self.page,
            h.hwnd as usize,
            true,
            rect(0, 0, 0, 0),
            None,
        );
        ST.with(|st| {
            st.keys.borrow_mut().remove(&h.hwnd);
        });
        with_view(|v| {
            v.tables.remove(&h.hwnd);
            v.canvases.remove(&h.hwnd);
            v.cursors.remove(&h.hwnd);
            v.bg.remove(&h.hwnd);
        });
        unsafe { DestroyWindow(h.hwnd as HWND) };
    }
}

/// A single-line edit with vertically centred text and a placeholder.
pub fn new_edit(parent: HWND, text: &str, hint: &str, font: HFONT, dark: bool) -> HWND {
    let h = child(
        parent,
        windows_sys::core::w!("EDIT"),
        text,
        ES_AUTOHSCROLL as u32 | WS_TABSTOP,
        0,
        font,
    );
    unsafe {
        let hw = wide(hint);
        SendMessageW(h, EM_SETCUEBANNER, 1, hw.as_ptr() as isize);
        SetWindowSubclass(h, Some(edit_proc), 1, 0);
    }
    theme_control(h, ThemeKind::Field, dark);
    h
}

unsafe extern "system" fn edit_proc(
    h: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    match msg {
        WM_NCCALCSIZE => {
            // The frame is drawn by the app; centre the text vertically.
            let rc = &mut *(lp as *mut RECT);
            let dc = GetDC(h);
            let font = SendMessageW(h, WM_GETFONT, 0, 0) as HFONT;
            let old = SelectObject(dc, font);
            let mut tm: TEXTMETRICW = std::mem::zeroed();
            GetTextMetricsW(dc, &mut tm);
            SelectObject(dc, old);
            ReleaseDC(h, dc);
            let s = with_view(|v| v.scale).unwrap_or(1.0);
            let side = (10.0 * s).round() as i32;
            let avail = rc.bottom - rc.top;
            let pad = ((avail - tm.tmHeight) / 2).max(1);
            rc.top += pad;
            rc.bottom = (rc.top + tm.tmHeight).min(rc.bottom - 1);
            rc.left += side;
            rc.right -= side;
            0
        }
        WM_NCPAINT => {
            paint_edit_frame(h);
            0
        }
        // The padding around the text still belongs to the field.
        WM_NCHITTEST => HTCLIENT as LRESULT,
        WM_NCLBUTTONDOWN => {
            SetFocus(h);
            0
        }
        WM_SETFOCUS | WM_KILLFOCUS | WM_ENABLE => {
            let r = DefSubclassProc(h, msg, wp, lp);
            RedrawWindow(h, null(), null_mut(), RDW_FRAME | RDW_INVALIDATE);
            r
        }
        _ => DefSubclassProc(h, msg, wp, lp),
    }
}

/// Windows 11 text box frame: rounded border with a darker bottom edge that
/// becomes an accent underline while the field has focus.
unsafe fn paint_edit_frame(h: HWND) {
    let Some((p, s, bg)) = with_view(|v| (v.pal, v.scale, v.bg.get(&(h as isize)).copied())) else {
        return;
    };
    let bg = bg.unwrap_or(p.bg);
    let mut wr: RECT = std::mem::zeroed();
    GetWindowRect(h, &mut wr);
    let mut cr: RECT = std::mem::zeroed();
    GetClientRect(h, &mut cr);
    let mut pt = POINT { x: 0, y: 0 };
    ClientToScreen(h, &mut pt);
    let (ox, oy) = (pt.x - wr.left, pt.y - wr.top);
    let w = wr.right - wr.left;
    let hh = wr.bottom - wr.top;
    let dc = GetWindowDC(h);
    ExcludeClipRect(dc, ox, oy, ox + cr.right, oy + cr.bottom);
    let full = rect(0, 0, w, hh);
    fill(dc, &full, bg);
    let focused = GetFocus() == h;
    {
        let g = G::hdc(dc);
        let field = p.field;
        let border = if p.dark {
            rgb(0x3D, 0x3D, 0x3D)
        } else {
            rgb(0xE5, 0xE5, 0xE5)
        };
        g.rrect(
            full,
            4.0 * s,
            Some(argb(field, 255)),
            Some((argb(border, 255), 1.0)),
        );
        let (line, lw) = if focused {
            (p.accent, (2.0 * s).round().max(2.0) as i32)
        } else if p.dark {
            (rgb(0x9A, 0x9A, 0x9A), 1)
        } else {
            (rgb(0x86, 0x86, 0x86), 1)
        };
        let r4 = (3.0 * s) as i32;
        g.rect(rect(r4, hh - lw, w - r4, hh), argb(line, 255));
    }
    ReleaseDC(h, dc);
}

/// List view headers drawn flat in the page colours (Windows 11 style, and
/// readable in dark mode whatever the theme does).
unsafe extern "system" fn list_proc(
    h: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    if msg == WM_NOTIFY {
        let nm = &*(lp as *const NMHDR);
        if nm.code == NM_CUSTOMDRAW {
            let cd = &*(lp as *const NMCUSTOMDRAW);
            if let Some(r) = draw_header(nm.hwndFrom, cd) {
                return r;
            }
        }
    }
    DefSubclassProc(h, msg, wp, lp)
}

unsafe fn draw_header(header: HWND, cd: &NMCUSTOMDRAW) -> Option<LRESULT> {
    let (p, font) = with_view(|v| (v.pal, v.fonts.get(TextStyle::Caption)))?;
    match cd.dwDrawStage {
        CDDS_PREPAINT => {
            let mut cr: RECT = std::mem::zeroed();
            GetClientRect(header, &mut cr);
            fill(cd.hdc, &cr, p.card);
            let mut line = cr;
            line.top = line.bottom - 1;
            fill(cd.hdc, &line, p.card_border);
            Some(CDRF_NOTIFYITEMDRAW as LRESULT)
        }
        CDDS_ITEMPREPAINT => {
            let r = cd.rc;
            let pressed = cd.uItemState & CDIS_SELECTED != 0;
            let mut bgr = r;
            bgr.bottom -= 1;
            fill(
                cd.hdc,
                &bgr,
                if pressed {
                    mix(p.card, p.text, 14)
                } else {
                    p.card
                },
            );
            let mut buf = [0u16; 128];
            let mut item: HDITEMW = std::mem::zeroed();
            item.mask = HDI_TEXT | HDI_FORMAT;
            item.pszText = buf.as_mut_ptr();
            item.cchTextMax = buf.len() as i32;
            SendMessageW(
                header,
                HDM_GETITEMW,
                cd.dwItemSpec,
                &mut item as *mut _ as isize,
            );
            let right = item.fmt & HDF_RIGHT != 0;
            let pad = 8;
            let tr = rect(r.left + pad, r.top, r.right - pad, r.bottom - 1);
            draw_text(
                cd.hdc,
                &buf,
                &tr,
                font,
                p.text2,
                DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | if right { DT_RIGHT } else { 0 },
            );
            let sep = rect(r.right - 1, r.top + 6, r.right, r.bottom - 6);
            fill(cd.hdc, &sep, p.card_border);
            Some(CDRF_SKIPDEFAULT as LRESULT)
        }
        _ => None,
    }
}

// ----------------------------------------------------------------- metrics

pub struct Meter {
    dc: HDC,
}

impl Meter {
    pub fn new() -> Meter {
        Meter {
            dc: unsafe { CreateCompatibleDC(null_mut()) },
        }
    }

    /// Text size in pixels.
    fn text_px(&self, font: HFONT, s: &str, wrap_px: Option<i32>) -> (i32, i32) {
        let w = wide(s);
        unsafe {
            let old = SelectObject(self.dc, font);
            let mut r = rect(0, 0, wrap_px.unwrap_or(100000), 0);
            let flags = DT_CALCRECT
                | DT_NOPREFIX
                | if wrap_px.is_some() {
                    DT_WORDBREAK | DT_EDITCONTROL
                } else {
                    DT_SINGLELINE
                };
            let text = if s.is_empty() { wide(" ") } else { w };
            DrawTextW(self.dc, text.as_ptr(), -1, &mut r, flags);
            SelectObject(self.dc, old);
            (r.right - r.left, r.bottom - r.top)
        }
    }
}

impl Drop for Meter {
    fn drop(&mut self) {
        unsafe { DeleteDC(self.dc) };
    }
}

impl Metrics for Meter {
    fn measure(&mut self, leaf: &Leaf, max_w: f32) -> Vec2 {
        let Some((s, fonts)) = with_view(|v| {
            let f: Vec<(TextStyle, HFONT)> = v.fonts.styles.iter().map(|(k, f)| (*k, *f)).collect();
            (v.scale, f)
        }) else {
            return Vec2::new(80.0, 24.0);
        };
        let font = |st: TextStyle| {
            fonts
                .iter()
                .find(|(k, _)| *k == st)
                .map(|(_, f)| *f)
                .unwrap_or(null_mut())
        };
        let body = font(TextStyle::Body);
        let pt = |px: i32| px as f32 / s;
        match leaf {
            Leaf::Text {
                text, style, wrap, ..
            } => {
                let f = font(*style);
                let (w, _) = self.text_px(f, text, None);
                let w = pt(w).min(max_w.max(1.0));
                let (_, h) = if *wrap {
                    self.text_px(f, text, Some((w * s).ceil() as i32 + 1))
                } else {
                    self.text_px(f, text, None)
                };
                Vec2::new(w.ceil() + 1.0, pt(h))
            }
            Leaf::Button { label, kind, .. } => {
                let (w, _) = self.text_px(body, label, None);
                if *kind == BtnKind::Link {
                    Vec2::new(pt(w) + 8.0, 26.0)
                } else {
                    Vec2::new((pt(w) + 24.0).max(72.0), 30.0)
                }
            }
            Leaf::Check { label, .. } => {
                let (w, _) = self.text_px(body, label, None);
                Vec2::new(pt(w) + 28.0, 24.0)
            }
            Leaf::Choice { items, .. } => {
                let w = items
                    .iter()
                    .map(|i| self.text_px(body, i, None).0)
                    .max()
                    .unwrap_or(40);
                Vec2::new(pt(w) + 44.0, 30.0)
            }
            Leaf::Entry { .. } => Vec2::new(220.0, 30.0),
            Leaf::Slider { .. } => Vec2::new(160.0, 28.0),
            Leaf::Level { .. } => Vec2::new(120.0, 6.0),
            Leaf::Image(img) => img.size_pt(),
            Leaf::Canvas(_) => Vec2::new(200.0, 120.0),
            Leaf::Table { .. } => Vec2::new(400.0, 240.0),
            Leaf::Panel(PanelStyle::Separator) => Vec2::new(max_w, 1.0),
            Leaf::Panel(_) => Vec2::ZERO,
        }
    }
}

// ---------------------------------------------------------------- painting

pub fn panel_fill(p: &Pal, style: PanelStyle) -> u32 {
    match style {
        PanelStyle::Card | PanelStyle::Separator => p.card,
        PanelStyle::CardAccent => mix(p.card, p.accent, if p.dark { 40 } else { 28 }),
        PanelStyle::Warning => p.warn,
        PanelStyle::Info => p.info,
    }
}

/// The colour behind a page rectangle (the innermost card containing it).
pub fn bg_at(v: &View, r: &RECT) -> u32 {
    let cx = (r.left + r.right) / 2;
    let cy = (r.top + r.bottom) / 2;
    let mut c = v.pal.bg;
    for it in &v.items {
        if let PItem::Panel(pr, st) = it {
            if *st != PanelStyle::Separator && contains(pr, cx, cy) {
                c = panel_fill(&v.pal, *st);
            }
        }
    }
    c
}

fn intersects(a: &RECT, b: &RECT) -> bool {
    a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
}

/// Paint the page's own content (cards, text, images, level bars).
pub fn paint_page(v: &View, dc: HDC, clip: RECT) {
    let p = v.pal;
    let s = v.scale;
    fill(dc, &clip, p.bg);
    {
        let g = G::hdc(dc);
        for it in &v.items {
            match it {
                PItem::Panel(r, st) if intersects(r, &clip) => match st {
                    PanelStyle::Separator => {
                        g.rect(*r, argb(p.sep, 255));
                    }
                    PanelStyle::CardAccent => g.rrect(
                        *r,
                        6.0 * s,
                        Some(argb(panel_fill(&p, *st), 255)),
                        Some((argb(p.accent, 255), (1.5 * s).max(1.0))),
                    ),
                    _ => {
                        let border = match st {
                            PanelStyle::Warning => p.warn_border,
                            PanelStyle::Info => p.info_border,
                            _ => p.card_border,
                        };
                        g.rrect(
                            *r,
                            6.0 * s,
                            Some(argb(panel_fill(&p, *st), 255)),
                            Some((argb(border, 255), 1.0)),
                        );
                    }
                },
                PItem::Level(r, val) if intersects(r, &clip) => {
                    let rad = (r.bottom - r.top) as f32 / 2.0;
                    g.rrect(*r, rad, Some(argb(p.sep, 255)), None);
                    let w = ((r.right - r.left) as f32 * val.clamp(0.0, 1.0)) as i32;
                    if w > 1 {
                        let mut f = *r;
                        f.right = f.left + w.max((rad * 2.0) as i32);
                        g.rrect(f, rad, Some(argb(p.accent, 255)), None);
                    }
                }
                PItem::Frame(r) if intersects(r, &clip) => {
                    g.rrect(*r, 4.0 * s, None, Some((argb(p.card_border, 255), 1.0)));
                }
                _ => {}
            }
        }
    }
    for it in &v.items {
        match it {
            PItem::Text {
                r,
                s: txt,
                style,
                wrap,
                color,
                center,
            } if intersects(r, &clip) => {
                let col = color.unwrap_or(match style {
                    TextStyle::Caption | TextStyle::Secondary => p.text2,
                    _ => p.text,
                });
                let mut flags = if *wrap {
                    DT_WORDBREAK | DT_EDITCONTROL
                } else {
                    DT_SINGLELINE | DT_END_ELLIPSIS | DT_VCENTER
                };
                if *center {
                    flags |= DT_CENTER;
                }
                draw_text(dc, txt, r, v.fonts.get(*style), col, flags);
            }
            PItem::Image(r, id) if intersects(r, &clip) => {
                if let Some(b) = v.bitmaps.get(id) {
                    blit(dc, b, *r);
                }
            }
            _ => {}
        }
    }
}

// ------------------------------------------------------- owner / custom draw

/// WM_CTLCOLOR* for the page, toolbar and pop-up.
pub unsafe fn ctl_color(msg: u32, dc: HDC, ctl: HWND, default_bg: impl Fn(&Pal) -> u32) -> LRESULT {
    with_view(|v| {
        let p = v.pal;
        match msg {
            WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
                SetTextColor(dc, p.text);
                SetBkColor(dc, p.field);
                brush_cache(&mut v.brushes, p.field) as LRESULT
            }
            _ => {
                let bg = v.bg.get(&(ctl as isize)).copied().unwrap_or(default_bg(&p));
                SetTextColor(dc, p.text);
                SetBkColor(dc, bg);
                brush_cache(&mut v.brushes, bg) as LRESULT
            }
        }
    })
    .unwrap_or(0)
}

/// WM_DRAWITEM: accent buttons and links.
pub unsafe fn draw_item(dis: &DRAWITEMSTRUCT, default_bg: u32) {
    let h = dis.hwndItem;
    let ud = GetWindowLongPtrW(h, GWLP_USERDATA);
    let label = wide(&get_text(h));
    let font = SendMessageW(h, WM_GETFONT, 0, 0) as HFONT;
    let pressed = dis.itemState & ODS_SELECTED != 0;
    let disabled = dis.itemState & ODS_DISABLED != 0;
    let focus = dis.itemState & ODS_FOCUS != 0 && dis.itemState & ODS_NOFOCUSRECT == 0;
    let Some((p, s, bg, icons)) = with_view(|v| {
        (
            v.pal,
            v.scale,
            v.bg.get(&(h as isize)).copied(),
            v.fonts.icons,
        )
    }) else {
        return;
    };
    let bg = bg.unwrap_or(default_bg);
    let r = dis.rcItem;
    let dc = dis.hDC;
    fill(dc, &r, bg);
    match ud {
        UD_PRIMARY => {
            let fillc = if disabled {
                if p.dark {
                    rgb(0x43, 0x43, 0x43)
                } else {
                    rgb(0xC5, 0xC5, 0xC5)
                }
            } else if pressed {
                mix(p.accent, bg, 60)
            } else {
                p.accent
            };
            {
                let g = G::hdc(dc);
                g.rrect(r, 4.0 * s, Some(argb(fillc, 255)), None);
            }
            let tc = if disabled { p.text2 } else { p.on_accent };
            draw_text(
                dc,
                &label,
                &r,
                font,
                tc,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
        }
        UD_TOOLBAR => {
            // Icon button in the toolbar (Segoe Fluent Icons glyph).
            let hot = GetPropW(h, windows_sys::core::w!("wx-hot")) as usize != 0;
            if pressed || hot {
                let g = G::hdc(dc);
                g.rrect(
                    r,
                    4.0 * s,
                    Some(if pressed { p.select } else { p.hover }),
                    None,
                );
            }
            let f = if label.len() <= 2 { icons } else { font };
            let tc = if disabled {
                mix(p.text2, bg, 120)
            } else {
                p.text
            };
            draw_text(
                dc,
                &label,
                &r,
                f,
                tc,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
        }
        _ => {
            let tc = if disabled {
                p.text2
            } else if pressed {
                mix(p.accent, bg, 90)
            } else {
                p.accent
            };
            draw_text(
                dc,
                &label,
                &r,
                font,
                tc,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
        }
    }
    if focus {
        let mut fr = inset(r, 1);
        DrawFocusRect(dc, &mut fr);
    }
}

/// NM_CUSTOMDRAW: Windows 11 style check boxes and sliders.
pub unsafe fn custom_draw(cd: &NMCUSTOMDRAW) -> Option<LRESULT> {
    let h = cd.hdr.hwndFrom;
    let ud = GetWindowLongPtrW(h, GWLP_USERDATA);
    match ud {
        UD_CHECK => {
            if cd.dwDrawStage != CDDS_PREPAINT {
                return None;
            }
            let (p, bg, s) = with_view(|v| (v.pal, v.bg.get(&(h as isize)).copied(), v.scale))?;
            let bg = bg.unwrap_or(p.bg);
            let dc = cd.hdc;
            let r = cd.rc;
            fill(dc, &r, bg);
            let checked = SendMessageW(h, BM_GETCHECK, 0, 0) == 1;
            let disabled = cd.uItemState & CDIS_DISABLED != 0;
            let pressed = cd.uItemState & CDIS_SELECTED != 0;
            let hot = cd.uItemState & CDIS_HOT != 0;
            let box_px = (18.0 * s).round() as i32;
            let top = r.top + (r.bottom - r.top - box_px) / 2;
            let br = rect(r.left + 1, top, r.left + 1 + box_px, top + box_px);
            {
                let g = G::hdc(dc);
                if checked {
                    let c = if disabled {
                        p.text2
                    } else if pressed {
                        mix(p.accent, bg, 60)
                    } else if hot {
                        mix(p.accent, bg, 30)
                    } else {
                        p.accent
                    };
                    g.rrect(br, 4.0 * s, Some(argb(c, 255)), None);
                } else {
                    let fillc = if hot || pressed {
                        mix(bg, p.text, 16)
                    } else {
                        mix(bg, p.text, 6)
                    };
                    g.rrect(
                        br,
                        4.0 * s,
                        Some(argb(fillc, 255)),
                        Some((argb(p.text2, if disabled { 90 } else { 200 }), 1.0)),
                    );
                }
            }
            if checked {
                // Check mark glyph (Segoe Fluent Icons) or a drawn tick.
                let (icons, ok) = with_view(|v| (v.fonts.icons_small, v.fonts.has_icons))?;
                if ok {
                    let g = wide("\u{E73E}");
                    draw_text(
                        dc,
                        &g,
                        &br,
                        icons,
                        p.on_accent,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                    );
                } else {
                    let pen = CreatePen(PS_SOLID, (2.0 * s) as i32, p.on_accent);
                    let old = SelectObject(dc, pen);
                    let x = br.left as f32;
                    let y = br.top as f32;
                    let k = box_px as f32;
                    MoveToEx(dc, (x + k * 0.25) as i32, (y + k * 0.52) as i32, null_mut());
                    LineTo(dc, (x + k * 0.43) as i32, (y + k * 0.70) as i32);
                    LineTo(dc, (x + k * 0.76) as i32, (y + k * 0.32) as i32);
                    SelectObject(dc, old);
                    DeleteObject(pen);
                }
            }
            let label = wide(&get_text(h));
            let font = SendMessageW(h, WM_GETFONT, 0, 0) as HFONT;
            let tr = rect(br.right + (8.0 * s) as i32, r.top, r.right, r.bottom);
            draw_text(
                dc,
                &label,
                &tr,
                font,
                if disabled { p.text2 } else { p.text },
                DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            if cd.uItemState & CDIS_FOCUS != 0
                && SendMessageW(h, WM_QUERYUISTATE, 0, 0) as u32 & UISF_HIDEFOCUS == 0
            {
                let mut fr = tr;
                fr.right = fr.left
                    + Meter::new()
                        .text_px(font, &get_text(h), None)
                        .0
                        .min(tr.right - tr.left);
                fr.top = r.top + 1;
                fr.bottom = r.bottom - 1;
                DrawFocusRect(dc, &fr);
            }
            Some(CDRF_SKIPDEFAULT as LRESULT)
        }
        UD_SLIDER => {
            if cd.dwDrawStage == CDDS_PREPAINT {
                return Some(CDRF_NOTIFYITEMDRAW as LRESULT);
            }
            if cd.dwDrawStage != CDDS_ITEMPREPAINT {
                return None;
            }
            let (p, bg, s) = with_view(|v| (v.pal, v.bg.get(&(h as isize)).copied(), v.scale))?;
            let bg = bg.unwrap_or(p.bg);
            let dc = cd.hdc;
            let mut thumb: RECT = std::mem::zeroed();
            SendMessageW(h, TBM_GETTHUMBRECT, 0, &mut thumb as *mut RECT as isize);
            let mut chan: RECT = std::mem::zeroed();
            SendMessageW(h, TBM_GETCHANNELRECT, 0, &mut chan as *mut RECT as isize);
            let cx = (thumb.left + thumb.right) as f32 / 2.0;
            let cy = (chan.top + chan.bottom) as f32 / 2.0;
            let g = G::hdc(dc);
            match cd.dwItemSpec as u32 {
                TBCD_CHANNEL => {
                    let th = (4.0 * s).round() as i32;
                    let y = cy as i32 - th / 2;
                    let track = rect(chan.left, y, chan.right, y + th);
                    let rest = if p.dark {
                        rgb(0x9A, 0x9A, 0x9A)
                    } else {
                        rgb(0x86, 0x86, 0x86)
                    };
                    g.rrect(track, th as f32 / 2.0, Some(argb(rest, 255)), None);
                    let mut done = track;
                    done.right = cx as i32;
                    if done.right > done.left {
                        g.rrect(done, th as f32 / 2.0, Some(argb(p.accent, 255)), None);
                    }
                    Some(CDRF_SKIPDEFAULT as LRESULT)
                }
                TBCD_THUMB => {
                    let outer = 10.0 * s;
                    let ring = if p.dark {
                        rgb(0x45, 0x45, 0x45)
                    } else {
                        rgb(0xFF, 0xFF, 0xFF)
                    };
                    g.ellipse(cx, cy, outer, argb(mix(bg, p.text, 40), 255));
                    g.ellipse(cx, cy, outer - 1.0, argb(ring, 255));
                    let inner = if cd.uItemState & CDIS_SELECTED != 0 {
                        4.0
                    } else if cd.uItemState & CDIS_HOT != 0 {
                        6.5
                    } else {
                        5.5
                    };
                    g.ellipse(cx, cy, inner * s, argb(p.accent, 255));
                    Some(CDRF_SKIPDEFAULT as LRESULT)
                }
                _ => Some(CDRF_SKIPDEFAULT as LRESULT),
            }
        }
        _ => None,
    }
}

/// WM_NOTIFY from page controls (list views and custom draw).
pub unsafe fn on_notify(lp: LPARAM) -> Option<LRESULT> {
    let nm = &*(lp as *const NMHDR);
    let from = nm.hwndFrom as isize;
    match nm.code {
        NM_CUSTOMDRAW => custom_draw(&*(lp as *const NMCUSTOMDRAW)),
        LVN_GETDISPINFOW => {
            let di = &mut *(lp as *mut NMLVDISPINFOW);
            with_view(|v| {
                let Some(t) = v.tables.get(&from) else { return };
                let row = di.item.iItem as usize;
                let col = di.item.iSubItem as usize;
                if di.item.mask & LVIF_TEXT != 0 && !di.item.pszText.is_null() {
                    let cell = t
                        .data
                        .rows
                        .get(row)
                        .and_then(|r| r.cells.get(col))
                        .map(String::as_str)
                        .unwrap_or("");
                    let max = (di.item.cchTextMax.max(1) - 1) as usize;
                    let mut n = 0;
                    for (i, u) in cell.encode_utf16().take(max).enumerate() {
                        *di.item.pszText.add(i) = u;
                        n = i + 1;
                    }
                    *di.item.pszText.add(n) = 0;
                }
                if di.item.mask & LVIF_IMAGE != 0 {
                    di.item.iImage = if col == 0 {
                        t.icons.get(row).copied().unwrap_or(I_IMAGENONE)
                    } else {
                        I_IMAGENONE
                    };
                }
            });
            Some(0)
        }
        LVN_ITEMCHANGED => {
            let lv = &*(lp as *const NMLISTVIEW);
            if lv.uChanged & LVIF_STATE != 0
                && lv.uNewState & LVIS_SELECTED != 0
                && lv.uOldState & LVIS_SELECTED == 0
                && lv.iItem >= 0
            {
                push_from(from, Ev::Select(lv.iItem as usize));
            }
            Some(0)
        }
        LVN_ITEMACTIVATE => {
            let ia = &*(lp as *const NMITEMACTIVATE);
            if ia.iItem >= 0 {
                push_from(from, Ev::Activate(ia.iItem as usize));
            }
            Some(0)
        }
        _ => None,
    }
}

/// Queue an event for the control `h` (ignored while the app updates controls).
pub fn push_from(h: isize, ev: Ev) {
    let key = ST.with(|st| {
        if st.updating.get() {
            return None;
        }
        st.keys.borrow().get(&h).cloned()
    });
    if let Some(k) = key {
        push(&k, ev);
    }
}

/// WM_COMMAND / WM_HSCROLL from page controls.
pub unsafe fn on_command(wp: WPARAM, lp: LPARAM) {
    let h = lp as HWND;
    if h.is_null() {
        return;
    }
    let code = ((wp >> 16) & 0xFFFF) as u32;
    let mut class = [0u16; 16];
    GetClassNameW(h, class.as_mut_ptr(), 16);
    let cls = String::from_utf16_lossy(&class).to_ascii_lowercase();
    if cls.starts_with("button") {
        if code == BN_CLICKED {
            let ev = if GetWindowLongPtrW(h, GWLP_USERDATA) == UD_CHECK {
                Ev::Toggle(SendMessageW(h, BM_GETCHECK, 0, 0) == 1)
            } else {
                Ev::Click
            };
            push_from(h as isize, ev);
        }
    } else if cls.starts_with("combobox") {
        if code == CBN_SELCHANGE {
            let i = SendMessageW(h, CB_GETCURSEL, 0, 0);
            if i >= 0 {
                push_from(h as isize, Ev::Select(i as usize));
            }
        }
    } else if cls.starts_with("edit") && code == EN_CHANGE {
        push_from(h as isize, Ev::Text(get_text(h)));
    }
}

pub unsafe fn on_hscroll(lp: LPARAM) {
    let h = lp as HWND;
    if h.is_null() {
        return;
    }
    let pos = SendMessageW(h, TBM_GETPOS_, 0, 0);
    push_from(h as isize, Ev::Value(pos as f32 / 100.0));
}

// ------------------------------------------------------------------ canvas

pub unsafe extern "system" fn canvas_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let pos = || {
        let s = with_view(|v| v.scale).unwrap_or(1.0);
        let x = (lp & 0xFFFF) as i16 as f32;
        let y = ((lp >> 16) & 0xFFFF) as i16 as f32;
        Pos2::new(x / s, y / s)
    };
    let send = |i: Input| {
        let key = ST.with(|st| st.keys.borrow().get(&(h as isize)).cloned());
        if let Some(k) = key {
            push(&format!("canvas-input:{k}"), Ev::Canvas(i));
        }
    };
    let is_map = || {
        ST.with(|st| {
            st.keys
                .borrow()
                .get(&(h as isize))
                .is_some_and(|k| k == "canvas-Map")
        })
    };
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let dc = BeginPaint(h, &mut ps);
            let mut cr: RECT = std::mem::zeroed();
            GetClientRect(h, &mut cr);
            let mut hdc_buf = null_mut();
            let pb = BeginBufferedPaint(dc, &cr, BPBF_COMPATIBLEBITMAP, null(), &mut hdc_buf);
            let target = if pb != 0 { hdc_buf } else { dc };
            with_view(|v| {
                let bg = v.bg.get(&(h as isize)).copied().unwrap_or(v.pal.bg);
                fill(target, &cr, bg);
                if let Some(b) = v.canvases.get(&(h as isize)) {
                    blit(target, b, cr);
                }
            });
            if pb != 0 {
                EndBufferedPaint(pb, 1);
            }
            EndPaint(h, &ps);
            0
        }
        WM_MOUSEMOVE => {
            if GetWindowLongPtrW(h, GWLP_USERDATA) == 0 {
                let mut t = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: h,
                    dwHoverTime: 0,
                };
                TrackMouseEvent(&mut t);
                SetWindowLongPtrW(h, GWLP_USERDATA, 1);
            }
            send(Input::Move(pos()));
            0
        }
        WM_MOUSELEAVE => {
            SetWindowLongPtrW(h, GWLP_USERDATA, 0);
            send(Input::Leave);
            0
        }
        WM_LBUTTONDOWN => {
            SetFocus(h);
            SetCapture(h);
            send(Input::Down(pos()));
            0
        }
        WM_LBUTTONUP => {
            ReleaseCapture();
            send(Input::Up(pos()));
            0
        }
        WM_MOUSEWHEEL if is_map() => {
            let delta = ((wp >> 16) & 0xFFFF) as i16 as f32 / 120.0;
            let keys = (wp & 0xFFFF) as u32;
            if keys & MK_CONTROL_ != 0 {
                send(Input::Zoom(1.1f32.powf(delta)));
            } else {
                send(Input::Scroll(Vec2::new(0.0, delta * 50.0)));
            }
            0
        }
        WM_MOUSEHWHEEL if is_map() => {
            let delta = ((wp >> 16) & 0xFFFF) as i16 as f32 / 120.0;
            send(Input::Scroll(Vec2::new(-delta * 50.0, 0.0)));
            0
        }
        WM_SETCURSOR => {
            let c = with_view(|v| v.cursors.get(&(h as isize)).copied())
                .flatten()
                .unwrap_or(IDC_ARROW);
            SetCursor(LoadCursorW(null_mut(), c));
            1
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}
