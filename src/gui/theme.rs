//! Visual themes: XP-style "Luna"-inspired colour schemes, Windows 95-style
//! classic schemes, and 1990s / 2000s cable weather broadcast looks.

use eframe::egui::Color32;

pub type Stops = Vec<(f32, Color32)>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Style {
    /// Glossy, rounded, gradient-heavy (XP era).
    Xp,
    /// Flat grey faces with 3D bevels (Windows 95 era).
    Classic,
    /// TV weather broadcast: deep blue glass, gold headers, shadowed text.
    Broadcast,
    /// Translucent glass frames, soft light gradients (Vista / 7 era).
    Aero,
}

/// macOS era; changes window chrome and controls on top of the base style.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mac {
    /// Mac OS 8 / 9 "Platinum" (1997-2001)
    Platinum,
    /// Mac OS X 10.0-10.4 "Aqua" (2001-2005)
    Aqua,
    /// Mac OS X 10.5-10.9 unified grey (2007-2013)
    Leopard,
    /// OS X 10.10-10.15 flat (2014-2019)
    Yosemite,
    /// macOS 11+ (2020-)
    BigSur,
}

/// Window layout: the standard toolbar + tabs, or the 2000s "weather desktop"
/// layout with a navy sidebar, big current-conditions block and forecast columns.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Layout {
    Standard,
    Desktop,
    /// Standard layout with an animated holiday scene banner above the views.
    Scene(Scene),
}

/// Animated holiday scenes (see scene.rs).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scene {
    FrontYard,
    LivingRoom,
    Fireside,
}

/// Which icon renderer a theme uses.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IconSet {
    Xp,
    Aero,
    /// Windows 95-style pixel art (VGA palette)
    Pixel,
    /// Mac OS 8-style pixel art (softer Mac palette)
    PixelMac,
    Broadcast,
    /// Flat, SF Symbols-like icons (Yosemite and later)
    Flat,
}

/// Human-readable name for a theme group id.
pub fn group_label(group: &str) -> &'static str {
    match group {
        "XP" => "Windows XP style",
        "Aero" => "Windows Vista / 7 style",
        "Classic" => "Windows 95 style",
        "MacClassic" => "Classic Mac OS",
        "MacOSX" => "Mac OS X",
        "MacModern" => "Modern macOS",
        "Holiday" => "Holiday scenes",
        "System" => "System",
        _ => "TV weather broadcast style",
    }
}

/// One or two sentences about a theme: its era and what stands out.
pub fn describe(id: &str) -> &'static str {
    match id {
        SYSTEM => "The app drawn with your computer's own windows, buttons and lists, in light or dark to match its settings.",
        "xp-blue" => "The default look of the early 2000s (2001 to 2006): a bright blue title bar, rounded glossy buttons and a green Go button.",
        "xp-olive" => "The quieter green color scheme of the early 2000s: olive title bar and panels with the same rounded, glossy buttons.",
        "xp-silver" => "The cool gray color scheme of the early 2000s: a metallic title bar and lavender-gray panels.",
        "aero-sky" => "The glass look of 2007 to 2012: see-through window frames, soft light gradients and glowing icons, tinted sky blue.",
        "aero-twilight" => "The 2007 to 2012 glass look in a deep evening blue, with soft gradients and glowing icons.",
        "aero-leaf" => "The 2007 to 2012 glass look in a fresh leaf green, with soft gradients and glowing icons.",
        "w95-standard" => "The mid 1990s desktop: flat gray panels with chiseled edges, a navy title bar and 16-color pixel icons.",
        "w95-teal" => "The mid 1990s desktop with the teal of its well-known background on the title bar, chiseled edges and pixel icons.",
        "w95-desert" => "A mid 1990s color scheme with sand-colored panels under a teal title bar, chiseled edges and pixel icons.",
        "w95-eggplant" => "A mid 1990s color scheme with gray-green panels under a deep purple title bar, chiseled edges and pixel icons.",
        "w95-brick" => "A mid 1990s color scheme with a brick red title bar on warm gray, chiseled edges and pixel icons.",
        "w95-rose" => "A mid 1990s color scheme in dusty rose and gray, with chiseled edges and pixel icons.",
        "w95-spruce" => "A mid 1990s color scheme in dark spruce green, with chiseled edges and pixel icons.",
        "cast-desktop" => "Modeled on desktop weather programs of 2006 to 2008: a navy sidebar, a big wind compass and a gold detail panel. This one has its own window layout.",
        "cast-2000s" => "Cable TV local forecasts of the 2000s: deep blue glass, gold headings and a news ticker along the bottom.",
        "cast-90s" => "Cable TV local forecasts of the 1990s: an indigo backdrop, orange headings, yellow shadowed lettering and a ticker.",
        "holiday-house" => "A snowy front yard with lights on the house. Sky, snow and time of day follow the real weather. Available November 1 to January 31.",
        "holiday-living" => "A living room with a lit tree, and the real weather outside the window. Available November 1 to January 31.",
        "holiday-fireside" => "Stockings over a crackling fire, with the real weather outside the window. Available November 1 to January 31.",
        "mac-platinum" => "The Mac desktop of 1997 to 2001: gray platinum panels, striped title bars and pixel icons.",
        "mac-aqua" => "The Mac desktop of 2001 to 2005: pinstripes, blue gel buttons and candy-colored window controls.",
        "mac-graphite" => "The gray version of the 2001 to 2005 Mac desktop: pinstripes and graphite gel buttons.",
        "mac-leopard" => "The Mac desktop of 2007 to 2013: one smooth gray gradient across the title bar and toolbar.",
        "mac-yosemite" => "The Mac desktop of 2014 to 2019: flat, light panels, thin lines and simple icons.",
        _ => "",
    }
}

#[derive(Clone)]
pub struct Theme {
    pub id: &'static str,
    pub name: &'static str,
    pub group: &'static str,
    pub style: Style,
    pub mac: Option<Mac>,
    pub icons: IconSet,
    pub layout: Layout,

    // Window chrome
    pub title: Stops,
    pub title_text: Color32,
    pub frame: Color32,

    // Surfaces
    pub body: Stops,
    pub toolbar: Stops,
    pub pane: Stops,
    pub group_head: Stops,
    pub group_head_text: Color32,
    pub group_body: Stops,
    pub group_border: Color32,
    pub page: Stops,
    pub page_border: Color32,
    pub card: Stops,
    pub card_border: Color32,

    // Text
    pub text: Color32,
    pub dim: Color32,
    pub accent: Color32,
    pub warm: Color32,
    pub cool: Color32,
    pub shadow: Option<Color32>,
    pub pane_text: Color32,
    pub pane_dim: Color32,

    // Lists
    pub header_row: Stops,
    pub header_text: Color32,
    pub row_alt: Color32,
    pub hover: Color32,
    pub hover_text: Color32,

    // Buttons
    pub button: Stops,
    pub button_border: Color32,
    pub button_text: Color32,
    pub go: Stops,
    pub go_border: Color32,
    pub go_text: Color32,
    pub hot: Color32,

    // Tabs
    pub tab: Stops,
    pub tab_sel: Stops,
    pub tab_text: Color32,
    pub tab_sel_text: Color32,
    pub tab_border: Color32,
    pub tab_hot: Color32,

    // Status bar / ticker
    pub status: Stops,
    pub status_text: Color32,
    pub ticker: bool,
    pub ticker_bg: Stops,
    pub ticker_text: Color32,
    pub ticker_label: Stops,

    // Classic 3D bevel palette
    pub face: Color32,
    pub hi: Color32,
    pub light: Color32,
    pub shade: Color32,
    pub dark: Color32,

    pub progress: Color32,
    pub chart_line: Color32,
    pub chart_fill: Color32,
}

impl Theme {
    /// Middle colour of the title bar gradient (works for any number of stops).
    pub fn title_mid(&self) -> Color32 {
        self.title[self.title.len() / 2].1
    }
}

pub const fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}
pub fn rgba(v: u32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied((v >> 16) as u8, (v >> 8) as u8, v as u8, a)
}
fn flat(c: Color32) -> Stops {
    vec![(0.0, c), (1.0, c)]
}
fn two(a: u32, b: u32) -> Stops {
    vec![(0.0, hex(a)), (1.0, hex(b))]
}

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    // Colours are premultiplied, so a straight lerp of all channels is correct.
    Color32::from_rgba_premultiplied(
        l(a.r(), b.r()),
        l(a.g(), b.g()),
        l(a.b(), b.b()),
        l(a.a(), b.a()),
    )
}

/// Palette for one XP colour scheme.
struct XpPalette {
    id: &'static str,
    name: &'static str,
    title: [u32; 5],
    title_text: u32,
    frame: u32,
    pane: (u32, u32),
    group_head_end: u32,
    group_head_text: u32,
    group_body: u32,
    accent: u32,
    card_end: u32,
    card_border: u32,
    chart: u32,
}

fn xp(p: XpPalette) -> Theme {
    let t = p.title;
    Theme {
        id: p.id,
        name: p.name,
        group: "XP",
        style: Style::Xp,
        mac: None,
        icons: IconSet::Xp,
        layout: Layout::Standard,
        title: vec![
            (0.0, hex(t[0])),
            (0.09, hex(t[1])),
            (0.45, hex(t[2])),
            (0.88, hex(t[3])),
            (1.0, hex(t[4])),
        ],
        title_text: hex(p.title_text),
        frame: hex(p.frame),
        body: flat(hex(0xECE9D8)),
        toolbar: vec![
            (0.0, hex(0xFAF9F4)),
            (0.6, hex(0xF1EFE2)),
            (1.0, hex(0xE3E0CF)),
        ],
        pane: two(p.pane.0, p.pane.1),
        group_head: two(0xFFFFFF, p.group_head_end),
        group_head_text: hex(p.group_head_text),
        group_body: flat(hex(p.group_body)),
        group_border: hex(0xFFFFFF),
        page: vec![(0.0, hex(0xFCFCFE)), (1.0, hex(0xF4F3EE))],
        page_border: hex(0x919B9C),
        card: two(0xFFFFFF, p.card_end),
        card_border: hex(p.card_border),
        text: hex(0x000000),
        dim: hex(0x5A5A5A),
        accent: hex(p.accent),
        warm: hex(0xC2410C),
        cool: hex(0x1D4ED8),
        shadow: None,
        pane_text: hex(0x1A1A1A),
        pane_dim: hex(0x4A4A4A),
        header_row: vec![
            (0.0, hex(0xFFFFFF)),
            (0.85, hex(0xEBEAE2)),
            (1.0, hex(0xD6D2C2)),
        ],
        header_text: hex(0x000000),
        row_alt: hex(0xF4F6FB),
        hover: hex(0x316AC5),
        hover_text: hex(0xFFFFFF),
        button: vec![
            (0.0, hex(0xFFFFFF)),
            (0.55, hex(0xF3F2EC)),
            (0.9, hex(0xE2DED3)),
            (1.0, hex(0xD6D0C5)),
        ],
        button_border: hex(0x003C74),
        button_text: hex(0x000000),
        go: vec![
            (0.0, hex(0xB6E6A6)),
            (0.45, hex(0x5DBE4D)),
            (1.0, hex(0x2E8B2E)),
        ],
        go_border: hex(0x24692A),
        go_text: hex(0xFFFFFF),
        hot: hex(0xF8B330),
        tab: vec![(0.0, hex(0xFFFFFF)), (1.0, hex(0xECEBE5))],
        tab_sel: flat(hex(0xFCFCFE)),
        tab_text: hex(0x000000),
        tab_sel_text: hex(0x000000),
        tab_border: hex(0x919B9C),
        tab_hot: hex(0xFFC83C),
        status: vec![(0.0, hex(0xF1EFE2)), (1.0, hex(0xE3E0CF))],
        status_text: hex(0x000000),
        ticker: false,
        ticker_bg: flat(hex(0x000000)),
        ticker_text: hex(0xFFFFFF),
        ticker_label: flat(hex(0x000000)),
        face: hex(0xECE9D8),
        hi: hex(0xFFFFFF),
        light: hex(0xF1EFE2),
        shade: hex(0xACA899),
        dark: hex(0x716F64),
        progress: hex(0x2EB82E),
        chart_line: hex(p.chart),
        chart_fill: rgba(p.chart, 70),
    }
}

/// Windows 95-style scheme from a face colour, title colour and accent.
fn classic(
    id: &'static str,
    name: &'static str,
    face: u32,
    title: u32,
    title_text: u32,
    accent: u32,
) -> Theme {
    let f = hex(face);
    let white = hex(0xFFFFFF);
    let black = hex(0x000000);
    let hi = if face == 0xC0C0C0 {
        white
    } else {
        mix(f, white, 0.7)
    };
    let light = if face == 0xC0C0C0 {
        hex(0xDFDFDF)
    } else {
        mix(f, white, 0.35)
    };
    let shade = if face == 0xC0C0C0 {
        hex(0x808080)
    } else {
        mix(f, black, 0.42)
    };
    Theme {
        id,
        name,
        group: "Classic",
        style: Style::Classic,
        mac: None,
        icons: IconSet::Pixel,
        layout: Layout::Standard,
        title: flat(hex(title)),
        title_text: hex(title_text),
        frame: f,
        body: flat(f),
        toolbar: flat(f),
        pane: flat(f),
        group_head: flat(f),
        group_head_text: black,
        group_body: flat(f),
        group_border: shade,
        page: flat(f),
        page_border: shade,
        card: flat(white),
        card_border: shade,
        text: black,
        dim: hex(0x404040),
        accent: hex(accent),
        warm: hex(0x800000),
        cool: hex(0x000080),
        shadow: None,
        pane_text: black,
        pane_dim: hex(0x404040),
        header_row: flat(f),
        header_text: black,
        row_alt: hex(0xF2F2F2),
        hover: hex(title),
        hover_text: hex(title_text),
        button: flat(f),
        button_border: black,
        button_text: black,
        go: flat(f),
        go_border: black,
        go_text: black,
        hot: black,
        tab: flat(f),
        tab_sel: flat(f),
        tab_text: black,
        tab_sel_text: black,
        tab_border: shade,
        tab_hot: black,
        status: flat(f),
        status_text: black,
        ticker: false,
        ticker_bg: flat(black),
        ticker_text: white,
        ticker_label: flat(black),
        face: f,
        hi,
        light,
        shade,
        dark: black,
        progress: hex(title),
        chart_line: hex(accent),
        chart_fill: rgba(accent, 60),
    }
}

/// Cable weather broadcast look.
/// Vista / 7 "Aero" look with a translucent glass colour.
fn aero(id: &'static str, name: &'static str, glass: u32, glass_dark: u32, bright: f32) -> Theme {
    let g = hex(glass);
    let gd = hex(glass_dark);
    let white = hex(0xFFFFFF);
    let a = |c: Color32, alpha: u8| Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), alpha);
    let two_tone = |a0: u32, a1: u32, b0: u32, b1: u32| {
        vec![
            (0.0, hex(a0)),
            (0.5, hex(a1)),
            (0.5, hex(b0)),
            (1.0, hex(b1)),
        ]
    };
    Theme {
        id,
        name,
        group: "Aero",
        style: Style::Aero,
        mac: None,
        icons: IconSet::Aero,
        layout: Layout::Standard,
        title: vec![
            (0.0, a(mix(g, white, bright), 225)),
            (0.45, a(mix(g, white, bright * 0.35), 212)),
            (1.0, a(gd, 218)),
        ],
        title_text: hex(0x000000),
        frame: a(g, 215),
        body: vec![(0.0, hex(0xF7FAFE)), (1.0, hex(0xEDF2F9))],
        toolbar: vec![
            (0.0, hex(0xFBFCFE)),
            (0.48, hex(0xEDF2F9)),
            (0.5, hex(0xE2EAF4)),
            (1.0, hex(0xD6E1EF)),
        ],
        pane: vec![(0.0, hex(0xF5F9FE)), (1.0, hex(0xE4ECF7))],
        group_head: vec![(0.0, hex(0xFFFFFF)), (1.0, hex(0xEEF4FB))],
        group_head_text: hex(0x1E395B),
        group_body: flat(hex(0xFFFFFF)),
        group_border: hex(0xD2DDEA),
        page: vec![(0.0, hex(0xFFFFFF)), (1.0, hex(0xF7FAFD))],
        page_border: hex(0x898C95),
        card: vec![(0.0, hex(0xFFFFFF)), (1.0, hex(0xECF3FC))],
        card_border: hex(0xBCD0EA),
        text: hex(0x000000),
        dim: hex(0x5A6779),
        accent: hex(0x1E5AA8),
        warm: hex(0xC2410C),
        cool: hex(0x1D4ED8),
        shadow: None,
        pane_text: hex(0x1E2A3A),
        pane_dim: hex(0x5A6779),
        header_row: vec![(0.0, hex(0xFFFFFF)), (1.0, hex(0xF0F3F7))],
        header_text: hex(0x4C607A),
        row_alt: hex(0xF8FAFD),
        hover: hex(0xDCECFC),
        hover_text: hex(0x000000),
        button: two_tone(0xF2F2F2, 0xEBEBEB, 0xDDDDDD, 0xCFCFCF),
        button_border: hex(0x707070),
        button_text: hex(0x000000),
        go: two_tone(0xA9D3FA, 0x63A2E6, 0x2F74CF, 0x1E5AA8),
        go_border: hex(0x1A4A8A),
        go_text: hex(0xFFFFFF),
        hot: hex(0x3C7FB1),
        tab: two_tone(0xF2F2F2, 0xEBEBEB, 0xDDDDDD, 0xCFCFCF),
        tab_sel: flat(hex(0xFFFFFF)),
        tab_text: hex(0x000000),
        tab_sel_text: hex(0x000000),
        tab_border: hex(0x898C95),
        tab_hot: hex(0xA7D9F5),
        status: vec![(0.0, hex(0xF5F8FC)), (1.0, hex(0xE1E9F3))],
        status_text: hex(0x1E2A3A),
        ticker: false,
        ticker_bg: flat(hex(0x000000)),
        ticker_text: white,
        ticker_label: flat(hex(0x000000)),
        face: hex(0xF0F0F0),
        hi: hex(0xFFFFFF),
        light: hex(0xF4F4F4),
        shade: hex(0xA0A0A0),
        dark: hex(0x6D6D6D),
        progress: hex(0x06B025),
        chart_line: hex(0x1E78D7),
        chart_fill: rgba(0x1E78D7, 60),
    }
}

struct CastPalette {
    id: &'static str,
    name: &'static str,
    bg: [u32; 3],
    panel: (u32, u32),
    panel_border: u32,
    head: [u32; 3],
    head_text: u32,
    text: u32,
    accent: u32,
    title: [u32; 3],
    ticker: (u32, u32),
    ticker_text: u32,
}

fn broadcast(p: CastPalette) -> Theme {
    let white = hex(0xFFFFFF);
    let head = vec![
        (0.0, hex(p.head[0])),
        (0.5, hex(p.head[1])),
        (1.0, hex(p.head[2])),
    ];
    let panel = vec![(0.0, rgba(p.panel.0, 235)), (1.0, rgba(p.panel.1, 235))];
    Theme {
        id: p.id,
        name: p.name,
        group: "Broadcast",
        style: Style::Broadcast,
        mac: None,
        icons: IconSet::Broadcast,
        layout: Layout::Standard,
        title: vec![
            (0.0, hex(p.title[0])),
            (0.5, hex(p.title[1])),
            (1.0, hex(p.title[2])),
        ],
        title_text: white,
        frame: hex(p.title[2]),
        body: vec![
            (0.0, hex(p.bg[0])),
            (0.55, hex(p.bg[1])),
            (1.0, hex(p.bg[2])),
        ],
        toolbar: vec![(0.0, rgba(0x000000, 90)), (1.0, rgba(0x000000, 40))],
        pane: vec![(0.0, rgba(0x000000, 0)), (1.0, rgba(0x000000, 0))],
        group_head: head.clone(),
        group_head_text: hex(p.head_text),
        group_body: panel.clone(),
        group_border: hex(p.panel_border),
        page: panel.clone(),
        page_border: hex(p.panel_border),
        card: vec![(0.0, rgba(p.panel.0, 200)), (1.0, rgba(p.panel.1, 220))],
        card_border: hex(p.panel_border),
        text: hex(p.text),
        dim: mix(hex(p.text), hex(p.panel.0), 0.35),
        accent: hex(p.accent),
        warm: hex(p.accent),
        cool: hex(0xA9D4FF),
        shadow: Some(rgba(0x000000, 200)),
        pane_text: hex(p.text),
        pane_dim: mix(hex(p.text), hex(p.panel.0), 0.3),
        header_row: head.clone(),
        header_text: hex(p.head_text),
        row_alt: rgba(0xFFFFFF, 18),
        hover: rgba(0xFFFFFF, 50),
        hover_text: white,
        button: vec![
            (0.0, hex(0x7FA6F5)),
            (0.5, hex(0x3D68D8)),
            (1.0, hex(0x1D3F9E)),
        ],
        button_border: hex(0x0B1F5C),
        button_text: white,
        go: head.clone(),
        go_border: hex(0x7A3A00),
        go_text: hex(p.head_text),
        hot: hex(p.accent),
        tab: vec![(0.0, hex(0x5B82E0)), (1.0, hex(0x1F3C99))],
        tab_sel: head,
        tab_text: white,
        tab_sel_text: hex(p.head_text),
        tab_border: hex(0x0B1F5C),
        tab_hot: hex(p.accent),
        status: vec![(0.0, hex(p.ticker.0)), (1.0, hex(p.ticker.1))],
        status_text: hex(p.ticker_text),
        ticker: true,
        ticker_bg: vec![(0.0, hex(p.ticker.0)), (1.0, hex(p.ticker.1))],
        ticker_text: hex(p.ticker_text),
        ticker_label: vec![(0.0, hex(p.head[0])), (1.0, hex(p.head[2]))],
        face: hex(p.panel.0),
        hi: hex(p.panel_border),
        light: hex(p.panel.0),
        shade: hex(p.panel.1),
        dark: hex(0x000000),
        progress: hex(p.accent),
        chart_line: hex(p.accent),
        chart_fill: rgba(p.accent, 70),
    }
}

/// Mac OS 8/9 Platinum: Classic bevels on a lighter grey, Mac-palette pixel icons.
fn platinum() -> Theme {
    let mut t = classic(
        "mac-platinum",
        "Platinum (Mac OS 8-9)",
        0xDDDDDD,
        0xCCCCCC,
        0x000000,
        0x333399,
    );
    t.group = "MacClassic";
    t.mac = Some(Mac::Platinum);
    t.icons = IconSet::PixelMac;
    t.title = vec![(0.0, hex(0xE8E8E8)), (1.0, hex(0xC8C8C8))];
    t.hi = hex(0xFFFFFF);
    t.light = hex(0xEEEEEE);
    t.shade = hex(0x999999);
    t.dark = hex(0x555555);
    t.hover = hex(0x3355AA);
    t.hover_text = hex(0xFFFFFF);
    t.progress = hex(0x6666CC);
    t.chart_line = hex(0x333399);
    t
}

/// Shared defaults for Mac OS X-era themes.
#[allow(clippy::too_many_arguments)]
fn mac_base(
    id: &'static str,
    name: &'static str,
    group: &'static str,
    mac: Mac,
    icons: IconSet,
    accent: u32,
    body: Stops,
    chrome: Stops,
    pane: Stops,
) -> Theme {
    let a = hex(accent);
    let white = hex(0xFFFFFF);
    Theme {
        id,
        name,
        group,
        style: Style::Aero,
        mac: Some(mac),
        icons,
        layout: Layout::Standard,
        title: chrome.clone(),
        title_text: hex(0x222222),
        frame: hex(0x9A9A9A),
        body,
        toolbar: chrome,
        pane,
        group_head: flat(white),
        group_head_text: hex(0x222222),
        group_body: flat(white),
        group_border: hex(0xC8C8C8),
        page: flat(white),
        page_border: hex(0xB5B5B5),
        card: vec![(0.0, white), (1.0, hex(0xF7F7F7))],
        card_border: hex(0xCFCFCF),
        text: hex(0x000000),
        dim: hex(0x6E6E6E),
        accent: a,
        warm: hex(0xD14A18),
        cool: hex(0x1F5FD0),
        shadow: None,
        pane_text: hex(0x1E1E1E),
        pane_dim: hex(0x6E6E6E),
        header_row: vec![(0.0, white), (1.0, hex(0xEBEBEB))],
        header_text: hex(0x333333),
        row_alt: hex(0xF3F6FA),
        hover: a,
        hover_text: white,
        button: vec![(0.0, white), (1.0, hex(0xE6E6E6))],
        button_border: hex(0x9A9A9A),
        button_text: hex(0x000000),
        go: vec![
            (0.0, mix(a, white, 0.45)),
            (0.5, a),
            (1.0, mix(a, white, 0.25)),
        ],
        go_border: mix(a, hex(0x000000), 0.35),
        go_text: white,
        hot: a,
        tab: vec![(0.0, white), (1.0, hex(0xE6E6E6))],
        tab_sel: vec![(0.0, mix(a, white, 0.45)), (1.0, a)],
        tab_text: hex(0x000000),
        tab_sel_text: white,
        tab_border: hex(0x9A9A9A),
        tab_hot: a,
        status: vec![(0.0, hex(0xECECEC)), (1.0, hex(0xDDDDDD))],
        status_text: hex(0x333333),
        ticker: false,
        ticker_bg: flat(hex(0x000000)),
        ticker_text: white,
        ticker_label: flat(hex(0x000000)),
        face: hex(0xECECEC),
        hi: white,
        light: hex(0xF4F4F4),
        shade: hex(0xA6A6A6),
        dark: hex(0x6D6D6D),
        progress: a,
        chart_line: a,
        chart_fill: rgba(accent, 60),
    }
}

/// Mac OS X 10.0-10.4 Aqua: pinstripes, gel buttons, traffic lights.
fn aqua(id: &'static str, name: &'static str, accent: u32) -> Theme {
    let pin = vec![(0.0, hex(0xEEEEEE)), (1.0, hex(0xE6E6E6))];
    let mut t = mac_base(
        id,
        name,
        "MacOSX",
        Mac::Aqua,
        IconSet::Aero,
        accent,
        pin.clone(),
        vec![(0.0, hex(0xF2F2F2)), (1.0, hex(0xDADADA))],
        pin,
    );
    t.button = vec![
        (0.0, hex(0xFFFFFF)),
        (0.5, hex(0xEDEDED)),
        (1.0, hex(0xFFFFFF)),
    ];
    t
}

/// Mac OS X 10.5-10.9: unified grey title/toolbar, blue-grey source list.
fn leopard() -> Theme {
    let mut t = mac_base(
        "mac-leopard",
        "Leopard (10.5-10.9)",
        "MacOSX",
        Mac::Leopard,
        IconSet::Aero,
        0x3875D7,
        vec![(0.0, hex(0xEDEDED)), (1.0, hex(0xE8E8E8))],
        vec![(0.0, hex(0xE9E9E9)), (1.0, hex(0xA9A9A9))],
        vec![(0.0, hex(0xE0E6ED)), (1.0, hex(0xD3DBE5))],
    );
    t.title_text = hex(0x1A1A1A);
    t.button = vec![
        (0.0, hex(0xFFFFFF)),
        (0.5, hex(0xF0F0F0)),
        (0.5, hex(0xE2E2E2)),
        (1.0, hex(0xF4F4F4)),
    ];
    t.button_border = hex(0x8C8C8C);
    t.frame = hex(0x7A7A7A);
    t
}

/// OS X 10.10-10.15 and macOS 11+: flat, light, vibrant sidebars.
fn modern(id: &'static str, name: &'static str, mac: Mac) -> Theme {
    let big_sur = mac == Mac::BigSur;
    let chrome = if big_sur {
        vec![(0.0, hex(0xFFFFFF)), (1.0, hex(0xFAFAFA))]
    } else {
        vec![(0.0, hex(0xEDEDED)), (1.0, hex(0xDEDEDE))]
    };
    let mut t = mac_base(
        id,
        name,
        "MacModern",
        mac,
        IconSet::Flat,
        if big_sur { 0x007AFF } else { 0x1A82FB },
        vec![(0.0, hex(0xFFFFFF)), (1.0, hex(0xFFFFFF))],
        chrome,
        if big_sur {
            vec![(0.0, hex(0xEFEFF2)), (1.0, hex(0xE8E8EC))]
        } else {
            vec![(0.0, hex(0xF2F2F4)), (1.0, hex(0xE7E7EA))]
        },
    );
    t.button = flat(hex(0xFFFFFF));
    t.button_border = hex(0xC8C8C8);
    t.go = flat(t.accent);
    t.tab = flat(if big_sur {
        hex(0xE3E3E8)
    } else {
        hex(0xFFFFFF)
    });
    t.tab_sel = flat(if big_sur { hex(0xFFFFFF) } else { t.accent });
    t.tab_sel_text = if big_sur {
        hex(0x000000)
    } else {
        hex(0xFFFFFF)
    };
    t.card = flat(hex(0xFFFFFF));
    t.card_border = hex(0xDCDCDC);
    t.header_row = flat(hex(0xFFFFFF));
    t.status = flat(if big_sur {
        hex(0xF6F6F6)
    } else {
        hex(0xECECEC)
    });
    t.frame = hex(0xB0B0B0);
    t.row_alt = hex(0xF5F5F7);
    t
}

/// Mid-2000s desktop weather app look: navy sidebar with glossy nav buttons,
/// white panels with blue headers, orange accents and a gold feature panel.
fn desktop_2007() -> Theme {
    let mut t = xp(XpPalette {
        id: "cast-desktop",
        name: "Weather Desktop 2007",
        title: [0x3A63C4, 0x24499F, 0x1C3D96, 0x163282, 0x0F2463],
        title_text: 0xFFFFFF,
        frame: 0x1C3D96,
        pane: (0x2A4FB0, 0x13307D),
        group_head_end: 0xCFE0F7,
        group_head_text: 0x1D3E93,
        group_body: 0xFFFFFF,
        accent: 0x2156C0,
        card_end: 0xEEF4FC,
        card_border: 0xB7CCEA,
        chart: 0x2B6BD8,
    });
    t.group = "Broadcast";
    t.layout = Layout::Desktop;
    t.body = flat(hex(0xFFFFFF));
    t.page = flat(hex(0xFFFFFF));
    t.header_row = vec![(0.0, hex(0xE4EEFB)), (1.0, hex(0xC9DBF4))];
    t.header_text = hex(0x1D3E93);
    t.hot = hex(0xF5A623);
    t.warm = hex(0xC2410C);
    t.cool = hex(0x1D4ED8);
    t
}

/// Themes for the platform: macOS builds get Mac and broadcast themes,
/// other platforms get Windows and broadcast themes.
/// Festive XP-style theme with an animated scene banner.
fn holiday(p: XpPalette, scene: Scene, body: u32, hot: u32) -> Theme {
    let mut t = xp(p);
    t.group = "Holiday";
    t.layout = Layout::Scene(scene);
    t.body = flat(hex(body));
    t.hot = hex(hot);
    t
}

fn holidays() -> Vec<Theme> {
    vec![
        holiday(
            XpPalette {
                id: "holiday-house",
                name: "Holiday Front Yard",
                title: [0x9CC3CC, 0x6F9FAB, 0x5E909C, 0x51818D, 0x3E6772],
                title_text: 0xFFFFFF,
                frame: 0x557F8A,
                pane: (0xB5D0D6, 0x8DB3BC),
                group_head_end: 0xCFE2E6,
                group_head_text: 0x8E1B1B,
                group_body: 0xE7F0F2,
                accent: 0xB3261E,
                card_end: 0xEEF5F6,
                card_border: 0x9DBEC6,
                chart: 0xB3261E,
            },
            Scene::FrontYard,
            0xF3F1EA,
            0xD62F27,
        ),
        holiday(
            XpPalette {
                id: "holiday-living",
                name: "Holiday Living Room",
                title: [0x4F9E6A, 0x2E7D4A, 0x267042, 0x1F6339, 0x164A2A],
                title_text: 0xFFFFFF,
                frame: 0x22663D,
                pane: (0xF2E6CC, 0xDCC79F),
                group_head_end: 0xE9D9B5,
                group_head_text: 0x1F5E36,
                group_body: 0xFBF5E8,
                accent: 0x1F6B3B,
                card_end: 0xF8F0DF,
                card_border: 0xCDB88E,
                chart: 0xB3261E,
            },
            Scene::LivingRoom,
            0xF7F0E1,
            0xC8102E,
        ),
        holiday(
            XpPalette {
                id: "holiday-fireside",
                name: "Holiday Fireside",
                title: [0xE0605A, 0xC0322F, 0xAE2A28, 0x962222, 0x701818],
                title_text: 0xFFFFFF,
                frame: 0x962222,
                pane: (0xF0D9B5, 0xD9B184),
                group_head_end: 0xF0DDBE,
                group_head_text: 0x8A1C1C,
                group_body: 0xFBF1E2,
                accent: 0xA52A2A,
                card_end: 0xF9EEDC,
                card_border: 0xD5B38A,
                chart: 0xC2410C,
            },
            Scene::Fireside,
            0xF6EEDF,
            0xE0A526,
        ),
    ]
}

/// Theme id of the native "System" look.
pub const SYSTEM: &str = "system";

/// Themes for the platform, without holiday themes out of season.
pub fn for_platform(mac: bool) -> Vec<Theme> {
    let season = crate::app_core::holiday_season();
    let mut v = platform_themes(mac);
    v.retain(|t| season || t.group != "Holiday");
    v
}

/// Default retro theme for the platform (used when the System look is not
/// available).
pub fn retro_default(mac: bool) -> &'static str {
    if mac {
        "mac-yosemite"
    } else {
        "xp-blue"
    }
}

/// Colours for the custom-painted parts (map, charts, scenes, icons) of the
/// native System look, matching the OS light / dark mode and accent colour.
pub fn system(dark: bool, accent: Color32) -> Theme {
    let mut t = modern(SYSTEM, "System", Mac::BigSur);
    t.group = "System";
    let a = accent;
    t.accent = a;
    t.hot = a;
    t.hover = a;
    t.progress = a;
    t.tab_hot = a;
    t.chart_line = a;
    t.chart_fill = Color32::from_rgba_unmultiplied(a.r(), a.g(), a.b(), 60);
    t.go = flat(a);
    if dark {
        let card = hex(0x2C2C2E);
        t.text = hex(0xF2F2F7);
        t.dim = hex(0x98989F);
        t.pane_text = t.text;
        t.pane_dim = t.dim;
        t.title_text = t.text;
        t.group_head_text = t.text;
        t.header_text = t.text;
        t.button_text = t.text;
        t.tab_text = t.text;
        t.tab_sel_text = t.text;
        t.status_text = t.dim;
        t.card = flat(card);
        t.card_border = hex(0x48484A);
        t.page = flat(hex(0x1C1C1E));
        t.body = flat(hex(0x1C1C1E));
        t.group_body = flat(card);
        t.group_head = flat(card);
        t.group_border = hex(0x48484A);
        t.button = flat(hex(0x3A3A3C));
        t.button_border = hex(0x545458);
        t.header_row = flat(card);
        t.row_alt = hex(0x262628);
        t.toolbar = flat(hex(0x2C2C2E));
        t.title = flat(hex(0x2C2C2E));
        t.status = flat(hex(0x2C2C2E));
        t.pane = flat(hex(0x232325));
        t.face = hex(0x3A3A3C);
        t.warm = hex(0xFF9F0A);
        t.cool = hex(0x64D2FF);
    }
    t
}

/// Menu entry for the native look. Choosing it restarts the app in the
/// native front end; the colours only serve as the menu swatch.
fn system_entry() -> Theme {
    let mut t = modern(SYSTEM, "System (native look)", Mac::BigSur);
    t.group = "System";
    t
}

fn platform_themes(mac: bool) -> Vec<Theme> {
    let mut v = vec![system_entry()];
    v.extend(retro_themes(mac));
    v
}

fn retro_themes(mac: bool) -> Vec<Theme> {
    if mac {
        let mut v = vec![
            platinum(),
            aqua("mac-aqua", "Aqua Blue (10.0-10.4)", 0x3875D7),
            aqua("mac-graphite", "Aqua Graphite (10.0-10.4)", 0x6E7C8C),
            leopard(),
            modern("mac-yosemite", "Yosemite (10.10-10.15)", Mac::Yosemite),
        ];
        v.extend(
            all()
                .into_iter()
                .filter(|t| t.group == "Broadcast" || t.group == "Holiday"),
        );
        v
    } else {
        all()
    }
}

pub fn all() -> Vec<Theme> {
    let mut v = vec![
        xp(XpPalette {
            id: "xp-blue",
            name: "XP Blue",
            title: [0x3C8DF8, 0x0B63EF, 0x0058E8, 0x004CDA, 0x0039B3],
            title_text: 0xFFFFFF,
            frame: 0x0831D9,
            pane: (0x7BA2E7, 0x6375D6),
            group_head_end: 0xC6D3F7,
            group_head_text: 0x215DC6,
            group_body: 0xD6DFF7,
            accent: 0x215DC6,
            card_end: 0xE3EBFA,
            card_border: 0x9DB5E8,
            chart: 0x2B6BD8,
        }),
        xp(XpPalette {
            id: "xp-olive",
            name: "XP Olive Green",
            title: [0xCBDBA4, 0xA9BE80, 0x97AD72, 0x83995D, 0x6B8248],
            title_text: 0xFFFFFF,
            frame: 0x8BA169,
            pane: (0xCCD9AD, 0xA5BD84),
            group_head_end: 0xE0E7B8,
            group_head_text: 0x56662D,
            group_body: 0xF6F6EC,
            accent: 0x56662D,
            card_end: 0xEEF2DC,
            card_border: 0xB5C48E,
            chart: 0x6B8E23,
        }),
        xp(XpPalette {
            id: "xp-silver",
            name: "XP Silver",
            title: [0xFFFFFF, 0xE6E5EE, 0xCCCBDC, 0xB2B1C6, 0x9897AE],
            title_text: 0x1A1A2A,
            frame: 0xA5A4BD,
            pane: (0xDCDCE8, 0xB4B3C8),
            group_head_end: 0xD6D6E4,
            group_head_text: 0x3F3D58,
            group_body: 0xF0F0F6,
            accent: 0x4C4B68,
            card_end: 0xE8E8F0,
            card_border: 0xAEADC4,
            chart: 0x5B5A80,
        }),
        aero("aero-sky", "Aero Sky", 0x7DB3E8, 0x4A86C5, 0.55),
        aero("aero-twilight", "Aero Twilight", 0x2E5A93, 0x142E55, 0.18),
        aero("aero-leaf", "Aero Leaf", 0x76B870, 0x3A8436, 0.4),
        classic(
            "w95-standard",
            "Classic 95 Standard",
            0xC0C0C0,
            0x000080,
            0xFFFFFF,
            0x000080,
        ),
        classic(
            "w95-teal",
            "Classic 95 Teal",
            0xC0C0C0,
            0x008080,
            0xFFFFFF,
            0x008080,
        ),
        classic(
            "w95-desert",
            "Classic 95 Desert",
            0xD5CCBB,
            0x008080,
            0xFFFFFF,
            0x006666,
        ),
        classic(
            "w95-eggplant",
            "Classic 95 Eggplant",
            0x90B0A8,
            0x400040,
            0xFFFFFF,
            0x400040,
        ),
        classic(
            "w95-brick",
            "Classic 95 Brick",
            0xC2BFA5,
            0x800000,
            0xFFFFFF,
            0x800000,
        ),
        classic(
            "w95-rose",
            "Classic 95 Rose",
            0xCFAFB7,
            0x9F6070,
            0xFFFFFF,
            0x7A3E4E,
        ),
        classic(
            "w95-spruce",
            "Classic 95 Spruce",
            0xA0BFA0,
            0x2F5F2F,
            0xFFFFFF,
            0x2F5F2F,
        ),
        desktop_2007(),
        broadcast(CastPalette {
            id: "cast-2000s",
            name: "Local Forecast 2000s",
            bg: [0x0A1A55, 0x1C3F9E, 0x2E62CC],
            panel: (0x2D5BC9, 0x122C78),
            panel_border: 0x86A8F0,
            head: [0xFFCB5C, 0xF79A1E, 0xD96A00],
            head_text: 0xFFFFFF,
            text: 0xFFFFFF,
            accent: 0xFFE45C,
            title: [0x2A4FA8, 0x142F7A, 0x0A1A55],
            ticker: (0x0A1747, 0x050C2A),
            ticker_text: 0xFFFFFF,
        }),
        broadcast(CastPalette {
            id: "cast-90s",
            name: "Local Forecast 90s",
            bg: [0x1B1464, 0x2A2486, 0x3B2F9E],
            panel: (0x3A35A8, 0x201B6E),
            panel_border: 0xC7B6FF,
            head: [0xF27A2E, 0xD5501A, 0xA5340C],
            head_text: 0xFFFF66,
            text: 0xFFFFFF,
            accent: 0xFFFF66,
            title: [0x4A3BB5, 0x2A2486, 0x14105A],
            ticker: (0x0C0A3A, 0x06051F),
            ticker_text: 0xFFFF66,
        }),
    ];
    v.extend(holidays());
    v
}
