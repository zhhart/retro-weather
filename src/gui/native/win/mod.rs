//! Windows 11 front end on Win32: an OS title bar, a Mica sidebar with Segoe
//! Fluent Icons, common controls for page content (buttons, check boxes,
//! combo boxes, edits, track bars, list views), dark mode and the accent
//! colour from Windows settings.

mod ctrls;
mod gfx;

use super::shell::{Effect, Look, Page, Shell};
use super::ui::*;
use crate::app_core::{self, Core};
use crate::notify::{self, Note};
use crate::settings::Appearance;
use ctrls::{Extra, Meter, Ops, TableView, H};
use eframe::egui::Vec2;
use gfx::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ptr::{null, null_mut};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows_sys::core::PCWSTR;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Media::Audio::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass, ShellExecuteW};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Sizes in points (1/96 inch).
const SIDE_W: f32 = 248.0;
const BAR_H: f32 = 60.0;
const INFO_H: f32 = 46.0;
const TOAST_W: f32 = 360.0;
const TOAST_H: f32 = 118.0;

const WM_APP_PROCESS: u32 = WM_APP + 1;
const TIMER_TICK: usize = 1;

// -------------------------------------------------------------- shared state

/// A page item drawn by the page window itself (pixel coordinates).
pub enum PItem {
    Panel(RECT, PanelStyle),
    Text {
        r: RECT,
        s: Vec<u16>,
        style: TextStyle,
        wrap: bool,
        color: Option<u32>,
        center: bool,
    },
    Image(RECT, u64),
    Level(RECT, f32),
    /// Border around a list view.
    Frame(RECT),
}

struct SideRow {
    glyph: Vec<u16>,
    label: Vec<u16>,
    badge: Option<Vec<u16>>,
}

#[derive(Default)]
struct Side {
    rows: Vec<SideRow>,
    sel: usize,
    hover: Option<usize>,
    focus: bool,
    /// Greeting, icon image id, tint.
    festive: Option<(Vec<u16>, u64, u32)>,
}

#[derive(Default)]
struct Bar {
    title: Vec<u16>,
    subtitle: Vec<u16>,
    /// Message and whether it is an error.
    info: Option<(Vec<u16>, bool)>,
    places: Vec<String>,
    title_right: i32,
}

struct Toast {
    title: Vec<u16>,
    body: Vec<u16>,
    severe: bool,
}

/// Everything the window procedures need to paint, kept apart from the app
/// state so painting never waits for (or re-enters) the app.
pub struct View {
    scale: f32,
    pal: Pal,
    fonts: Fonts,
    mica: bool,
    items: Vec<PItem>,
    bg: HashMap<isize, u32>,
    brushes: HashMap<u32, HBRUSH>,
    bitmaps: HashMap<u64, Bmp>,
    canvases: HashMap<isize, Bmp>,
    cursors: HashMap<isize, PCWSTR>,
    tables: HashMap<isize, TableView>,
    side: Side,
    bar: Bar,
    toast: Option<Toast>,
    scroll: i32,
    content_h: i32,
}

impl Drop for View {
    fn drop(&mut self) {
        for b in self.brushes.values() {
            unsafe { DeleteObject(*b) };
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Hw {
    main: isize,
    side: isize,
    viewport: isize,
    page: isize,
    search: isize,
    here: isize,
    places: isize,
    fav: isize,
    refresh: isize,
    progress: isize,
    toast: isize,
    toast_show: isize,
    toast_close: isize,
    tip: isize,
}

pub struct St {
    queue: RefCell<Vec<(String, Ev)>>,
    updating: Cell<bool>,
    posted: Cell<bool>,
    keys: RefCell<HashMap<isize, String>>,
    view: RefCell<Option<View>>,
    hw: Cell<Hw>,
    dirty: Cell<bool>,
    restyle: Cell<bool>,
    force_style: Cell<bool>,
}

thread_local! {
    pub static ST: St = St {
        queue: RefCell::new(Vec::new()),
        updating: Cell::new(false),
        posted: Cell::new(false),
        keys: RefCell::new(HashMap::new()),
        view: RefCell::new(None),
        hw: Cell::new(Hw::default()),
        dirty: Cell::new(true),
        restyle: Cell::new(false),
        force_style: Cell::new(false),
    };
    static GUI: RefCell<Option<Gui>> = const { RefCell::new(None) };
}

fn hw() -> Hw {
    ST.with(|s| s.hw.get())
}

fn h(x: isize) -> HWND {
    x as HWND
}

pub fn with_view<R>(f: impl FnOnce(&mut View) -> R) -> Option<R> {
    ST.with(|st| {
        st.view
            .try_borrow_mut()
            .ok()
            .and_then(|mut v| v.as_mut().map(f))
    })
}

/// Queue a control event; it is handled after the current message returns.
pub fn push(key: &str, ev: Ev) {
    ST.with(|st| {
        st.queue.borrow_mut().push((key.to_string(), ev));
        if !st.posted.get() {
            st.posted.set(true);
            unsafe { PostMessageW(h(st.hw.get().main), WM_APP_PROCESS, 0, 0) };
        }
    });
}

pub fn hinst() -> HINSTANCE {
    unsafe { GetModuleHandleW(null()) }
}

fn with_gui(f: impl FnOnce(&mut Gui)) {
    GUI.with(|g| {
        if let Ok(mut g) = g.try_borrow_mut() {
            if let Some(g) = g.as_mut() {
                f(g);
            }
        }
    });
}

// ------------------------------------------------------------------ layout

fn px(v: f32, s: f32) -> i32 {
    (v * s).round() as i32
}

/// Position the window's fixed parts (sidebar, toolbar, page area, pop-up).
fn arrange() {
    let hw = hw();
    if hw.main == 0 {
        return;
    }
    let mut cr: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetClientRect(h(hw.main), &mut cr) };
    let (w, ht) = (cr.right, cr.bottom);
    let Some((s, info, toast, icons)) = with_view(|v| {
        (
            v.scale,
            v.bar.info.is_some(),
            v.toast.is_some(),
            v.fonts.has_icons,
        )
    }) else {
        return;
    };
    let sw = px(SIDE_W, s);
    let bar = px(BAR_H, s);
    let info_h = if info { px(INFO_H, s) } else { 0 };
    let bw = if icons { px(38.0, s) } else { px(76.0, s) };
    let bh = px(34.0, s);
    let by = (bar - bh) / 2;
    let gap = px(4.0, s);
    let refresh_x = w - px(16.0, s) - bw;
    let fav_x = refresh_x - gap - bw;
    let places_x = fav_x - gap - bw;
    let here_x = places_x - gap - bw;
    let search_w = px(260.0, s).min((here_x - px(12.0, s) - sw - px(160.0, s)).max(px(120.0, s)));
    let search_x = here_x - px(12.0, s) - search_w;
    let eh = px(32.0, s);
    let tw = px(TOAST_W, s);
    let th = px(TOAST_H, s);
    unsafe {
        let mv = |x: isize, l: i32, t: i32, ww: i32, hh: i32| {
            SetWindowPos(
                h(x),
                null_mut(),
                l,
                t,
                ww.max(1),
                hh.max(1),
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        };
        mv(hw.side, 0, 0, sw, ht);
        mv(hw.search, search_x, (bar - eh) / 2, search_w, eh);
        mv(hw.here, here_x, by, bw, bh);
        mv(hw.places, places_x, by, bw, bh);
        mv(hw.fav, fav_x, by, bw, bh);
        mv(hw.refresh, refresh_x, by, bw, bh);
        mv(hw.progress, sw, bar - px(3.0, s), w - sw, px(3.0, s));
        mv(hw.viewport, sw, bar + info_h, w - sw, ht - bar - info_h);
        if toast {
            SetWindowPos(
                h(hw.toast),
                HWND_TOP,
                w - px(20.0, s) - tw,
                ht - px(20.0, s) - th,
                tw,
                th,
                SWP_SHOWWINDOW | SWP_NOACTIVATE,
            );
            mv(
                hw.toast_show,
                tw - px(16.0, s) - px(88.0, s),
                th - px(14.0, s) - px(30.0, s),
                px(88.0, s),
                px(30.0, s),
            );
            mv(
                hw.toast_close,
                tw - px(10.0, s) - px(30.0, s),
                px(8.0, s),
                px(30.0, s),
                px(30.0, s),
            );
        } else {
            ShowWindow(h(hw.toast), SW_HIDE);
        }
    }
    with_view(|v| v.bar.title_right = search_x - px(12.0, s));
    unsafe { InvalidateRect(h(hw.main), null(), 0) };
}

fn side_layout(v: &View, w: i32) -> (Option<RECT>, Vec<RECT>) {
    let s = v.scale;
    let mut y = px(8.0, s);
    let festive = v.side.festive.as_ref().map(|_| {
        let r = rect(0, y, w, y + px(40.0, s));
        y += px(44.0, s);
        r
    });
    let rows = (0..v.side.rows.len())
        .map(|i| {
            let t = y + i as i32 * px(40.0, s);
            rect(px(6.0, s), t, w - px(6.0, s), t + px(36.0, s))
        })
        .collect();
    (festive, rows)
}

// --------------------------------------------------------------- painting

/// Draw text that keeps correct alpha over Mica (DrawThemeTextEx), or plain
/// GDI text on an opaque background.
unsafe fn side_text(
    dc: HDC,
    theme: HTHEME,
    s: &[u16],
    r: &RECT,
    font: HFONT,
    color: u32,
    flags: u32,
) {
    if theme == 0 {
        draw_text(dc, s, r, font, color, flags);
        return;
    }
    let old = SelectObject(dc, font);
    let mut opts: DTTOPTS = std::mem::zeroed();
    opts.dwSize = std::mem::size_of::<DTTOPTS>() as u32;
    opts.dwFlags = DTT_COMPOSITED | DTT_TEXTCOLOR;
    opts.crText = color;
    let mut rr = *r;
    let n = s.iter().position(|c| *c == 0).unwrap_or(s.len());
    DrawThemeTextEx(
        theme,
        dc,
        0,
        0,
        s.as_ptr(),
        n as i32,
        flags | DT_NOPREFIX,
        &mut rr,
        &opts,
    );
    SelectObject(dc, old);
}

unsafe fn paint_side(hwnd: HWND) {
    let mut ps: PAINTSTRUCT = std::mem::zeroed();
    let dc = BeginPaint(hwnd, &mut ps);
    let mut cr: RECT = std::mem::zeroed();
    GetClientRect(hwnd, &mut cr);
    let params = BP_PAINTPARAMS {
        cbSize: std::mem::size_of::<BP_PAINTPARAMS>() as u32,
        dwFlags: BPPF_ERASE,
        prcExclude: null(),
        pBlendFunction: null(),
    };
    let mut mdc = null_mut();
    let pb = BeginBufferedPaint(dc, &cr, BPBF_TOPDOWNDIB, &params, &mut mdc);
    if pb == 0 {
        EndPaint(hwnd, &ps);
        return;
    }
    let mut bits: *mut RGBQUAD = null_mut();
    let mut row = 0i32;
    GetBufferedPaintBits(pb, &mut bits, &mut row);
    with_view(|v| {
        let p = v.pal;
        let s = v.scale;
        let w = cr.right;
        let (festive_r, rows) = side_layout(v, w);
        {
            let g = G::pixels(bits as *mut u8, w, cr.bottom, row * 4);
            if !v.mica {
                g.rect(cr, argb(p.side, 255));
            }
            if let Some((_, _, tint)) = &v.side.festive {
                let band = px(22.0, s);
                for k in 0..10 {
                    let a = (30 * (10 - k) / 10) as u8;
                    g.rect(rect(0, k * band, w, (k + 1) * band), argb(*tint, a));
                }
            }
            for (i, r) in rows.iter().enumerate() {
                if i == v.side.sel {
                    g.rrect(*r, 4.0 * s, Some(p.select | 0x0800_0000), None);
                    let ih = px(16.0, s);
                    let t = (r.top + r.bottom - ih) / 2;
                    g.rrect(
                        rect(r.left, t, r.left + px(3.0, s), t + ih),
                        1.5 * s,
                        Some(argb(p.accent, 255)),
                        None,
                    );
                    if v.side.focus {
                        g.rrect(*r, 4.0 * s, None, Some((argb(p.text, 200), 1.5 * s)));
                    }
                } else if Some(i) == v.side.hover {
                    g.rrect(*r, 4.0 * s, Some(p.hover | 0x0400_0000), None);
                }
                if let Some(b) = &v.side.rows[i].badge {
                    let bw = px(12.0, s) + px(7.0, s) * (b.len() as i32 - 1).max(1);
                    let bh = px(18.0, s);
                    let t = (r.top + r.bottom - bh) / 2;
                    let br = rect(r.right - px(10.0, s) - bw, t, r.right - px(10.0, s), t + bh);
                    g.rrect(br, bh as f32 / 2.0, Some(argb(p.accent, 255)), None);
                }
            }
        }
        let theme = if v.mica {
            OpenThemeData(hwnd, windows_sys::core::w!("WINDOW"))
        } else {
            0
        };
        if let (Some(fr), Some((greet, icon, tint))) = (festive_r, &v.side.festive) {
            let ir = px(20.0, s);
            let t = (fr.top + fr.bottom - ir) / 2;
            if let Some(b) = v.bitmaps.get(icon) {
                blit(mdc, b, rect(px(18.0, s), t, px(18.0, s) + ir, t + ir));
            }
            let tr = rect(px(48.0, s), fr.top, fr.right - px(8.0, s), fr.bottom);
            side_text(
                mdc,
                theme,
                greet,
                &tr,
                v.fonts.get(TextStyle::Strong),
                *tint,
                DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
            );
        }
        for (i, r) in rows.iter().enumerate() {
            let row = &v.side.rows[i];
            let gr = rect(r.left + px(12.0, s), r.top, r.left + px(36.0, s), r.bottom);
            if v.fonts.has_icons {
                side_text(
                    mdc,
                    theme,
                    &row.glyph,
                    &gr,
                    v.fonts.icons,
                    p.text,
                    DT_SINGLELINE | DT_VCENTER | DT_CENTER,
                );
            }
            let lx = if v.fonts.has_icons { 46.0 } else { 16.0 };
            let lr = rect(r.left + px(lx, s), r.top, r.right - px(44.0, s), r.bottom);
            side_text(
                mdc,
                theme,
                &row.label,
                &lr,
                v.fonts.get(TextStyle::Body),
                p.text,
                DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
            );
            if let Some(b) = &row.badge {
                let bw = px(12.0, s) + px(7.0, s) * (b.len() as i32 - 1).max(1);
                let br = rect(
                    r.right - px(10.0, s) - bw,
                    r.top,
                    r.right - px(10.0, s),
                    r.bottom,
                );
                side_text(
                    mdc,
                    theme,
                    b,
                    &br,
                    v.fonts.get(TextStyle::Caption),
                    p.on_accent,
                    DT_SINGLELINE | DT_VCENTER | DT_CENTER,
                );
            }
        }
        if theme != 0 {
            CloseThemeData(theme);
        }
    });
    EndBufferedPaint(pb, 1);
    EndPaint(hwnd, &ps);
}

unsafe fn paint_bar(hwnd: HWND) {
    let mut ps: PAINTSTRUCT = std::mem::zeroed();
    let dc = BeginPaint(hwnd, &mut ps);
    let mut mdc = null_mut();
    let pb = BeginBufferedPaint(dc, &ps.rcPaint, BPBF_COMPATIBLEBITMAP, null(), &mut mdc);
    let target = if pb != 0 { mdc } else { dc };
    let mut cr: RECT = std::mem::zeroed();
    GetClientRect(hwnd, &mut cr);
    with_view(|v| {
        let p = v.pal;
        let s = v.scale;
        fill(target, &ps.rcPaint, p.bg);
        let sw = px(SIDE_W, s);
        let x = sw + px(24.0, s);
        let right = v.bar.title_right.max(x + 10);
        if v.bar.subtitle.len() > 1 {
            draw_text(
                target,
                &v.bar.title,
                &rect(x, px(9.0, s), right, px(35.0, s)),
                v.fonts.get(TextStyle::Heading),
                p.text,
                DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
            );
            draw_text(
                target,
                &v.bar.subtitle,
                &rect(x, px(34.0, s), right, px(52.0, s)),
                v.fonts.get(TextStyle::Caption),
                p.text2,
                DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
            );
        } else {
            draw_text(
                target,
                &v.bar.title,
                &rect(x, 0, right, px(BAR_H, s)),
                v.fonts.get(TextStyle::Heading),
                p.text,
                DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
            );
        }
        if let Some((msg, err)) = &v.bar.info {
            let top = px(BAR_H, s);
            let r = rect(
                sw + px(16.0, s),
                top + px(2.0, s),
                cr.right - px(16.0, s),
                top + px(INFO_H - 6.0, s),
            );
            let (bg, border, icon_c, glyph) = if *err {
                (
                    p.error,
                    mix(p.error, p.error_icon, 50),
                    p.error_icon,
                    "\u{EA39}",
                )
            } else {
                (p.info, p.info_border, p.accent, "\u{E946}")
            };
            {
                let g = G::hdc(target);
                g.rrect(
                    r,
                    4.0 * s,
                    Some(argb(bg, 255)),
                    Some((argb(border, 255), 1.0)),
                );
            }
            let mut tx = r.left + px(14.0, s);
            if v.fonts.has_icons {
                let gw = wide(glyph);
                draw_text(
                    target,
                    &gw,
                    &rect(tx, r.top, tx + px(20.0, s), r.bottom),
                    v.fonts.icons,
                    icon_c,
                    DT_SINGLELINE | DT_VCENTER | DT_CENTER,
                );
                tx += px(30.0, s);
            }
            draw_text(
                target,
                msg,
                &rect(tx, r.top, r.right - px(12.0, s), r.bottom),
                v.fonts.get(TextStyle::Body),
                p.text,
                DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
            );
        }
    });
    if pb != 0 {
        EndBufferedPaint(pb, 1);
    }
    EndPaint(hwnd, &ps);
}

unsafe fn paint_toast(hwnd: HWND) {
    let mut ps: PAINTSTRUCT = std::mem::zeroed();
    let dc = BeginPaint(hwnd, &mut ps);
    let mut cr: RECT = std::mem::zeroed();
    GetClientRect(hwnd, &mut cr);
    let mut mdc = null_mut();
    let pb = BeginBufferedPaint(dc, &cr, BPBF_COMPATIBLEBITMAP, null(), &mut mdc);
    let target = if pb != 0 { mdc } else { dc };
    with_view(|v| {
        let p = v.pal;
        let s = v.scale;
        fill(target, &cr, p.bg);
        let Some(t) = &v.toast else { return };
        {
            let g = G::hdc(target);
            let card = if p.dark {
                rgb(0x2C, 0x2C, 0x2C)
            } else {
                rgb(0xFC, 0xFC, 0xFC)
            };
            g.rrect(
                cr,
                8.0 * s,
                Some(argb(card, 255)),
                Some((argb(mix(card, p.text, 50), 255), 1.0)),
            );
            if t.severe {
                g.rrect(
                    rect(px(6.0, s), px(14.0, s), px(9.0, s), cr.bottom - px(14.0, s)),
                    1.5 * s,
                    Some(argb(p.error_icon, 255)),
                    None,
                );
            }
        }
        let x = px(18.0, s);
        draw_text(
            target,
            &t.title,
            &rect(x, px(12.0, s), cr.right - px(44.0, s), px(34.0, s)),
            v.fonts.get(TextStyle::Strong),
            p.text,
            DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
        );
        draw_text(
            target,
            &t.body,
            &rect(
                x,
                px(36.0, s),
                cr.right - px(18.0, s),
                cr.bottom - px(50.0, s),
            ),
            v.fonts.get(TextStyle::Body),
            p.text2,
            DT_WORDBREAK | DT_EDITCONTROL | DT_END_ELLIPSIS,
        );
    });
    if pb != 0 {
        EndBufferedPaint(pb, 1);
    }
    EndPaint(hwnd, &ps);
}

unsafe fn paint_page_window(hwnd: HWND) {
    let mut ps: PAINTSTRUCT = std::mem::zeroed();
    let dc = BeginPaint(hwnd, &mut ps);
    let mut mdc = null_mut();
    let pb = BeginBufferedPaint(dc, &ps.rcPaint, BPBF_COMPATIBLEBITMAP, null(), &mut mdc);
    let target = if pb != 0 { mdc } else { dc };
    with_view(|v| ctrls::paint_page(v, target, ps.rcPaint));
    if pb != 0 {
        EndBufferedPaint(pb, 1);
    }
    EndPaint(hwnd, &ps);
}

// ------------------------------------------------------------- scrolling

fn scroll_to(pos: i32) {
    let hw = hw();
    let mut cr: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetClientRect(h(hw.viewport), &mut cr) };
    let Some(pos) = with_view(|v| {
        let max = (v.content_h - cr.bottom).max(0);
        v.scroll = pos.clamp(0, max);
        v.scroll
    }) else {
        return;
    };
    unsafe {
        SetScrollPos(h(hw.viewport), SB_VERT, pos, 1);
        SetWindowPos(
            h(hw.page),
            null_mut(),
            0,
            -pos,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

// --------------------------------------------------------- window procedures

unsafe extern "system" fn main_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_SIZE => {
            arrange();
            0
        }
        WM_GETMINMAXINFO => {
            let mm = &mut *(lp as *mut MINMAXINFO);
            let s = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
            mm.ptMinTrackSize = POINT {
                x: px(760.0, s),
                y: px(560.0, s),
            };
            0
        }
        WM_DPICHANGED => {
            let r = &*(lp as *const RECT);
            SetWindowPos(
                hwnd,
                null_mut(),
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            ST.with(|st| {
                st.force_style.set(true);
                st.restyle.set(true);
            });
            0
        }
        WM_SETTINGCHANGE | WM_THEMECHANGED | WM_SYSCOLORCHANGE | WM_DWMCOLORIZATIONCOLORCHANGED => {
            ST.with(|st| st.restyle.set(true));
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            paint_bar(hwnd);
            0
        }
        WM_COMMAND => {
            let ctl = lp;
            if ctl != 0 && ctl == hw().places && ((wp >> 16) & 0xFFFF) as u32 == BN_CLICKED {
                places_menu(hwnd);
            } else {
                ctrls::on_command(wp, lp);
            }
            0
        }
        WM_DRAWITEM => {
            let bg = with_view(|v| v.pal.bg).unwrap_or(0xFFFFFF);
            ctrls::draw_item(&*(lp as *const DRAWITEMSTRUCT), bg);
            1
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX | WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
            ctrls::ctl_color(msg, wp as HDC, lp as HWND, |p| p.bg)
        }
        WM_TIMER if wp == TIMER_TICK => {
            with_gui(|g| g.tick());
            0
        }
        WM_APP_PROCESS => {
            ST.with(|st| st.posted.set(false));
            with_gui(|g| g.process());
            0
        }
        WM_CLOSE => {
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe fn places_menu(hwnd: HWND) {
    let places = with_view(|v| v.bar.places.clone()).unwrap_or_default();
    let menu = CreatePopupMenu();
    if places.is_empty() {
        let t = wide("No favorites yet");
        AppendMenuW(menu, MF_STRING | MF_GRAYED, 1, t.as_ptr());
    }
    for (i, p) in places.iter().enumerate() {
        let t = wide(p);
        AppendMenuW(menu, MF_STRING, i + 1, t.as_ptr());
    }
    let mut r: RECT = std::mem::zeroed();
    GetWindowRect(h(hw().places), &mut r);
    let cmd = TrackPopupMenu(
        menu,
        TPM_RETURNCMD | TPM_RIGHTALIGN | TPM_TOPALIGN,
        r.right,
        r.bottom + 2,
        0,
        hwnd,
        null(),
    );
    DestroyMenu(menu);
    if cmd > 0 && !places.is_empty() {
        push("tb-place", Ev::Select(cmd as usize - 1));
    }
}

fn side_hit(hwnd: HWND, x: i32, y: i32) -> Option<usize> {
    let mut cr: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetClientRect(hwnd, &mut cr) };
    with_view(|v| {
        let (_, rows) = side_layout(v, cr.right);
        rows.iter().position(|r| contains(r, x, y))
    })
    .flatten()
}

fn side_select(hwnd: HWND, i: usize) {
    let changed = with_view(|v| {
        if i >= v.side.rows.len() || v.side.sel == i {
            return false;
        }
        v.side.sel = i;
        true
    })
    .unwrap_or(false);
    if changed {
        unsafe { InvalidateRect(hwnd, null(), 0) };
        push("nav", Ev::Select(i));
    }
}

unsafe extern "system" fn side_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let xy = || {
        (
            (lp & 0xFFFF) as i16 as i32,
            ((lp >> 16) & 0xFFFF) as i16 as i32,
        )
    };
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            paint_side(hwnd);
            0
        }
        WM_MOUSEMOVE => {
            let (x, y) = xy();
            let hit = side_hit(hwnd, x, y);
            let changed = with_view(|v| {
                let c = v.side.hover != hit;
                v.side.hover = hit;
                c
            })
            .unwrap_or(false);
            if changed {
                let mut t = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                TrackMouseEvent(&mut t);
                InvalidateRect(hwnd, null(), 0);
            }
            0
        }
        WM_MOUSELEAVE => {
            with_view(|v| v.side.hover = None);
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_LBUTTONDOWN => {
            let (x, y) = xy();
            if let Some(i) = side_hit(hwnd, x, y) {
                side_select(hwnd, i);
            }
            0
        }
        WM_KEYDOWN => {
            let Some((sel, n)) = with_view(|v| (v.side.sel, v.side.rows.len())) else {
                return 0;
            };
            let next = match wp as u16 {
                VK_UP => sel.checked_sub(1),
                VK_DOWN => (sel + 1 < n).then_some(sel + 1),
                VK_HOME => Some(0),
                VK_END => n.checked_sub(1),
                _ => None,
            };
            if let Some(i) = next {
                side_select(hwnd, i);
            }
            0
        }
        WM_GETDLGCODE => DLGC_WANTARROWS as LRESULT,
        WM_SETFOCUS | WM_KILLFOCUS => {
            with_view(|v| v.side.focus = msg == WM_SETFOCUS);
            InvalidateRect(hwnd, null(), 0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe extern "system" fn viewport_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_SIZE => {
            ST.with(|st| st.dirty.set(true));
            with_gui(|g| g.rebuild());
            0
        }
        WM_ERASEBKGND => {
            let mut cr: RECT = std::mem::zeroed();
            GetClientRect(hwnd, &mut cr);
            let bg = with_view(|v| v.pal.bg).unwrap_or(0xFFFFFF);
            fill(wp as HDC, &cr, bg);
            1
        }
        WM_VSCROLL => {
            let mut si: SCROLLINFO = std::mem::zeroed();
            si.cbSize = std::mem::size_of::<SCROLLINFO>() as u32;
            si.fMask = SIF_ALL;
            GetScrollInfo(hwnd, SB_VERT, &mut si);
            let s = with_view(|v| v.scale).unwrap_or(1.0);
            let line = px(40.0, s);
            let pos = match (wp & 0xFFFF) as u32 {
                x if x == SB_LINEUP as u32 => si.nPos - line,
                x if x == SB_LINEDOWN as u32 => si.nPos + line,
                x if x == SB_PAGEUP as u32 => si.nPos - si.nPage as i32,
                x if x == SB_PAGEDOWN as u32 => si.nPos + si.nPage as i32,
                x if x == SB_THUMBTRACK as u32 || x == SB_THUMBPOSITION as u32 => si.nTrackPos,
                x if x == SB_TOP as u32 => 0,
                x if x == SB_BOTTOM as u32 => si.nMax,
                _ => si.nPos,
            };
            scroll_to(pos);
            0
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp >> 16) & 0xFFFF) as i16 as i32;
            let s = with_view(|v| v.scale).unwrap_or(1.0);
            let cur = with_view(|v| v.scroll).unwrap_or(0);
            scroll_to(cur - delta * px(48.0, s) / 120);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe extern "system" fn page_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            paint_page_window(hwnd);
            0
        }
        WM_PRINTCLIENT => {
            let mut cr: RECT = std::mem::zeroed();
            GetClientRect(hwnd, &mut cr);
            with_view(|v| ctrls::paint_page(v, wp as HDC, cr));
            0
        }
        WM_COMMAND => {
            ctrls::on_command(wp, lp);
            0
        }
        WM_HSCROLL => {
            ctrls::on_hscroll(lp);
            0
        }
        WM_NOTIFY => ctrls::on_notify(lp).unwrap_or_else(|| DefWindowProcW(hwnd, msg, wp, lp)),
        WM_DRAWITEM => {
            let bg = with_view(|v| v.pal.bg).unwrap_or(0xFFFFFF);
            ctrls::draw_item(&*(lp as *const DRAWITEMSTRUCT), bg);
            1
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX | WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
            ctrls::ctl_color(msg, wp as HDC, lp as HWND, |p| p.bg)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe extern "system" fn toast_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            paint_toast(hwnd);
            0
        }
        WM_COMMAND => {
            ctrls::on_command(wp, lp);
            0
        }
        WM_DRAWITEM => {
            let bg = with_view(|v| {
                if v.pal.dark {
                    rgb(0x2C, 0x2C, 0x2C)
                } else {
                    rgb(0xFC, 0xFC, 0xFC)
                }
            })
            .unwrap_or(0xFFFFFF);
            ctrls::draw_item(&*(lp as *const DRAWITEMSTRUCT), bg);
            1
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX | WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
            ctrls::ctl_color(msg, wp as HDC, lp as HWND, |p| {
                if p.dark {
                    rgb(0x2C, 0x2C, 0x2C)
                } else {
                    rgb(0xFC, 0xFC, 0xFC)
                }
            })
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// Hover highlight for the toolbar's icon buttons.
unsafe extern "system" fn hot_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    let prop = windows_sys::core::w!("wx-hot");
    match msg {
        WM_MOUSEMOVE => {
            if GetPropW(hwnd, prop).is_null() {
                SetPropW(hwnd, prop, 1 as HANDLE);
                let mut t = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                TrackMouseEvent(&mut t);
                InvalidateRect(hwnd, null(), 0);
            }
        }
        WM_MOUSELEAVE => {
            RemovePropW(hwnd, prop);
            InvalidateRect(hwnd, null(), 0);
        }
        WM_NCDESTROY => {
            RemovePropW(hwnd, prop);
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

// ------------------------------------------------------------------ the app

struct Gui {
    shell: Shell,
    rec: Reconciler<H>,
    meter: Meter,
    page: Option<Page>,
    ticks: u64,
    notes: Vec<Note>,
    toast_note: Option<usize>,
    toast_until: Option<Instant>,
    last_status: Option<(String, bool)>,
    fav_tip: String,
}

const GLYPH_LOCATE: &str = "\u{E81D}";
const GLYPH_PLACES: &str = "\u{E728}";
const GLYPH_STAR: &str = "\u{E734}";
const GLYPH_STAR_FILL: &str = "\u{E735}";
const GLYPH_REFRESH: &str = "\u{E72C}";
const GLYPH_CLOSE: &str = "\u{E711}";

impl Gui {
    fn ops(&self) -> Option<Ops> {
        let hw = hw();
        with_view(|v| Ops {
            page: h(hw.page),
            tip: h(hw.tip),
            scale: v.scale,
            font: v.fonts.get(TextStyle::Body),
            pal: v.pal,
        })
    }

    fn look(&self) -> Look {
        let dark = match self.shell.core.settings.appearance {
            Appearance::Auto => os_dark(),
            Appearance::Light => false,
            Appearance::Dark => true,
        };
        Look {
            dark,
            accent: os_accent(dark),
            reduce_motion: reduce_motion(),
        }
    }

    /// Re-read the Windows look. Dark mode, accent and DPI changes recreate
    /// fonts and controls.
    fn restyle(&mut self, force: bool) {
        let hw = hw();
        let main = h(hw.main);
        let scale = unsafe { GetDpiForWindow(main) }.max(96) as f32 / 96.0;
        let look = self.look();
        let cur = with_view(|v| v.scale);
        let big = force
            || cur.is_none()
            || cur != Some(scale)
            || look.dark != self.shell.look.dark
            || look.accent != self.shell.look.accent;
        self.shell.set_look(look);
        if !big {
            return;
        }
        let dark = look.dark;
        set_app_dark(dark);
        let mica;
        unsafe {
            let v: BOOL = dark as BOOL;
            DwmSetWindowAttribute(
                main,
                DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
                &v as *const BOOL as *const _,
                4,
            );
            let backdrop: i32 = 2; // DWMSBT_MAINWINDOW (Mica)
            mica = mica_supported()
                && DwmSetWindowAttribute(
                    main,
                    DWMWA_SYSTEMBACKDROP_TYPE as u32,
                    &backdrop as *const i32 as *const _,
                    4,
                ) == 0;
            let m = MARGINS {
                cxLeftWidth: if mica { px(SIDE_W, scale) } else { 0 },
                cxRightWidth: 0,
                cyTopHeight: 0,
                cyBottomHeight: 0,
            };
            DwmExtendFrameIntoClientArea(main, &m);
        }
        if let Some(mut ops) = self.ops() {
            ST.with(|st| st.updating.set(true));
            self.rec.clear(&mut ops);
            ST.with(|st| st.updating.set(false));
        }
        let fonts = Fonts::new(scale);
        let body = fonts.get(TextStyle::Body);
        let (icons, has_icons) = (fonts.icons, fonts.has_icons);
        let new = View {
            scale,
            pal: Pal::new(dark, look.accent),
            fonts,
            mica,
            items: Vec::new(),
            bg: HashMap::new(),
            brushes: HashMap::new(),
            bitmaps: HashMap::new(),
            canvases: HashMap::new(),
            cursors: HashMap::new(),
            tables: HashMap::new(),
            side: Side::default(),
            bar: Bar::default(),
            toast: None,
            scroll: 0,
            content_h: 0,
        };
        let old = ST.with(|st| st.view.borrow_mut().replace(new));
        unsafe {
            let setf = |x: isize, f: HFONT| {
                SendMessageW(h(x), WM_SETFONT, f as usize, 1);
            };
            setf(hw.search, body);
            SetWindowPos(
                h(hw.search),
                null_mut(),
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
            theme_control(h(hw.search), ThemeKind::Field, dark);
            for (b, glyph, word) in [
                (hw.here, GLYPH_LOCATE, "Locate"),
                (hw.places, GLYPH_PLACES, "Places"),
                (hw.fav, GLYPH_STAR, "Save"),
                (hw.refresh, GLYPH_REFRESH, "Refresh"),
            ] {
                setf(b, if has_icons { icons } else { body });
                ctrls::set_text(h(b), if has_icons { glyph } else { word });
            }
            setf(hw.toast_show, body);
            setf(hw.toast_close, if has_icons { icons } else { body });
            ctrls::set_text(h(hw.toast_close), if has_icons { GLYPH_CLOSE } else { "x" });
            for x in [hw.toast_show, hw.toast_close] {
                theme_control(h(x), ThemeKind::Explorer, dark);
            }
            theme_control(h(hw.tip), ThemeKind::Explorer, dark);
            SendMessageW(h(hw.tip), TTM_SETMAXTIPWIDTH, 0, px(380.0, scale) as isize);
            theme_control(h(hw.viewport), ThemeKind::Explorer, dark);
            allow_dark(main, dark);
        }
        drop(old);
        self.page = None;
        self.fav_tip.clear();
        ST.with(|st| st.dirty.set(true));
        arrange();
        self.chrome();
        unsafe {
            RedrawWindow(
                main,
                null(),
                null_mut(),
                RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN | RDW_FRAME,
            );
        }
    }

    fn chrome(&mut self) {
        let hw = hw();
        let tb = self.shell.toolbar();
        let title = self.shell.window_title();
        let items = self.shell.sidebar();
        let festive = self.shell.festive();
        let status = self.shell.status();
        self.last_status = status.clone();
        unsafe {
            ctrls::set_text(h(hw.main), &title);
            if GetFocus() != h(hw.search) && ctrls::get_text(h(hw.search)) != tb.search {
                ST.with(|st| st.updating.set(true));
                ctrls::set_text(h(hw.search), &tb.search);
                ST.with(|st| st.updating.set(false));
            }
            let has_icons = with_view(|v| v.fonts.has_icons).unwrap_or(false);
            let on = tb.favorite == Some(true);
            let label = match (has_icons, on) {
                (true, true) => GLYPH_STAR_FILL,
                (true, false) => GLYPH_STAR,
                (false, true) => "Saved",
                (false, false) => "Save",
            };
            if ctrls::get_text(h(hw.fav)) != label {
                ctrls::set_text(h(hw.fav), label);
            }
            EnableWindow(h(hw.fav), tb.favorite.is_some() as BOOL);
            let tip = if on {
                "Remove from favorites"
            } else {
                "Add to favorites"
            };
            if self.fav_tip != tip {
                self.fav_tip = tip.into();
                ctrls::tool(
                    h(hw.tip),
                    h(hw.main),
                    hw.fav as usize,
                    true,
                    rect(0, 0, 0, 0),
                    Some(tip),
                );
            }
            ShowWindow(h(hw.progress), if tb.loading { SW_SHOWNA } else { SW_HIDE });
            SendMessageW(h(hw.progress), PBM_SETMARQUEE, tb.loading as usize, 30);
            EnableWindow(h(hw.refresh), (!tb.loading) as BOOL);
        }
        let sel = items
            .iter()
            .position(|i| i.page == self.shell.page)
            .unwrap_or(0);
        let info_was = with_view(|v| v.bar.info.is_some()).unwrap_or(false);
        with_view(|v| {
            v.bar.title = wide(&tb.title);
            v.bar.subtitle = wide(&tb.subtitle);
            v.bar.places = tb.places.clone();
            v.bar.info = status.as_ref().map(|(m, e)| (wide(m), *e));
            v.side.rows = items
                .iter()
                .map(|i| SideRow {
                    glyph: wide(&i.page.symbol().segoe.to_string()),
                    label: wide(i.label),
                    badge: i.badge.as_deref().map(wide),
                })
                .collect();
            v.side.sel = sel;
            v.side.festive = festive.as_ref().map(|f| {
                v.bitmaps
                    .entry(f.icon.id)
                    .or_insert_with(|| bitmap(&f.icon, None));
                (
                    wide(f.greeting),
                    f.icon.id,
                    if v.pal.dark {
                        mix(cref(f.tint), rgb(0xFF, 0xFF, 0xFF), 110)
                    } else {
                        cref(f.tint)
                    },
                )
            });
        });
        if status.is_some() != info_was {
            arrange();
        }
        unsafe {
            InvalidateRect(h(hw.main), null(), 0);
            InvalidateRect(h(hw.side), null(), 0);
        }
    }

    fn rebuild(&mut self) {
        let hw = hw();
        let vp = h(hw.viewport);
        let page = self.shell.page;
        let scrolls = page.scrolls();
        unsafe { ShowScrollBar(vp, SB_VERT, scrolls as BOOL) };
        let mut cr: RECT = unsafe { std::mem::zeroed() };
        unsafe { GetClientRect(vp, &mut cr) };
        let (vw, vh) = (cr.right, cr.bottom);
        let Some(mut ops) = self.ops() else { return };
        let s = ops.scale;
        if vw < 50 || vh < 50 {
            return;
        }
        ST.with(|st| st.dirty.set(false));
        self.shell.width = vw as f32 / s;
        self.shell.scale = s;
        let node = self.shell.build();
        let (placed, ch) = layout_page(
            &mut self.meter,
            &node,
            vw as f32 / s,
            vh as f32 / s,
            scrolls,
        );
        ST.with(|st| st.updating.set(true));
        let new_page = self.page != Some(page);
        if new_page {
            self.rec.clear(&mut ops);
        }
        self.rec.sync(&mut ops, &placed);
        ST.with(|st| st.updating.set(false));

        let mut items = Vec::with_capacity(placed.len());
        let mut images: Vec<&Image> = Vec::new();
        for p in &placed {
            let r = ops.px(p.rect);
            match p.leaf {
                Leaf::Panel(st) => items.push(PItem::Panel(r, *st)),
                Leaf::Text {
                    text,
                    style,
                    wrap,
                    color,
                    center,
                } => items.push(PItem::Text {
                    r,
                    s: wide(text),
                    style: *style,
                    wrap: *wrap,
                    color: color.map(cref),
                    center: *center,
                }),
                Leaf::Image(img) => {
                    images.push(img);
                    // Keep the picture's shape: centered in its space, and
                    // scaled down only when it doesn't fit.
                    let size = img.size_pt() * s;
                    let (rw, rh) = ((r.right - r.left) as f32, (r.bottom - r.top) as f32);
                    let k = (rw / size.x).min(rh / size.y).min(1.0);
                    let (w, h) = ((size.x * k).round() as i32, (size.y * k).round() as i32);
                    let x = (r.left + r.right - w) / 2;
                    let y = (r.top + r.bottom - h) / 2;
                    items.push(PItem::Image(rect(x, y, x + w, y + h), img.id));
                }
                Leaf::Level { value } => {
                    let bh = px(6.0, s);
                    let t = (r.top + r.bottom - bh) / 2;
                    items.push(PItem::Level(rect(r.left, t, r.right, t + bh), *value));
                }
                Leaf::Table { .. } => items.push(PItem::Frame(inset(r, -1))),
                _ => {}
            }
        }
        let content_h = if scrolls { px(ch, s).max(vh) } else { vh };
        let controls: Vec<(isize, RECT)> = placed
            .iter()
            .filter_map(|p| {
                let hd = self.rec.handle(&p.key)?;
                (hd.hwnd != 0).then(|| (hd.hwnd, ops.px(p.rect)))
            })
            .collect();
        let scroll = with_view(|v| {
            v.items = items;
            let keep: std::collections::HashSet<u64> = images
                .iter()
                .map(|i| i.id)
                .chain(v.side.festive.as_ref().map(|f| f.1))
                .collect();
            v.bitmaps.retain(|id, _| keep.contains(id));
            for img in &images {
                v.bitmaps.entry(img.id).or_insert_with(|| bitmap(img, None));
            }
            v.bg.clear();
            for (hwnd, r) in &controls {
                let c = ctrls::bg_at(v, r);
                v.bg.insert(*hwnd, c);
            }
            v.content_h = content_h;
            if new_page {
                v.scroll = 0;
            }
            v.scroll = v.scroll.clamp(0, (content_h - vh).max(0));
            v.scroll
        })
        .unwrap_or(0);
        unsafe {
            SetWindowPos(
                h(hw.page),
                null_mut(),
                0,
                -scroll,
                vw,
                content_h,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            if scrolls {
                let si = SCROLLINFO {
                    cbSize: std::mem::size_of::<SCROLLINFO>() as u32,
                    fMask: SIF_RANGE | SIF_PAGE | SIF_POS | SIF_DISABLENOSCROLL,
                    nMin: 0,
                    nMax: content_h - 1,
                    nPage: vh as u32,
                    nPos: scroll,
                    nTrackPos: 0,
                };
                SetScrollInfo(vp, SB_VERT, &si, 1);
            }
            RedrawWindow(
                h(hw.page),
                null(),
                null_mut(),
                RDW_INVALIDATE | RDW_ALLCHILDREN,
            );
        }
        self.page = Some(page);
        drop(node);
        self.paint_canvases(true);
    }

    fn paint_canvases(&mut self, all: bool) {
        let mut todo: Vec<(CanvasId, isize, Vec2)> = Vec::new();
        for (_, hd) in self.rec.keys() {
            if let Extra::Canvas { id, size, stale } = &*hd.extra {
                let s = size.get();
                if s.x < 2.0 || s.y < 2.0 {
                    continue;
                }
                let anim_ok = *id != CanvasId::Scene || self.ticks % 2 == 0;
                if stale.get() || all || (anim_ok && self.shell.canvas_wants_frame(*id)) {
                    stale.set(false);
                    todo.push((*id, hd.hwnd, s));
                }
            }
        }
        for (id, hwnd, s) in todo {
            let (img, fx) = self.shell.canvas_frame(id, s);
            let cursor = if id != CanvasId::HourlyChart {
                use eframe::egui::CursorIcon as C;
                Some(match self.shell.canvas_cursor(id) {
                    C::Grab | C::PointingHand => IDC_HAND,
                    C::Grabbing => IDC_SIZEALL,
                    _ => IDC_ARROW,
                })
            } else {
                None
            };
            with_view(|v| {
                v.canvases.insert(hwnd, bitmap(&img, None));
                if let Some(c) = cursor {
                    v.cursors.insert(hwnd, c);
                }
            });
            unsafe { InvalidateRect(h(hwnd), null(), 0) };
            self.effects(fx);
        }
    }

    fn show_toast(&mut self, title: &str, body: &str, severe: bool, note: Option<usize>) {
        let hw = hw();
        with_view(|v| {
            v.toast = Some(Toast {
                title: wide(title),
                body: wide(body),
                severe,
            })
        });
        self.toast_note = note;
        self.toast_until = (!severe).then(|| Instant::now() + Duration::from_secs(7));
        unsafe {
            ShowWindow(
                h(hw.toast_show),
                if note.is_some() { SW_SHOWNA } else { SW_HIDE },
            );
        }
        arrange();
        unsafe { InvalidateRect(h(hw.toast), null(), 0) };
    }

    fn hide_toast(&mut self) {
        with_view(|v| v.toast = None);
        self.toast_until = None;
        self.toast_note = None;
        arrange();
    }

    fn effects(&mut self, fx: Vec<Effect>) {
        let hw = hw();
        for e in fx {
            match e {
                Effect::Rebuild => ST.with(|st| st.dirty.set(true)),
                Effect::Chrome => self.chrome(),
                Effect::Appearance => ST.with(|st| st.restyle.set(true)),
                Effect::Notify {
                    note,
                    os,
                    popup,
                    sound,
                } => {
                    if std::env::var_os("WEATHER_DEBUG").is_some() {
                        eprintln!(
                            "notify os={os} popup={popup}: {} / {}",
                            note.title, note.body
                        );
                    }
                    if os {
                        if let Err(e) = notify::send_native(&note.title, &note.body, note.severe) {
                            self.show_toast("Notifications", &e, false, None);
                        }
                    }
                    if popup {
                        self.notes.push(note.clone());
                        let i = self.notes.len() - 1;
                        self.show_toast(&note.title, &note.body, note.severe, Some(i));
                    }
                    if sound {
                        let alias = wide("Notification.Default");
                        unsafe {
                            PlaySoundW(alias.as_ptr(), null_mut(), SND_ALIAS | SND_ASYNC);
                        }
                    }
                }
                Effect::OpenUrl(url) => {
                    let op = wide("open");
                    let u = wide(&url);
                    unsafe {
                        ShellExecuteW(
                            h(hw.main),
                            op.as_ptr(),
                            u.as_ptr(),
                            null(),
                            null(),
                            SW_SHOWNORMAL,
                        );
                    }
                }
                Effect::Relaunch => app_core::relaunch(),
                Effect::Restart(path) => app_core::restart(&path),
                Effect::FocusSearch => unsafe {
                    SetFocus(h(hw.search));
                    SendMessageW(h(hw.search), EM_SETSEL, 0, -1);
                },
                Effect::SettingsWindow => {
                    self.shell.page = Page::Settings;
                    ST.with(|st| st.dirty.set(true));
                    self.chrome();
                }
            }
        }
    }

    fn process(&mut self) {
        let q: Vec<(String, Ev)> = ST.with(|st| std::mem::take(&mut *st.queue.borrow_mut()));
        for (k, ev) in q {
            if let Some(rest) = k.strip_prefix("canvas-input:") {
                if let Ev::Canvas(i) = ev {
                    let id = match rest {
                        "canvas-Map" => CanvasId::Map,
                        "canvas-Scene" => CanvasId::Scene,
                        _ => CanvasId::HourlyChart,
                    };
                    self.shell.canvas_input(id, i);
                }
                continue;
            }
            match k.as_str() {
                "toast-close" => {
                    self.hide_toast();
                    continue;
                }
                "toast-show" => {
                    if let Some(n) = self.toast_note.and_then(|i| self.notes.get(i)).cloned() {
                        self.shell.open_note(&n);
                        ST.with(|st| st.dirty.set(true));
                        self.chrome();
                    }
                    self.hide_toast();
                    continue;
                }
                _ => {}
            }
            let fx = self.shell.on(&k, ev);
            self.effects(fx);
        }
        if ST.with(|st| st.dirty.get()) {
            self.rebuild();
        }
        self.paint_canvases(false);
    }

    fn tick(&mut self) {
        self.ticks += 1;
        if ST.with(|st| !st.queue.borrow().is_empty()) {
            self.process();
        }
        if ST.with(|st| st.restyle.replace(false)) {
            let force = ST.with(|st| st.force_style.replace(false));
            self.restyle(force);
        }
        if self.ticks % 20 == 0 && std::env::var_os("WEATHER_WINDOW_INFO").is_some() {
            // Visible frame in physical pixels (without the resize border).
            let mut r: RECT = unsafe { std::mem::zeroed() };
            let ok = unsafe {
                DwmGetWindowAttribute(
                    h(hw().main),
                    DWMWA_EXTENDED_FRAME_BOUNDS as u32,
                    &mut r as *mut RECT as *mut core::ffi::c_void,
                    std::mem::size_of::<RECT>() as u32,
                )
            };
            if ok == 0 {
                super::report_window(
                    "main",
                    r.left as f64,
                    r.top as f64,
                    (r.right - r.left) as f64,
                    (r.bottom - r.top) as f64,
                );
            }
        }
        if self.ticks % 2 == 0 {
            let fx = self.shell.tick();
            self.effects(fx);
            if self.shell.status() != self.last_status {
                self.chrome();
            }
        }
        if self.toast_until.is_some_and(|t| Instant::now() > t) {
            self.hide_toast();
        }
        if ST.with(|st| st.dirty.get()) {
            self.rebuild();
        } else {
            self.paint_canvases(false);
        }
    }
}

// --------------------------------------------------------------------- run

unsafe fn register(name: PCWSTR, proc_: WNDPROC, icon: HICON) -> bool {
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_DBLCLKS,
        lpfnWndProc: proc_,
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst(),
        hIcon: icon,
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        hbrBackground: null_mut(),
        lpszMenuName: null(),
        lpszClassName: name,
        hIconSm: icon,
    };
    RegisterClassExW(&wc) != 0
}

pub fn run(initial: Option<String>) -> Result<i32, String> {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let icc = INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_STANDARD_CLASSES
                | ICC_LISTVIEW_CLASSES
                | ICC_BAR_CLASSES
                | ICC_PROGRESS_CLASS
                | ICC_TAB_CLASSES,
        };
        InitCommonControlsEx(&icc);
        gdiplus_init();
        let icon = LoadIconW(hinst(), 1 as PCWSTR);
        let main_cls = windows_sys::core::w!("WxMain");
        let ok = register(main_cls, Some(main_proc), icon)
            && register(windows_sys::core::w!("WxSide"), Some(side_proc), null_mut())
            && register(
                windows_sys::core::w!("WxViewport"),
                Some(viewport_proc),
                null_mut(),
            )
            && register(windows_sys::core::w!("WxPage"), Some(page_proc), null_mut())
            && register(
                windows_sys::core::w!("WxToast"),
                Some(toast_proc),
                null_mut(),
            )
            && register(ctrls::CANVAS_CLASS, Some(ctrls::canvas_proc), null_mut());
        if !ok {
            return Err("The System look could not start (window classes).".into());
        }
        let title = wide("Weather");
        let main = CreateWindowExW(
            WS_EX_CONTROLPARENT,
            main_cls,
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            1120,
            780,
            null_mut(),
            null_mut(),
            hinst(),
            null(),
        );
        if main.is_null() {
            return Err("The System look could not start (no window).".into());
        }
        let mk = |parent: HWND, cls: PCWSTR, style: u32, ex: u32| {
            ctrls::child(parent, cls, "", style, ex, null_mut())
        };
        let side = mk(main, windows_sys::core::w!("WxSide"), WS_TABSTOP, 0);
        let viewport = mk(
            main,
            windows_sys::core::w!("WxViewport"),
            WS_CLIPCHILDREN | WS_VSCROLL,
            WS_EX_CONTROLPARENT,
        );
        let page = mk(
            viewport,
            windows_sys::core::w!("WxPage"),
            WS_CLIPCHILDREN,
            WS_EX_CONTROLPARENT,
        );
        let search = ctrls::new_edit(
            main,
            "",
            "Search city, ZIP code or lat,lon",
            null_mut(),
            false,
        );
        let btn = windows_sys::core::w!("BUTTON");
        let tool_btn = |key: &str| {
            let b = mk(main, btn, BS_OWNERDRAW as u32 | WS_TABSTOP, 0);
            SetWindowLongPtrW(b, GWLP_USERDATA, ctrls::UD_TOOLBAR);
            SetWindowSubclass(b, Some(hot_proc), 1, 0);
            ST.with(|st| st.keys.borrow_mut().insert(b as isize, key.to_string()));
            b
        };
        let here = tool_btn("tb-here");
        let places = tool_btn("tb-places");
        let fav = tool_btn("tb-fav");
        let refresh = tool_btn("tb-refresh");
        let progress = mk(main, PROGRESS_CLASSW, PBS_MARQUEE as u32, 0);
        ShowWindow(progress, SW_HIDE);
        let toast = mk(
            main,
            windows_sys::core::w!("WxToast"),
            WS_CLIPCHILDREN,
            WS_EX_CONTROLPARENT,
        );
        ShowWindow(toast, SW_HIDE);
        let toast_show = ctrls::child(
            toast,
            btn,
            "Show",
            BS_PUSHBUTTON as u32 | WS_TABSTOP,
            0,
            null_mut(),
        );
        let toast_close = ctrls::child(
            toast,
            btn,
            "x",
            BS_PUSHBUTTON as u32 | WS_TABSTOP,
            0,
            null_mut(),
        );
        let tip = CreateWindowExW(
            WS_EX_TOPMOST,
            TOOLTIPS_CLASSW,
            null(),
            WS_POPUP | TTS_ALWAYSTIP as u32 | TTS_NOPREFIX as u32,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            main,
            null_mut(),
            hinst(),
            null(),
        );
        ST.with(|st| {
            let mut k = st.keys.borrow_mut();
            k.insert(search as isize, "tb-search".into());
            k.insert(toast_show as isize, "toast-show".into());
            k.insert(toast_close as isize, "toast-close".into());
            st.hw.set(Hw {
                main: main as isize,
                side: side as isize,
                viewport: viewport as isize,
                page: page as isize,
                search: search as isize,
                here: here as isize,
                places: places as isize,
                fav: fav as isize,
                refresh: refresh as isize,
                progress: progress as isize,
                toast: toast as isize,
                toast_show: toast_show as isize,
                toast_close: toast_close as isize,
                tip: tip as isize,
            });
        });
        for (b, t) in [
            (here, "My location"),
            (places, "Favorite places"),
            (refresh, "Refresh (F5)"),
        ] {
            ctrls::tool(tip, main, b as usize, true, rect(0, 0, 0, 0), Some(t));
        }

        let core = Core::new(Arc::new(|| {}));
        let mut shell = Shell::new(core, false);
        if !shell.core.cfg.extra.contains_key("gui.delivery") {
            // The System look uses OS notifications by default.
            shell.core.settings.delivery = crate::settings::Delivery::System;
        }
        if let Some(p) = Page::from_env() {
            shell.page = p;
        }
        GUI.with(|g| {
            *g.borrow_mut() = Some(Gui {
                shell,
                rec: Reconciler::default(),
                meter: Meter::new(),
                page: None,
                ticks: 0,
                notes: Vec::new(),
                toast_note: None,
                toast_until: None,
                last_status: None,
                fav_tip: String::new(),
            });
        });
        let s = GetDpiForWindow(main).max(96) as f32 / 96.0;
        SetWindowPos(
            main,
            null_mut(),
            0,
            0,
            px(1180.0, s),
            px(800.0, s),
            SWP_NOMOVE | SWP_NOZORDER,
        );
        with_gui(|g| {
            g.restyle(true);
            g.shell.core.start(initial);
            g.chrome();
        });
        ShowWindow(main, SW_SHOW);
        UpdateWindow(main);
        SetTimer(main, TIMER_TICK, 50, None);

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if msg.message == WM_KEYDOWN && accelerator(&msg) {
                continue;
            }
            if IsDialogMessageW(main, &msg) != 0 {
                continue;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        KillTimer(main, TIMER_TICK);
        GUI.with(|g| g.borrow_mut().take());
        Ok(msg.wParam as i32)
    }
}

/// Keyboard shortcuts: Ctrl+F search, Ctrl+R / F5 refresh, Ctrl+, settings,
/// and Enter in text fields.
unsafe fn accelerator(msg: &MSG) -> bool {
    let ctrl = GetKeyState(VK_CONTROL as i32) < 0;
    let vk = msg.wParam as u16;
    let hw = hw();
    if ctrl && vk == b'F' as u16 {
        SetFocus(h(hw.search));
        SendMessageW(h(hw.search), EM_SETSEL, 0, -1);
        return true;
    }
    if (ctrl && vk == b'R' as u16) || vk == VK_F5 {
        push("tb-refresh", Ev::Click);
        return true;
    }
    if ctrl && vk == VK_OEM_COMMA {
        push("page:Settings", Ev::Click);
        return true;
    }
    if vk == VK_RETURN {
        let f = GetFocus();
        let mut class = [0u16; 16];
        GetClassNameW(f, class.as_mut_ptr(), 16);
        let cls = String::from_utf16_lossy(&class).to_ascii_lowercase();
        if cls.starts_with("edit") {
            let key = ST.with(|st| st.keys.borrow().get(&(f as isize)).cloned());
            if let Some(k) = key {
                push(&k, Ev::Submit(ctrls::get_text(f)));
                return true;
            }
        }
        if cls.starts_with("syslistview32") {
            TranslateMessage(msg);
            DispatchMessageW(msg);
            return true;
        }
    }
    if vk == VK_ESCAPE && GetFocus() == h(hw.search) {
        ctrls::set_text(h(hw.search), "");
        return true;
    }
    false
}
