//! Persistent GUI settings and the themed Settings dialog.

use crate::draw::{self, text, Btn, Caption, DropRow, Icon};
use crate::notify::{self, SoundKind};
use crate::preview;
use crate::scene::LightsHold;
use crate::theme::{hex, mix, rgba, Scene, Style, Theme};
use crate::updates::{self, UpdateMode};
use eframe::egui::{
    self, Align2, Color32, Id, Key, Order, Pos2, Rect, ScrollArea, Sense, Stroke, Ui, UiBuilder,
    Vec2,
};
use weather::api::Source;
use weather::config::{Config, Favorite};
use weather::units::{self, Units};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Delivery {
    BuiltIn,
    System,
    Both,
    Off,
}

impl Delivery {
    fn id(self) -> &'static str {
        match self {
            Delivery::BuiltIn => "builtin",
            Delivery::System => "system",
            Delivery::Both => "both",
            Delivery::Off => "off",
        }
    }
    fn parse(s: &str) -> Delivery {
        match s {
            "builtin" => Delivery::BuiltIn,
            "system" => Delivery::System,
            "off" => Delivery::Off,
            _ => Delivery::Both,
        }
    }
    pub fn builtin(self) -> bool {
        matches!(self, Delivery::BuiltIn | Delivery::Both)
    }
    pub fn system(self) -> bool {
        matches!(self, Delivery::System | Delivery::Both)
    }
}

/// What to show when the app starts.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Startup {
    Home,
    /// The place that was open when the app was last used.
    Last,
    Nothing,
}

/// Config key holding the last open place (only while `Startup::Last` is chosen).
pub const LAST_PLACE: &str = "gui.last_place";

impl Startup {
    pub const ALL: [Startup; 3] = [Startup::Home, Startup::Last, Startup::Nothing];
    pub fn id(self) -> &'static str {
        match self {
            Startup::Home => "home",
            Startup::Last => "last",
            Startup::Nothing => "none",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Startup::Home => "Home location",
            Startup::Last => "Last open location",
            Startup::Nothing => "No location",
        }
    }
    pub fn parse(s: &str) -> Startup {
        match s {
            "last" => Startup::Last,
            "none" => Startup::Nothing,
            _ => Startup::Home,
        }
    }
}

/// Light or dark appearance for the System (native) theme.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Appearance {
    /// Follow the operating system.
    Auto,
    Light,
    Dark,
}

impl Appearance {
    pub const ALL: [Appearance; 3] = [Appearance::Auto, Appearance::Light, Appearance::Dark];
    pub fn id(self) -> &'static str {
        match self {
            Appearance::Auto => "auto",
            Appearance::Light => "light",
            Appearance::Dark => "dark",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Appearance::Auto => "Match system",
            Appearance::Light => "Light",
            Appearance::Dark => "Dark",
        }
    }
    pub fn parse(s: &str) -> Appearance {
        match s {
            "light" => Appearance::Light,
            "dark" => Appearance::Dark,
            _ => Appearance::Auto,
        }
    }
}

/// Holiday scene choices for the System theme.
pub const SCENES: [(Option<Scene>, &str, &str); 4] = [
    (None, "off", "Off"),
    (Some(Scene::FrontYard), "front-yard", "Front Yard"),
    (Some(Scene::LivingRoom), "living-room", "Living Room"),
    (Some(Scene::Fireside), "fireside", "Fireside"),
];

/// Minutes between automatic refreshes.
pub const REFRESH: [(u32, &str); 6] = [
    (0, "Off"),
    (5, "Every 5 minutes"),
    (10, "Every 10 minutes"),
    (15, "Every 15 minutes"),
    (30, "Every 30 minutes"),
    (60, "Every hour"),
];

/// Pages of the settings dialog that other parts of the app open directly.
pub const TAB_GENERAL: usize = 0;
pub const TAB_APPEARANCE: usize = 1;
pub const TAB_LOCATIONS: usize = 2;
pub const TAB_UPDATES: usize = 6;

/// Position in the quick unit list: automatic, imperial, metric, own mix.
pub fn quick_units(u: Option<Units>) -> usize {
    match u {
        None => 0,
        Some(Units::IMPERIAL) => 1,
        Some(Units::METRIC) => 2,
        Some(_) => 3,
    }
}

/// Entries of the quick unit list; "own mix" is there only while it applies.
pub fn quick_unit_labels(u: Option<Units>, auto: Units) -> Vec<String> {
    let now = if auto == Units::IMPERIAL {
        "imperial"
    } else {
        "metric"
    };
    let mut v = vec![
        format!("By country (now {now})"),
        "Imperial".into(),
        "Metric".into(),
    ];
    if quick_units(u) == 3 {
        v.push("Your own mix".into());
    }
    v
}

#[derive(Clone, PartialEq, Debug)]
pub struct Settings {
    /// None = automatic by country.
    pub units: Option<Units>,
    /// Where forecasts for US places come from.
    pub us_source: Source,
    /// None = automatic, Some(true) = 12-hour.
    pub clock12: Option<bool>,
    /// Minutes between automatic refreshes; 0 disables.
    pub refresh_mins: u32,
    pub startup: Startup,
    pub tooltips: bool,
    pub notify_alerts: bool,
    pub notify_rain: bool,
    pub rain_threshold: u32,
    pub rain_hours: u32,
    pub notify_freeze: bool,
    pub notify_uv: bool,
    pub delivery: Delivery,
    pub sound: bool,
    pub volume: f32,
    pub alert_custom: bool,
    pub alert_path: String,
    pub info_custom: bool,
    pub info_path: String,
    /// EONET categories the user has hidden (all shown by default).
    pub events_hidden: Vec<String>,
    /// Natural Events tab: only show events near the current location.
    pub events_near: bool,
    pub events_radius_km: u32,
    pub events_notify: bool,
    pub events_notify_km: u32,
    /// Minutes between natural-event refreshes.
    pub events_refresh_mins: u32,
    /// Map layers.
    pub map_events: bool,
    /// Radar overlay opacity, 10..=100 percent.
    pub radar_opacity: u32,
    /// System theme: light / dark.
    pub appearance: Appearance,
    /// System theme: animated holiday scene (shown only in season).
    pub holiday_scene: Option<Scene>,
    /// The front yard's light switch, while it overrides the schedule.
    pub yard_lights: Option<LightsHold>,
    /// New releases from GitHub.
    pub updates: UpdateMode,
}

impl Settings {
    /// The holiday scene to show now (None outside November to January).
    pub fn active_scene(&self) -> Option<Scene> {
        self.holiday_scene
            .filter(|_| crate::app_core::holiday_season())
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            units: None,
            us_source: Source::default(),
            clock12: None,
            refresh_mins: 15,
            startup: Startup::Home,
            tooltips: true,
            notify_alerts: true,
            notify_rain: true,
            rain_threshold: 60,
            rain_hours: 2,
            notify_freeze: true,
            notify_uv: false,
            delivery: Delivery::Both,
            sound: true,
            volume: 0.7,
            alert_custom: false,
            alert_path: String::new(),
            info_custom: false,
            info_path: String::new(),
            events_hidden: Vec::new(),
            events_near: false,
            events_radius_km: 800,
            events_notify: false,
            events_notify_km: 160,
            events_refresh_mins: 30,
            map_events: true,
            radar_opacity: 84,
            appearance: Appearance::Auto,
            holiday_scene: None,
            yard_lights: None,
            updates: UpdateMode::Auto,
        }
    }
}

impl Settings {
    pub fn load(cfg: &Config) -> Settings {
        let d = Settings::default();
        let get = |k: &str| cfg.extra.get(&format!("gui.{k}")).map(String::as_str);
        let flag = |k: &str, def: bool| get(k).map(|v| v == "true").unwrap_or(def);
        let num = |k: &str, def: u32| get(k).and_then(|v| v.parse().ok()).unwrap_or(def);
        Settings {
            units: Units::from_config(cfg),
            us_source: cfg
                .us_source
                .as_deref()
                .and_then(Source::parse)
                .unwrap_or_default(),
            clock12: cfg.clock.as_deref().map(|c| c == "12"),
            refresh_mins: num("refresh_mins", d.refresh_mins),
            // Up to 0.11.0 this was a yes/no setting, `open_home`.
            startup: match get("startup") {
                Some(v) => Startup::parse(v),
                None if !flag("open_home", true) => Startup::Nothing,
                None => d.startup,
            },
            tooltips: flag("tooltips", d.tooltips),
            notify_alerts: flag("notify_alerts", d.notify_alerts),
            notify_rain: flag("notify_rain", d.notify_rain),
            rain_threshold: num("rain_threshold", d.rain_threshold),
            rain_hours: num("rain_hours", d.rain_hours),
            notify_freeze: flag("notify_freeze", d.notify_freeze),
            notify_uv: flag("notify_uv", d.notify_uv),
            delivery: get("delivery").map(Delivery::parse).unwrap_or(d.delivery),
            sound: flag("sound", d.sound),
            volume: get("volume")
                .and_then(|v| v.parse::<f32>().ok())
                .map(|v| (v / 100.0).clamp(0.0, 1.0))
                .unwrap_or(d.volume),
            alert_custom: flag("alert_custom", false),
            alert_path: get("alert_path").unwrap_or("").to_string(),
            info_custom: flag("info_custom", false),
            info_path: get("info_path").unwrap_or("").to_string(),
            events_hidden: get("events_hidden")
                .map(|v| {
                    v.split(',')
                        .map(str::trim)
                        .filter(|c| !c.is_empty())
                        .map(String::from)
                        .collect()
                })
                .unwrap_or_default(),
            events_near: flag("events_near", d.events_near),
            events_radius_km: num("events_radius_km", d.events_radius_km).max(50),
            events_notify: flag("events_notify", d.events_notify),
            events_notify_km: num("events_notify_km", d.events_notify_km).max(10),
            events_refresh_mins: num("events_refresh_mins", d.events_refresh_mins).max(5),
            map_events: flag("map_events", d.map_events),
            radar_opacity: num("radar_opacity", d.radar_opacity).clamp(10, 100),
            appearance: get("appearance")
                .map(Appearance::parse)
                .unwrap_or(d.appearance),
            holiday_scene: get("holiday_scene")
                .and_then(|v| SCENES.iter().find(|s| s.1 == v))
                .and_then(|s| s.0),
            yard_lights: get("yard_lights").and_then(LightsHold::parse),
            updates: get("updates").map(UpdateMode::parse).unwrap_or(d.updates),
        }
    }

    pub fn store(&self, cfg: &mut Config) {
        Units::store(self.units, cfg);
        // The default is not written, so it stays out of untouched files.
        cfg.us_source =
            (self.us_source != Source::default()).then(|| self.us_source.key().to_string());
        cfg.clock = self
            .clock12
            .map(|c| if c { "12".into() } else { "24".into() });
        cfg.extra.remove("gui.open_home");
        cfg.extra.remove("gui.yard_lights");
        let mut put = |k: &str, v: String| {
            cfg.extra.insert(format!("gui.{k}"), v);
        };
        put("refresh_mins", self.refresh_mins.to_string());
        put("startup", self.startup.id().to_string());
        put("tooltips", self.tooltips.to_string());
        put("notify_alerts", self.notify_alerts.to_string());
        put("notify_rain", self.notify_rain.to_string());
        put("rain_threshold", self.rain_threshold.to_string());
        put("rain_hours", self.rain_hours.to_string());
        put("notify_freeze", self.notify_freeze.to_string());
        put("notify_uv", self.notify_uv.to_string());
        put("delivery", self.delivery.id().to_string());
        put("sound", self.sound.to_string());
        put("volume", format!("{:.0}", self.volume * 100.0));
        put("alert_custom", self.alert_custom.to_string());
        put("alert_path", self.alert_path.clone());
        put("info_custom", self.info_custom.to_string());
        put("info_path", self.info_path.clone());
        put("events_hidden", self.events_hidden.join(","));
        put("events_near", self.events_near.to_string());
        put("events_radius_km", self.events_radius_km.to_string());
        put("events_notify", self.events_notify.to_string());
        put("events_notify_km", self.events_notify_km.to_string());
        put("events_refresh_mins", self.events_refresh_mins.to_string());
        put("map_events", self.map_events.to_string());
        put("radar_opacity", self.radar_opacity.to_string());
        put("appearance", self.appearance.id().to_string());
        put(
            "holiday_scene",
            SCENES
                .iter()
                .find(|s| s.0 == self.holiday_scene)
                .map(|s| s.1)
                .unwrap_or("off")
                .to_string(),
        );
        if let Some(h) = self.yard_lights {
            put("yard_lights", h.encode());
        }
        put("updates", self.updates.id().to_string());
    }

    /// The place to open when the app starts, if any.
    pub fn startup_place(&self, cfg: &Config) -> Option<Favorite> {
        match self.startup {
            Startup::Home => cfg.home(),
            // Nothing remembered yet: home is the better guess.
            Startup::Last => cfg
                .extra
                .get(LAST_PLACE)
                .and_then(|v| Favorite::decode(v))
                .or_else(|| cfg.home()),
            Startup::Nothing => None,
        }
    }

    pub fn event_shown(&self, category: &str) -> bool {
        !self.events_hidden.iter().any(|c| c == category)
    }

    pub fn set_event_shown(&mut self, category: &str, on: bool) {
        self.events_hidden.retain(|c| c != category);
        if !on {
            self.events_hidden.push(category.to_string());
        }
    }
}

// ------------------------------------------------------------------ dialog

pub enum Action {
    Ok,
    Apply,
    Cancel,
    TestNotification,
    TestSound(SoundKind),
    Browse(SoundKind),
    AddCurrentFavorite,
    SetCurrentHome,
    CheckUpdates,
    InstallUpdate,
    RestartForUpdate,
    OpenUrl(String),
}

pub struct Dialog {
    pub open: bool,
    tab: usize,
    pub draft: Settings,
    pub theme: usize,
    pub favorites: Vec<Favorite>,
    pub home: Option<Favorite>,
    /// Mac window chrome and "Preferences" wording.
    pub mac_platform: bool,
    /// Update status, refreshed by the app before each `show`.
    pub updates: Option<updates::View>,
}

impl Dialog {
    pub fn new(mac_platform: bool) -> Self {
        Dialog {
            open: false,
            tab: 0,
            draft: Settings::default(),
            theme: 0,
            favorites: Vec::new(),
            home: None,
            mac_platform,
            updates: None,
        }
    }

    pub fn open_with(&mut self, s: &Settings, theme: usize, cfg: &Config, tab: usize) {
        self.open = true;
        self.tab = tab;
        self.draft = s.clone();
        self.theme = theme;
        self.favorites = cfg.favorites.clone();
        self.home = cfg.home();
    }

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        th: &Theme,
        themes: &[std::rc::Rc<Theme>],
        current: Option<&Favorite>,
    ) -> Vec<Action> {
        let mut actions = Vec::new();
        let screen = ctx.screen_rect();
        egui::Area::new(Id::new("settings-modal"))
            .order(Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                // Swallow clicks outside the dialog and dim the window.
                let (scr, _) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter().rect_filled(scr, 0, rgba(0x000000, 70));
                let size = Vec2::new(
                    690.0_f32.min(scr.width() - 20.0),
                    566.0_f32.min(scr.height() - 20.0),
                );
                let r = Rect::from_center_size(scr.center(), size);
                let (client, close) = if self.mac_platform || th.mac.is_some() {
                    mac_dialog_frame(
                        ui,
                        r,
                        th,
                        if self.mac_platform {
                            "Preferences"
                        } else {
                            "Settings"
                        },
                        Id::new("dlg-close"),
                    )
                } else {
                    dialog_frame(
                        ui,
                        r,
                        th,
                        "Settings",
                        |p, c| draw::draw_icon(p, c, 16.0, Icon::Gear, th.title_mid()),
                        Id::new("dlg-close"),
                    )
                };
                if close {
                    actions.push(Action::Cancel);
                }
                let p = ui.painter().clone();
                let tc = fg(th);

                // Tabs
                let names = [
                    "General",
                    "Appearance",
                    "Locations",
                    "Notifications",
                    "Sounds",
                    "Natural Events",
                    "Updates",
                ];
                let tab_y = client.top() + 10.0;
                // All tabs fit in one row, whatever the font.
                let labels: f32 = names
                    .iter()
                    .map(|n| draw::text_width(&p, n, 12.5, true) + 1.0)
                    .sum();
                let pad = ((client.width() - 24.0 - labels) / names.len() as f32).clamp(8.0, 24.0);
                let page = Rect::from_min_max(
                    Pos2::new(client.left() + 10.0, tab_y + 23.0),
                    Pos2::new(client.right() - 10.0, client.bottom() - 46.0),
                );
                page_bg(&p, page, th);
                let mut x = client.left() + 12.0;
                if th.mac == Some(crate::theme::Mac::BigSur) {
                    // Big Sur segmented control: white selection pill on a grey track.
                    let total: f32 = names
                        .iter()
                        .map(|n| draw::text_width(&p, n, 12.5, true) + pad + 1.0)
                        .sum();
                    p.rect_filled(
                        Rect::from_min_size(
                            Pos2::new(x - 2.0, tab_y - 1.0),
                            Vec2::new(total + 3.0, 25.0),
                        ),
                        draw::cr(8.0),
                        hex(0xE3E3E8),
                    );
                }
                let mut sel = None;
                for (i, n) in names.iter().enumerate() {
                    let w = draw::text_width(&p, n, 12.5, true) + pad;
                    let tr = Rect::from_min_size(Pos2::new(x, tab_y + 1.0), Vec2::new(w, 22.0));
                    if i != self.tab
                        && draw::tab(ui, tr, Id::new(("set-tab", i)), n, false, th).clicked()
                    {
                        self.tab = i;
                    }
                    if i == self.tab {
                        sel = Some((tr, *n));
                    }
                    x += w + 1.0;
                }
                if let Some((tr, n)) = sel {
                    draw::tab(
                        ui,
                        tr.with_max_y(tr.bottom() + 1.5),
                        Id::new(("set-tab-sel", n)),
                        n,
                        true,
                        th,
                    );
                }
                let inner = page.shrink(14.0);
                match self.tab {
                    TAB_GENERAL => self.general(ui, inner, th, current),
                    TAB_APPEARANCE => self.appearance(ui, inner, th, themes, current),
                    TAB_LOCATIONS => self.locations(ui, inner, th, current, &mut actions),
                    3 => self.notifications(ui, inner, th, &mut actions),
                    4 => self.sounds(ui, inner, th, &mut actions),
                    5 => self.natural_events(ui, inner, th),
                    _ => self.updates(ui, inner, th, &mut actions),
                }

                // Bottom buttons
                let by = client.bottom() - 36.0;
                let bw = 78.0;
                let mut bx = client.right() - 12.0 - bw;
                let mut btn = |ui: &mut Ui, label: &str, a: Action, actions: &mut Vec<Action>| {
                    let rr = Rect::from_min_size(Pos2::new(bx, by), Vec2::new(bw, 25.0));
                    if draw::button(ui, rr, Id::new(("set-btn", label)), label, th, Btn::Normal)
                        .clicked()
                    {
                        actions.push(a);
                    }
                    bx -= bw + 8.0;
                };
                btn(ui, "Apply", Action::Apply, &mut actions);
                btn(ui, "Cancel", Action::Cancel, &mut actions);
                btn(ui, "OK", Action::Ok, &mut actions);
                let path = weather::config::path()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default();
                text(
                    &p,
                    Pos2::new(client.left() + 14.0, by + 12.5),
                    Align2::LEFT_CENTER,
                    &draw::fit(
                        &p,
                        &format!("Saved to {path}"),
                        11.0,
                        false,
                        client.width() - 3.0 * (bw + 8.0) - 30.0,
                    ),
                    11.0,
                    mix(tc, th.face, 0.4),
                    false,
                    th.shadow,
                );
            });
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            actions.push(Action::Cancel);
        }
        actions
    }

    /// Units that "Automatic" stands for: by the country of the place shown,
    /// else of the home location.
    fn auto_units(&self, current: Option<&Favorite>) -> Units {
        let place = current.or(self.home.as_ref());
        Units::preset(weather::location::imperial_country(
            place.and_then(|p| p.country_code.as_deref()),
        ))
    }

    fn general(&mut self, ui: &mut Ui, r: Rect, th: &Theme, current: Option<&Favorite>) {
        let p = ui.painter().clone();
        let auto = self.auto_units(current);
        let d = &mut self.draft;
        const ROW: f32 = 30.0;
        // A label with a drop-down list; `x`, `y` is the top left corner.
        let mut pick = |x: f32,
                        y: f32,
                        label: &str,
                        lw: f32,
                        w: f32,
                        id: &str,
                        items: &[&str],
                        sel: &mut usize|
         -> bool {
            text(
                &p,
                Pos2::new(x, y + 11.0),
                Align2::LEFT_CENTER,
                label,
                12.5,
                fg(th),
                false,
                th.shadow,
            );
            let q = Rect::from_min_size(Pos2::new(x + lw, y), Vec2::new(w, 22.0));
            draw::dropdown(ui, q, Id::new(("general", id.to_string())), items, sel, th)
        };

        // ---- units
        let g = group(
            &p,
            Rect::from_min_size(r.min, Vec2::new(r.width(), 4.0 * ROW + 32.0)),
            "Units of measurement",
            th,
        );
        let mut quick = quick_units(d.units);
        let labels = quick_unit_labels(d.units, auto);
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        if pick(
            g.left(),
            g.top(),
            "Quick select:",
            106.0,
            240.0,
            "units",
            &labels,
            &mut quick,
        ) {
            d.units = match quick {
                0 => None,
                1 => Some(Units::IMPERIAL),
                2 => Some(Units::METRIC),
                _ => d.units,
            };
        }
        let half = (g.width() + 14.0) / 2.0;
        let shown = d.units.unwrap_or(auto);
        for (k, kind) in units::KINDS.iter().enumerate() {
            let items: Vec<&str> = kind.choices.iter().map(|c| c.1).collect();
            let mut i = shown.get(k);
            let x = g.left() + (k % 2) as f32 * half;
            let y = g.top() + (1 + k / 2) as f32 * ROW;
            let w = half - 14.0 - 106.0;
            if pick(
                x,
                y,
                &format!("{}:", kind.title),
                106.0,
                w,
                kind.key,
                &items,
                &mut i,
            ) {
                let mut u = shown;
                u.set(k, i);
                d.units = Some(u);
            }
        }

        // ---- time and forecast
        let g2 = group(
            &p,
            Rect::from_min_size(
                Pos2::new(r.left(), r.top() + 4.0 * ROW + 46.0),
                Vec2::new(r.width(), 4.0 * ROW + 32.0),
            ),
            "Time and forecast",
            th,
        );
        let (lw, w) = (190.0, 250.0);
        let clocks = [None, Some(true), Some(false)];
        let mut i = clocks.iter().position(|c| *c == d.clock12).unwrap_or(0);
        if pick(
            g2.left(),
            g2.top(),
            "Clock:",
            lw,
            w,
            "clock",
            &[
                "Automatic (by temperature unit)",
                "12-hour (3:00 PM)",
                "24-hour (15:00)",
            ],
            &mut i,
        ) {
            d.clock12 = clocks[i];
        }
        let sources = [Source::OpenMeteo, Source::Nws];
        let mut i = sources.iter().position(|s| *s == d.us_source).unwrap_or(0);
        let y = g2.top() + ROW;
        crate::glossary::zone(
            Rect::from_min_size(Pos2::new(g2.left(), y), Vec2::new(lw, 22.0)),
            "us_source",
        );
        if pick(
            g2.left(),
            y,
            "US forecasts from:",
            lw,
            w,
            "us-source",
            &sources.map(Source::name),
            &mut i,
        ) {
            d.us_source = sources[i];
        }
        let mut i = REFRESH
            .iter()
            .position(|r| r.0 == d.refresh_mins)
            .unwrap_or(3);
        if pick(
            g2.left(),
            g2.top() + 2.0 * ROW,
            "Refresh the forecast:",
            lw,
            w,
            "refresh",
            &REFRESH.map(|r| r.1),
            &mut i,
        ) {
            d.refresh_mins = REFRESH[i].0;
        }
        let mut i = Startup::ALL
            .iter()
            .position(|s| *s == d.startup)
            .unwrap_or(0);
        if pick(
            g2.left(),
            g2.top() + 3.0 * ROW,
            "When the app starts, open:",
            lw,
            w,
            "startup",
            &Startup::ALL.map(Startup::label),
            &mut i,
        ) {
            d.startup = Startup::ALL[i];
        }
        draw::checkbox(
            ui,
            Pos2::new(r.left(), r.top() + 8.0 * ROW + 92.0),
            Id::new("tooltips"),
            "Explain weather terms when you hover over them (tooltips)",
            &mut self.draft.tooltips,
            th,
        );
    }

    /// Theme list with a live preview. The app itself changes only on Apply
    /// or OK.
    fn appearance(
        &mut self,
        ui: &mut Ui,
        r: Rect,
        th: &Theme,
        themes: &[std::rc::Rc<Theme>],
        current: Option<&Favorite>,
    ) {
        let p = ui.painter().clone();
        let tc = fg(th);
        // Rows of the list: a heading before each group of themes.
        let mut rows = Vec::new();
        let mut index = Vec::new();
        let mut last = "";
        let mut sel = 0;
        for (i, t) in themes.iter().enumerate() {
            if t.group != last {
                last = t.group;
                rows.push(DropRow::Heading(crate::theme::group_label(t.group)));
                index.push(None);
            }
            if i == self.theme {
                sel = rows.len();
            }
            rows.push(DropRow::Swatch(t.name, &t.title));
            index.push(Some(i));
        }
        let lab = text(
            &p,
            r.min + Vec2::new(0.0, 12.0),
            Align2::LEFT_CENTER,
            "Theme:",
            12.5,
            tc,
            false,
            th.shadow,
        );
        let q = Rect::from_min_size(
            Pos2::new(lab.right() + 10.0, r.top()),
            Vec2::new(270.0, 24.0),
        );
        if draw::dropdown_rows(ui, q, Id::new("theme-pick"), &rows, &mut sel, th) {
            if let Some(Some(i)) = index.get(sel) {
                self.theme = *i;
            }
        }
        let Some(t) = themes.get(self.theme) else {
            return;
        };
        let system = t.id == crate::theme::SYSTEM;
        if system {
            text(
                &p,
                Pos2::new(q.right() + 12.0, q.center().y),
                Align2::LEFT_CENTER,
                "The app restarts to apply this.",
                12.0,
                th_accent(th),
                true,
                th.shadow,
            );
        }
        let mut y = q.bottom() + 9.0;
        for line in
            crate::views::wrap_lines(&p, crate::theme::describe(t.id), 12.0, false, r.width(), 2)
        {
            text(
                &p,
                Pos2::new(r.left(), y),
                Align2::LEFT_TOP,
                &line,
                12.0,
                tc,
                false,
                th.shadow,
            );
            y += 16.0;
        }
        let strip_h = 68.0;
        let top = q.bottom() + 9.0 + 2.0 * 16.0 + 8.0;
        let strip = Rect::from_min_max(Pos2::new(r.left(), r.bottom() - strip_h), r.max);
        let win = Rect::from_min_max(
            Pos2::new(r.left(), top),
            Pos2::new(r.right(), strip.top() - 27.0),
        );
        let shown = if system {
            let dark = match self.draft.appearance {
                Appearance::Dark => true,
                Appearance::Light => false,
                Appearance::Auto => ui.ctx().system_theme() == Some(egui::Theme::Dark),
            };
            std::rc::Rc::new(crate::theme::system(dark, hex(0x2F7CF6)))
        } else {
            t.clone()
        };
        let units = self.draft.units.unwrap_or(self.auto_units(current));
        let opts = preview::Options {
            mac: self.mac_platform,
            units,
            clock12: self.draft.clock12.unwrap_or(units.fahrenheit()),
        };
        preview::window(ui, win, &shown, &opts);
        text(
            &p,
            Pos2::new(r.left(), strip.top() - 11.0),
            Align2::LEFT_CENTER,
            "Weather icons in this theme:",
            12.0,
            tc,
            false,
            th.shadow,
        );
        preview::icon_strip(ui, strip, &shown);
    }

    fn locations(
        &mut self,
        ui: &mut Ui,
        r: Rect,
        th: &Theme,
        current: Option<&Favorite>,
        actions: &mut Vec<Action>,
    ) {
        let p = ui.painter().clone();
        let tc = fg(th);
        let g1 = group(
            &p,
            Rect::from_min_size(r.min, Vec2::new(r.width(), 86.0)),
            "Home location",
            th,
        );
        draw::draw_icon(&p, g1.min + Vec2::new(10.0, 10.0), 18.0, Icon::Home, tc);
        let home = self
            .home
            .as_ref()
            .map(|h| h.name.clone())
            .unwrap_or_else(|| "No home location set".into());
        text(
            &p,
            g1.min + Vec2::new(26.0, 10.0),
            Align2::LEFT_CENTER,
            &draw::fit(&p, &home, 13.0, true, g1.width() - 30.0),
            13.0,
            tc,
            true,
            th.shadow,
        );
        let by = g1.top() + 28.0;
        let cur_name = current.map(|c| c.name.split(',').next().unwrap_or("").trim().to_string());
        let set_label = match &cur_name {
            Some(n) => format!("Make {n} my home"),
            None => "Make this place my home".into(),
        };
        let sw = draw::text_width(&p, &set_label, 12.5, false) + 30.0;
        if draw::icon_button(
            ui,
            Rect::from_min_size(Pos2::new(g1.left(), by), Vec2::new(sw + 20.0, 25.0)),
            Id::new("loc-sethome"),
            &set_label,
            Icon::Home,
            th,
        )
        .clicked()
            && current.is_some()
        {
            actions.push(Action::SetCurrentHome);
        }
        if self.home.is_some()
            && draw::button(
                ui,
                Rect::from_min_size(Pos2::new(g1.left() + sw + 30.0, by), Vec2::new(96.0, 25.0)),
                Id::new("loc-clearhome"),
                "Clear home",
                th,
                Btn::Normal,
            )
            .clicked()
        {
            self.home = None;
        }

        let g2r = Rect::from_min_max(Pos2::new(r.left(), g1.bottom() + 20.0), r.max);
        let g2 = group(&p, g2r, "Favorite locations", th);
        let add_label = match &cur_name {
            Some(n) => format!("Add {n} to favorites"),
            None => "Add this place to favorites".into(),
        };
        let aw = draw::text_width(&p, &add_label, 12.5, false) + 50.0;
        let already = current
            .map(|c| self.favorites.iter().any(|f| same_place(f, c)))
            .unwrap_or(true);
        if draw::icon_button(
            ui,
            Rect::from_min_size(g2.min, Vec2::new(aw, 25.0)),
            Id::new("loc-addfav"),
            &add_label,
            Icon::Star(true),
            th,
        )
        .clicked()
            && !already
        {
            actions.push(Action::AddCurrentFavorite);
        }
        if already && current.is_some() {
            text(
                &p,
                Pos2::new(g2.left() + aw + 10.0, g2.top() + 12.5),
                Align2::LEFT_CENTER,
                "(already a favorite)",
                11.5,
                mix(tc, th.face, 0.4),
                false,
                th.shadow,
            );
        }
        let list = Rect::from_min_max(Pos2::new(g2.left(), g2.top() + 34.0), g2.max);
        match th.style {
            Style::Classic => {
                p.rect_filled(list, 0, Color32::WHITE);
                draw::bevel(&p, list, false, th);
            }
            Style::Xp | Style::Aero => {
                p.rect_filled(list, 0, Color32::WHITE);
                p.rect_stroke(
                    list,
                    0,
                    Stroke::new(1.0_f32, hex(0x7F9DB9)),
                    egui::StrokeKind::Inside,
                );
            }
            Style::Broadcast => {
                p.rect_filled(list, draw::cr(5.0), rgba(0x000000, 60));
                p.rect_stroke(
                    list,
                    draw::cr(5.0),
                    Stroke::new(1.0_f32, th.page_border),
                    egui::StrokeKind::Inside,
                );
            }
        }
        if self.favorites.is_empty() {
            text(
                &p,
                list.center(),
                Align2::CENTER_CENTER,
                "No favorites yet. Use the star button in the toolbar or the button above.",
                12.0,
                mix(lt(th), th.face, 0.3),
                false,
                th.shadow,
            );
            return;
        }
        let mut op: Option<(usize, i32)> = None; // (index, -1 up / 1 down / 0 remove / 2 home)
        let lt = lt(th);
        ui.scope_builder(UiBuilder::new().max_rect(list.shrink(2.0)), |ui| {
            ScrollArea::vertical()
                .id_salt("fav-list")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    let w = ui.available_width();
                    for (i, f) in self.favorites.iter().enumerate() {
                        let (row, resp) =
                            ui.allocate_exact_size(Vec2::new(w, 30.0), Sense::hover());
                        let p = ui.painter();
                        if resp.hovered() {
                            p.rect_filled(
                                row,
                                0,
                                if th.style == Style::Broadcast {
                                    rgba(0xFFFFFF, 30)
                                } else {
                                    hex(0xE8EEF9)
                                },
                            );
                        } else if i % 2 == 1 && th.style != Style::Broadcast {
                            p.rect_filled(row, 0, hex(0xF6F7FB));
                        }
                        draw::star(p, Pos2::new(row.left() + 14.0, row.center().y), 7.0, true);
                        let bx_w = [62.0, 26.0, 26.0, 66.0];
                        let total: f32 = bx_w.iter().sum::<f32>() + 4.0 * 4.0;
                        let name_w = row.width() - total - 40.0;
                        text(
                            p,
                            Pos2::new(row.left() + 28.0, row.center().y),
                            Align2::LEFT_CENTER,
                            &draw::fit(p, &f.name, 12.5, false, name_w),
                            12.5,
                            lt,
                            false,
                            th.shadow,
                        );
                        let mut bx = row.right() - total;
                        for (k, (label, code)) in [("Home", 2), ("▲", -1), ("▼", 1), ("Remove", 0)]
                            .iter()
                            .enumerate()
                        {
                            let br = Rect::from_min_size(
                                Pos2::new(bx, row.top() + 4.0),
                                Vec2::new(bx_w[k], 22.0),
                            );
                            if draw::button(
                                ui,
                                br,
                                Id::new(("fav-btn", i, k)),
                                label,
                                th,
                                Btn::Normal,
                            )
                            .clicked()
                            {
                                op = Some((i, *code));
                            }
                            bx += bx_w[k] + 4.0;
                        }
                    }
                });
        });
        if let Some((i, code)) = op {
            match code {
                -1 if i > 0 => self.favorites.swap(i, i - 1),
                1 if i + 1 < self.favorites.len() => self.favorites.swap(i, i + 1),
                0 => {
                    self.favorites.remove(i);
                }
                2 => self.home = Some(self.favorites[i].clone()),
                _ => {}
            }
        }
    }

    fn notifications(&mut self, ui: &mut Ui, r: Rect, th: &Theme, actions: &mut Vec<Action>) {
        let p = ui.painter().clone();
        let d = &mut self.draft;
        let g1 = group(
            &p,
            Rect::from_min_size(r.min, Vec2::new(r.width(), 168.0)),
            "Notify me about",
            th,
        );
        let mut y = g1.top();
        draw::checkbox(
            ui,
            Pos2::new(g1.left(), y),
            Id::new("n-alerts"),
            "New weather alerts (watches, warnings, advisories; US locations)",
            &mut d.notify_alerts,
            th,
        );
        y += 24.0;
        draw::checkbox(
            ui,
            Pos2::new(g1.left(), y),
            Id::new("n-rain"),
            "Rain or snow starting soon",
            &mut d.notify_rain,
            th,
        );
        y += 21.0;
        let ind = g1.left() + 22.0;
        let lab = text(
            &p,
            Pos2::new(ind, y + 9.0),
            Align2::LEFT_CENTER,
            "Chance at least",
            12.0,
            fg(th),
            false,
            th.shadow,
        );
        let mut x = lab.right() + 10.0;
        for (i, v) in [40u32, 60, 80].iter().enumerate() {
            if draw::radio(
                ui,
                Pos2::new(x, y),
                Id::new(("thr", i)),
                &format!("{v}%"),
                d.rain_threshold == *v,
                th,
            ) {
                d.rain_threshold = *v;
            }
            x += 60.0;
        }
        let lab = text(
            &p,
            Pos2::new(x + 14.0, y + 9.0),
            Align2::LEFT_CENTER,
            "within",
            12.0,
            fg(th),
            false,
            th.shadow,
        );
        let mut x = lab.right() + 10.0;
        for (i, v) in [1u32, 2, 3].iter().enumerate() {
            let label = if *v == 1 {
                "1 hour".to_string()
            } else {
                format!("{v} hours")
            };
            if draw::radio(
                ui,
                Pos2::new(x, y),
                Id::new(("lead", i)),
                &label,
                d.rain_hours == *v,
                th,
            ) {
                d.rain_hours = *v;
            }
            x += draw::text_width(&p, &label, 12.5, false) + 34.0;
        }
        y += 26.0;
        draw::checkbox(
            ui,
            Pos2::new(g1.left(), y),
            Id::new("n-freeze"),
            "Freezing temperatures expected in the next 12 hours",
            &mut d.notify_freeze,
            th,
        );
        y += 24.0;
        draw::checkbox(
            ui,
            Pos2::new(g1.left(), y),
            Id::new("n-uv"),
            "Very high UV index (8 or more) today",
            &mut d.notify_uv,
            th,
        );
        text(
            &p,
            Pos2::new(g1.left(), y + 26.0),
            Align2::LEFT_TOP,
            "Checked each time the forecast refreshes, for the location you are viewing.",
            11.5,
            mix(fg(th), th.face, 0.35),
            false,
            th.shadow,
        );

        let g2 = group(
            &p,
            Rect::from_min_size(
                Pos2::new(r.left(), g1.bottom() + 22.0),
                Vec2::new(r.width(), 120.0),
            ),
            "Show notifications as",
            th,
        );
        let opts = [
            (Delivery::BuiltIn, "Pop-ups inside this window"),
            (
                Delivery::System,
                "System notifications (also appear when the window is minimised)",
            ),
            (Delivery::Both, "Both"),
            (Delivery::Off, "Don't show notifications"),
        ];
        for (i, (v, label)) in opts.iter().enumerate() {
            if draw::radio(
                ui,
                g2.min + Vec2::new(0.0, i as f32 * 21.0),
                Id::new(("deliv", i)),
                label,
                d.delivery == *v,
                th,
            ) {
                d.delivery = *v;
            }
        }
        let note = notify::native_description();
        text(
            &p,
            Pos2::new(r.left(), g2.bottom() + 20.0),
            Align2::LEFT_TOP,
            &draw::fit(&p, note, 11.5, false, r.width()),
            11.5,
            mix(fg(th), th.face, 0.35),
            false,
            th.shadow,
        );
        if draw::button(
            ui,
            Rect::from_min_size(
                Pos2::new(r.left(), r.bottom() - 26.0),
                Vec2::new(170.0, 25.0),
            ),
            Id::new("test-note"),
            "Send test notification",
            th,
            Btn::Normal,
        )
        .clicked()
        {
            actions.push(Action::TestNotification);
        }
    }

    fn updates(&mut self, ui: &mut Ui, r: Rect, th: &Theme, actions: &mut Vec<Action>) {
        let p = ui.painter().clone();
        let tc = fg(th);
        let g = group(
            &p,
            Rect::from_min_size(r.min, Vec2::new(r.width(), 92.0)),
            "When a new version is released",
            th,
        );
        for (i, (m, label)) in [
            (UpdateMode::Auto, "Download and install it automatically"),
            (
                UpdateMode::Notify,
                "Tell me, and I will install it from here",
            ),
            (UpdateMode::Off, "Don't check for updates"),
        ]
        .into_iter()
        .enumerate()
        {
            if draw::radio(
                ui,
                g.min + Vec2::new(0.0, i as f32 * 21.0),
                Id::new(("upd-mode", i)),
                label,
                self.draft.updates == m,
                th,
            ) {
                self.draft.updates = m;
            }
        }
        let g2 = group(
            &p,
            Rect::from_min_size(r.min + Vec2::new(0.0, 104.0), Vec2::new(r.width(), 120.0)),
            "Status",
            th,
        );
        let font = egui::FontId::proportional(12.5);
        if let Some(v) = &self.updates {
            let gal = p.layout(v.status.clone(), font.clone(), tc, g2.width());
            p.galley(g2.min, gal, tc);
            let mut buttons: Vec<(&str, Action)> = Vec::new();
            if v.can_check {
                buttons.push(("Check now", Action::CheckUpdates));
            }
            if v.can_install {
                buttons.push(("Install now", Action::InstallUpdate));
            }
            if v.can_restart {
                buttons.push(("Restart now", Action::RestartForUpdate));
            }
            if let Some(u) = &v.notes {
                buttons.push(("Release notes", Action::OpenUrl(u.clone())));
            }
            let mut x = g2.left();
            let by = g2.bottom() - 26.0;
            for (label, a) in buttons {
                let w = draw::text_width(&p, label, 12.5, false) + 30.0;
                let br = Rect::from_min_size(Pos2::new(x, by), Vec2::new(w, 25.0));
                if draw::button(ui, br, Id::new(("upd-btn", label)), label, th, Btn::Normal)
                    .clicked()
                {
                    actions.push(a);
                }
                x += w + 8.0;
            }
        }
        let note = format!(
            "Updates come from the project's releases on GitHub (github.com/{}). Each download \
             is checked against the SHA-256 checksum GitHub publishes for it before anything \
             is replaced. A new version takes effect the next time Weather starts.",
            weather::update::REPO
        );
        let gal = p.layout(note, font, mix(tc, th.face, 0.35), r.width());
        p.galley(Pos2::new(r.left(), g2.bottom() + 22.0), gal, tc);
    }

    fn natural_events(&mut self, ui: &mut Ui, r: Rect, th: &Theme) {
        let p = ui.painter().clone();
        let d = &mut self.draft;
        let dim = mix(fg(th), th.face, 0.35);
        let cats = &weather::eonet::CATEGORIES;
        let rows = cats.len().div_ceil(3);
        let g1 = group(
            &p,
            Rect::from_min_size(r.min, Vec2::new(r.width(), 34.0 + rows as f32 * 21.0)),
            "Show these kinds of events (list, map and notifications)",
            th,
        );
        let col_w = g1.width() / 3.0;
        for (i, (id, name)) in cats.iter().enumerate() {
            let pos = g1.min + Vec2::new((i / rows) as f32 * col_w, (i % rows) as f32 * 21.0);
            let mut on = d.event_shown(id);
            if draw::checkbox(ui, pos, Id::new(("set-ev-cat", *id)), "", &mut on, th) {
                d.set_event_shown(id, on);
            }
            crate::icons::event_icon(&p, pos + Vec2::new(28.0, 9.0), 16.0, id);
            let lr = text(
                &p,
                pos + Vec2::new(40.0, 9.0),
                Align2::LEFT_CENTER,
                name,
                12.0,
                fg(th),
                false,
                th.shadow,
            );
            crate::glossary::zone(lr, crate::events::glossary_key(id));
        }

        let g2 = group(
            &p,
            Rect::from_min_size(
                Pos2::new(r.left(), g1.bottom() + 20.0),
                Vec2::new(r.width(), 52.0),
            ),
            "\"Near\" means within (Natural Events filter and Overview card)",
            th,
        );
        let mut x = g2.left();
        for (i, (km, label)) in [
            (160u32, "100 mi (160 km)"),
            (400, "250 mi (400 km)"),
            (800, "500 mi (800 km)"),
            (1600, "1,000 mi (1,600 km)"),
        ]
        .iter()
        .enumerate()
        {
            if draw::radio(
                ui,
                Pos2::new(x, g2.top()),
                Id::new(("set-ev-rad", i)),
                label,
                d.events_radius_km == *km,
                th,
            ) {
                d.events_radius_km = *km;
            }
            x += draw::text_width(&p, label, 12.5, false) + 34.0;
        }

        let g3 = group(
            &p,
            Rect::from_min_size(
                Pos2::new(r.left(), g2.bottom() + 20.0),
                Vec2::new(r.width(), 74.0),
            ),
            "Notifications",
            th,
        );
        draw::checkbox(
            ui,
            g3.min,
            Id::new("set-ev-notify"),
            "Notify me about new natural events near my home and favorite places",
            &mut d.events_notify,
            th,
        );
        let mut x = g3.left() + 22.0;
        let lab = text(
            &p,
            Pos2::new(x, g3.top() + 33.0),
            Align2::LEFT_CENTER,
            "Within",
            12.0,
            fg(th),
            false,
            th.shadow,
        );
        x = lab.right() + 10.0;
        for (i, (km, label)) in [
            (80u32, "50 mi (80 km)"),
            (160, "100 mi (160 km)"),
            (400, "250 mi (400 km)"),
        ]
        .iter()
        .enumerate()
        {
            if draw::radio(
                ui,
                Pos2::new(x, g3.top() + 24.0),
                Id::new(("set-ev-nkm", i)),
                label,
                d.events_notify_km == *km,
                th,
            ) {
                d.events_notify_km = *km;
            }
            x += draw::text_width(&p, label, 12.5, false) + 34.0;
        }

        let g4 = group(
            &p,
            Rect::from_min_size(
                Pos2::new(r.left(), g3.bottom() + 20.0),
                Vec2::new(r.width(), 52.0),
            ),
            "Check for new events every",
            th,
        );
        let mut x = g4.left();
        for (i, (m, label)) in [
            (15u32, "15 min"),
            (30, "30 min"),
            (60, "1 hour"),
            (120, "2 hours"),
        ]
        .iter()
        .enumerate()
        {
            if draw::radio(
                ui,
                Pos2::new(x, g4.top()),
                Id::new(("set-ev-ref", i)),
                label,
                d.events_refresh_mins == *m,
                th,
            ) {
                d.events_refresh_mins = *m;
            }
            x += draw::text_width(&p, label, 12.5, false) + 40.0;
        }
        let note = "Data: NASA Earth Observatory Natural Event Tracker (EONET). Locations are approximate and events appear once agencies report them.";
        let g = p.layout(note.to_string(), draw::font(11.5, false), dim, r.width());
        if g4.bottom() + 14.0 + g.size().y < r.bottom() + 8.0 {
            p.galley(Pos2::new(r.left(), g4.bottom() + 14.0), g, dim);
        }
    }

    fn sounds(&mut self, ui: &mut Ui, r: Rect, th: &Theme, actions: &mut Vec<Action>) {
        let p = ui.painter().clone();
        let tc = fg(th);
        let d = &mut self.draft;
        draw::checkbox(
            ui,
            r.min,
            Id::new("snd-on"),
            "Play a sound with notifications",
            &mut d.sound,
            th,
        );
        let vy = r.top() + 34.0;
        text(
            &p,
            Pos2::new(r.left(), vy + 10.0),
            Align2::LEFT_CENTER,
            "Volume",
            12.5,
            tc,
            false,
            th.shadow,
        );
        draw::draw_icon(
            &p,
            Pos2::new(r.left() + 62.0, vy + 10.0),
            16.0,
            Icon::Speaker,
            tc,
        );
        draw::slider(
            ui,
            Rect::from_min_size(Pos2::new(r.left() + 78.0, vy), Vec2::new(260.0, 22.0)),
            Id::new("vol"),
            &mut d.volume,
            th,
        );
        text(
            &p,
            Pos2::new(r.left() + 348.0, vy + 10.0),
            Align2::LEFT_CENTER,
            &format!("{:.0}%", d.volume * 100.0),
            12.5,
            tc,
            true,
            th.shadow,
        );

        let style_name = notify::default_sound_name(th.style);
        let mut y = vy + 42.0;
        for (kind, title) in [
            (
                SoundKind::Alert,
                "Alert sound (warnings and other severe alerts)",
            ),
            (SoundKind::Info, "Notification sound (everything else)"),
        ] {
            let g = group(
                &p,
                Rect::from_min_size(Pos2::new(r.left(), y), Vec2::new(r.width(), 96.0)),
                title,
                th,
            );
            let (custom, path) = match kind {
                SoundKind::Alert => (&mut d.alert_custom, &mut d.alert_path),
                SoundKind::Info => (&mut d.info_custom, &mut d.info_path),
            };
            let tag = kind as u8;
            if draw::radio(
                ui,
                g.min,
                Id::new(("snd-def", tag)),
                &format!("Theme default: {}", style_name(kind)),
                !*custom,
                th,
            ) {
                *custom = false;
            }
            if draw::radio(
                ui,
                g.min + Vec2::new(0.0, 26.0),
                Id::new(("snd-cus", tag)),
                "Custom file:",
                *custom,
                th,
            ) {
                *custom = true;
            }
            let fx = g.left() + 110.0;
            let fw = g.width() - 110.0 - 190.0;
            let fr = Rect::from_min_size(Pos2::new(fx, g.top() + 23.0), Vec2::new(fw, 24.0));
            if draw::text_field(ui, fr, th, path, "Choose a WAV, MP3, OGG or FLAC file").changed() {
                *custom = true;
            }
            if draw::button(
                ui,
                Rect::from_min_size(Pos2::new(fr.right() + 6.0, fr.top()), Vec2::new(86.0, 24.0)),
                Id::new(("browse", tag)),
                "Browse...",
                th,
                Btn::Normal,
            )
            .clicked()
            {
                actions.push(Action::Browse(kind));
            }
            if draw::icon_button(
                ui,
                Rect::from_min_size(
                    Pos2::new(fr.right() + 98.0, fr.top()),
                    Vec2::new(86.0, 24.0),
                ),
                Id::new(("test", tag)),
                "Test",
                Icon::Speaker,
                th,
            )
            .clicked()
            {
                actions.push(Action::TestSound(kind));
            }
            y = g.bottom() + 24.0;
        }
        text(
            &p,
            Pos2::new(r.left(), y - 6.0),
            Align2::LEFT_TOP,
            "Theme defaults are original sounds generated by the app to match each style.",
            11.5,
            mix(tc, th.face, 0.35),
            false,
            th.shadow,
        );
        if let Some(e) = notify::last_sound_error() {
            text(
                &p,
                Pos2::new(r.left(), y + 12.0),
                Align2::LEFT_TOP,
                &draw::fit(&p, &format!("Sound error: {e}"), 11.5, true, r.width()),
                11.5,
                hex(0xC0392B),
                true,
                None,
            );
        }
    }
}

pub fn same_place(a: &Favorite, b: &Favorite) -> bool {
    (a.lat - b.lat).abs() < 0.01 && (a.lon - b.lon).abs() < 0.01
}

fn fg(th: &Theme) -> Color32 {
    if th.style == Style::Broadcast {
        th.text
    } else {
        Color32::BLACK
    }
}

fn lt(th: &Theme) -> Color32 {
    fg(th)
}

fn th_accent(th: &Theme) -> Color32 {
    match th.style {
        Style::Xp => hex(0x0046D5),
        Style::Aero => hex(0x1E395B),
        Style::Classic => th.accent,
        Style::Broadcast => th.accent,
    }
}

fn page_bg(p: &egui::Painter, page: Rect, th: &Theme) {
    match th.style {
        Style::Classic => {
            p.rect_filled(page, 0, th.face);
            draw::bevel(p, page, true, th);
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
            p.rect_filled(page, draw::cr(6.0), rgba(0x000000, 50));
            p.rect_stroke(
                page,
                draw::cr(6.0),
                Stroke::new(1.0_f32, th.page_border),
                egui::StrokeKind::Inside,
            );
        }
    }
}

/// Dialog-style group frame: XP rounded etched frame with blue caption,
/// classic etched groove, or broadcast glass panel. Returns the content rect.
fn group(p: &egui::Painter, rect: Rect, title: &str, th: &Theme) -> Rect {
    match th.style {
        Style::Xp => {
            let frame = Rect::from_min_max(rect.min + Vec2::new(0.0, 7.0), rect.max);
            p.rect_stroke(
                frame,
                draw::cr(4.0),
                Stroke::new(1.0_f32, hex(0xD0D0BF)),
                egui::StrokeKind::Inside,
            );
            let tw = draw::text_width(p, title, 12.0, false);
            p.rect_filled(
                Rect::from_min_size(rect.min + Vec2::new(7.0, 0.0), Vec2::new(tw + 8.0, 15.0)),
                0,
                th.page[1].1,
            );
            text(
                p,
                rect.min + Vec2::new(11.0, 0.0),
                Align2::LEFT_TOP,
                title,
                12.0,
                hex(0x0046D5),
                false,
                None,
            );
            Rect::from_min_max(
                rect.min + Vec2::new(12.0, 22.0),
                rect.max - Vec2::new(12.0, 8.0),
            )
        }
        _ => draw::group_box(p, rect, title, th),
    }
}

/// Mac-style dialog window: traffic-light close button, centred title.
pub fn mac_dialog_frame(ui: &mut Ui, r: Rect, th: &Theme, title: &str, id: Id) -> (Rect, bool) {
    use crate::theme::Mac;
    let p = ui.painter().clone();
    let era = th.mac;
    let rad = match era {
        Some(Mac::Platinum) => 0.0,
        Some(Mac::BigSur) => 10.0,
        _ => 7.0,
    };
    p.rect_filled(
        r.translate(Vec2::new(0.0, 8.0)),
        draw::cr(rad + 4.0),
        rgba(0x000000, 60),
    );
    let body = match era {
        Some(_) => th.body.clone(),
        None => th.body.clone(),
    };
    draw::vgrad(&p, r, [rad; 4], &body);
    let tr = Rect::from_min_size(
        r.min,
        Vec2::new(
            r.width(),
            if era == Some(Mac::Platinum) {
                22.0
            } else {
                26.0
            },
        ),
    );
    if era == Some(Mac::Platinum) {
        p.rect_filled(tr, 0, th.face);
        draw::bevel(&p, tr, true, th);
        for i in 0..6 {
            let y = tr.top() + 5.0 + i as f32 * 2.0;
            p.line_segment(
                [
                    Pos2::new(tr.left() + 26.0, y),
                    Pos2::new(tr.right() - 8.0, y),
                ],
                Stroke::new(1.0_f32, hex(0x9A9A9A)),
            );
            p.line_segment(
                [
                    Pos2::new(tr.left() + 26.0, y + 1.0),
                    Pos2::new(tr.right() - 8.0, y + 1.0),
                ],
                Stroke::new(1.0_f32, Color32::WHITE),
            );
        }
    } else {
        draw::vgrad(&p, tr, [rad, rad, 0.0, 0.0], &th.title);
        if era == Some(Mac::Aqua) {
            draw::pinstripes(&p, tr);
        }
        p.line_segment(
            [tr.left_bottom(), tr.right_bottom()],
            Stroke::new(1.0_f32, rgba(0x000000, 80)),
        );
    }
    let client = Rect::from_min_max(
        Pos2::new(r.left() + 1.0, tr.bottom()),
        r.max - Vec2::splat(1.0),
    );
    if era == Some(Mac::Aqua) {
        draw::pinstripes(&p, client);
    }
    let tw = draw::text_width(&p, title, 13.0, era == Some(Mac::Platinum));
    if era == Some(Mac::Platinum) {
        p.rect_filled(
            Rect::from_center_size(tr.center(), Vec2::new(tw + 16.0, 16.0)),
            0,
            th.face,
        );
    }
    text(
        &p,
        tr.center(),
        Align2::CENTER_CENTER,
        title,
        13.0,
        th.title_text,
        era.is_none() || era == Some(Mac::Platinum),
        if era.is_none() { th.shadow } else { None },
    );
    let cr = Rect::from_center_size(
        Pos2::new(tr.left() + 16.0, tr.center().y),
        Vec2::splat(13.0),
    );
    let close = if era == Some(Mac::Platinum) {
        draw::caption_button(ui, cr, id, Caption::Close, th).clicked()
    } else {
        let resp = ui.interact(cr, id, Sense::click());
        let glossy = era
            .map(|m| matches!(m, Mac::Aqua | Mac::Leopard))
            .unwrap_or(true);
        draw::traffic_light(
            &p,
            cr,
            Caption::Close,
            glossy,
            th.id == "mac-graphite",
            resp.hovered(),
            resp.is_pointer_button_down_on(),
        );
        resp.clicked()
    };
    p.rect_stroke(
        r,
        draw::cr(rad),
        Stroke::new(1.0_f32, rgba(0x000000, 110)),
        egui::StrokeKind::Inside,
    );
    (client, close)
}

/// Small themed window frame for dialogs. Returns (client rect, close clicked).
pub fn dialog_frame(
    ui: &mut Ui,
    r: Rect,
    th: &Theme,
    title: &str,
    icon: impl FnOnce(&egui::Painter, Pos2),
    id: Id,
) -> (Rect, bool) {
    let p = ui.painter().clone();
    p.rect_filled(
        r.translate(Vec2::new(5.0, 6.0)),
        draw::cr(8.0),
        rgba(0x000000, 70),
    );
    let (client, title_r, bs) = match th.style {
        Style::Classic => {
            p.rect_filled(r, 0, th.face);
            draw::bevel(&p, r, true, th);
            let tr =
                Rect::from_min_size(r.min + Vec2::splat(4.0), Vec2::new(r.width() - 8.0, 20.0));
            draw::vgrad(&p, tr, [0.0; 4], &th.title);
            (
                Rect::from_min_max(
                    Pos2::new(r.left() + 4.0, tr.bottom() + 2.0),
                    r.max - Vec2::splat(4.0),
                ),
                tr,
                Vec2::new(16.0, 14.0),
            )
        }
        Style::Aero => {
            draw::aero_glass(&p, r, 8.0, th);
            let tr = Rect::from_min_size(r.min, Vec2::new(r.width(), 28.0));
            let client = Rect::from_min_max(
                Pos2::new(r.left() + 7.0, tr.bottom()),
                r.max - Vec2::splat(7.0),
            );
            p.rect_stroke(
                client.expand(1.0),
                0,
                Stroke::new(1.0_f32, rgba(0x000000, 110)),
                egui::StrokeKind::Inside,
            );
            (client, tr, Vec2::new(43.0, 19.0))
        }
        _ => {
            draw::vgrad(
                &p,
                r,
                [8.0, 8.0, 0.0, 0.0],
                &[(0.0, th.frame), (1.0, mix(th.frame, Color32::BLACK, 0.15))],
            );
            let tr = Rect::from_min_size(r.min, Vec2::new(r.width(), 28.0));
            draw::vgrad(&p, tr, [8.0, 8.0, 0.0, 0.0], &th.title);
            let client = Rect::from_min_max(
                Pos2::new(r.left() + 3.0, tr.bottom()),
                r.max - Vec2::splat(3.0),
            );
            (client, tr, Vec2::new(21.0, 21.0))
        }
    };
    let body = match th.style {
        Style::Broadcast => th.body.clone(),
        Style::Aero => vec![(0.0, hex(0xF0F0F0)), (1.0, hex(0xF0F0F0))],
        _ => vec![(0.0, th.face), (1.0, th.face)],
    };
    draw::vgrad(&p, client, [0.0; 4], &body);
    let shadow = match th.style {
        Style::Classic => None,
        _ if th.id == "xp-silver" => None,
        _ => Some(mix(th.title_mid(), Color32::BLACK, 0.45)),
    };
    icon(&p, Pos2::new(title_r.left() + 14.0, title_r.center().y));
    if th.style == Style::Aero {
        draw::glow_text(
            &p,
            Pos2::new(title_r.left() + 30.0, title_r.center().y),
            Align2::LEFT_CENTER,
            title,
            13.0,
            false,
        );
    } else {
        text(
            &p,
            Pos2::new(title_r.left() + 28.0, title_r.center().y),
            Align2::LEFT_CENTER,
            title,
            if th.style == Style::Classic {
                12.0
            } else {
                13.0
            },
            th.title_text,
            true,
            shadow,
        );
    }
    let cy = if th.style == Style::Aero {
        title_r.top() + 1.0
    } else {
        title_r.center().y - bs.y / 2.0
    };
    let cr = Rect::from_min_size(
        Pos2::new(
            title_r.right() - bs.x - if th.style == Style::Aero { 7.0 } else { 5.0 },
            cy,
        ),
        bs,
    );
    let close = draw::caption_button(ui, cr, id, Caption::Close, th).clicked();
    (client, close)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(name: &str, lat: f64) -> Favorite {
        Favorite {
            name: name.into(),
            lat,
            lon: -100.0,
            country_code: Some("US".into()),
        }
    }

    #[test]
    fn startup_replaces_the_old_yes_no_setting() {
        let mut cfg = Config::default();
        assert_eq!(Settings::load(&cfg).startup, Startup::Home);
        cfg.extra.insert("gui.open_home".into(), "true".into());
        assert_eq!(Settings::load(&cfg).startup, Startup::Home);
        cfg.extra.insert("gui.open_home".into(), "false".into());
        let mut s = Settings::load(&cfg);
        assert_eq!(s.startup, Startup::Nothing);
        for want in Startup::ALL {
            s.startup = want;
            s.store(&mut cfg);
            assert!(!cfg.extra.contains_key("gui.open_home"));
            assert_eq!(Settings::load(&cfg).startup, want);
        }
    }

    #[test]
    fn startup_place_follows_the_setting() {
        let (home, last) = (place("Home; Town", 40.0), place("Last; Town", 30.0));
        let mut cfg = Config::default();
        let mut s = Settings::default();
        s.startup = Startup::Last;
        assert_eq!(s.startup_place(&cfg), None);
        cfg.set_home(Some(&home));
        assert_eq!(s.startup_place(&cfg), Some(home.clone()));
        cfg.extra.insert(LAST_PLACE.into(), "garbage".into());
        assert_eq!(s.startup_place(&cfg), Some(home.clone()));
        cfg.extra.insert(LAST_PLACE.into(), last.encode());
        assert_eq!(s.startup_place(&cfg), Some(last));
        s.startup = Startup::Home;
        assert_eq!(s.startup_place(&cfg), Some(home));
        s.startup = Startup::Nothing;
        assert_eq!(s.startup_place(&cfg), None);
    }
}
