//! Win32 drawing helpers: colours, fonts, bitmaps, GDI+ shapes, and reading
//! the Windows look (dark mode, accent colour, animations) from the system.

use super::super::ui::{Image, TextStyle};
use eframe::egui::Color32;
use std::collections::HashMap;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Graphics::GdiPlus::*;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::UI::Controls::SetWindowTheme;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 0x00BBGGRR
pub fn rgb(r: u8, g: u8, b: u8) -> u32 {
    r as u32 | (g as u32) << 8 | (b as u32) << 16
}

pub fn cref(c: Color32) -> u32 {
    rgb(c.r(), c.g(), c.b())
}

/// COLORREF + alpha -> GDI+ ARGB (straight alpha).
pub fn argb(c: u32, a: u8) -> u32 {
    let r = c & 0xFF;
    let g = (c >> 8) & 0xFF;
    let b = (c >> 16) & 0xFF;
    (a as u32) << 24 | r << 16 | g << 8 | b
}

/// Blend `top` over `base` (both COLORREF) with alpha 0..255.
pub fn mix(base: u32, top: u32, a: u8) -> u32 {
    let f = a as u32;
    let ch = |s: u32| {
        let b = (base >> s) & 0xFF;
        let t = (top >> s) & 0xFF;
        ((b * (255 - f) + t * f) / 255) << s
    };
    ch(0) | ch(8) | ch(16)
}

fn lum(c: u32) -> f32 {
    let r = (c & 0xFF) as f32;
    let g = ((c >> 8) & 0xFF) as f32;
    let b = ((c >> 16) & 0xFF) as f32;
    (0.299 * r + 0.587 * g + 0.114 * b) / 255.0
}

// ------------------------------------------------------------------ palette

/// Windows 11 colours for one appearance.
#[derive(Clone, Copy)]
pub struct Pal {
    pub dark: bool,
    /// Content area behind the page.
    pub bg: u32,
    /// Sidebar when Mica is not available.
    pub side: u32,
    pub card: u32,
    pub card_border: u32,
    pub text: u32,
    pub text2: u32,
    pub accent: u32,
    /// Text drawn on an accent fill.
    pub on_accent: u32,
    pub sep: u32,
    pub warn: u32,
    pub warn_border: u32,
    pub info: u32,
    pub info_border: u32,
    pub error: u32,
    pub error_icon: u32,
    /// Text fields and drop-down lists.
    pub field: u32,
    /// Subtle fills (ARGB) for selected / hovered sidebar rows.
    pub select: u32,
    pub hover: u32,
}

impl Pal {
    pub fn new(dark: bool, accent: Color32) -> Pal {
        let a = cref(accent);
        if dark {
            Pal {
                dark,
                bg: rgb(0x27, 0x27, 0x27),
                side: rgb(0x20, 0x20, 0x20),
                card: rgb(0x2D, 0x2D, 0x2D),
                card_border: rgb(0x1C, 0x1C, 0x1C),
                text: rgb(0xFF, 0xFF, 0xFF),
                text2: rgb(0xC5, 0xC5, 0xC5),
                accent: a,
                on_accent: if lum(a) > 0.55 {
                    rgb(0, 0, 0)
                } else {
                    rgb(0xFF, 0xFF, 0xFF)
                },
                sep: rgb(0x3A, 0x3A, 0x3A),
                warn: rgb(0x43, 0x35, 0x19),
                warn_border: rgb(0x5E, 0x4A, 0x22),
                info: mix(rgb(0x2D, 0x2D, 0x2D), a, 36),
                info_border: mix(rgb(0x2D, 0x2D, 0x2D), a, 80),
                error: rgb(0x44, 0x27, 0x26),
                error_icon: rgb(0xFF, 0x99, 0xA4),
                field: rgb(0x2F, 0x2F, 0x2F),
                select: 0x0FFF_FFFF,
                hover: 0x0AFF_FFFF,
            }
        } else {
            Pal {
                dark,
                bg: rgb(0xF9, 0xF9, 0xF9),
                side: rgb(0xF0, 0xF0, 0xF0),
                card: rgb(0xFF, 0xFF, 0xFF),
                card_border: rgb(0xE5, 0xE5, 0xE5),
                text: rgb(0x1A, 0x1A, 0x1A),
                text2: rgb(0x5F, 0x5F, 0x5F),
                accent: a,
                on_accent: if lum(a) > 0.6 {
                    rgb(0, 0, 0)
                } else {
                    rgb(0xFF, 0xFF, 0xFF)
                },
                sep: rgb(0xE5, 0xE5, 0xE5),
                warn: rgb(0xFF, 0xF4, 0xCE),
                warn_border: rgb(0xF2, 0xDE, 0x9C),
                info: mix(rgb(0xFF, 0xFF, 0xFF), a, 20),
                info_border: mix(rgb(0xFF, 0xFF, 0xFF), a, 60),
                error: rgb(0xFD, 0xE7, 0xE9),
                error_icon: rgb(0xC4, 0x2B, 0x1C),
                field: rgb(0xFF, 0xFF, 0xFF),
                select: 0x0F00_0000,
                hover: 0x0900_0000,
            }
        }
    }
}

// -------------------------------------------------------------------- fonts

pub struct Fonts {
    pub styles: HashMap<TextStyle, HFONT>,
    /// Segoe Fluent Icons / MDL2 Assets at 16 px.
    pub icons: HFONT,
    pub icons_small: HFONT,
    pub has_icons: bool,
}

impl Drop for Fonts {
    fn drop(&mut self) {
        unsafe {
            for f in self.styles.values() {
                DeleteObject(*f);
            }
            DeleteObject(self.icons);
            DeleteObject(self.icons_small);
        }
    }
}

fn make_font(face: &str, px: f32, weight: i32) -> HFONT {
    let f = wide(face);
    unsafe {
        CreateFontW(
            -(px.round() as i32),
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            OUT_DEFAULT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32,
            CLEARTYPE_QUALITY as u32,
            DEFAULT_PITCH as u32,
            f.as_ptr(),
        )
    }
}

/// Face name GDI actually picked for a font.
fn face_of(font: HFONT) -> String {
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        let old = SelectObject(dc, font);
        let mut buf = [0u16; 64];
        let n = GetTextFaceW(dc, buf.len() as i32, buf.as_mut_ptr());
        SelectObject(dc, old);
        DeleteDC(dc);
        String::from_utf16_lossy(&buf[..(n.max(1) as usize - 1).min(63)])
    }
}

fn pick_font(faces: &[&str], px: f32, weight: i32) -> (HFONT, bool) {
    for (i, face) in faces.iter().enumerate() {
        let f = make_font(face, px, weight);
        if face_of(f).eq_ignore_ascii_case(face) {
            return (f, true);
        }
        if i + 1 == faces.len() {
            return (f, false);
        }
        unsafe { DeleteObject(f) };
    }
    (make_font("Segoe UI", px, weight), false)
}

impl Fonts {
    pub fn new(scale: f32) -> Fonts {
        let mut styles = HashMap::new();
        for st in [
            TextStyle::Hero,
            TextStyle::Title,
            TextStyle::Heading,
            TextStyle::Body,
            TextStyle::Strong,
            TextStyle::Caption,
            TextStyle::Secondary,
        ] {
            let (display, px, weight) = match st {
                TextStyle::Hero => (true, 46.0, 300),
                TextStyle::Title => (true, 24.0, 600),
                TextStyle::Heading => (true, 18.0, 600),
                TextStyle::Strong => (false, 14.0, 600),
                TextStyle::Body | TextStyle::Secondary => (false, 14.0, 400),
                TextStyle::Caption => (false, 12.0, 400),
            };
            let var = if display {
                "Segoe UI Variable Display"
            } else {
                "Segoe UI Variable Text"
            };
            let (f, _) = pick_font(&[var, "Segoe UI"], px * scale, weight);
            styles.insert(st, f);
        }
        let (icons, has_icons) = pick_font(
            &["Segoe Fluent Icons", "Segoe MDL2 Assets"],
            16.0 * scale,
            400,
        );
        let (icons_small, _) = pick_font(
            &["Segoe Fluent Icons", "Segoe MDL2 Assets"],
            12.0 * scale,
            400,
        );
        Fonts {
            styles,
            icons,
            icons_small,
            has_icons,
        }
    }

    pub fn get(&self, s: TextStyle) -> HFONT {
        self.styles[&s]
    }
}

// ------------------------------------------------------------------ bitmaps

/// A 32-bit premultiplied DIB section.
pub struct Bmp {
    pub h: HBITMAP,
    pub w: i32,
    pub hh: i32,
}

impl Drop for Bmp {
    fn drop(&mut self) {
        unsafe { DeleteObject(self.h) };
    }
}

pub fn dib(w: i32, h: i32) -> (HBITMAP, *mut u8) {
    unsafe {
        let mut bi: BITMAPINFO = std::mem::zeroed();
        bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = w.max(1);
        bi.bmiHeader.biHeight = -h.max(1);
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        bi.bmiHeader.biCompression = BI_RGB;
        let mut bits: *mut core::ffi::c_void = null_mut();
        let hb = CreateDIBSection(null_mut(), &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        (hb, bits as *mut u8)
    }
}

/// RGBA premultiplied -> BGRA premultiplied bitmap, optionally placed
/// vertically centred in a taller cell.
pub fn bitmap(img: &Image, cell_h: Option<i32>) -> Bmp {
    let w = img.w as i32;
    let h = img.h as i32;
    let ch = cell_h.unwrap_or(h).max(h);
    let (hb, bits) = dib(w, ch);
    if !bits.is_null() {
        let out = unsafe { std::slice::from_raw_parts_mut(bits, (w * ch * 4) as usize) };
        out.fill(0);
        let top = (ch - h) / 2;
        for y in 0..h as usize {
            let src = &img.rgba[y * w as usize * 4..(y + 1) * w as usize * 4];
            let dst = &mut out[(y + top as usize) * w as usize * 4..][..w as usize * 4];
            for (d, s) in dst.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
                d[0] = s[2];
                d[1] = s[1];
                d[2] = s[0];
                d[3] = s[3];
            }
        }
    }
    Bmp { h: hb, w, hh: ch }
}

/// Alpha-blend a premultiplied bitmap into `dst` at `r`.
pub fn blit(dst: HDC, b: &Bmp, r: RECT) {
    unsafe {
        let src = CreateCompatibleDC(dst);
        let old = SelectObject(src, b.h);
        let bf = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        if r.right - r.left == b.w && r.bottom - r.top == b.hh {
            AlphaBlend(dst, r.left, r.top, b.w, b.hh, src, 0, 0, b.w, b.hh, bf);
        } else {
            SetStretchBltMode(dst, HALFTONE);
            AlphaBlend(
                dst,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                src,
                0,
                0,
                b.w,
                b.hh,
                bf,
            );
        }
        SelectObject(src, old);
        DeleteDC(src);
    }
}

// ------------------------------------------------------------------- GDI+

pub fn gdiplus_init() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| unsafe {
        let input = GdiplusStartupInput {
            GdiplusVersion: 1,
            DebugEventCallback: 0,
            SuppressBackgroundThread: 0,
            SuppressExternalCodecs: 0,
        };
        let mut token = 0usize;
        GdiplusStartup(&mut token, &input, null_mut());
    });
}

const PIXEL_FORMAT_32BPP_PARGB: i32 = 0x000E_200B;

/// An anti-aliased GDI+ drawing context.
pub struct G {
    g: *mut GpGraphics,
    bmp: *mut GpBitmap,
}

impl G {
    pub fn hdc(dc: HDC) -> G {
        let mut g = null_mut();
        unsafe {
            GdipCreateFromHDC(dc, &mut g);
            GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
            GdipSetPixelOffsetMode(g, PixelOffsetModeHalf);
        }
        G { g, bmp: null_mut() }
    }

    /// Draw straight into top-down 32-bit premultiplied pixels (keeps alpha,
    /// for surfaces composited over Mica).
    pub fn pixels(bits: *mut u8, w: i32, h: i32, stride: i32) -> G {
        let mut bmp = null_mut();
        let mut g = null_mut();
        unsafe {
            GdipCreateBitmapFromScan0(w, h, stride, PIXEL_FORMAT_32BPP_PARGB, bits, &mut bmp);
            if !bmp.is_null() {
                GdipGetImageGraphicsContext(bmp as *mut GpImage, &mut g);
                GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
                GdipSetPixelOffsetMode(g, PixelOffsetModeHalf);
            }
        }
        G { g, bmp }
    }

    pub fn ok(&self) -> bool {
        !self.g.is_null()
    }

    fn path(x: f32, y: f32, w: f32, h: f32, r: f32) -> *mut GpPath {
        let mut p = null_mut();
        unsafe {
            GdipCreatePath(FillModeAlternate, &mut p);
            let r = r.min(w / 2.0).min(h / 2.0);
            if r <= 0.5 {
                GdipAddPathArc(p, x, y, 0.01, 0.01, 180.0, 90.0);
                GdipAddPathArc(p, x + w, y, 0.01, 0.01, 270.0, 90.0);
                GdipAddPathArc(p, x + w, y + h, 0.01, 0.01, 0.0, 90.0);
                GdipAddPathArc(p, x, y + h, 0.01, 0.01, 90.0, 90.0);
            } else {
                let d = r * 2.0;
                GdipAddPathArc(p, x, y, d, d, 180.0, 90.0);
                GdipAddPathArc(p, x + w - d, y, d, d, 270.0, 90.0);
                GdipAddPathArc(p, x + w - d, y + h - d, d, d, 0.0, 90.0);
                GdipAddPathArc(p, x, y + h - d, d, d, 90.0, 90.0);
            }
            GdipClosePathFigure(p);
        }
        p
    }

    /// Rounded rectangle with optional fill and stroke (ARGB).
    pub fn rrect(&self, r: RECT, radius: f32, fill: Option<u32>, stroke: Option<(u32, f32)>) {
        if self.g.is_null() {
            return;
        }
        let (x, y, w, h) = (
            r.left as f32,
            r.top as f32,
            (r.right - r.left) as f32,
            (r.bottom - r.top) as f32,
        );
        unsafe {
            if let Some(c) = fill {
                let p = Self::path(x, y, w, h, radius);
                let mut b = null_mut();
                GdipCreateSolidFill(c, &mut b);
                GdipFillPath(self.g, b as *mut GpBrush, p);
                GdipDeleteBrush(b as *mut GpBrush);
                GdipDeletePath(p);
            }
            if let Some((c, width)) = stroke {
                let o = width / 2.0;
                let p = Self::path(x + o, y + o, w - width, h - width, (radius - o).max(0.0));
                let mut pen = null_mut();
                GdipCreatePen1(c, width, UnitPixel, &mut pen);
                GdipDrawPath(self.g, pen, p);
                GdipDeletePen(pen);
                GdipDeletePath(p);
            }
        }
    }

    pub fn ellipse(&self, cx: f32, cy: f32, rad: f32, fill: u32) {
        if self.g.is_null() {
            return;
        }
        unsafe {
            let mut b = null_mut();
            GdipCreateSolidFill(fill, &mut b);
            GdipFillEllipse(
                self.g,
                b as *mut GpBrush,
                cx - rad,
                cy - rad,
                rad * 2.0,
                rad * 2.0,
            );
            GdipDeleteBrush(b as *mut GpBrush);
        }
    }

    pub fn rect(&self, r: RECT, fill: u32) {
        if self.g.is_null() {
            return;
        }
        unsafe {
            let mut b = null_mut();
            GdipCreateSolidFill(fill, &mut b);
            GdipFillRectangle(
                self.g,
                b as *mut GpBrush,
                r.left as f32,
                r.top as f32,
                (r.right - r.left) as f32,
                (r.bottom - r.top) as f32,
            );
            GdipDeleteBrush(b as *mut GpBrush);
        }
    }
}

impl Drop for G {
    fn drop(&mut self) {
        unsafe {
            if !self.g.is_null() {
                GdipDeleteGraphics(self.g);
            }
            if !self.bmp.is_null() {
                GdipDisposeImage(self.bmp as *mut GpImage);
            }
        }
    }
}

// ----------------------------------------------------------------- the look

fn reg_dword(key: &str, value: &str) -> Option<u32> {
    let k = wide(key);
    let v = wide(value);
    let mut out = 0u32;
    let mut size = 4u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            k.as_ptr(),
            v.as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            &mut out as *mut u32 as *mut _,
            &mut size,
        )
    };
    (r == 0).then_some(out)
}

fn reg_binary(key: &str, value: &str) -> Option<Vec<u8>> {
    let k = wide(key);
    let v = wide(value);
    let mut buf = vec![0u8; 64];
    let mut size = buf.len() as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            k.as_ptr(),
            v.as_ptr(),
            RRF_RT_REG_BINARY,
            null_mut(),
            buf.as_mut_ptr() as *mut _,
            &mut size,
        )
    };
    (r == 0).then(|| {
        buf.truncate(size as usize);
        buf
    })
}

fn build_number() -> u32 {
    let k = wide("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion");
    let v = wide("CurrentBuildNumber");
    let mut buf = [0u16; 32];
    let mut size = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            k.as_ptr(),
            v.as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            buf.as_mut_ptr() as *mut _,
            &mut size,
        )
    };
    if r != 0 {
        return 0;
    }
    let s = String::from_utf16_lossy(&buf);
    s.trim_end_matches('\0').trim().parse().unwrap_or(0)
}

/// Windows 11 22H2 (build 22621) and newer draw Mica behind windows.
pub fn mica_supported() -> bool {
    std::env::var_os("WEATHER_NO_MICA").is_none() && build_number() >= 22621
}

const PERSONALIZE: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize";
const ACCENT: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Accent";

/// "Choose your app mode": dark.
pub fn os_dark() -> bool {
    reg_dword(PERSONALIZE, "AppsUseLightTheme") == Some(0)
}

/// The accent colour as WinUI uses it: a darker shade on light backgrounds
/// and a lighter one on dark backgrounds.
pub fn os_accent(dark: bool) -> Color32 {
    if let Some(p) = reg_binary(ACCENT, "AccentPalette") {
        // Light3, Light2, Light1, Accent, Dark1, Dark2, Dark3 (RGBA each).
        let i = if dark { 1 } else { 4 };
        if p.len() >= (i + 1) * 4 {
            return Color32::from_rgb(p[i * 4], p[i * 4 + 1], p[i * 4 + 2]);
        }
    }
    if let Some(c) = reg_dword(ACCENT, "AccentColorMenu") {
        return Color32::from_rgb(c as u8, (c >> 8) as u8, (c >> 16) as u8);
    }
    if dark {
        Color32::from_rgb(0x4C, 0xC2, 0xFF)
    } else {
        Color32::from_rgb(0x00, 0x5F, 0xB8)
    }
}

/// Settings > Accessibility > Visual effects > Animation effects is off.
pub fn reduce_motion() -> bool {
    let mut on: BOOL = 1;
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            &mut on as *mut BOOL as *mut _,
            0,
        );
    }
    on == 0
}

// --------------------------------------------------------------- dark mode

type FnPreferredAppMode = unsafe extern "system" fn(i32) -> i32;
type FnVoid = unsafe extern "system" fn();
type FnAllowDark = unsafe extern "system" fn(HWND, BOOL) -> BOOL;

fn uxtheme_ordinal(n: usize) -> Option<unsafe extern "system" fn() -> isize> {
    unsafe {
        let name = wide("uxtheme.dll");
        let m = LoadLibraryW(name.as_ptr());
        if m.is_null() {
            return None;
        }
        GetProcAddress(m, n as *const u8)
    }
}

/// Dark context menus, scroll bars and common controls for the process
/// (undocumented uxtheme entry points used by Explorer and Notepad).
pub fn set_app_dark(dark: bool) {
    unsafe {
        if let Some(f) = uxtheme_ordinal(135) {
            let f: FnPreferredAppMode = std::mem::transmute(f);
            f(if dark { 2 } else { 3 });
        }
        if let Some(f) = uxtheme_ordinal(136) {
            let f: FnVoid = std::mem::transmute(f);
            f();
        }
    }
}

pub fn allow_dark(hwnd: HWND, dark: bool) {
    unsafe {
        if let Some(f) = uxtheme_ordinal(133) {
            let f: FnAllowDark = std::mem::transmute(f);
            f(hwnd, dark as BOOL);
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum ThemeKind {
    /// Buttons, scroll bars, list views, tooltips.
    Explorer,
    /// Edit fields and combo boxes.
    Field,
}

pub fn theme_control(h: HWND, kind: ThemeKind, dark: bool) {
    allow_dark(h, dark);
    let name = match (kind, dark) {
        (ThemeKind::Explorer, true) => Some("DarkMode_Explorer"),
        (ThemeKind::Explorer, false) => Some("Explorer"),
        (ThemeKind::Field, true) => Some("DarkMode_CFD"),
        (ThemeKind::Field, false) => None,
    };
    unsafe {
        match name {
            Some(n) => {
                let w = wide(n);
                SetWindowTheme(h, w.as_ptr(), null());
            }
            None => {
                SetWindowTheme(h, null(), null());
            }
        }
        SendMessageW(h, WM_THEMECHANGED, 0, 0);
    }
}

// --------------------------------------------------------------- utilities

pub fn brush_cache(cache: &mut HashMap<u32, HBRUSH>, c: u32) -> HBRUSH {
    *cache
        .entry(c)
        .or_insert_with(|| unsafe { CreateSolidBrush(c) })
}

pub fn fill(dc: HDC, r: &RECT, c: u32) {
    unsafe {
        let b = CreateSolidBrush(c);
        FillRect(dc, r, b);
        DeleteObject(b);
    }
}

/// Draw text with GDI. `flags` are DT_* flags.
pub fn draw_text(dc: HDC, s: &[u16], r: &RECT, font: HFONT, color: u32, flags: u32) {
    unsafe {
        let old = SelectObject(dc, font);
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, color);
        let mut rr = *r;
        let n = s.iter().position(|c| *c == 0).unwrap_or(s.len());
        DrawTextW(dc, s.as_ptr(), n as i32, &mut rr, flags | DT_NOPREFIX);
        SelectObject(dc, old);
    }
}

pub fn rect(l: i32, t: i32, r: i32, b: i32) -> RECT {
    RECT {
        left: l,
        top: t,
        right: r,
        bottom: b,
    }
}

pub fn inset(r: RECT, d: i32) -> RECT {
    rect(r.left + d, r.top + d, r.right - d, r.bottom - d)
}

pub fn contains(r: &RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}
