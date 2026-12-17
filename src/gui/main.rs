//! weather-gui: a desktop weather app with retro skeuomorphic themes.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(feature = "alloc-stats")]
mod alloc_stats;
#[cfg(feature = "alloc-stats")]
#[global_allocator]
static GLOBAL: alloc_stats::Counting = alloc_stats::Counting;

mod desktop;
mod draw;
mod events;
mod glossary;
mod icons;
mod map;
mod mem;
mod notify;
mod scene;
mod settings;
mod theme;
mod views;

use draw::{text, Btn, Caption, Icon};
use eframe::egui::{
    self, Align2, Color32, CursorIcon, FontData, FontDefinitions, FontFamily, Id, Key, LayerId,
    Order, Pos2, Rect, ResizeDirection, Sense, Stroke, Ui, Vec2, ViewportCommand,
};
use notify::{Note, SoundKind};
use settings::{Action, Settings};
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};
use theme::{hex, mix, rgba, Mac, Style, Theme};
use views::{Data, Tab};
use weather::api::Client;
use weather::config::{Config, Favorite};
use weather::location::{imperial_country, maybe_us, resolve_query, Location};

enum Target {
    Query(String),
    Loc(Location),
}

struct App {
    /// Shared, so per-frame code can hold a theme without deep-copying it.
    themes: Vec<Rc<Theme>>,
    theme: usize,
    applied_theme: Option<usize>,
    cfg: Config,
    settings: Settings,
    dialog: settings::Dialog,
    watcher: notify::Watcher,
    toasts: notify::Toasts,
    places_menu: bool,
    map: map::MapState,
    events: events::Events,
    /// A setting changed by dragging; saved when the mouse is released.
    settings_dirty: bool,
    map_hidden_since: Option<Instant>,
    /// True on macOS (or with --mac-themes): Mac window chrome and wording.
    mac_platform: bool,
    /// Broadcast ticker text, rebuilt only when the forecast changes.
    ticker: std::cell::RefCell<(f64, f64, String)>,
    client: Client,
    query: String,
    data: Option<Data>,
    rx: Option<Receiver<Result<Data, String>>>,
    loading_since: Option<Instant>,
    last_fetch: Option<Instant>,
    error: Option<(String, Instant)>,
    notice: Option<(String, Instant)>,
    tab: Tab,
    theme_menu: bool,
    /// Desktop layout state: forecast page, hours/days, feature panel, search.
    desk_page: usize,
    desk_hours: bool,
    desk_panel: usize,
    desk_search: bool,
    desk_search_focus: bool,
    #[cfg(feature = "alloc-stats")]
    stats: (Instant, u64, usize),
    start: Instant,
}

impl App {
    fn new(
        cc: &eframe::CreationContext<'_>,
        initial: Option<String>,
        theme_arg: Option<String>,
        mac: bool,
    ) -> Self {
        setup_fonts(&cc.egui_ctx, mac);
        let themes: Vec<Rc<Theme>> = theme::for_platform(mac).into_iter().map(Rc::new).collect();
        let cfg = Config::load();
        let default_theme = if mac { "mac-aqua" } else { "xp-blue" };
        let wanted = theme_arg
            .or(cfg.theme.clone())
            .unwrap_or_else(|| default_theme.into());
        let theme = themes.iter().position(|t| t.id == wanted).unwrap_or(0);
        let settings = Settings::load(&cfg);
        let mut app = App {
            themes,
            theme,
            applied_theme: None,
            cfg,
            settings,
            dialog: settings::Dialog::new(mac),
            watcher: notify::Watcher::default(),
            toasts: notify::Toasts::default(),
            places_menu: false,
            map: map::MapState::new(),
            events: events::Events::new(),
            settings_dirty: false,
            map_hidden_since: None,
            mac_platform: mac,
            ticker: std::cell::RefCell::new((0.0, 0.0, String::new())),
            client: Client::new(),
            query: String::new(),
            data: None,
            rx: None,
            loading_since: None,
            last_fetch: None,
            error: None,
            notice: None,
            tab: Tab::Overview,
            theme_menu: false,
            desk_page: 0,
            desk_hours: false,
            desk_panel: 0,
            desk_search: false,
            desk_search_focus: false,
            #[cfg(feature = "alloc-stats")]
            stats: (Instant::now(), 0, 0),
            start: Instant::now(),
        };
        if let Some(q) = initial {
            app.query = q.clone();
            app.fetch(&cc.egui_ctx, Target::Query(q));
        } else if let Some(home) = app.cfg.home().filter(|_| app.settings.open_home) {
            app.query = home.name.clone();
            app.fetch(&cc.egui_ctx, Target::Loc(fav_to_loc(&home)));
        }
        app
    }

    /// Cheap handle to the current theme (a reference-count bump, not a copy).
    fn th_rc(&self) -> Rc<Theme> {
        self.themes[self.theme].clone()
    }

    fn th(&self) -> &Theme {
        &self.themes[self.theme]
    }

    fn clock12(&self) -> bool {
        self.settings
            .clock12
            .unwrap_or_else(|| self.data.as_ref().map(|d| d.imperial).unwrap_or(false))
    }

    fn current_fav(&self) -> Option<Favorite> {
        self.data.as_ref().map(|d| loc_to_fav(&d.loc))
    }

    fn is_favorite(&self) -> bool {
        self.current_fav()
            .map(|c| {
                self.cfg
                    .favorites
                    .iter()
                    .any(|f| settings::same_place(f, &c))
            })
            .unwrap_or(false)
    }

    fn toggle_favorite(&mut self) {
        let Some(c) = self.current_fav() else { return };
        if let Some(i) = self
            .cfg
            .favorites
            .iter()
            .position(|f| settings::same_place(f, &c))
        {
            self.cfg.favorites.remove(i);
            self.say(format!("Removed {} from favorites", c.name));
        } else {
            self.cfg.favorites.push(c.clone());
            self.say(format!("Added {} to favorites", c.name));
        }
        self.save_cfg();
    }

    fn save_cfg(&mut self) {
        if let Err(e) = self.cfg.save() {
            self.say(e);
        }
    }

    fn say(&mut self, msg: String) {
        self.notice = Some((msg, Instant::now()));
    }

    /// Markers for the map: the current place, home and favourites (deduplicated).
    fn map_markers(&self) -> Vec<map::Marker> {
        let mut out: Vec<map::Marker> = Vec::new();
        let mut push = |place: Favorite, kind: map::MarkerKind| {
            if !out.iter().any(|m| settings::same_place(&m.place, &place)) {
                out.push(map::Marker { place, kind });
            }
        };
        if let Some(c) = self.current_fav() {
            push(c, map::MarkerKind::Current);
        }
        if let Some(h) = self.cfg.home() {
            push(h, map::MarkerKind::Home);
        }
        for f in &self.cfg.favorites {
            push(f.clone(), map::MarkerKind::Favorite);
        }
        out
    }

    /// Where natural-event distances are measured from: the place being
    /// viewed, else home.
    fn here(&self) -> Option<events::Here> {
        if let Some(d) = &self.data {
            return Some(events::Here {
                name: d.loc.name.clone(),
                lat: d.loc.lat,
                lon: d.loc.lon,
            });
        }
        self.cfg.home().map(|h| events::Here {
            name: h.name,
            lat: h.lat,
            lon: h.lon,
        })
    }

    /// Imperial units for views that may show before any forecast loads.
    fn imperial(&self) -> bool {
        self.settings
            .units
            .or(self.data.as_ref().map(|d| d.imperial))
            .unwrap_or_else(|| {
                self.cfg
                    .home()
                    .map(|h| imperial_country(h.country_code.as_deref()))
                    .unwrap_or(false)
            })
    }

    fn save_settings(&mut self) {
        self.settings.store(&mut self.cfg);
        self.save_cfg();
    }

    /// Centre the map on an event and switch to the Map tab.
    fn show_event_on_map(&mut self, id: &str) {
        let Some(e) = self.events.get(id) else { return };
        let pts: Vec<(f64, f64)> = e
            .fixes
            .iter()
            .map(|f| (f.lat, f.lon))
            .chain(e.outline.iter().copied())
            .collect();
        self.map.focus(&pts);
        self.map.selected_event = Some(id.to_string());
        if !self.settings.map_events {
            self.settings.map_events = true;
            self.save_settings();
        }
        self.tab = Tab::Map;
    }

    /// Download natural events when due and announce new ones nearby.
    fn events_tick(&mut self, ctx: &egui::Context, now: f64) {
        if self.events.due(self.settings.events_refresh_mins) {
            let client = self.client.clone();
            self.events.fetch(ctx, &client);
        }
        let fresh = self.events.poll();
        if fresh.is_empty() || !self.settings.events_notify {
            return;
        }
        let mut places: Vec<Favorite> = Vec::new();
        if let Some(h) = self.cfg.home() {
            places.push(h);
        }
        for f in &self.cfg.favorites {
            if !places.iter().any(|p| settings::same_place(p, f)) {
                places.push(f.clone());
            }
        }
        let km = self.settings.events_notify_km as f64;
        let imperial = self.imperial();
        let mut notes = Vec::new();
        for e in &fresh {
            if !self.settings.event_shown(&e.category) {
                continue;
            }
            let best = places
                .iter()
                .map(|p| (p, weather::eonet::event_distance_km(e, p.lat, p.lon)))
                .min_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((p, _)) = best.filter(|(_, d)| *d <= km) {
                let place = p.name.split(',').next().unwrap_or("").trim().to_string();
                let body = format!(
                    "{} ({} away)",
                    e.title,
                    weather::eonet::distance_text(e, p.lat, p.lon, imperial)
                );
                notes.push(Note {
                    title: format!("New {} near {place}", singular(e.category_name())),
                    body,
                    severe: false,
                    is_alert: false,
                    event: Some(e.id.clone()),
                });
            }
        }
        let extra = notes.len().saturating_sub(3);
        notes.truncate(3);
        if extra > 0 {
            notes.push(Note {
                title: format!("{extra} more natural events nearby"),
                body: "Open the Natural Events tab to see them all.".into(),
                severe: false,
                is_alert: false,
                event: Some(String::new()),
            });
        }
        let s = self.settings.clone();
        let style = self.th().style;
        for n in notes {
            self.deliver(n, &s, style, now);
        }
    }

    fn go_to(&mut self, ctx: &egui::Context, f: &Favorite) {
        self.query = f.name.clone();
        self.fetch(ctx, Target::Loc(fav_to_loc(f)));
    }

    /// Deliver a notification according to the given settings.
    fn deliver(&mut self, note: Note, s: &Settings, style: Style, now: f64) {
        if s.delivery == settings::Delivery::Off {
            return;
        }
        if s.delivery.builtin() {
            self.toasts.push(note.clone(), now);
        }
        if s.delivery.system() {
            if let Err(e) = notify::send_native(&note.title, &note.body, note.severe) {
                self.say(e);
            }
        }
        if s.sound {
            let kind = if note.severe || note.is_alert {
                SoundKind::Alert
            } else {
                SoundKind::Info
            };
            let custom = match kind {
                SoundKind::Alert if s.alert_custom => Some(s.alert_path.clone()),
                SoundKind::Info if s.info_custom => Some(s.info_path.clone()),
                _ => None,
            };
            notify::play(kind, style, custom, s.volume);
        }
    }

    fn fetch(&mut self, ctx: &egui::Context, target: Target) {
        let (tx, rx) = channel();
        let client = self.client.clone();
        let units = self.settings.units;
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let res = (|| -> Result<Data, String> {
                let loc = match target {
                    Target::Query(q) => {
                        if q.trim().is_empty() {
                            return Err("Type a city, ZIP code, or coordinates first.".into());
                        }
                        resolve_query(&client, &q)?
                    }
                    Target::Loc(l) => l,
                };
                let imperial =
                    units.unwrap_or_else(|| imperial_country(loc.country_code.as_deref()));
                let us = maybe_us(&loc);
                let (fc, aq, al) = std::thread::scope(|s| {
                    let aq = s.spawn(|| client.air_quality(loc.lat, loc.lon));
                    let al = us.then(|| s.spawn(|| client.nws_alerts(loc.lat, loc.lon)));
                    let fc = client.forecast(loc.lat, loc.lon, imperial, 16);
                    let aq = aq.join().unwrap_or_else(|_| Err("worker failed".into()));
                    let al = al.map(|h| h.join().unwrap_or_else(|_| Err("worker failed".into())));
                    (fc, aq, al)
                });
                let (f, _) = fc?;
                Ok(Data {
                    loc,
                    imperial,
                    f,
                    aq: aq.map(|a| a.0),
                    alerts: al.map(|r| r.map(|a| a.0)),
                    fetched_unix: weather::util::now_unix(),
                })
            })();
            let _ = tx.send(res);
            ctx.request_repaint();
        });
        self.rx = Some(rx);
        self.loading_since = Some(Instant::now());
    }

    fn poll(&mut self, now: f64) {
        let Some(rx) = &self.rx else { return };
        if let Ok(res) = rx.try_recv() {
            self.rx = None;
            self.loading_since = None;
            self.last_fetch = Some(Instant::now());
            match res {
                Ok(d) => {
                    self.query = d.loc.name.clone();
                    self.error = None;
                    let notes = self.watcher.check(&d, &self.settings);
                    self.data = Some(d);
                    self.ticker.replace((0.0, 0.0, String::new()));
                    // The previous forecast and response buffers were just freed.
                    mem::trim();
                    let s = self.settings.clone();
                    let style = self.th().style;
                    for n in notes {
                        self.deliver(n, &s, style, now);
                    }
                }
                Err(e) => self.error = Some((e.replace(" (try --search)", ""), Instant::now())),
            }
        }
    }

    fn refresh(&mut self, ctx: &egui::Context) {
        if let Some(d) = &self.data {
            let loc = d.loc.clone();
            self.fetch(ctx, Target::Loc(loc));
        } else {
            let q = self.query.clone();
            self.fetch(ctx, Target::Query(q));
        }
    }

    fn save_home(&mut self) {
        let Some(c) = self.current_fav() else { return };
        self.cfg.set_home(Some(&c));
        self.say(format!("{} is now your home location", c.name));
        self.save_cfg();
    }

    fn set_theme(&mut self, i: usize) {
        self.theme = i;
        self.cfg.theme = Some(self.themes[i].id.to_string());
        let _ = self.cfg.save();
    }
}

fn fav_to_loc(f: &Favorite) -> Location {
    Location {
        name: f.name.clone(),
        lat: f.lat,
        lon: f.lon,
        country_code: f.country_code.clone(),
    }
}

fn loc_to_fav(l: &Location) -> Favorite {
    Favorite {
        name: l.name.clone(),
        lat: l.lat,
        lon: l.lon,
        country_code: l.country_code.clone(),
    }
}

// ------------------------------------------------------------------- fonts

/// Number of faces in a font file: TrueType collections hold several.
fn face_count(bytes: &[u8]) -> u32 {
    if bytes.len() >= 12 && &bytes[0..4] == b"ttcf" {
        u32::from_be_bytes([bytes[8], bytes[9], bytes[10], bytes[11]])
    } else {
        1
    }
}

fn setup_fonts(ctx: &egui::Context, mac: bool) {
    // macOS: Lucida Grande, the Mac OS X system font (a collection:
    // face 0 regular, face 1 bold). Checked so a bad index can never crash.
    let mut fonts = FontDefinitions::default();
    if mac {
        if let Ok(bytes) = std::fs::read("/System/Library/Fonts/LucidaGrande.ttc") {
            if face_count(&bytes) >= 2 {
                // One copy of the file serves both faces (it lives for the whole run).
                let bytes: &'static [u8] = Box::leak(bytes.into_boxed_slice());
                let mut regular = FontData::from_static(bytes);
                regular.index = 0;
                let mut bold = FontData::from_static(bytes);
                bold.index = 1;
                fonts.font_data.insert("ui".into(), Arc::new(regular));
                fonts.font_data.insert("ui-bold".into(), Arc::new(bold));
                fonts
                    .families
                    .entry(FontFamily::Proportional)
                    .or_default()
                    .insert(0, "ui".into());
                let mut bold_family = vec!["ui-bold".to_string()];
                bold_family.extend(
                    fonts
                        .families
                        .get(&FontFamily::Proportional)
                        .cloned()
                        .unwrap_or_default(),
                );
                fonts
                    .families
                    .insert(FontFamily::Name("bold".into()), bold_family);
                ctx.set_fonts(fonts);
                return;
            }
        }
    }
    // Prefer period-appropriate system fonts when present; fall back to egui's.
    let pairs: &[(&str, &str)] = &[
        (
            "C:\\Windows\\Fonts\\tahoma.ttf",
            "C:\\Windows\\Fonts\\tahomabd.ttf",
        ),
        (
            "/System/Library/Fonts/Supplemental/Tahoma.ttf",
            "/System/Library/Fonts/Supplemental/Tahoma Bold.ttf",
        ),
        (
            "/usr/share/fonts/truetype/msttcorefonts/Tahoma.ttf",
            "/usr/share/fonts/truetype/msttcorefonts/Tahoma_Bold.ttf",
        ),
        (
            "C:\\Windows\\Fonts\\verdana.ttf",
            "C:\\Windows\\Fonts\\verdanab.ttf",
        ),
        (
            "/System/Library/Fonts/Supplemental/Verdana.ttf",
            "/System/Library/Fonts/Supplemental/Verdana Bold.ttf",
        ),
        (
            "/usr/share/fonts/truetype/msttcorefonts/Verdana.ttf",
            "/usr/share/fonts/truetype/msttcorefonts/Verdana_Bold.ttf",
        ),
        (
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
        ),
        (
            "/usr/share/fonts/TTF/DejaVuSans.ttf",
            "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf",
        ),
        (
            "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf",
            "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans-Bold.ttf",
        ),
        (
            "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
        ),
    ];
    let mut regular = None;
    let mut bold = None;
    for (r, b) in pairs {
        if let Ok(bytes) = std::fs::read(r) {
            regular = Some(bytes);
            bold = std::fs::read(b).ok();
            break;
        }
    }
    let mut bold_family: Vec<String> = Vec::new();
    if let Some(r) = regular {
        fonts
            .font_data
            .insert("ui".into(), Arc::new(FontData::from_owned(r)));
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "ui".into());
        if let Some(b) = bold {
            fonts
                .font_data
                .insert("ui-bold".into(), Arc::new(FontData::from_owned(b)));
            bold_family.push("ui-bold".into());
        } else {
            bold_family.push("ui".into());
        }
    }
    bold_family.extend(
        fonts
            .families
            .get(&FontFamily::Proportional)
            .cloned()
            .unwrap_or_default(),
    );
    fonts
        .families
        .insert(FontFamily::Name("bold".into()), bold_family);
    ctx.set_fonts(fonts);
}

fn apply_visuals(ctx: &egui::Context, th: &Theme) {
    let mut v = if th.style == Style::Broadcast {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    v.override_text_color = Some(if th.style == Style::Broadcast {
        th.text
    } else {
        Color32::BLACK
    });
    v.selection.bg_fill = if th.style == Style::Classic {
        th.hover
    } else {
        hex(0x316AC5)
    };
    v.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);
    v.extreme_bg_color = Color32::WHITE;
    v.panel_fill = Color32::TRANSPARENT;
    v.window_fill = th.face;
    let r = if th.style == Style::Classic { 0 } else { 3 };
    for w in [
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.noninteractive,
    ] {
        w.corner_radius = egui::CornerRadius::same(r);
    }
    v.widgets.inactive.bg_fill = mix(th.face, Color32::BLACK, 0.12);
    v.widgets.inactive.weak_bg_fill = mix(th.face, Color32::BLACK, 0.12);
    v.widgets.hovered.bg_fill = mix(th.accent, th.face, 0.4);
    v.widgets.active.bg_fill = th.accent;
    v.text_cursor.stroke = Stroke::new(1.5_f32, Color32::BLACK);
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.spacing.scroll = egui::style::ScrollStyle::solid();
        s.spacing.scroll.bar_width = if th.style == Style::Classic {
            14.0
        } else {
            12.0
        };
    });
}

// ------------------------------------------------------------------ chrome

const TITLE_H_XP: f32 = 30.0;
const TITLE_H_CLASSIC: f32 = 20.0;

/// Draws the window frame and title bar; returns the client rect.
/// Mac-style window frame: traffic lights on the left, centred title.
/// Used for every theme on macOS, including the broadcast themes.
fn mac_chrome(app: &mut App, ui: &mut Ui, full: Rect, maximized: bool) -> Rect {
    let th = app.th_rc();
    let p = ui.painter().clone();
    let ctx = ui.ctx().clone();
    let era = th.mac;
    let title = match &app.data {
        Some(d) => d.loc.name.clone(),
        None => "Weather".to_string(),
    };
    let rad = if maximized {
        0.0
    } else {
        match era {
            Some(Mac::Platinum) => 0.0,
            Some(Mac::BigSur) => 10.0,
            _ => 7.0,
        }
    };
    let title_h = match era {
        Some(Mac::Platinum) => 22.0,
        Some(Mac::BigSur) => 30.0,
        _ => 24.0,
    };
    draw::vgrad(&p, full, [rad; 4], &th.body);
    let title_rect = Rect::from_min_size(full.min, Vec2::new(full.width(), title_h));
    match era {
        Some(Mac::Platinum) => {
            p.rect_filled(title_rect, 0, th.face);
            draw::bevel(&p, title_rect, true, &th);
            // Classic horizontal title stripes.
            for i in 0..6 {
                let y = title_rect.top() + 5.0 + i as f32 * 2.0;
                p.line_segment(
                    [
                        Pos2::new(title_rect.left() + 26.0, y),
                        Pos2::new(title_rect.right() - 46.0, y),
                    ],
                    Stroke::new(1.0_f32, hex(0x9A9A9A)),
                );
                p.line_segment(
                    [
                        Pos2::new(title_rect.left() + 26.0, y + 1.0),
                        Pos2::new(title_rect.right() - 46.0, y + 1.0),
                    ],
                    Stroke::new(1.0_f32, Color32::WHITE),
                );
            }
        }
        Some(Mac::Aqua) => {
            draw::vgrad(&p, title_rect, [rad, rad, 0.0, 0.0], &th.title);
            draw::pinstripes(&p, title_rect);
            p.line_segment(
                [title_rect.left_bottom(), title_rect.right_bottom()],
                Stroke::new(1.0_f32, hex(0x8A8A8A)),
            );
        }
        Some(_) => {
            // Unified title bar and toolbar share one gradient.
            let chrome = Rect::from_min_size(full.min, Vec2::new(full.width(), title_h + 40.0));
            draw::vgrad(&p, chrome, [rad, rad, 0.0, 0.0], &th.title);
        }
        None => {
            draw::vgrad(&p, title_rect, [rad, rad, 0.0, 0.0], &th.title);
            let gl = Rect::from_min_max(
                title_rect.min + Vec2::new(rad, 1.0),
                Pos2::new(title_rect.right() - rad, title_rect.center().y),
            );
            draw::vgrad(
                &p,
                gl,
                [3.0, 3.0, 0.0, 0.0],
                &[(0.0, rgba(0xFFFFFF, 80)), (1.0, rgba(0xFFFFFF, 0))],
            );
        }
    }
    if era == Some(Mac::Aqua) {
        draw::pinstripes(
            &p,
            Rect::from_min_max(Pos2::new(full.left(), title_rect.bottom()), full.max),
        );
    }

    // Window controls
    let cy = title_rect.center().y;
    let drag_left;
    let mut drag_right = title_rect.right();
    if era == Some(Mac::Platinum) {
        let close_r =
            Rect::from_center_size(Pos2::new(title_rect.left() + 14.0, cy), Vec2::splat(13.0));
        let zoom_r =
            Rect::from_center_size(Pos2::new(title_rect.right() - 34.0, cy), Vec2::splat(13.0));
        let shade_r =
            Rect::from_center_size(Pos2::new(title_rect.right() - 16.0, cy), Vec2::splat(13.0));
        if draw::caption_button(ui, close_r, Id::new("cap-close"), Caption::Close, &th).clicked() {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        if draw::caption_button(ui, zoom_r, Id::new("cap-max"), Caption::Max, &th).clicked() {
            ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
        }
        if draw::caption_button(ui, shade_r, Id::new("cap-min"), Caption::Min, &th).clicked() {
            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
        }
        drag_left = close_r.right() + 4.0;
        drag_right = zoom_r.left() - 4.0;
    } else {
        let d = if era == Some(Mac::BigSur) { 12.0 } else { 13.0 };
        let x0 = title_rect.left() + if era == Some(Mac::BigSur) { 18.0 } else { 14.0 };
        let group = Rect::from_min_max(
            Pos2::new(x0 - 8.0, cy - 9.0),
            Pos2::new(x0 + 48.0, cy + 9.0),
        );
        let group_hover = ui.rect_contains_pointer(group);
        let glossy = era
            .map(|m| matches!(m, Mac::Aqua | Mac::Leopard))
            .unwrap_or(true);
        for (i, kind) in [Caption::Close, Caption::Min, Caption::Max]
            .into_iter()
            .enumerate()
        {
            let r = Rect::from_center_size(Pos2::new(x0 + i as f32 * 20.0, cy), Vec2::splat(d));
            let resp = ui.interact(r, Id::new(("traffic", i)), Sense::click());
            draw::traffic_light(
                &p,
                r,
                kind,
                glossy,
                th.id == "mac-graphite",
                group_hover,
                resp.is_pointer_button_down_on(),
            );
            if resp.clicked() {
                ctx.send_viewport_cmd(match kind {
                    Caption::Close => ViewportCommand::Close,
                    Caption::Min => ViewportCommand::Minimized(true),
                    Caption::Max => ViewportCommand::Maximized(!maximized),
                });
            }
        }
        drag_left = group.right();
    }

    // Centred title
    let tsize = if era == Some(Mac::Platinum) {
        12.5
    } else {
        13.0
    };
    let shown = draw::fit(
        &p,
        &title,
        tsize,
        era == Some(Mac::Platinum),
        title_rect.width() - 240.0,
    );
    let tw = draw::text_width(&p, &shown, tsize, era == Some(Mac::Platinum));
    if era == Some(Mac::Platinum) {
        p.rect_filled(
            Rect::from_center_size(
                Pos2::new(title_rect.center().x, cy),
                Vec2::new(tw + 16.0, 16.0),
            ),
            0,
            th.face,
        );
    }
    let shadow = if era.is_none() { th.shadow } else { None };
    text(
        &p,
        Pos2::new(title_rect.center().x, cy),
        Align2::CENTER_CENTER,
        &shown,
        tsize,
        th.title_text,
        era.is_none() || era == Some(Mac::Platinum),
        shadow,
    );
    if th.style == Style::Broadcast {
        if let Some(d) = &app.data {
            let clock = views::local_clock(d, app.clock12(), true);
            text(
                &p,
                Pos2::new(title_rect.right() - 14.0, cy),
                Align2::RIGHT_CENTER,
                &clock,
                14.0,
                th.accent,
                true,
                th.shadow,
            );
        }
    }

    let drag = Rect::from_min_max(
        Pos2::new(drag_left, title_rect.top()),
        Pos2::new(drag_right, title_rect.bottom()),
    );
    let resp = ui.interact(drag, Id::new("title-drag"), Sense::click_and_drag());
    if resp.drag_started() {
        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
    }
    if resp.double_clicked() {
        ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
    }
    if !maximized {
        p.rect_stroke(
            full,
            draw::cr(rad),
            Stroke::new(1.0_f32, rgba(0x000000, 110)),
            egui::StrokeKind::Inside,
        );
    }
    Rect::from_min_max(
        Pos2::new(full.left() + 1.0, title_rect.bottom()),
        full.max - Vec2::splat(1.0),
    )
}

fn window_chrome(app: &mut App, ui: &mut Ui, full: Rect, maximized: bool) -> Rect {
    if app.mac_platform || app.th().mac.is_some() {
        return mac_chrome(app, ui, full, maximized);
    }
    let th = app.th_rc();
    let p = ui.painter().clone();
    let title = match &app.data {
        Some(d) => format!("Weather - {}", d.loc.name),
        None => "Weather".to_string(),
    };
    let ctx = ui.ctx().clone();

    let (client, title_rect, btn_size, btn_gap) = match th.style {
        Style::Classic => {
            p.rect_filled(full, 0, th.face);
            if !maximized {
                draw::bevel(&p, full, true, &th);
            }
            let m = if maximized { 2.0 } else { 4.0 };
            let tr = Rect::from_min_size(
                full.min + Vec2::splat(m),
                Vec2::new(full.width() - 2.0 * m, TITLE_H_CLASSIC),
            );
            draw::vgrad(&p, tr, [0.0; 4], &th.title);
            let client = Rect::from_min_max(
                Pos2::new(full.left() + m, tr.bottom() + 2.0),
                full.max - Vec2::splat(m),
            );
            (client, tr, Vec2::new(16.0, 14.0), 2.0)
        }
        Style::Aero => {
            let r = if maximized { 0.0 } else { 8.0 };
            let border = if maximized { 0.0 } else { 7.0 };
            draw::aero_glass(&p, full, r, &th);
            let tr = Rect::from_min_size(full.min, Vec2::new(full.width(), TITLE_H_XP));
            let client = Rect::from_min_max(
                Pos2::new(full.left() + border, tr.bottom()),
                Pos2::new(full.right() - border, full.bottom() - border),
            );
            p.rect_stroke(
                client.expand(1.0),
                0,
                Stroke::new(1.0_f32, rgba(0x000000, 110)),
                egui::StrokeKind::Inside,
            );
            (client, tr, Vec2::new(26.0, 19.0), 0.0)
        }
        _ => {
            let r = if maximized { 0.0 } else { 9.0 };
            let border = if maximized { 0.0 } else { 4.0 };
            // Frame
            draw::vgrad(
                &p,
                full,
                [r, r, 0.0, 0.0],
                &[(0.0, th.frame), (1.0, mix(th.frame, Color32::BLACK, 0.15))],
            );
            let tr = Rect::from_min_size(full.min, Vec2::new(full.width(), TITLE_H_XP));
            draw::vgrad(&p, tr, [r, r, 0.0, 0.0], &th.title);
            // Gloss on the upper title edge
            let gl = Rect::from_min_max(
                tr.min + Vec2::new(r * 0.6, 1.0),
                Pos2::new(tr.right() - r * 0.6, tr.top() + 5.0),
            );
            draw::vgrad(
                &p,
                gl,
                [3.0, 3.0, 0.0, 0.0],
                &[(0.0, rgba(0xFFFFFF, 90)), (1.0, rgba(0xFFFFFF, 0))],
            );
            let client = Rect::from_min_max(
                Pos2::new(full.left() + border, tr.bottom()),
                Pos2::new(full.right() - border, full.bottom() - border),
            );
            if !maximized {
                p.rect_stroke(
                    client.expand(1.0),
                    0,
                    Stroke::new(1.0_f32, mix(th.frame, Color32::BLACK, 0.3)),
                    egui::StrokeKind::Inside,
                );
            }
            (client, tr, Vec2::new(21.0, 21.0), 2.0)
        }
    };

    // Window icon + title text
    let icon_c = Pos2::new(
        title_rect.left()
            + if th.style == Style::Classic {
                11.0
            } else {
                16.0
            },
        title_rect.center().y,
    );
    draw::weather_icon(
        &p,
        icon_c,
        if th.style == Style::Classic {
            18.0
        } else {
            22.0
        },
        Some(2.0),
        true,
    );
    let tx = icon_c.x
        + if th.style == Style::Classic {
            12.0
        } else {
            15.0
        };
    let tsize = if th.style == Style::Classic {
        12.0
    } else {
        13.5
    };
    let shadow = match th.style {
        Style::Classic => None,
        _ if th.id == "xp-silver" => None,
        _ => Some(mix(th.title_mid(), Color32::BLACK, 0.45)),
    };
    let max_title_w = title_rect.width()
        - 3.0 * (btn_size.x + btn_gap)
        - 60.0
        - if th.style == Style::Broadcast {
            140.0
        } else {
            0.0
        };
    let title_fit = draw::fit(&p, &title, tsize, th.style != Style::Aero, max_title_w);
    if th.style == Style::Aero {
        draw::glow_text(
            &p,
            Pos2::new(tx + 2.0, title_rect.center().y),
            Align2::LEFT_CENTER,
            &title_fit,
            tsize,
            false,
        );
    } else {
        text(
            &p,
            Pos2::new(tx, title_rect.center().y),
            Align2::LEFT_CENTER,
            &title_fit,
            tsize,
            th.title_text,
            true,
            shadow,
        );
    }

    // Caption buttons
    let aero = th.style == Style::Aero;
    let mut x = title_rect.right()
        - if th.style == Style::Classic {
            2.0
        } else if aero {
            7.0
        } else {
            6.0
        };
    // Windows 7 caption buttons hang from the top edge of the frame.
    let y = if aero {
        title_rect.top() + 1.0
    } else {
        title_rect.center().y - btn_size.y / 2.0
    };
    let mut place = |w: f32, gap: f32| {
        x -= w;
        let r = Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, btn_size.y));
        x -= gap;
        r
    };
    let close_r = place(
        if aero { 45.0 } else { btn_size.x },
        if th.style == Style::Classic {
            2.0
        } else {
            btn_gap
        },
    );
    let max_r = place(btn_size.x, 0.0 + btn_gap * 0.0);
    let min_r = place(btn_size.x, btn_gap);
    if draw::caption_button(ui, close_r, Id::new("cap-close"), Caption::Close, &th).clicked() {
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }
    if draw::caption_button(ui, max_r, Id::new("cap-max"), Caption::Max, &th).clicked() {
        ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
    }
    if draw::caption_button(ui, min_r, Id::new("cap-min"), Caption::Min, &th).clicked() {
        ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
    }

    // Broadcast themes show a big station-style clock in the title bar.
    if th.style == Style::Broadcast {
        if let Some(d) = &app.data {
            let clock = views::local_clock(d, app.clock12(), true);
            text(
                &p,
                Pos2::new(min_r.left() - 14.0, title_rect.center().y),
                Align2::RIGHT_CENTER,
                &clock,
                15.0,
                th.accent,
                true,
                th.shadow,
            );
        }
    }

    // Drag to move, double-click to maximise.
    let drag = Rect::from_min_max(
        title_rect.min,
        Pos2::new(min_r.left() - 4.0, title_rect.bottom()),
    );
    let resp = ui.interact(drag, Id::new("title-drag"), Sense::click_and_drag());
    if resp.drag_started() {
        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
    }
    if resp.double_clicked() {
        ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
    }

    let p = ui.painter();
    draw::vgrad(p, client, [0.0; 4], &th.body);
    client
}

fn resize_handles(ui: &mut Ui, full: Rect) {
    let e = 5.0;
    let c = 14.0;
    let zones = [
        (
            Rect::from_min_max(full.min, Pos2::new(full.left() + c, full.top() + e)),
            ResizeDirection::NorthWest,
            CursorIcon::ResizeNwSe,
        ),
        (
            Rect::from_min_max(
                Pos2::new(full.right() - c, full.top()),
                Pos2::new(full.right(), full.top() + e),
            ),
            ResizeDirection::NorthEast,
            CursorIcon::ResizeNeSw,
        ),
        (
            Rect::from_min_max(
                Pos2::new(full.left(), full.bottom() - c),
                Pos2::new(full.left() + c, full.bottom()),
            ),
            ResizeDirection::SouthWest,
            CursorIcon::ResizeNeSw,
        ),
        (
            Rect::from_min_max(full.max - Vec2::splat(c), full.max),
            ResizeDirection::SouthEast,
            CursorIcon::ResizeNwSe,
        ),
        (
            Rect::from_min_max(
                Pos2::new(full.left() + c, full.top()),
                Pos2::new(full.right() - c, full.top() + e),
            ),
            ResizeDirection::North,
            CursorIcon::ResizeVertical,
        ),
        (
            Rect::from_min_max(
                Pos2::new(full.left() + c, full.bottom() - e),
                Pos2::new(full.right() - c, full.bottom()),
            ),
            ResizeDirection::South,
            CursorIcon::ResizeVertical,
        ),
        (
            Rect::from_min_max(
                Pos2::new(full.left(), full.top() + c),
                Pos2::new(full.left() + e, full.bottom() - c),
            ),
            ResizeDirection::West,
            CursorIcon::ResizeHorizontal,
        ),
        (
            Rect::from_min_max(
                Pos2::new(full.right() - e, full.top() + c),
                Pos2::new(full.right(), full.bottom() - c),
            ),
            ResizeDirection::East,
            CursorIcon::ResizeHorizontal,
        ),
    ];
    for (i, (r, dir, cursor)) in zones.into_iter().enumerate() {
        let resp = ui.interact(r, Id::new(("resize", i)), Sense::drag());
        if resp.hovered() || resp.dragged() {
            ui.ctx().set_cursor_icon(cursor);
        }
        if resp.drag_started() {
            ui.ctx()
                .send_viewport_cmd(ViewportCommand::BeginResize(dir));
        }
    }
}

// ----------------------------------------------------------------- toolbar

fn toolbar(app: &mut App, ui: &mut Ui, rect: Rect) {
    let th = app.th_rc();
    let ctx = ui.ctx().clone();
    {
        let p = ui.painter();
        match th.mac {
            // Unified eras: the chrome already painted one gradient across
            // title bar and toolbar; just close it off with a hairline.
            Some(Mac::Leopard) => {
                p.line_segment(
                    [rect.left_bottom(), rect.right_bottom()],
                    Stroke::new(1.0_f32, hex(0x777777)),
                );
            }
            Some(Mac::Yosemite | Mac::BigSur) => {
                p.line_segment(
                    [rect.left_bottom(), rect.right_bottom()],
                    Stroke::new(1.0_f32, hex(0xD1D1D1)),
                );
            }
            Some(Mac::Aqua) => {
                p.line_segment(
                    [rect.left_bottom(), rect.right_bottom()],
                    Stroke::new(1.0_f32, hex(0xA0A0A0)),
                );
            }
            _ => draw::vgrad(p, rect, [0.0; 4], &th.toolbar),
        }
        match th.style {
            _ if th.mac.is_some() && th.mac != Some(Mac::Platinum) => {}
            Style::Aero => {
                p.line_segment(
                    [rect.left_bottom(), rect.right_bottom()],
                    Stroke::new(1.0_f32, hex(0xA0AFC3)),
                );
                p.line_segment(
                    [rect.left_top(), rect.right_top()],
                    Stroke::new(1.0_f32, Color32::WHITE),
                );
            }
            Style::Xp => {
                p.line_segment(
                    [rect.left_bottom(), rect.right_bottom()],
                    Stroke::new(1.0_f32, hex(0xC5C2B2)),
                );
                p.line_segment(
                    [rect.left_top(), rect.right_top()],
                    Stroke::new(1.0_f32, Color32::WHITE),
                );
            }
            Style::Classic => {
                p.line_segment(
                    [
                        rect.left_bottom() - Vec2::new(0.0, 1.0),
                        rect.right_bottom() - Vec2::new(0.0, 1.0),
                    ],
                    Stroke::new(1.0_f32, th.shade),
                );
                p.line_segment(
                    [rect.left_bottom(), rect.right_bottom()],
                    Stroke::new(1.0_f32, th.hi),
                );
            }
            Style::Broadcast => {}
        }
    }
    let h = 26.0;
    let y = rect.center().y - h / 2.0;
    let gap = 6.0;
    let mut x = rect.left() + 10.0;
    let lab = text(
        ui.painter(),
        Pos2::new(x, rect.center().y),
        Align2::LEFT_CENTER,
        "Location:",
        12.5,
        if th.style == Style::Broadcast {
            th.text
        } else {
            Color32::BLACK
        },
        th.style == Style::Broadcast,
        th.shadow,
    );
    x = lab.right() + 8.0;

    // Fixed-width controls; the search field takes what is left.
    let settings_label = if app.mac_platform {
        "Preferences"
    } else {
        "Settings"
    };
    let w_settings = draw::text_width(ui.painter(), settings_label, 12.5, false) + 44.0;
    let (w_go, w_star, w_places, w_refresh, w_units) = (46.0, 30.0, 92.0, 30.0, 72.0);
    let theme_w = (rect.width() * 0.2).clamp(150.0, 230.0);
    let fixed = w_go
        + w_star
        + w_places
        + w_refresh
        + w_units
        + w_settings
        + gap * 7.0
        + 10.0
        + theme_w
        + 10.0;
    let field_w = (rect.right() - x - fixed).clamp(120.0, 340.0);
    let fr = Rect::from_min_size(Pos2::new(x, y), Vec2::new(field_w, h));
    let resp = draw::text_field(ui, fr, &th, &mut app.query, "City, ZIP code, or lat,lon");
    let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    x = fr.right() + gap;
    let mut place = |w: f32| {
        let r = Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h));
        x += w + gap;
        r
    };
    let go_r = place(w_go);
    if draw::button(ui, go_r, Id::new("go"), "Go", &th, Btn::Go).clicked() || enter {
        let q = app.query.clone();
        app.fetch(&ctx, Target::Query(q));
    }
    let star_r = place(w_star);
    let fav = app.is_favorite();
    let star = draw::icon_button(ui, star_r, Id::new("fav-star"), "", Icon::Star(fav), &th);
    if star.clicked() {
        app.toggle_favorite();
    }
    glossary_hint(star_r, if fav { "fav-remove" } else { "fav-add" });
    let places_r = place(w_places);
    if draw::icon_button(ui, places_r, Id::new("places"), "Places ▾", Icon::Pin, &th).clicked() {
        app.places_menu = !app.places_menu;
        app.theme_menu = false;
    }
    let refresh_r = place(w_refresh);
    if draw::icon_button(ui, refresh_r, Id::new("refresh"), "", Icon::Refresh, &th).clicked() {
        app.refresh(&ctx);
    }
    glossary_hint(refresh_r, "refresh");
    let imp = app
        .settings
        .units
        .unwrap_or_else(|| app.data.as_ref().map(|d| d.imperial).unwrap_or(false));
    let ul = if imp { "°F → °C" } else { "°C → °F" };
    if draw::button(ui, place(w_units), Id::new("units"), ul, &th, Btn::Normal).clicked() {
        app.settings.units = Some(!imp);
        app.settings.store(&mut app.cfg);
        app.save_cfg();
        if app.data.is_some() {
            app.refresh(&ctx);
        }
    }
    if draw::icon_button(
        ui,
        place(w_settings),
        Id::new("settings-btn"),
        settings_label,
        Icon::Gear,
        &th,
    )
    .clicked()
    {
        let cfg = app.cfg.clone();
        app.dialog.open_with(&app.settings, app.theme, &cfg, 0);
        app.places_menu = false;
        app.theme_menu = false;
    }

    // Theme picker on the right
    let tr = Rect::from_min_size(
        Pos2::new(rect.right() - theme_w - 10.0, y),
        Vec2::new(theme_w, h),
    );
    let label = draw::fit(
        ui.painter(),
        &format!("Theme: {}  ▾", app.th().name),
        12.5,
        true,
        theme_w - 12.0,
    );
    if draw::button(ui, tr, Id::new("theme-btn"), &label, &th, Btn::Normal).clicked() {
        app.theme_menu = !app.theme_menu;
        app.places_menu = false;
    }
    if app.theme_menu {
        theme_menu(
            app,
            ui.ctx(),
            Pos2::new(tr.right() - 236.0, tr.bottom() + 2.0),
            tr,
        );
    }
    if app.places_menu {
        places_menu(
            app,
            ui.ctx(),
            Pos2::new(places_r.left(), places_r.bottom() + 2.0),
            places_r,
        );
    }

    // Error balloon under the search box, XP notification style.
    if let Some((msg, at)) = &app.error {
        if at.elapsed() < Duration::from_secs(10) {
            balloon(
                ui.ctx(),
                &th,
                Pos2::new(fr.left() + 24.0, fr.bottom() + 4.0),
                msg,
            );
        }
    }
}

/// Toolbar buttons reuse the tooltip system for short hints.
fn glossary_hint(r: Rect, key: &'static str) {
    glossary::zone(r, key);
}

/// Highlight a hovered menu item; returns the text colour to use.
fn menu_hover(p: &egui::Painter, ir: Rect, th: &Theme) -> Color32 {
    match th.mac {
        Some(Mac::Aqua) => {
            draw::vgrad(
                p,
                ir,
                [0.0; 4],
                &[(0.0, mix(th.accent, Color32::WHITE, 0.3)), (1.0, th.accent)],
            );
            return Color32::WHITE;
        }
        Some(Mac::Leopard | Mac::Yosemite | Mac::BigSur) => {
            let rad = if th.mac == Some(Mac::BigSur) {
                5.0
            } else {
                0.0
            };
            p.rect_filled(
                ir.shrink2(Vec2::new(if rad > 0.0 { 3.0 } else { 0.0 }, 0.0)),
                draw::cr(rad),
                th.accent,
            );
            return Color32::WHITE;
        }
        _ => {}
    }
    match th.style {
        Style::Aero => draw::aero_highlight(p, ir),
        Style::Classic => {
            p.rect_filled(ir, 0, th.hover);
            th.hover_text
        }
        _ => {
            p.rect_filled(ir, 0, hex(0x316AC5));
            Color32::WHITE
        }
    }
}

/// Menu frame shared by the Places and Theme menus.
fn menu_frame(p: &egui::Painter, r: Rect, th: &Theme) {
    if let Some(m) = th.mac.filter(|m| *m != Mac::Platinum) {
        let rad = match m {
            Mac::BigSur => 8.0,
            Mac::Yosemite => 5.0,
            _ => 4.0,
        };
        p.rect_filled(
            r.translate(Vec2::new(0.0, 4.0)),
            draw::cr(rad + 2.0),
            rgba(0x000000, 45),
        );
        p.rect_filled(r, draw::cr(rad), rgba(0xFFFFFF, 245));
        p.rect_stroke(
            r,
            draw::cr(rad),
            Stroke::new(1.0_f32, rgba(0x000000, 60)),
            egui::StrokeKind::Inside,
        );
        return;
    }
    p.rect_filled(r.translate(Vec2::new(3.0, 3.0)), 0, rgba(0x000000, 60));
    match th.style {
        Style::Classic => {
            p.rect_filled(r, 0, th.face);
            draw::bevel(p, r, true, th);
        }
        Style::Aero => {
            // Windows 7 context menu: light grey, icon gutter divider, thin border.
            p.rect_filled(r, draw::cr(2.0), hex(0xF5F5F5));
            let gx = r.left() + 27.0;
            p.line_segment(
                [
                    Pos2::new(gx, r.top() + 2.0),
                    Pos2::new(gx, r.bottom() - 2.0),
                ],
                Stroke::new(1.0_f32, hex(0xE2E3E3)),
            );
            p.line_segment(
                [
                    Pos2::new(gx + 1.0, r.top() + 2.0),
                    Pos2::new(gx + 1.0, r.bottom() - 2.0),
                ],
                Stroke::new(1.0_f32, Color32::WHITE),
            );
            p.rect_stroke(
                r,
                draw::cr(2.0),
                Stroke::new(1.0_f32, hex(0x979797)),
                egui::StrokeKind::Inside,
            );
        }
        Style::Xp => {
            p.rect_filled(r, 0, Color32::WHITE);
            p.rect_filled(
                Rect::from_min_size(r.min, Vec2::new(26.0, r.height())),
                0,
                hex(0xF0EFE8),
            );
            p.rect_stroke(
                r,
                0,
                Stroke::new(1.0_f32, hex(0xACA899)),
                egui::StrokeKind::Inside,
            );
        }
        Style::Broadcast => {
            draw::rgrad(p, r, 6.0, &th.page);
            p.rect_stroke(
                r,
                draw::cr(6.0),
                Stroke::new(1.0_f32, th.page_border),
                egui::StrokeKind::Inside,
            );
        }
    }
}

enum PlaceRow {
    Heading(&'static str),
    Go(Favorite, Icon, bool),
    Command(&'static str, Icon, u8),
    Note(String),
    Separator,
}

fn places_menu(app: &mut App, ctx: &egui::Context, pos: Pos2, button: Rect) {
    let th = app.th_rc();
    let cur = app.current_fav();
    let mut rows = vec![PlaceRow::Heading("Home")];
    match app.cfg.home() {
        Some(h) => {
            let here = cur
                .as_ref()
                .map(|c| settings::same_place(c, &h))
                .unwrap_or(false);
            rows.push(PlaceRow::Go(h, Icon::Home, here));
        }
        None => rows.push(PlaceRow::Note("No home set yet".into())),
    }
    rows.push(PlaceRow::Heading("Favorites"));
    if app.cfg.favorites.is_empty() {
        rows.push(PlaceRow::Note("Click the star to add favorites".into()));
    }
    for f in &app.cfg.favorites {
        let here = cur
            .as_ref()
            .map(|c| settings::same_place(c, f))
            .unwrap_or(false);
        rows.push(PlaceRow::Go(f.clone(), Icon::Star(true), here));
    }
    rows.push(PlaceRow::Separator);
    if cur.is_some() {
        if app.is_favorite() {
            rows.push(PlaceRow::Command(
                "Remove current location from favorites",
                Icon::Star(false),
                1,
            ));
        } else {
            rows.push(PlaceRow::Command(
                "Add current location to favorites",
                Icon::Star(true),
                1,
            ));
        }
        rows.push(PlaceRow::Command(
            "Make current location my home",
            Icon::Home,
            2,
        ));
    }
    rows.push(PlaceRow::Command("Manage locations...", Icon::Gear, 3));

    let item_h = 24.0;
    let w = 330.0;
    let h: f32 = rows
        .iter()
        .map(|r| {
            if matches!(r, PlaceRow::Separator) {
                8.0
            } else {
                item_h
            }
        })
        .sum::<f32>()
        + 6.0;
    let rect = Rect::from_min_size(pos, Vec2::new(w, h));
    let mut chosen: Option<Favorite> = None;
    let mut command = 0u8;
    egui::Area::new(Id::new("places-menu"))
        .order(Order::Foreground)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            let (r, _) = ui.allocate_exact_size(rect.size(), Sense::hover());
            menu_frame(ui.painter(), r, &th);
            let base = if th.style == Style::Broadcast {
                th.text
            } else {
                Color32::BLACK
            };
            let dim = if th.style == Style::Broadcast {
                th.accent
            } else {
                hex(0x6D6D6D)
            };
            let mut y = r.top() + 3.0;
            for (k, row) in rows.iter().enumerate() {
                let rh = if matches!(row, PlaceRow::Separator) {
                    8.0
                } else {
                    item_h
                };
                let ir = Rect::from_min_size(Pos2::new(r.left() + 3.0, y), Vec2::new(w - 6.0, rh));
                y += rh;
                match row {
                    PlaceRow::Separator => {
                        let p = ui.painter();
                        let ly = ir.center().y;
                        p.line_segment(
                            [
                                Pos2::new(ir.left() + 28.0, ly),
                                Pos2::new(ir.right() - 4.0, ly),
                            ],
                            Stroke::new(1.0_f32, th.shade),
                        );
                        if th.style == Style::Classic {
                            p.line_segment(
                                [
                                    Pos2::new(ir.left() + 28.0, ly + 1.0),
                                    Pos2::new(ir.right() - 4.0, ly + 1.0),
                                ],
                                Stroke::new(1.0_f32, th.hi),
                            );
                        }
                    }
                    PlaceRow::Heading(t) => {
                        text(
                            ui.painter(),
                            Pos2::new(ir.left() + 30.0, ir.center().y),
                            Align2::LEFT_CENTER,
                            t,
                            11.5,
                            dim,
                            true,
                            th.shadow,
                        );
                    }
                    PlaceRow::Note(t) => {
                        text(
                            ui.painter(),
                            Pos2::new(ir.left() + 30.0, ir.center().y),
                            Align2::LEFT_CENTER,
                            t,
                            12.0,
                            dim,
                            false,
                            th.shadow,
                        );
                    }
                    PlaceRow::Go(_, icon, _) | PlaceRow::Command(_, icon, _) => {
                        let resp = ui.interact(ir, Id::new(("place-row", k)), Sense::click());
                        let p = ui.painter();
                        let mut tc = base;
                        if resp.hovered() {
                            tc = menu_hover(p, ir, &th);
                        }
                        draw::draw_icon(
                            p,
                            Pos2::new(ir.left() + 13.0, ir.center().y),
                            16.0,
                            *icon,
                            if th.style == Style::Broadcast {
                                th.face
                            } else {
                                th.face
                            },
                        );
                        let (label, bold) = match row {
                            PlaceRow::Go(f, _, here) => (
                                if *here {
                                    format!("{}  ✔", f.name)
                                } else {
                                    f.name.clone()
                                },
                                *here,
                            ),
                            PlaceRow::Command(t, _, _) => (t.to_string(), false),
                            _ => unreachable!(),
                        };
                        text(
                            p,
                            Pos2::new(ir.left() + 30.0, ir.center().y),
                            Align2::LEFT_CENTER,
                            &draw::fit(p, &label, 12.5, bold, w - 44.0),
                            12.5,
                            tc,
                            bold,
                            if resp.hovered() { None } else { th.shadow },
                        );
                        if resp.clicked() {
                            match row {
                                PlaceRow::Go(f, _, _) => chosen = Some(f.clone()),
                                PlaceRow::Command(_, _, c) => command = *c,
                                _ => {}
                            }
                        }
                    }
                }
            }
        });
    let mut close = false;
    if let Some(f) = chosen {
        app.go_to(ctx, &f);
        close = true;
    }
    match command {
        1 => app.toggle_favorite(),
        2 => app.save_home(),
        3 => {
            let cfg = app.cfg.clone();
            app.dialog.open_with(&app.settings, app.theme, &cfg, 1);
        }
        _ => {}
    }
    if command != 0 {
        close = true;
    }
    let clicked_outside = ctx.input(|i| i.pointer.any_click())
        && ctx
            .input(|i| i.pointer.interact_pos())
            .map(|p| !rect.contains(p) && !button.contains(p))
            .unwrap_or(false);
    if clicked_outside || ctx.input(|i| i.key_pressed(Key::Escape)) {
        close = true;
    }
    if close {
        app.places_menu = false;
    }
}

fn theme_menu(app: &mut App, ctx: &egui::Context, pos: Pos2, button: Rect) {
    let th = app.th_rc();
    let item_h = 22.0;
    let w = 236.0;
    let mut rows: Vec<Option<usize>> = Vec::new();
    let mut last = "";
    for (i, t) in app.themes.iter().enumerate() {
        if t.group != last {
            rows.push(None);
            last = t.group;
        }
        rows.push(Some(i));
    }
    let h = rows.len() as f32 * item_h + 6.0;
    let rect = Rect::from_min_size(pos, Vec2::new(w, h));
    let mut chosen = None;
    let mut close = false;
    egui::Area::new(Id::new("theme-menu"))
        .order(Order::Foreground)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            let (r, _) = ui.allocate_exact_size(rect.size(), Sense::hover());
            let p = ui.painter();
            menu_frame(p, r, &th);
            let mut y = r.top() + 3.0;
            for (k, row) in rows.iter().enumerate() {
                let ir =
                    Rect::from_min_size(Pos2::new(r.left() + 3.0, y), Vec2::new(w - 6.0, item_h));
                let base_text = if th.style == Style::Broadcast {
                    th.text
                } else {
                    Color32::BLACK
                };
                match row {
                    None => {
                        let g = rows
                            .get(k + 1)
                            .copied()
                            .flatten()
                            .map(|i| theme::group_label(app.themes[i].group))
                            .unwrap_or("");
                        text(
                            p,
                            Pos2::new(ir.left() + 28.0, ir.center().y),
                            Align2::LEFT_CENTER,
                            g,
                            11.5,
                            if th.style == Style::Broadcast {
                                th.accent
                            } else {
                                hex(0x6D6D6D)
                            },
                            true,
                            th.shadow,
                        );
                    }
                    Some(i) => {
                        let resp = ui.interact(ir, Id::new(("theme-item", *i)), Sense::click());
                        let p = ui.painter();
                        let mut tc = base_text;
                        if resp.hovered() {
                            tc = menu_hover(p, ir, &th);
                        }
                        // Colour swatch from the theme's title bar
                        let sw = Rect::from_center_size(
                            Pos2::new(ir.left() + 11.0, ir.center().y),
                            Vec2::new(14.0, 12.0),
                        );
                        let t = &app.themes[*i];
                        draw::vgrad(p, sw, [2.0; 4], &t.title);
                        p.rect_stroke(
                            sw,
                            draw::cr(2.0),
                            Stroke::new(1.0_f32, rgba(0x000000, 120)),
                            egui::StrokeKind::Inside,
                        );
                        let name = if *i == app.theme {
                            format!("{}  ✔", t.name)
                        } else {
                            t.name.to_string()
                        };
                        text(
                            p,
                            Pos2::new(ir.left() + 28.0, ir.center().y),
                            Align2::LEFT_CENTER,
                            &name,
                            12.5,
                            tc,
                            *i == app.theme,
                            if resp.hovered() { None } else { th.shadow },
                        );
                        if resp.clicked() {
                            chosen = Some(*i);
                        }
                    }
                }
                y += item_h;
            }
        });
    if let Some(i) = chosen {
        app.set_theme(i);
        close = true;
    }
    let clicked_outside = ctx.input(|i| i.pointer.any_click())
        && ctx
            .input(|i| i.pointer.interact_pos())
            .map(|p| !rect.contains(p) && !button.contains(p))
            .unwrap_or(false);
    if clicked_outside || ctx.input(|i| i.key_pressed(Key::Escape)) {
        close = true;
    }
    if close {
        app.theme_menu = false;
    }
}

fn balloon(ctx: &egui::Context, th: &Theme, tip: Pos2, msg: &str) {
    let p = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::new("balloon")));
    let w = 320.0;
    let lines: Vec<String> = msg.lines().map(str::to_string).collect();
    let h = 36.0 + lines.len().min(6) as f32 * 15.0;
    let r = Rect::from_min_size(tip + Vec2::new(-24.0, 12.0), Vec2::new(w, h));
    p.rect_filled(
        r.translate(Vec2::new(2.0, 3.0)),
        draw::cr(7.0),
        rgba(0x000000, 50),
    );
    let bg = if th.style == Style::Aero {
        hex(0xFFFFFF)
    } else {
        hex(0xFFFFE1)
    };
    p.add(egui::Shape::convex_polygon(
        vec![tip, tip + Vec2::new(16.0, 13.0), tip + Vec2::new(0.0, 13.0)],
        bg,
        Stroke::NONE,
    ));
    p.rect_filled(r, draw::cr(7.0), bg);
    if th.style == Style::Aero {
        draw::rgrad(&p, r, 7.0, &[(0.0, hex(0xFFFFFF)), (1.0, hex(0xE4E5F0))]);
    }
    p.rect_stroke(
        r,
        draw::cr(7.0),
        Stroke::new(1.0_f32, Color32::BLACK),
        egui::StrokeKind::Inside,
    );
    p.line_segment(
        [tip, tip + Vec2::new(0.0, 12.5)],
        Stroke::new(1.0_f32, Color32::BLACK),
    );
    p.line_segment(
        [tip, tip + Vec2::new(16.0, 12.5)],
        Stroke::new(1.0_f32, Color32::BLACK),
    );
    draw::error_icon(&p, r.min + Vec2::new(16.0, 16.0), 8.0);
    let title = if msg.starts_with("no place")
        || msg.starts_with("no match")
        || msg.contains("too short")
    {
        "Location not found"
    } else {
        "Could not get the weather"
    };
    text(
        &p,
        r.min + Vec2::new(30.0, 9.0),
        Align2::LEFT_TOP,
        title,
        12.0,
        Color32::BLACK,
        true,
        None,
    );
    for (i, l) in lines.iter().take(6).enumerate() {
        let l = draw::fit(&p, l.trim(), 11.5, false, w - 40.0);
        text(
            &p,
            r.min + Vec2::new(30.0, 28.0 + i as f32 * 15.0),
            Align2::LEFT_TOP,
            &l,
            11.5,
            Color32::BLACK,
            false,
            None,
        );
    }
}

// -------------------------------------------------------------- status bar

fn status_bar(app: &App, ui: &mut Ui, rect: Rect, now: f64) {
    let th = app.th();
    let p = ui.painter_at(rect);
    if th.ticker {
        if let Some(d) = &app.data {
            if app.loading_since.is_some() {
                views::ticker(&p, rect, th, "Retrieving the latest forecast data...", now);
            } else {
                let mut cache = app.ticker.borrow_mut();
                let ev_at = app
                    .events
                    .feed
                    .as_ref()
                    .map(|f| f.fetched_unix)
                    .unwrap_or(0.0);
                if cache.0 != d.fetched_unix || cache.1 != ev_at || cache.2.is_empty() {
                    let mut msg = views::ticker_text(d);
                    let near = app.events.nearby(
                        &app.settings,
                        d.loc.lat,
                        d.loc.lon,
                        app.settings.events_radius_km as f64,
                    );
                    for (e, _) in near.iter().take(3) {
                        let mut item = format!(
                            "NATURAL EVENT: {} ({}), {}",
                            e.title,
                            e.category_name().to_lowercase(),
                            weather::eonet::distance_text(e, d.loc.lat, d.loc.lon, d.imperial)
                        );
                        if let Some(sz) = events::size_text(e, d.imperial) {
                            item.push_str(&format!(", {sz}"));
                        }
                        msg.push_str("   •   ");
                        msg.push_str(&item);
                    }
                    *cache = (d.fetched_unix, ev_at, msg);
                }
                views::ticker(&p, rect, th, &cache.2, now);
            }
            return;
        }
    }
    draw::vgrad(&p, rect, [0.0; 4], &th.status);
    if th.mac == Some(Mac::Aqua) {
        draw::pinstripes(&p, rect);
    }
    if matches!(th.style, Style::Xp | Style::Aero) {
        p.line_segment(
            [rect.left_top(), rect.right_top()],
            Stroke::new(1.0_f32, hex(0xC5C2B2)),
        );
    }
    let tc = th.status_text;
    let panes = [0.32, 0.30, 0.38];
    let mut x = rect.left() + 2.0;
    let inner_w = rect.width() - 20.0;
    for (i, w) in panes.iter().enumerate() {
        let pr = Rect::from_min_size(
            Pos2::new(x, rect.top() + 3.0),
            Vec2::new(inner_w * w - 3.0, rect.height() - 5.0),
        );
        x += inner_w * w;
        if th.style != Style::Broadcast && (th.mac.is_none() || th.mac == Some(Mac::Platinum)) {
            draw::thin_sunken(&p, pr, th);
        }
        let pos = Pos2::new(pr.left() + 6.0, pr.center().y);
        match i {
            0 => {
                if app.loading_since.is_some() {
                    let tr = text(
                        &p,
                        pos,
                        Align2::LEFT_CENTER,
                        "Retrieving forecast...",
                        11.5,
                        tc,
                        false,
                        th.shadow,
                    );
                    let bar = Rect::from_min_max(
                        Pos2::new(tr.right() + 8.0, pr.top() + 2.0),
                        Pos2::new(pr.right() - 4.0, pr.bottom() - 2.0),
                    );
                    if bar.width() > 30.0 {
                        draw::progress(&p, bar, th, now);
                    }
                } else if let Some((n, at)) = &app.notice {
                    if at.elapsed() < Duration::from_secs(5) {
                        text(
                            &p,
                            pos,
                            Align2::LEFT_CENTER,
                            &draw::fit(&p, n, 11.5, false, pr.width() - 10.0),
                            11.5,
                            tc,
                            false,
                            th.shadow,
                        );
                    } else {
                        text(
                            &p,
                            pos,
                            Align2::LEFT_CENTER,
                            "Done",
                            11.5,
                            tc,
                            false,
                            th.shadow,
                        );
                    }
                } else {
                    text(
                        &p,
                        pos,
                        Align2::LEFT_CENTER,
                        "Done",
                        11.5,
                        tc,
                        false,
                        th.shadow,
                    );
                }
            }
            1 => {
                if let Some(d) = &app.data {
                    let age = ((weather::util::now_unix() - d.fetched_unix) / 60.0).floor();
                    let mut s = if age < 1.0 {
                        "Updated just now".to_string()
                    } else {
                        format!("Updated {age:.0} min ago")
                    };
                    match (app.settings.refresh_mins, app.last_fetch) {
                        (0, _) => s.push_str("  ·  auto refresh off"),
                        (m, Some(t)) => {
                            let left = (m as f64 * 60.0 - t.elapsed().as_secs_f64()).max(0.0);
                            s.push_str(&format!("  ·  next in {:.0} min", (left / 60.0).ceil()));
                        }
                        _ => {}
                    }
                    text(
                        &p,
                        pos,
                        Align2::LEFT_CENTER,
                        &draw::fit(&p, &s, 11.5, false, pr.width() - 10.0),
                        11.5,
                        tc,
                        false,
                        th.shadow,
                    );
                }
            }
            _ => {
                let s = match &app.data {
                    Some(d) => format!(
                        "{:.3}, {:.3}  ·  Open-Meteo · CAMS · NOAA/NWS",
                        d.loc.lat, d.loc.lon
                    ),
                    None => "Data: Open-Meteo · CAMS · NOAA/NWS".to_string(),
                };
                text(
                    &p,
                    pos,
                    Align2::LEFT_CENTER,
                    &draw::fit(&p, &s, 11.5, false, pr.width() - 10.0),
                    11.5,
                    tc,
                    false,
                    th.shadow,
                );
            }
        }
    }
    // Size grip (modern macOS windows have none)
    if matches!(th.mac, Some(Mac::Yosemite | Mac::BigSur)) {
        return;
    }
    let g = rect.right_bottom() - Vec2::new(4.0, 4.0);
    for k in 0..3 {
        for j in 0..=k {
            let c = g - Vec2::new((k - j) as f32 * 4.0, j as f32 * 4.0);
            p.rect_filled(
                Rect::from_center_size(c + Vec2::splat(1.0), Vec2::splat(2.0)),
                0,
                th.hi,
            );
            p.rect_filled(Rect::from_center_size(c, Vec2::splat(2.0)), 0, th.shade);
        }
    }
}

// ----------------------------------------------------------------- tabbed UI

fn tab_area(app: &mut App, ui: &mut Ui, rect: Rect, now: f64) {
    let th = app.th_rc();
    let tab_h = 24.0;
    let n_alerts = app.data.as_ref().map(|d| d.alert_list().len()).unwrap_or(0);
    let alerts_label = if n_alerts > 0 {
        format!("Alerts ({n_alerts})")
    } else {
        "Alerts".to_string()
    };
    let tabs = [
        (Tab::Overview, "Overview".to_string()),
        (Tab::Hourly, "Hourly".to_string()),
        (Tab::Daily, "16-Day".to_string()),
        (Tab::Air, "Air Quality".to_string()),
        (Tab::Alerts, alerts_label),
        (Tab::Map, "Map".to_string()),
        (Tab::Events, "Natural Events".to_string()),
    ];
    let page = Rect::from_min_max(Pos2::new(rect.left(), rect.top() + tab_h), rect.max);

    // Page background
    let mac_tabs = th.mac.filter(|m| *m != Mac::Platinum);
    {
        let p = ui.painter();
        match th.style {
            _ if mac_tabs.is_some() => {
                // Mac tab view: rounded box; the segmented control straddles its top edge.
                let rad = if mac_tabs == Some(Mac::BigSur) {
                    10.0
                } else {
                    6.0
                };
                let bx = page.with_min_y(page.top() - tab_h / 2.0 + 2.0);
                p.rect_filled(
                    bx,
                    draw::cr(rad),
                    if mac_tabs == Some(Mac::Aqua) {
                        rgba(0x000000, 12)
                    } else {
                        Color32::WHITE
                    },
                );
                p.rect_stroke(
                    bx,
                    draw::cr(rad),
                    Stroke::new(1.0_f32, th.page_border),
                    egui::StrokeKind::Inside,
                );
            }
            Style::Classic => {
                p.rect_filled(page, 0, th.face);
                draw::bevel(p, page, true, &th);
            }
            Style::Xp | Style::Aero => {
                draw::vgrad(p, page, [0.0; 4], &th.page);
                p.rect_stroke(
                    page,
                    0,
                    Stroke::new(1.0_f32, th.page_border),
                    egui::StrokeKind::Inside,
                );
            }
            Style::Broadcast => {
                draw::vgrad(
                    p,
                    page,
                    [0.0, 8.0, 8.0, 8.0],
                    &[(0.0, rgba(0x000000, 50)), (1.0, rgba(0x000000, 25))],
                );
                p.rect_stroke(
                    page,
                    egui::CornerRadius {
                        nw: 0,
                        ne: 8,
                        sw: 8,
                        se: 8,
                    },
                    Stroke::new(1.0_f32, th.page_border),
                    egui::StrokeKind::Inside,
                );
            }
        }
    }

    let widths: Vec<f32> = tabs
        .iter()
        .map(|(_, l)| draw::text_width(ui.painter(), l, 12.5, true) + 26.0)
        .collect();
    let total: f32 = widths.iter().sum::<f32>() + (tabs.len() as f32 - 1.0);
    // Mac tab views centre their segmented control.
    let mut x = if mac_tabs.is_some() {
        rect.center().x - total / 2.0
    } else {
        rect.left() + 2.0
    };
    if mac_tabs == Some(Mac::BigSur) {
        let track = Rect::from_min_size(
            Pos2::new(x - 2.0, rect.top()),
            Vec2::new(total + 4.0, tab_h + 2.0),
        );
        ui.painter()
            .rect_filled(track, draw::cr(8.0), hex(0xE3E3E8));
    }
    let mut sel_rect = None;
    for (t, label) in &tabs {
        let w = draw::text_width(ui.painter(), label, 12.5, true) + 26.0;
        let r = Rect::from_min_size(Pos2::new(x, rect.top() + 2.0), Vec2::new(w, tab_h - 1.0));
        if *t != app.tab
            && draw::tab(ui, r, Id::new(("tab", label.as_str())), label, false, &th).clicked()
        {
            app.tab = *t;
        }
        if *t == app.tab {
            sel_rect = Some((r, label.clone()));
        }
        x += w + 1.0;
    }
    // Selected tab drawn last so it overlaps its neighbours and the page edge.
    if let Some((r, label)) = sel_rect {
        let r = r.with_max_y(r.bottom() + 1.5);
        draw::tab(ui, r, Id::new(("tab", label.as_str())), &label, true, &th);
    }

    let content = page.shrink(12.0);
    let clock12 = app.clock12();
    if app.tab == Tab::Events {
        events_tab(app, ui, content, &th, now);
        return;
    }
    if app.tab == Tab::Map {
        map_tab(app, ui, page.shrink(2.0), &th);
        return;
    }
    let mut content = content;
    if app.tab == Tab::Overview && app.loading_since.is_none() {
        if let Some(b) = events_banner(app, ui, content, &th) {
            content.min.y = b.bottom() + 8.0;
        }
    }
    match &app.data {
        None => {
            let p = ui.painter_at(content);
            if app.loading_since.is_some() {
                views::message(
                    &p,
                    content,
                    &th,
                    "Retrieving forecast...",
                    "Contacting Open-Meteo, Copernicus CAMS and the National Weather Service.",
                );
                let bar = Rect::from_center_size(
                    Pos2::new(content.center().x, content.top() + 170.0),
                    Vec2::new(260.0, 18.0),
                );
                draw::progress(&p, bar, &th, now);
            } else {
                welcome(&p, content, &th);
            }
        }
        Some(d) => {
            let action = match app.tab {
                Tab::Map | Tab::Events => None,
                Tab::Overview => views::overview(ui, content, &th, d, clock12),
                Tab::Hourly => {
                    views::hourly(ui, content, &th, d, clock12);
                    None
                }
                Tab::Daily => {
                    views::daily(ui, content, &th, d, clock12);
                    None
                }
                Tab::Air => {
                    views::air(ui, content, &th, d);
                    None
                }
                Tab::Alerts => {
                    views::alerts(ui, content, &th, d, clock12);
                    None
                }
            };
            if let Some(t) = action {
                app.tab = t;
            }
        }
    }
}

fn singular(category: &str) -> String {
    let c = category.to_lowercase();
    match c.as_str() {
        "wildfires" => "wildfire".into(),
        "severe storms" => "severe storm".into(),
        "volcanoes" => "volcano".into(),
        "floods" => "flood".into(),
        "earthquakes" => "earthquake".into(),
        "landslides" => "landslide".into(),
        "temperature extremes" => "temperature extreme".into(),
        "man-made" => "man-made event".into(),
        _ => format!("{c} event"),
    }
}

fn events_tab(app: &mut App, ui: &mut Ui, rect: Rect, th: &Theme, now: f64) {
    let here = app.here();
    let imperial = app.imperial();
    let clock12 = app.clock12();
    let mut s = app.settings.clone();
    let act = app
        .events
        .show(ui, rect, th, &mut s, here.as_ref(), imperial, clock12, now);
    if s != app.settings {
        app.settings = s;
        app.save_settings();
    }
    match act {
        Some(events::EvAction::ShowOnMap(id)) => app.show_event_on_map(&id),
        Some(events::EvAction::Refresh) => {
            let client = app.client.clone();
            app.events.fetch(ui.ctx(), &client);
        }
        Some(events::EvAction::SettingsChanged) | None => {}
    }
}

fn map_tab(app: &mut App, ui: &mut Ui, rect: Rect, th: &Theme) {
    let markers = app.map_markers();
    let client = app.client.clone();
    let imperial = app.imperial();
    let evs: Vec<&weather::eonet::Event> = if app.settings.map_events {
        app.events
            .feed
            .as_ref()
            .map(|f| {
                f.events
                    .iter()
                    .filter(|e| app.settings.event_shown(&e.category))
                    .collect()
            })
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let mut opts = map::Layers {
        events: app.settings.map_events,
        radar_opacity: app.settings.radar_opacity,
    };
    let before = opts;
    let action = app
        .map
        .show(ui, rect, th, &client, &markers, &evs, &mut opts, imperial);
    drop(evs);
    if opts != before {
        app.settings.map_events = opts.events;
        app.settings.radar_opacity = opts.radar_opacity;
        // Saved when the slider is released, not on every drag step.
        if !ui.ctx().input(|i| i.pointer.any_down()) || opts.events != before.events {
            app.save_settings();
        } else {
            app.settings_dirty = true;
        }
    } else if app.settings_dirty && !ui.ctx().input(|i| i.pointer.any_down()) {
        app.settings_dirty = false;
        app.save_settings();
    }
    match action {
        Some(map::Action::Go(f)) => app.go_to(&ui.ctx().clone(), &f),
        Some(map::Action::EventDetails(id)) => {
            app.events.select(id);
            app.tab = Tab::Events;
        }
        None => {}
    }
}

/// Small card above the Overview when ongoing natural events are nearby.
/// Returns its rect when shown.
fn events_banner(app: &mut App, ui: &mut Ui, rect: Rect, th: &Theme) -> Option<Rect> {
    let (lat, lon, imperial) = app
        .data
        .as_ref()
        .map(|d| (d.loc.lat, d.loc.lon, d.imperial))?;
    let km = app.settings.events_radius_km as f64;
    let near = app.events.nearby(&app.settings, lat, lon, km);
    let (first, _) = *near.first()?;
    let n = near.len();
    let r = Rect::from_min_size(rect.min, Vec2::new(rect.width(), 34.0));
    let resp = ui.interact(r, Id::new("ev-banner"), egui::Sense::click());
    let p = ui.painter_at(r);
    draw::card(&p, r, th, resp.hovered());
    icons::event_icon(
        &p,
        Pos2::new(r.left() + 19.0, r.center().y),
        22.0,
        &first.category,
    );
    let tc = if th.style == Style::Broadcast {
        th.text
    } else {
        Color32::BLACK
    };
    let radius = events::radius_text(app.settings.events_radius_km, imperial);
    let head = if n == 1 {
        format!("1 natural event within {radius}:")
    } else {
        format!("{n} natural events within {radius}. Nearest:")
    };
    let hr = text(
        &p,
        Pos2::new(r.left() + 38.0, r.center().y),
        Align2::LEFT_CENTER,
        &head,
        12.5,
        tc,
        true,
        th.shadow,
    );
    let detail = format!(
        "{} ({}), {}",
        first.title,
        first.category_name().to_lowercase(),
        weather::eonet::distance_text(first, lat, lon, imperial)
    );
    let more = "View all ›";
    let mw = draw::text_width(&p, more, 12.0, true);
    text(
        &p,
        Pos2::new(hr.right() + 6.0, r.center().y),
        Align2::LEFT_CENTER,
        &draw::fit(&p, &detail, 12.5, false, r.right() - hr.right() - mw - 30.0),
        12.5,
        tc,
        false,
        th.shadow,
    );
    text(
        &p,
        Pos2::new(r.right() - 10.0, r.center().y),
        Align2::RIGHT_CENTER,
        more,
        12.0,
        if th.style == Style::Broadcast {
            th.hot
        } else {
            hex(0x0645AD)
        },
        true,
        th.shadow,
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if resp.clicked() {
        let id = first.id.clone();
        app.events.select(id);
        if !app.settings.events_near {
            app.settings.events_near = true;
            app.save_settings();
        }
        app.tab = Tab::Events;
    }
    Some(r)
}

fn welcome(p: &egui::Painter, rect: Rect, th: &Theme) {
    let r = Rect::from_center_size(
        Pos2::new(rect.center().x, rect.top() + 150.0),
        Vec2::new(rect.width().min(480.0), 220.0),
    );
    draw::card(p, r, th, false);
    draw::weather_icon(
        p,
        Pos2::new(r.center().x, r.top() + 62.0),
        96.0,
        Some(2.0),
        true,
    );
    let tc = if th.style == Style::Broadcast {
        th.text
    } else {
        Color32::BLACK
    };
    text(
        p,
        Pos2::new(r.center().x, r.top() + 126.0),
        Align2::CENTER_CENTER,
        "Welcome to Weather",
        18.0,
        tc,
        true,
        th.shadow,
    );
    text(
        p,
        Pos2::new(r.center().x, r.top() + 156.0),
        Align2::CENTER_CENTER,
        "Enter a city, ZIP code, or coordinates above and press Go.",
        12.5,
        tc,
        false,
        th.shadow,
    );
    text(
        p,
        Pos2::new(r.center().x, r.top() + 178.0),
        Align2::CENTER_CENTER,
        "Save places with the star, and pick a home in the Places menu.",
        12.0,
        th.dim,
        false,
        th.shadow,
    );
}

// ---------------------------------------------------------------- app loop

impl eframe::App for App {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let now = self.start.elapsed().as_secs_f64();
        #[cfg(feature = "alloc-stats")]
        {
            self.stats.1 += 1;
            if self.stats.0.elapsed() > Duration::from_secs(3) {
                let atlas = ctx.fonts(|f| f.font_image_size());
                eprintln!(
                    "[alloc-stats] {}, font atlas {}x{}",
                    alloc_stats::report(self.stats.1, &mut self.stats.2),
                    atlas[0],
                    atlas[1]
                );
                self.stats = (Instant::now(), 0, self.stats.2);
            }
        }
        self.poll(now);
        self.events_tick(ctx, now);
        if self.applied_theme != Some(self.theme) {
            apply_visuals(ctx, self.th());
            self.applied_theme = Some(self.theme);
        }
        glossary::set_enabled(self.settings.tooltips);
        icons::set_icons(self.th().icons);
        let refresh = self.settings.refresh_mins;
        if refresh > 0
            && self.rx.is_none()
            && self.data.is_some()
            && self
                .last_fetch
                .map(|t| t.elapsed() > Duration::from_secs(refresh as u64 * 60))
                .unwrap_or(false)
        {
            self.refresh(ctx);
        }
        // F5 / Cmd-R (Ctrl-R) refresh; Cmd-, (Ctrl-,) opens settings; Cmd-W closes.
        let (refresh_key, prefs_key, close_key) = ctx.input(|i| {
            let cmd = i.modifiers.command;
            (
                i.key_pressed(Key::F5) || (cmd && i.key_pressed(Key::R)),
                cmd && i.key_pressed(Key::Comma),
                cmd && i.key_pressed(Key::W),
            )
        });
        if refresh_key {
            self.refresh(ctx);
        }
        if prefs_key && !self.dialog.open {
            let cfg = self.cfg.clone();
            self.dialog.open_with(&self.settings, self.theme, &cfg, 0);
        }
        if close_key && self.mac_platform {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        let mut toast_area = Rect::NOTHING;
        // Free map textures once the map has been hidden for a minute.
        if self.tab == Tab::Map {
            self.map_hidden_since = None;
        } else if self
            .map_hidden_since
            .get_or_insert_with(Instant::now)
            .elapsed()
            > Duration::from_secs(60)
            && self.map.release()
        {
            mem::trim();
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                let full = ui.max_rect();
                if self.th().layout == theme::Layout::Desktop {
                    toast_area = desktop::show(self, ui, full, maximized, now);
                    if !maximized {
                        resize_handles(ui, full);
                    }
                    return;
                }
                let client = window_chrome(self, ui, full, maximized);

                let tb = Rect::from_min_size(client.min, Vec2::new(client.width(), 40.0));
                let status_h = if self.th().ticker && self.data.is_some() {
                    30.0
                } else {
                    24.0
                };
                let sb = Rect::from_min_max(
                    Pos2::new(client.left(), client.bottom() - status_h),
                    client.max,
                );
                let body = Rect::from_min_max(
                    Pos2::new(client.left(), tb.bottom()),
                    Pos2::new(client.right(), sb.top()),
                );
                toast_area = body;

                let pane_w = if body.width() > 820.0 { 250.0 } else { 0.0 };
                if pane_w > 0.0 {
                    let pane = Rect::from_min_size(body.min, Vec2::new(pane_w, body.height()));
                    let clock12 = self.clock12();
                    views::task_pane(ui, pane, self.th(), self.data.as_ref(), clock12);
                }
                let mut main = Rect::from_min_max(
                    Pos2::new(body.left() + pane_w + 10.0, body.top() + 10.0),
                    body.max - Vec2::new(10.0, 8.0),
                );
                if let theme::Layout::Scene(kind) = self.th().layout {
                    // Animated holiday scene above the views.
                    let bh = (main.height() * 0.34).clamp(110.0, 230.0);
                    let banner = Rect::from_min_size(main.min, Vec2::new(main.width(), bh));
                    let t = self.start.elapsed().as_secs_f32();
                    let frame = self.th().frame;
                    scene::show(
                        ui,
                        banner,
                        kind,
                        self.data.as_ref(),
                        t,
                        self.clock12(),
                        frame,
                    );
                    main.min.y = banner.bottom() + 8.0;
                    // Ambient animation: ~20 fps focused, ~10 fps in the
                    // background, nothing while minimised.
                    let (focused, minimized) = ui.ctx().input(|i| {
                        (
                            i.viewport().focused.unwrap_or(true),
                            i.viewport().minimized.unwrap_or(false),
                        )
                    });
                    if !minimized {
                        let ms = if focused { 50 } else { 100 };
                        ui.ctx().request_repaint_after(Duration::from_millis(ms));
                    }
                }
                tab_area(self, ui, main, now);
                status_bar(self, ui, sb, now);
                // Toolbar last so its popups and balloon sit above the content.
                toolbar(self, ui, tb);
                if !maximized {
                    resize_handles(ui, full);
                }
            });

        let th = self.th_rc();

        // Settings dialog
        if self.dialog.open {
            let cur = self.current_fav();
            let actions = self.dialog.show(ctx, &th, &self.themes, cur.as_ref());
            for a in actions {
                self.handle_dialog(ctx, a, now);
            }
        }

        // Built-in notification pop-ups, above everything else.
        match self.toasts.show(
            ctx,
            &th,
            toast_area,
            now,
            self.dialog.open || th.mac.is_some_and(|m| m != Mac::Platinum),
            self.dialog.open,
        ) {
            Some(notify::ToastClick::OpenAlerts) => {
                self.tab = Tab::Alerts;
                self.dialog.open = false;
            }
            Some(notify::ToastClick::OpenEvent(id)) => {
                self.tab = Tab::Events;
                if !id.is_empty() {
                    self.events.select(id);
                }
                self.dialog.open = false;
            }
            None => {}
        }

        let blocked = self.dialog.open || self.places_menu || self.theme_menu;
        glossary::show(ctx, &th, self.settings.tooltips, blocked);

        if self.loading_since.is_some()
            || (self.th().ticker && self.data.is_some())
            || self.toasts.is_active()
        {
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
    }
}

impl App {
    fn handle_dialog(&mut self, ctx: &egui::Context, a: Action, now: f64) {
        match a {
            Action::Ok | Action::Apply => {
                let units_changed = self.dialog.draft.units != self.settings.units;
                self.settings = self.dialog.draft.clone();
                self.cfg.favorites = self.dialog.favorites.clone();
                self.cfg.set_home(self.dialog.home.as_ref());
                if self.dialog.theme != self.theme {
                    self.set_theme(self.dialog.theme);
                }
                self.settings.store(&mut self.cfg);
                self.save_cfg();
                if units_changed && self.data.is_some() {
                    self.refresh(ctx);
                }
                if matches!(a, Action::Ok) {
                    self.dialog.open = false;
                }
            }
            Action::Cancel => self.dialog.open = false,
            Action::TestNotification => {
                let s = self.dialog.draft.clone();
                let style = self.themes[self.dialog.theme].style;
                let note = Note {
                    title: "Test notification".into(),
                    body: "This is how weather notifications will look and sound.".into(),
                    severe: false,
                    is_alert: false,
                    event: None,
                };
                if s.delivery == settings::Delivery::Off {
                    self.say("Notifications are turned off".into());
                }
                self.deliver(note, &s, style, now);
            }
            Action::TestSound(kind) => {
                let d = &self.dialog.draft;
                let custom = match kind {
                    SoundKind::Alert if d.alert_custom => Some(d.alert_path.clone()),
                    SoundKind::Info if d.info_custom => Some(d.info_path.clone()),
                    _ => None,
                };
                notify::play(kind, self.themes[self.dialog.theme].style, custom, d.volume);
            }
            Action::Browse(kind) => {
                let picked = rfd::FileDialog::new()
                    .set_title("Choose a notification sound")
                    .add_filter("Audio files", &["wav", "mp3", "ogg", "oga", "flac"])
                    .pick_file();
                if let Some(path) = picked {
                    let d = &mut self.dialog.draft;
                    let s = path.display().to_string();
                    match kind {
                        SoundKind::Alert => {
                            d.alert_path = s;
                            d.alert_custom = true;
                        }
                        SoundKind::Info => {
                            d.info_path = s;
                            d.info_custom = true;
                        }
                    }
                }
            }
            Action::AddCurrentFavorite => {
                if let Some(c) = self.current_fav() {
                    if !self
                        .dialog
                        .favorites
                        .iter()
                        .any(|f| settings::same_place(f, &c))
                    {
                        self.dialog.favorites.push(c);
                    }
                }
            }
            Action::SetCurrentHome => self.dialog.home = self.current_fav(),
        }
    }
}

fn main() -> eframe::Result {
    mem::tune();
    let mut initial = None;
    let mut theme = None;
    let mut mac = cfg!(target_os = "macos");
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--theme" => theme = args.next(),
            // Preview the macOS theme set on other platforms.
            "--mac-themes" => mac = true,
            "--export-sounds" => {
                let dir = args.next().unwrap_or_else(|| "weather-sounds".into());
                match notify::export_sounds(std::path::Path::new(&dir)) {
                    Ok(files) => files.iter().for_each(|f| println!("{}", f.display())),
                    Err(e) => eprintln!("weather-gui: {e}"),
                }
                return Ok(());
            }
            "-h" | "--help" => {
                println!("weather-gui [LOCATION] [--theme ID] [--mac-themes] [--export-sounds DIR]\n\nThemes:");
                for t in theme::for_platform(mac) {
                    println!("  {:<14} {}", t.id, t.name);
                }
                return Ok(());
            }
            _ => {
                let q: &mut String = initial.get_or_insert_with(String::new);
                if !q.is_empty() {
                    q.push(' ');
                }
                q.push_str(&a);
            }
        }
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Weather")
            .with_inner_size([1060.0, 720.0])
            .with_min_inner_size([760.0, 600.0])
            .with_decorations(false)
            .with_transparent(true)
            .with_icon(Arc::new(egui::IconData {
                rgba: include_bytes!("../../assets/icon-64.rgba").to_vec(),
                width: 64,
                height: 64,
            })),
        ..Default::default()
    };
    eframe::run_native(
        "Weather",
        options,
        Box::new(move |cc| Ok(Box::new(App::new(cc, initial, theme, mac)))),
    )
}
