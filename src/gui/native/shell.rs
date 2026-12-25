//! The platform-independent half of the native System look: builds every
//! page from the shared app core as a `ui::Node` tree, and turns control
//! events into changes to the core and settings.

use super::canvas::{self, IconCache, Surface};
use super::ui::*;
use crate::app_core::Core;
use crate::events::{self, Sort};
use crate::glossary;
use crate::icons;
use crate::map::{self, MapCmd};
use crate::notify::Note;
use crate::preview;
use crate::settings::{self, Appearance, Delivery, Startup, REFRESH, SCENES};
use crate::theme::{self, Theme};
use crate::updates::UpdateMode;
use crate::views;
use eframe::egui::{Color32, Pos2, Rect, Vec2};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::time::Instant;
use weather::api::{at, Source};
use weather::eonet::{self, CATEGORIES};
use weather::units::{self, Units};
use weather::util;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Page {
    Overview,
    Hourly,
    Daily,
    Air,
    Alerts,
    Map,
    Events,
    Settings,
}

/// Icon names for a sidebar item on each platform.
pub struct Symbol {
    /// SF Symbols name (macOS).
    pub sf: &'static str,
    /// Freedesktop / Adwaita symbolic icon name (GTK).
    pub gtk: &'static str,
    /// Segoe Fluent Icons / MDL2 Assets code point (Windows).
    pub segoe: char,
}

impl Page {
    pub const ALL: [Page; 8] = [
        Page::Overview,
        Page::Hourly,
        Page::Daily,
        Page::Air,
        Page::Alerts,
        Page::Map,
        Page::Events,
        Page::Settings,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Page::Overview => "Overview",
            Page::Hourly => "Hourly",
            Page::Daily => "Daily",
            Page::Air => "Air Quality",
            Page::Alerts => "Alerts",
            Page::Map => "Map",
            Page::Events => "Natural Events",
            Page::Settings => "Settings",
        }
    }

    pub fn symbol(self) -> Symbol {
        let (sf, gtk, segoe) = match self {
            Page::Overview => ("house", "go-home-symbolic", '\u{E80F}'),
            Page::Hourly => ("clock", "alarm-symbolic", '\u{E823}'),
            Page::Daily => ("calendar", "x-office-calendar-symbolic", '\u{E787}'),
            Page::Air => ("aqi.medium", "weather-fog-symbolic", '\u{E753}'),
            Page::Alerts => (
                "exclamationmark.triangle",
                "dialog-warning-symbolic",
                '\u{E7BA}',
            ),
            Page::Map => ("map", "mark-location-symbolic", '\u{E707}'),
            Page::Events => ("globe.americas", "weather-storm-symbolic", '\u{E909}'),
            Page::Settings => ("gearshape", "emblem-system-symbolic", '\u{E713}'),
        };
        Symbol { sf, gtk, segoe }
    }

    /// `WEATHER_PAGE=<name>` opens a page at start (used to take screenshots).
    pub fn from_env() -> Option<Page> {
        let v = std::env::var("WEATHER_PAGE").ok()?;
        let v = v.trim();
        Page::ALL
            .iter()
            .copied()
            .find(|p| p.label().eq_ignore_ascii_case(v) || format!("{p:?}").eq_ignore_ascii_case(v))
    }

    /// Pages that fill the window instead of scrolling (their tables and the
    /// map scroll by themselves).
    pub fn scrolls(self) -> bool {
        !matches!(self, Page::Hourly | Page::Daily | Page::Map | Page::Events)
    }
}

/// The OS look the window is using.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Look {
    pub dark: bool,
    pub accent: Color32,
    pub reduce_motion: bool,
}

impl Default for Look {
    fn default() -> Self {
        Look {
            dark: false,
            accent: Color32::from_rgb(0x00, 0x7A, 0xFF),
            reduce_motion: false,
        }
    }
}

/// What a front end should do after an event or tick.
#[derive(Debug)]
pub enum Effect {
    /// Page content changed: rebuild and re-lay out the page.
    Rebuild,
    /// Toolbar, title or sidebar changed.
    Chrome,
    /// The Appearance setting changed: re-apply light / dark.
    Appearance,
    /// Show a notification.
    Notify {
        note: Note,
        /// Through the OS notification centre.
        os: bool,
        /// As an in-window pop-up.
        popup: bool,
        /// Play the OS alert sound (only needed for pop-ups; OS notifications
        /// make their own sound).
        sound: bool,
    },
    OpenUrl(String),
    /// Restart in the retro app (a retro theme was chosen).
    Relaunch,
    /// Start the newly installed version (a file or a macOS app bundle) and
    /// quit.
    Restart(std::path::PathBuf),
    /// Open the separate Settings window (macOS).
    SettingsWindow,
    /// Put keyboard focus in the search field.
    FocusSearch,
}

/// The toolbar / header bar contents.
pub struct Toolbar {
    pub title: String,
    pub subtitle: String,
    pub search: String,
    /// None when no place is loaded.
    pub favorite: Option<bool>,
    pub loading: bool,
    /// Favourite place names (home first, marked).
    pub places: Vec<String>,
}

pub struct SideItem {
    pub page: Page,
    pub label: &'static str,
    pub badge: Option<String>,
}

/// Holiday decorations for the window chrome.
pub struct Festive {
    pub greeting: &'static str,
    pub icon: Image,
    pub tint: Color32,
}

pub struct Shell {
    pub core: Core,
    pub page: Page,
    pub look: Look,
    pub th: Rc<Theme>,
    /// Device pixels per point.
    pub scale: f32,
    /// Content width in points (set by the front end before `build`).
    pub width: f32,
    /// macOS: Settings lives in its own window and the menu bar.
    pub mac: bool,
    pub map: map::MapState,
    scene: Surface,
    map_surface: Surface,
    map_hidden_since: Option<Instant>,
    chart: Surface,
    icons: IconCache,
    hourly_sel: Option<usize>,
    daily_sel: Option<usize>,
    alert_sel: usize,
    places: Vec<settings_place::Place>,
    /// Themes of the retro look.
    retro: Vec<Theme>,
    /// Theme shown in the preview: 0 is this look, then `retro`.
    theme_pick: usize,
    preview: Option<(u64, Image)>,
    preview_surface: Surface,
    inflatable: crate::scene::Inflatable,
    started: Instant,
    last_minute: i64,
    data_stamp: u64,
}

mod settings_place {
    use weather::config::Favorite;
    pub struct Place {
        pub fav: Favorite,
        pub home: bool,
    }
}

const RADII: [u32; 6] = [160, 400, 800, 1600, 3200, 8000];
const NOTIFY_RADII: [u32; 5] = [50, 100, 160, 400, 800];
const EVENT_REFRESH: [u32; 5] = [10, 15, 30, 60, 120];
const RAIN: [u32; 5] = [30, 40, 50, 60, 80];

fn hash(v: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}

impl Shell {
    pub fn new(core: Core, mac: bool) -> Shell {
        icons::set_icons(theme::IconSet::Flat);
        glossary::set_enabled(core.settings.tooltips);
        let mut map = map::MapState::new();
        map.native_controls = true;
        let look = Look::default();
        let mut retro = theme::for_platform(mac);
        retro.retain(|t| t.id != theme::SYSTEM);
        Shell {
            th: Rc::new(theme::system(look.dark, look.accent)),
            core,
            page: Page::Overview,
            look,
            scale: 1.0,
            width: 800.0,
            mac,
            map,
            scene: Surface::new(),
            map_surface: Surface::new(),
            map_hidden_since: None,
            chart: Surface::new(),
            icons: IconCache::default(),
            hourly_sel: None,
            daily_sel: None,
            alert_sel: 0,
            places: Vec::new(),
            retro,
            theme_pick: 0,
            preview: None,
            preview_surface: Surface::new(),
            inflatable: Default::default(),
            started: Instant::now(),
            last_minute: 0,
            data_stamp: 0,
        }
    }

    pub fn set_look(&mut self, look: Look) -> bool {
        if look == self.look {
            return false;
        }
        self.look = look;
        self.th = Rc::new(theme::system(look.dark, look.accent));
        self.icons.clear();
        self.scene.invalidate();
        self.map_surface.invalidate();
        self.chart.invalidate();
        true
    }

    fn units(&self) -> Units {
        self.core.units()
    }

    fn tip(&self, key: &str) -> Option<String> {
        if !self.core.settings.tooltips {
            return None;
        }
        glossary::lookup(key).map(|(t, b)| format!("{t}\n\n{b}"))
    }

    // ------------------------------------------------------------- chrome

    pub fn toolbar(&self) -> Toolbar {
        let d = self.core.data.as_ref();
        let title = d
            .map(|d| d.loc.name.clone())
            .unwrap_or_else(|| "Weather".into());
        let subtitle = match d {
            Some(d) => format!(
                "{}  ·  {}",
                util::wmo(d.f.current.weather_code).0,
                views::local_clock(d, self.core.clock12(), false)
            ),
            None => String::new(),
        };
        let home = self.core.cfg.home();
        let mut places: Vec<String> = Vec::new();
        if let Some(h) = &home {
            places.push(format!("{} (home)", h.name));
        }
        for f in &self.core.cfg.favorites {
            if home.as_ref().is_some_and(|h| settings::same_place(h, f)) {
                continue;
            }
            places.push(f.name.clone());
        }
        Toolbar {
            title,
            subtitle,
            search: self.core.query.clone(),
            favorite: d.map(|_| self.core.is_favorite()),
            loading: self.core.is_loading(),
            places,
        }
    }

    /// Places in the same order as `Toolbar::places`.
    fn place_list(&self) -> Vec<settings_place::Place> {
        let home = self.core.cfg.home();
        let mut v = Vec::new();
        if let Some(h) = &home {
            v.push(settings_place::Place {
                fav: h.clone(),
                home: true,
            });
        }
        for f in &self.core.cfg.favorites {
            if home.as_ref().is_some_and(|h| settings::same_place(h, f)) {
                continue;
            }
            v.push(settings_place::Place {
                fav: f.clone(),
                home: false,
            });
        }
        v
    }

    pub fn sidebar(&self) -> Vec<SideItem> {
        let alerts = self
            .core
            .data
            .as_ref()
            .map(|d| d.alert_list().len())
            .unwrap_or(0);
        let near = self.near_events().len();
        Page::ALL
            .iter()
            .filter(|p| !(self.mac && **p == Page::Settings))
            .map(|&page| SideItem {
                page,
                label: page.label(),
                badge: match page {
                    Page::Alerts if alerts > 0 => Some(alerts.to_string()),
                    Page::Events if near > 0 => Some(near.to_string()),
                    _ => None,
                },
            })
            .collect()
    }

    /// Status line: (message, is_error).
    pub fn status(&self) -> Option<(String, bool)> {
        if let Some((e, _)) = &self.core.error {
            return Some((e.clone(), true));
        }
        if let Some(n) = self.core.current_notice(5) {
            return Some((n.to_string(), false));
        }
        if self.core.is_locating() {
            return Some(("Finding your location…".into(), false));
        }
        if self.core.is_loading() {
            return Some(("Loading forecast…".into(), false));
        }
        None
    }

    pub fn festive(&mut self) -> Option<Festive> {
        let scene = self.core.settings.active_scene()?;
        let (greeting, tint) = match scene {
            theme::Scene::FrontYard => ("Happy holidays", Color32::from_rgb(0xB3, 0x26, 0x1E)),
            theme::Scene::LivingRoom => ("Season's greetings", Color32::from_rgb(0x1F, 0x6B, 0x3B)),
            theme::Scene::Fireside => ("Warm wishes", Color32::from_rgb(0xA5, 0x2A, 0x2A)),
        };
        let icon = self.icons.get("festive-flake", 18.0, self.scale, |p, r| {
            snowflake(p, r, tint)
        });
        Some(Festive {
            greeting,
            icon,
            tint,
        })
    }

    pub fn window_title(&self) -> String {
        match &self.core.data {
            Some(d) => format!("{} - Weather", d.loc.name),
            None => "Weather".into(),
        }
    }

    // --------------------------------------------------------------- tick

    pub fn tick(&mut self) -> Vec<Effect> {
        let mut fx = Vec::new();
        let up = self.core.tick();
        if up.data_changed {
            self.map_surface.invalidate();
            self.chart.invalidate();
            self.scene.invalidate();
            self.hourly_sel = None;
            self.daily_sel = None;
            self.alert_sel = 0;
            self.data_stamp = self
                .core
                .data
                .as_ref()
                .map(|d| d.fetched_unix.to_bits())
                .unwrap_or(0);
        }
        if up.events_changed {
            self.map_surface.invalidate();
        }
        if up.position_changed {
            if let Some(p) = self.core.position.as_ref().filter(|_| up.show_position) {
                self.map.go_to(p.lat, p.lon, p.accuracy_m);
            }
            self.map_surface.invalidate();
        }
        if up.data_changed || up.events_changed || up.error_changed || up.position_changed {
            fx.push(Effect::Rebuild);
            fx.push(Effect::Chrome);
        }
        if up.update_changed && (self.page == Page::Settings || self.mac) {
            fx.push(Effect::Rebuild);
        }
        // Free map tiles and radar frames once the map has been hidden for a
        // minute. The empty frame lets the surface drop its copies.
        if self.page == Page::Map {
            self.map_hidden_since = None;
        } else if self
            .map_hidden_since
            .get_or_insert_with(Instant::now)
            .elapsed()
            > std::time::Duration::from_secs(60)
            && self.map.release()
        {
            self.map_surface
                .render(Vec2::splat(1.0), self.scale, None, |_, _| {});
            self.map_surface.invalidate();
            crate::mem::trim();
        }
        // Clocks and "updated N min ago" text.
        let minute = (util::now_unix() / 60.0) as i64;
        if minute != self.last_minute {
            self.last_minute = minute;
            fx.push(Effect::Rebuild);
            fx.push(Effect::Chrome);
        }
        let s = &self.core.settings;
        for note in up.notes {
            if s.delivery == Delivery::Off {
                continue;
            }
            let os = s.delivery.system();
            let popup = s.delivery.builtin();
            fx.push(Effect::Notify {
                note,
                os,
                popup,
                sound: s.sound && !os,
            });
        }
        fx
    }

    // ----------------------------------------------------------- canvases

    pub fn canvas_wants_frame(&self, id: CanvasId) -> bool {
        match id {
            CanvasId::Scene => !self.look.reduce_motion || self.scene.wants_frame(),
            CanvasId::Map => self.map_surface.wants_frame(),
            CanvasId::HourlyChart => self.chart.wants_frame(),
        }
    }

    pub fn canvas_input(&mut self, id: CanvasId, i: canvas::Input) {
        match id {
            CanvasId::Map => self.map_surface.input(i),
            CanvasId::Scene => self.scene.input(i),
            CanvasId::HourlyChart => self.chart.input(i),
        }
    }

    pub fn canvas_cursor(&self, id: CanvasId) -> eframe::egui::CursorIcon {
        match id {
            CanvasId::Map => self.map_surface.cursor,
            CanvasId::Scene => self.scene.cursor,
            _ => eframe::egui::CursorIcon::Default,
        }
    }

    /// Paint a canvas at `size` points. Returns effects (map clicks can
    /// change place or page).
    pub fn canvas_frame(&mut self, id: CanvasId, size: Vec2) -> (Image, Vec<Effect>) {
        let scale = self.scale;
        let th = self.th.clone();
        let mut fx = Vec::new();
        glossary::clear();
        match id {
            CanvasId::Scene => {
                let scene = self
                    .core
                    .settings
                    .active_scene()
                    .unwrap_or(theme::Scene::FrontYard);
                let t = if self.look.reduce_motion {
                    0.0
                } else {
                    self.started.elapsed().as_secs_f32()
                };
                let data = self.core.data.as_ref();
                let clock12 = self.core.clock12();
                let yard = crate::scene::Yard {
                    hold: &mut self.core.settings.yard_lights,
                    inflatable: &mut self.inflatable,
                    still: self.look.reduce_motion,
                };
                let mut used = false;
                let img = self.scene.render(size, scale, None, |ui, r| {
                    let none = Color32::TRANSPARENT;
                    used = crate::scene::show(ui, r, scene, data, t, clock12, none, Some(yard));
                });
                if used {
                    self.save();
                }
                (img, fx)
            }
            CanvasId::HourlyChart => {
                let data = self.core.data.as_ref();
                let clock12 = self.core.clock12();
                let img = self.chart.render(size, scale, None, |ui, r| {
                    if let Some(d) = data {
                        views::hourly_chart(ui.painter(), r, &th, d, clock12, false);
                    }
                });
                (img, fx)
            }
            CanvasId::Map => {
                let markers = self.core.map_markers();
                let client = self.core.client.clone();
                let units = self.core.units();
                let settings = &self.core.settings;
                let evs: Vec<&eonet::Event> = if settings.map_events {
                    self.core
                        .events
                        .feed
                        .as_ref()
                        .map(|f| {
                            f.events
                                .iter()
                                .filter(|e| settings.event_shown(&e.category))
                                .collect()
                        })
                        .unwrap_or_default()
                } else {
                    Vec::new()
                };
                let clock12 = self.core.clock12();
                let mut layers = map::Layers {
                    events: settings.map_events,
                    radar_opacity: settings.radar_opacity,
                };
                let before = layers;
                let mut action = None;
                let here = self
                    .core
                    .position
                    .as_ref()
                    .map(|p| (p.lat, p.lon, p.accuracy_m));
                let map = &mut self.map;
                map.source = settings.us_source;
                map.clock12 = clock12;
                map.here = here;
                let status = map.radar_status();
                let img = self.map_surface.render(size, scale, None, |ui, r| {
                    action = map.show(ui, r, &th, &client, &markers, &evs, &mut layers, units);
                });
                drop(evs);
                if self.map.radar_status() != status {
                    // The time-lapse moved on; update the native controls.
                    fx.push(Effect::Rebuild);
                }
                if layers != before {
                    self.core.settings.map_events = layers.events;
                    self.core.settings.radar_opacity = layers.radar_opacity;
                    self.core.save_settings();
                    fx.push(Effect::Rebuild);
                }
                match action {
                    Some(map::Action::Go(f)) => {
                        self.core.go_to(&f);
                        fx.push(Effect::Chrome);
                    }
                    // Native controls have their own button.
                    Some(map::Action::Locate) => {}
                    Some(map::Action::EventDetails(id)) => {
                        self.core.events.select(id);
                        self.page = Page::Events;
                        fx.push(Effect::Rebuild);
                        fx.push(Effect::Chrome);
                    }
                    None => {}
                }
                (img, fx)
            }
        }
    }

    fn weather_icon(&mut self, code: Option<f64>, day: bool, size: f32) -> Image {
        let key = format!("wx-{:?}-{day}", code.map(|c| c as i32));
        self.icons.get(&key, size, self.scale, |p, r| {
            icons::weather_icon(p, r.center(), r.width(), code, day);
        })
    }

    fn event_icon(&mut self, category: &str, size: f32) -> Image {
        let key = format!("ev-{category}");
        let cat = category.to_string();
        self.icons.get(&key, size, self.scale, |p, r| {
            icons::event_icon(p, r.center(), r.width(), &cat);
        })
    }

    // -------------------------------------------------------------- pages

    /// The current page as a node tree. `content_h` is the visible height,
    /// used by pages that fill the window.
    pub fn build(&mut self) -> Node {
        self.build_page(self.page)
    }

    pub fn build_page(&mut self, page: Page) -> Node {
        let mut kids: Vec<Node> = Vec::new();
        // Holiday banner above every page.
        if page != Page::Settings && self.core.settings.active_scene().is_some() {
            let h = if page.scrolls() { 200.0 } else { 150.0 };
            kids.push(canvas(CanvasId::Scene).fill().height(h));
        }
        if page != Page::Settings {
            if let Some(b) = self.alert_banner(page) {
                kids.push(b);
            }
        }
        let body: Vec<Node> = match page {
            Page::Settings => self.settings_page(),
            _ if self.core.data.is_none() => vec![self.welcome()],
            Page::Overview => self.overview(),
            Page::Hourly => self.hourly(),
            Page::Daily => self.daily(),
            Page::Air => self.air(),
            Page::Alerts => self.alerts(),
            Page::Map => self.map_page(),
            Page::Events => self.events_page(),
        };
        kids.extend(body);
        let root = col(14.0, kids).pad(20.0);
        if page.scrolls() {
            root
        } else {
            root.fill_h()
        }
    }

    fn welcome(&self) -> Node {
        let msg = if self.core.is_locating() {
            "Finding your location. If your computer asks, allow Weather to use it."
        } else if self.core.is_loading() {
            "Loading the forecast…"
        } else {
            "Search for a city, ZIP code or coordinates to see its weather."
        };
        panel(
            PanelStyle::Card,
            24.0,
            col(
                8.0,
                vec![
                    text("Welcome to Weather", TextStyle::Title),
                    para(msg, TextStyle::Secondary),
                    row(
                        8.0,
                        vec![
                            button_kind("welcome-search", "Search", BtnKind::Primary, true),
                            button("tb-here", "Use my location").tip(self.tip("my_location")),
                        ],
                    ),
                ],
            ),
        )
    }

    fn alert_banner(&self, page: Page) -> Option<Node> {
        if page == Page::Alerts {
            return None;
        }
        let d = self.core.data.as_ref()?;
        let list = d.alert_list();
        let a = list.first()?;
        let until = a
            .ends
            .as_deref()
            .or(a.expires.as_deref())
            .map(|t| format!(" until {}", util::fmt_datetime(t, self.core.clock12())))
            .unwrap_or_default();
        let more = if list.len() > 1 {
            format!(" (+{} more)", list.len() - 1)
        } else {
            String::new()
        };
        Some(panel(
            PanelStyle::Warning,
            10.0,
            row(
                10.0,
                vec![
                    text(format!("{}{until}{more}", a.event), TextStyle::Strong),
                    spacer(),
                    link("banner-alerts", "Details"),
                ],
            ),
        ))
    }

    fn stat(&self, label: &str, value: String, tip_key: &str) -> Node {
        panel(
            PanelStyle::Card,
            12.0,
            col(
                4.0,
                vec![
                    text(label, TextStyle::Caption),
                    text(value, TextStyle::Heading),
                ],
            ),
        )
        .tip(self.tip(tip_key))
    }

    fn overview(&mut self) -> Vec<Node> {
        let d = self.core.data.as_ref().expect("data");
        let clock12 = self.core.clock12();
        let c = &d.f.current;
        let units = d.units;
        let ti = d.f.today_index();
        let day = &d.f.daily;
        let cond = util::wmo(c.weather_code).0;
        let hi = views::temp(at(&day.temperature_2m_max, ti));
        let lo = views::temp(at(&day.temperature_2m_min, ti));
        let code = c.weather_code;
        let is_day = c.is_day.unwrap_or(1.0) > 0.5;
        let place = d.loc.name.clone();
        let updated = format!(
            "Local time {}  ·  Updated {}  ·  {}",
            views::local_clock(d, clock12, false),
            age((util::now_unix() - d.fetched_unix).max(0.0)),
            d.f.credit()
        );
        let temp = format!("{}{}", views::temp(c.temperature_2m), units.temp_letter());
        let feels = format!(
            "Feels like {}   ·   High {hi}   Low {lo}",
            views::temp(c.apparent_temperature)
        );

        // Stats
        let wind = views::wind(c.wind_speed_10m, c.wind_direction_10m, units);
        let gusts = c
            .wind_gusts_10m
            .map(|g| units.wind_text(g))
            .unwrap_or_else(|| "--".into());
        let hum = views::pct(c.relative_humidity_2m);
        let dew = views::temp(c.dew_point_2m);
        let pres = c
            .pressure_msl
            .map(|p| units.pressure_text(p))
            .unwrap_or_else(|| "--".into());
        let vis = c
            .visibility
            .map(|v| units.visibility_text(v))
            .unwrap_or_else(|| "--".into());
        let uv = c
            .uv_index
            .map(|u| format!("{u:.0} {}", util::uv_category(u)))
            .unwrap_or_else(|| "--".into());
        let clouds = views::pct(c.cloud_cover);
        let sunrise = day
            .sunrise
            .get(ti)
            .cloned()
            .flatten()
            .map(|s| views::short_time(&s, clock12))
            .unwrap_or_else(|| "--".into());
        let sunset = day
            .sunset
            .get(ti)
            .cloned()
            .flatten()
            .map(|s| views::short_time(&s, clock12))
            .unwrap_or_else(|| "--".into());
        let rain_today = views::precip(at(&day.precipitation_sum, ti), units);

        // Next hours
        let h = &d.f.hourly;
        let start = d.f.hourly_start();
        let hours: Vec<(String, Option<f64>, bool, String, String)> = (start
            ..(start + 12).min(h.time.len()))
            .map(|i| {
                (
                    if i == start {
                        "Now".to_string()
                    } else {
                        util::fmt_hour(&h.time[i], clock12).trim().to_string()
                    },
                    at(&h.weather_code, i),
                    at(&h.is_day, i).unwrap_or(1.0) > 0.5,
                    views::temp(at(&h.temperature_2m, i)),
                    at(&h.precipitation_probability, i)
                        .filter(|p| *p >= 10.0)
                        .map(|p| format!("{p:.0}%"))
                        .unwrap_or_default(),
                )
            })
            .collect();
        // Next days
        let days: Vec<(String, Option<f64>, String, String, String)> = (ti..(ti + 7)
            .min(day.time.len()))
            .map(|i| {
                (
                    if i == ti {
                        "Today".to_string()
                    } else {
                        util::fmt_day(&day.time[i])
                    },
                    at(&day.weather_code, i),
                    util::wmo(at(&day.weather_code, i)).0.to_string(),
                    format!(
                        "{} / {}",
                        views::temp(at(&day.temperature_2m_max, i)),
                        views::temp(at(&day.temperature_2m_min, i))
                    ),
                    at(&day.precipitation_probability_max, i)
                        .filter(|p| *p >= 10.0)
                        .map(|p| format!("{p:.0}%"))
                        .unwrap_or_default(),
                )
            })
            .collect();
        let near: Vec<(String, String, String, String)> = {
            let (lat, lon) = (d.loc.lat, d.loc.lon);
            self.near_events()
                .into_iter()
                .take(3)
                .filter_map(|id| {
                    let e = self.core.events.get(&id)?;
                    Some((
                        id.clone(),
                        e.title.clone(),
                        e.category.clone(),
                        eonet::distance_text(e, lat, lon, units),
                    ))
                })
                .collect()
        };

        let big = self.weather_icon(code, is_day, 88.0);
        let hero = panel(
            PanelStyle::Card,
            20.0,
            row(
                20.0,
                vec![
                    image(big),
                    col(
                        4.0,
                        vec![
                            text(place, TextStyle::Title),
                            text(cond, TextStyle::Heading).tip(self.tip(glossary::wmo_key(code))),
                            text(feels, TextStyle::Secondary).tip(self.tip("feels")),
                            text(updated, TextStyle::Caption),
                        ],
                    )
                    .fill(),
                    text(temp, TextStyle::Hero).tip(self.tip("temp")),
                ],
            ),
        );

        let cols = if self.width > 980.0 {
            4
        } else if self.width > 620.0 {
            3
        } else {
            2
        };
        let stats = grid(
            cols,
            Vec2::splat(12.0),
            GridMode::Equal,
            vec![
                self.stat("Wind", wind, "wind"),
                self.stat("Gusts", gusts, "gusts"),
                self.stat("Humidity", hum, "humidity"),
                self.stat("Dew point", dew, "dew"),
                self.stat("Pressure", pres, "pressure"),
                self.stat("Visibility", vis, "visibility"),
                self.stat("UV index", uv, "uv"),
                self.stat("Cloud cover", clouds, "clouds"),
                self.stat("Sunrise", sunrise, "sun"),
                self.stat("Sunset", sunset, "sun"),
                self.stat("Rain today", rain_today, "rain_today"),
                self.stat(
                    "Moon",
                    util::moon_phase(util::now_unix()).0.to_string(),
                    "moon",
                ),
            ],
        );

        let n_hours = if self.width > 760.0 { 12 } else { 8 };
        let mut hour_cells = Vec::new();
        for (t, code, day, temp, pop) in hours.into_iter().take(n_hours) {
            let ic = self.weather_icon(code, day, 32.0);
            hour_cells.push(col_align(
                4.0,
                Align::Center,
                vec![
                    text_center(t, TextStyle::Caption),
                    image(ic),
                    text_center(temp, TextStyle::Strong),
                    text_center(
                        if pop.is_empty() { " ".into() } else { pop },
                        TextStyle::Caption,
                    ),
                ],
            ));
        }
        let hours_card = panel(
            PanelStyle::Card,
            14.0,
            col(
                10.0,
                vec![
                    row(
                        8.0,
                        vec![
                            text("Next hours", TextStyle::Heading),
                            spacer(),
                            link("ov-hourly", "Hourly forecast"),
                        ],
                    ),
                    grid(n_hours, Vec2::new(4.0, 0.0), GridMode::Equal, hour_cells),
                ],
            ),
        );

        let mut day_cells = Vec::new();
        for (name, code, cond, temps, pop) in days {
            let ic = self.weather_icon(code, true, 26.0);
            day_cells.push(text(name, TextStyle::Strong));
            day_cells.push(image(ic));
            day_cells.push(text(cond, TextStyle::Body));
            day_cells.push(text(pop, TextStyle::Caption));
            day_cells.push(text(temps, TextStyle::Strong));
        }
        let days_card = panel(
            PanelStyle::Card,
            14.0,
            col(
                10.0,
                vec![
                    row(
                        8.0,
                        vec![
                            text("Next 7 days", TextStyle::Heading),
                            spacer(),
                            link("ov-daily", "Daily forecast"),
                        ],
                    ),
                    grid(5, Vec2::new(14.0, 6.0), GridMode::Fill(2), day_cells),
                ],
            ),
        );

        let mut out = vec![hero];
        if !near.is_empty() {
            let mut rows = vec![row(
                8.0,
                vec![
                    text("Natural events nearby", TextStyle::Heading),
                    spacer(),
                    link("ov-events", "All events"),
                ],
            )];
            for (id, title, cat, dist) in near {
                let ic = self.event_icon(&cat, 22.0);
                rows.push(row(
                    10.0,
                    vec![
                        image(ic),
                        text(title, TextStyle::Body).fill(),
                        text(dist, TextStyle::Caption),
                        link(&format!("ov-event:{id}"), "Details"),
                    ],
                ));
            }
            out.push(panel(PanelStyle::Info, 14.0, col(8.0, rows)));
        }
        out.push(hours_card);
        out.push(stats);
        out.push(days_card);
        out
    }

    fn table_version(&self, page: Page, extra: u64) -> u64 {
        hash((
            page,
            self.data_stamp,
            self.core.clock12(),
            self.look.dark,
            self.core.units(),
            (self.scale * 100.0) as u32,
            extra,
        ))
    }

    fn hourly(&mut self) -> Vec<Node> {
        let d = self.core.data.as_ref().expect("data");
        let clock12 = self.core.clock12();
        let units = d.units;
        let f = &d.f;
        let h = &f.hourly;
        let start = f.hourly_start();
        let end = (start + 48).min(h.time.len());
        let rows_src: Vec<(Option<f64>, bool, Vec<String>)> = (start..end)
            .map(|i| {
                let t = &h.time[i];
                let day = if i == start || t.ends_with("T00:00") {
                    format!("{} ", util::fmt_day(t))
                } else {
                    String::new()
                };
                (
                    at(&h.weather_code, i),
                    at(&h.is_day, i).unwrap_or(1.0) > 0.5,
                    vec![
                        format!("{day}{}", util::fmt_hour(t, clock12).trim()),
                        util::wmo(at(&h.weather_code, i)).0.into(),
                        views::temp(at(&h.temperature_2m, i)),
                        views::temp(at(&h.apparent_temperature, i)),
                        views::pct(at(&h.precipitation_probability, i)),
                        views::precip(at(&h.precipitation, i), units),
                        views::wind(
                            at(&h.wind_speed_10m, i),
                            at(&h.wind_direction_10m, i),
                            units,
                        ),
                        views::pct(at(&h.relative_humidity_2m, i)),
                        at(&h.uv_index, i)
                            .map(|u| format!("{u:.0}"))
                            .unwrap_or_else(|| "--".into()),
                    ],
                )
            })
            .collect();
        let mut rows = Vec::with_capacity(rows_src.len());
        for (code, day, cells) in rows_src {
            let icon = self.weather_icon(code, day, 20.0);
            rows.push(TableRow {
                icon: Some(icon),
                cells,
            });
        }
        let cols = cols(&[
            ("Time", 130.0, false),
            ("Conditions", 170.0, false),
            ("Temp", 60.0, true),
            ("Feels", 60.0, true),
            ("Rain", 60.0, true),
            ("Precip", 80.0, true),
            ("Wind", 120.0, false),
            ("Humidity", 80.0, true),
            ("UV", 40.0, true),
        ]);
        let data = Rc::new(TableData {
            cols,
            rows,
            version: self.table_version(Page::Hourly, 0),
            icon: 20.0,
        });
        vec![
            panel(
                PanelStyle::Card,
                8.0,
                canvas(CanvasId::HourlyChart).fill().height(170.0),
            ),
            table("hr-table", data, self.hourly_sel).fill().fill_h(),
        ]
    }

    fn daily(&mut self) -> Vec<Node> {
        let d = self.core.data.as_ref().expect("data");
        let clock12 = self.core.clock12();
        let units = d.units;
        let day = &d.f.daily;
        let ti = d.f.today_index();
        let src: Vec<(Option<f64>, Vec<String>)> = (ti..day.time.len())
            .map(|i| {
                let t = |v: &Vec<Option<String>>| {
                    v.get(i)
                        .cloned()
                        .flatten()
                        .map(|s| views::short_time(&s, clock12))
                        .unwrap_or_else(|| "--".into())
                };
                (
                    at(&day.weather_code, i),
                    vec![
                        if i == ti {
                            "Today".into()
                        } else {
                            util::fmt_day(&day.time[i])
                        },
                        util::wmo(at(&day.weather_code, i)).0.into(),
                        views::temp(at(&day.temperature_2m_max, i)),
                        views::temp(at(&day.temperature_2m_min, i)),
                        views::pct(at(&day.precipitation_probability_max, i)),
                        views::precip(at(&day.precipitation_sum, i), units),
                        views::wind(
                            at(&day.wind_speed_10m_max, i),
                            at(&day.wind_direction_10m_dominant, i),
                            units,
                        ),
                        at(&day.uv_index_max, i)
                            .map(|u| format!("{u:.0}"))
                            .unwrap_or_else(|| "--".into()),
                        t(&day.sunrise),
                        t(&day.sunset),
                    ],
                )
            })
            .collect();
        let mut rows = Vec::new();
        for (code, cells) in src {
            let icon = self.weather_icon(code, true, 20.0);
            rows.push(TableRow {
                icon: Some(icon),
                cells,
            });
        }
        let cols = cols(&[
            ("Day", 110.0, false),
            ("Conditions", 180.0, false),
            ("High", 60.0, true),
            ("Low", 60.0, true),
            ("Rain", 60.0, true),
            ("Precip", 80.0, true),
            ("Wind", 120.0, false),
            ("UV", 40.0, true),
            ("Sunrise", 90.0, true),
            ("Sunset", 90.0, true),
        ]);
        let data = Rc::new(TableData {
            cols,
            rows,
            version: self.table_version(Page::Daily, 0),
            icon: 20.0,
        });
        let mut out = vec![table("dl-table", data, self.daily_sel).fill().fill_h()];
        if let Some(sel) = self.daily_sel {
            out.push(self.day_detail(ti + sel));
        }
        out
    }

    fn day_detail(&self, i: usize) -> Node {
        let d = self.core.data.as_ref().expect("data");
        let day = &d.f.daily;
        let units = d.units;
        let name = day
            .time
            .get(i)
            .map(|t| util::fmt_day(t))
            .unwrap_or_default();
        let feels = format!(
            "{} / {}",
            views::temp(at(&day.apparent_temperature_max, i)),
            views::temp(at(&day.apparent_temperature_min, i))
        );
        let gusts = at(&day.wind_gusts_10m_max, i)
            .map(|g| units.wind_text(g))
            .unwrap_or_else(|| "--".into());
        let daylight = at(&day.daylight_duration, i)
            .map(util::fmt_duration)
            .unwrap_or_else(|| "--".into());
        let hours = at(&day.precipitation_hours, i)
            .map(|h| format!("{h:.0} h"))
            .unwrap_or_else(|| "--".into());
        let snow = match at(&day.snowfall_sum, i) {
            Some(s) if s > 0.0 => units.snow_text(s),
            _ => "None".into(),
        };
        panel(
            PanelStyle::Card,
            14.0,
            col(
                10.0,
                vec![
                    text(
                        format!("{name}: {}", util::wmo(at(&day.weather_code, i)).0),
                        TextStyle::Heading,
                    ),
                    grid(
                        5,
                        Vec2::new(12.0, 6.0),
                        GridMode::Equal,
                        vec![
                            kv("Feels like", feels).tip(self.tip("feels")),
                            kv("Gusts", gusts).tip(self.tip("gusts")),
                            kv("Daylight", daylight).tip(self.tip("daylight")),
                            kv("Hours of rain", hours).tip(self.tip("precip")),
                            kv("Snowfall", snow),
                        ],
                    ),
                ],
            ),
        )
    }

    fn air(&mut self) -> Vec<Node> {
        let d = self.core.data.as_ref().expect("data");
        let a = match &d.aq {
            Ok(a) => a,
            Err(e) => {
                return vec![panel(
                    PanelStyle::Card,
                    20.0,
                    col(
                        6.0,
                        vec![
                            text("Air quality data is unavailable", TextStyle::Heading),
                            para(e.clone(), TextStyle::Secondary),
                        ],
                    ),
                )]
            }
        };
        let c = &a.current;
        let aqi_card =
            |name: &str, v: Option<f64>, cat: fn(f64) -> &'static str, max: f64, key: &str| {
                let (num, label, lvl) = match v {
                    Some(v) => (
                        format!("{v:.0}"),
                        cat(v).to_string(),
                        (v / max).clamp(0.0, 1.0) as f32,
                    ),
                    None => ("--".into(), "No data".into(), 0.0),
                };
                panel(
                    PanelStyle::Card,
                    16.0,
                    col(
                        8.0,
                        vec![
                            text(name, TextStyle::Caption),
                            row(
                                12.0,
                                vec![text(num, TextStyle::Hero), text(label, TextStyle::Heading)],
                            ),
                            level(lvl).fill(),
                        ],
                    ),
                )
                .tip(self.tip(key))
            };
        let us = aqi_card(
            "US AQI (EPA)",
            c.us_aqi,
            util::us_aqi_category,
            300.0,
            "us_aqi",
        );
        let eu = aqi_card(
            "European AQI (EEA)",
            c.european_aqi,
            util::eu_aqi_category,
            100.0,
            "eu_aqi",
        );
        let u = |k: &str| a.current_units.get(k).cloned().unwrap_or_default();
        let pol: Vec<Node> = [
            ("PM2.5", c.pm2_5, "pm2_5", "pm25"),
            ("PM10", c.pm10, "pm10", "pm10"),
            ("Ozone (O₃)", c.ozone, "ozone", "o3"),
            ("NO₂", c.nitrogen_dioxide, "nitrogen_dioxide", "no2"),
            ("SO₂", c.sulphur_dioxide, "sulphur_dioxide", "so2"),
            ("CO", c.carbon_monoxide, "carbon_monoxide", "co"),
        ]
        .iter()
        .map(|(label, v, unit, key)| {
            self.stat(
                label,
                v.map(|v| format!("{v:.1} {}", u(unit)))
                    .unwrap_or_else(|| "--".into()),
                key,
            )
        })
        .collect();
        let pollen: Vec<String> = [
            ("Alder", c.alder_pollen),
            ("Birch", c.birch_pollen),
            ("Grass", c.grass_pollen),
            ("Mugwort", c.mugwort_pollen),
            ("Olive", c.olive_pollen),
            ("Ragweed", c.ragweed_pollen),
        ]
        .iter()
        .filter_map(|(n, v)| v.map(|v| format!("{n} {v:.0}")))
        .collect();
        let pollen = if pollen.is_empty() {
            "Pollen: not available for this region (Europe only)".to_string()
        } else {
            format!("Pollen (grains/m³): {}", pollen.join(", "))
        };
        let cols = if self.width > 700.0 { 3 } else { 2 };
        vec![
            grid(2, Vec2::splat(12.0), GridMode::Equal, vec![us, eu]),
            text("Pollutants", TextStyle::Heading),
            grid(cols, Vec2::splat(12.0), GridMode::Equal, pol),
            para(pollen, TextStyle::Secondary),
            text(
                "Data: Copernicus Atmosphere Monitoring Service via Open-Meteo",
                TextStyle::Caption,
            ),
        ]
    }

    fn alerts(&mut self) -> Vec<Node> {
        let d = self.core.data.as_ref().expect("data");
        let clock12 = self.core.clock12();
        match &d.alerts {
            None => {
                return vec![empty(
                    "No alert service here",
                    "Weather alerts come from the US National Weather Service and are only available for US locations.",
                )]
            }
            Some(Err(e)) => return vec![empty("Alerts could not be loaded", e)],
            Some(Ok(l)) if l.is_empty() => {
                return vec![empty(
                    "No active alerts",
                    "There are no watches, warnings or advisories for this location.",
                )]
            }
            _ => {}
        }
        let list = d.alert_list();
        let sel = self.alert_sel.min(list.len() - 1);
        let rows: Vec<TableRow> = list
            .iter()
            .map(|a| TableRow {
                icon: None,
                cells: vec![
                    a.event.clone(),
                    a.severity.clone().unwrap_or_else(|| "Unknown".into()),
                    a.ends
                        .as_deref()
                        .or(a.expires.as_deref())
                        .map(|t| util::fmt_datetime(t, clock12))
                        .unwrap_or_else(|| "--".into()),
                ],
            })
            .collect();
        let data = Rc::new(TableData {
            cols: cols(&[
                ("Alert", 300.0, false),
                ("Severity", 110.0, false),
                ("Until", 200.0, false),
            ]),
            rows,
            version: self.table_version(Page::Alerts, list.len() as u64),
            icon: 0.0,
        });
        let a = &list[sel];
        let mut detail = vec![text(a.event.clone(), TextStyle::Title)];
        if let Some(h) = &a.headline {
            detail.push(para(h.clone(), TextStyle::Strong));
        }
        if let Some(area) = &a.area_desc {
            detail.push(para(format!("Areas: {area}"), TextStyle::Secondary));
        }
        if let Some(desc) = &a.description {
            detail.push(para(views::paragraphs(desc), TextStyle::Body));
        }
        if let Some(ins) = &a.instruction {
            detail.push(text("What to do", TextStyle::Heading));
            detail.push(para(views::paragraphs(ins), TextStyle::Body));
        }
        if let Some(s) = &a.sender_name {
            detail.push(text(format!("Issued by {s}"), TextStyle::Caption));
        }
        let h = (list.len().min(5) as f32 + 1.0) * 28.0 + 8.0;
        vec![
            table("al-table", data, Some(sel)).fill().height(h),
            panel(PanelStyle::Card, 18.0, col(8.0, detail)),
        ]
    }

    fn map_page(&mut self) -> Vec<Node> {
        let s = &self.core.settings;
        let mut controls = vec![
            button("map-zoom-in", "+").width(36.0),
            button("map-zoom-out", "−").width(36.0),
            button("map-here", "My location").tip(self.tip("map_here")),
            button("map-fit", "Fit places"),
            button("map-fit-events", "Fit events"),
            spacer(),
            check("map-events", "Natural events", s.map_events).tip(self.tip("eonet")),
        ];
        let mut out = vec![row(8.0, controls).fill()];
        controls = vec![check("map-radar", "Radar", self.map.radar).tip(self.tip("radar"))];
        if self.map.radar {
            controls.push(text("Opacity", TextStyle::Body).tip(self.tip("radar_opacity")));
            controls.push(
                slider(
                    "map-opacity",
                    (s.radar_opacity.clamp(10, 100) as f32 - 10.0) / 90.0,
                )
                .width(90.0),
            );
        }
        // Radar time controls: on the same row if there is room.
        if self.map.radar && self.width < 700.0 {
            out.push(row(8.0, std::mem::take(&mut controls)));
        }
        if self.map.radar {
            let playing = self.map.radar_status().playing;
            controls.extend([
                button("map-play", if playing { "Pause" } else { "Play" }).width(76.0),
                slider("map-scrub", self.map.scrub_value())
                    .fill()
                    .tip(self.tip("radar_time")),
                text(self.map.radar_label(), TextStyle::Body)
                    .width(170.0)
                    .tip(self.tip("radar_time")),
            ]);
        }
        out.push(row(8.0, controls).fill());
        out.push(canvas(CanvasId::Map).fill().fill_h());
        out
    }

    fn near_events(&self) -> Vec<String> {
        let Some(d) = &self.core.data else {
            return Vec::new();
        };
        let km = self.core.settings.events_radius_km as f64;
        self.core
            .events
            .nearby(&self.core.settings, d.loc.lat, d.loc.lon, km)
            .into_iter()
            .map(|(e, _)| e.id.clone())
            .collect()
    }

    fn events_page(&mut self) -> Vec<Node> {
        let here = self.core.here();
        let units = self.units();
        let clock12 = self.core.clock12();
        let settings = self.core.settings.clone();
        let vis = self.core.events.visible(&settings, here.as_ref());
        let feed_len = self
            .core
            .events
            .feed
            .as_ref()
            .map(|f| f.events.len())
            .unwrap_or(0);

        // Filters
        let mut cats: Vec<String> = vec!["All categories".into()];
        cats.extend(CATEGORIES.iter().map(|c| c.1.to_string()));
        let shown: Vec<usize> = CATEGORIES
            .iter()
            .enumerate()
            .filter(|(_, c)| settings.event_shown(c.0))
            .map(|(i, _)| i)
            .collect();
        let cat_sel = if shown.len() == 1 { shown[0] + 1 } else { 0 };
        let radius_items: Vec<String> = RADII
            .iter()
            .map(|r| format!("Within {}", events::radius_text(*r, units)))
            .collect();
        let radius_sel = RADII
            .iter()
            .position(|r| *r >= settings.events_radius_km)
            .unwrap_or(RADII.len() - 1);
        let sort_sel = match self.core.events.sort {
            Sort::Newest => 0,
            Sort::Nearest => 1,
            Sort::Type => 2,
        };
        let near_label = match &here {
            Some(h) => format!("Near {}", h.name.split(',').next().unwrap_or("here")),
            None => "Near this place".into(),
        };
        let a = vec![
            entry(
                "ev-search",
                self.core.events.search_text(),
                "Filter events",
                true,
            )
            .width(190.0),
            choice_enabled("ev-cat", cats, cat_sel, true),
            choice(
                "ev-sort",
                &["Newest first", "Nearest first", "By type"],
                sort_sel,
            ),
        ];
        let b = vec![
            check_enabled("ev-near", near_label, settings.events_near, here.is_some()),
            choice_enabled("ev-radius", radius_items, radius_sel, settings.events_near),
            spacer(),
            button("ev-refresh", "Refresh"),
        ];
        // One row on wide windows, two on narrower ones.
        let filters = if self.width > 1180.0 {
            row(8.0, a.into_iter().chain(b).collect())
        } else {
            col(
                8.0,
                vec![
                    row(8.0, a.into_iter().chain([spacer()]).collect()),
                    row(8.0, b),
                ],
            )
        };
        let status = match (&self.core.events.error, self.core.events.loading()) {
            (_, true) if feed_len == 0 => "Loading natural events from NASA EONET…".to_string(),
            (Some(e), _) if feed_len == 0 => format!("Could not load natural events: {e}"),
            _ => format!(
                "{} of {} events  ·  NASA EONET  ·  updated {}",
                vis.len(),
                feed_len,
                self.core.events.age_text()
            ),
        };

        // Table
        let mut rows = Vec::with_capacity(vis.len());
        let mut ids = Vec::with_capacity(vis.len());
        let mut sel = None;
        for (k, (i, dist)) in vis.iter().enumerate() {
            let e = &self.core.events.feed.as_ref().expect("feed").events[*i];
            let cells = vec![
                e.title.clone(),
                e.category_name().to_string(),
                if dist.is_nan() {
                    "--".into()
                } else {
                    eonet::distance_text(
                        e,
                        here.as_ref().map(|h| h.lat).unwrap_or(0.0),
                        here.as_ref().map(|h| h.lon).unwrap_or(0.0),
                        units,
                    )
                },
                events::day(e.updated()),
                if e.is_open() {
                    "Ongoing".into()
                } else {
                    "Closed".into()
                },
            ];
            if self.core.events.selected.as_deref() == Some(e.id.as_str()) {
                sel = Some(k);
            }
            ids.push((e.id.clone(), e.category.clone()));
            rows.push(TableRow { icon: None, cells });
        }
        for (k, (_, cat)) in ids.iter().enumerate() {
            rows[k].icon = Some(self.event_icon(cat, 20.0));
        }
        let data = Rc::new(TableData {
            cols: cols(&[
                ("Event", 300.0, false),
                ("Type", 150.0, false),
                ("Distance", 110.0, true),
                ("Updated", 110.0, false),
                ("Status", 80.0, false),
            ]),
            rows,
            version: self.table_version(
                Page::Events,
                hash((
                    &ids.iter().map(|x| &x.0).collect::<Vec<_>>(),
                    &here.as_ref().map(|h| h.name.clone()),
                )),
            ),
            icon: 20.0,
        });
        let mut out = vec![
            filters,
            text(status, TextStyle::Caption),
            table("ev-table", data, sel).fill().fill_h(),
        ];
        // Details
        if let Some(e) = self
            .core
            .events
            .selected
            .as_deref()
            .and_then(|id| self.core.events.get(id))
        {
            let mut meta = vec![e.category_name().to_string()];
            if let Some(s) = e.start() {
                meta.push(format!("since {}", events::day(s)));
            }
            if let Some((v, u)) = e.magnitude() {
                meta.push(eonet::magnitude_text(v, u, units));
            }
            if let Some(h) = &here {
                meta.push(format!(
                    "{} from {}",
                    eonet::distance_text(e, h.lat, h.lon, units),
                    h.name.split(',').next().unwrap_or("")
                ));
            }
            let _ = clock12;
            let mut btns = vec![button_kind(
                "ev-show-map",
                "Show on Map",
                BtnKind::Primary,
                true,
            )];
            for (k, (src, _)) in e.sources.iter().enumerate().take(3) {
                btns.push(link(&format!("ev-src:{k}"), events::source_name(src)));
            }
            let mut detail = vec![
                text(e.title.clone(), TextStyle::Heading),
                text(meta.join("  ·  "), TextStyle::Secondary),
            ];
            if let Some(desc) = e.description.as_ref().filter(|d| !d.trim().is_empty()) {
                detail.push(para(desc.clone(), TextStyle::Body));
            }
            detail.push(row(8.0, btns));
            out.push(panel(PanelStyle::Card, 14.0, col(6.0, detail)));
        }
        out
    }

    // ----------------------------------------------------------- settings

    fn setting_row(&self, label: &str, control: Node, tip: Option<String>) -> Node {
        row(
            12.0,
            vec![text(label, TextStyle::Body).tip(tip), spacer(), control],
        )
        .fill()
    }

    fn section(&self, title: &str, rows: Vec<Node>) -> Node {
        let mut kids = Vec::new();
        for (i, r) in rows.into_iter().enumerate() {
            if i > 0 {
                kids.push(separator());
            }
            kids.push(r);
        }
        col(
            8.0,
            vec![
                text(title, TextStyle::Heading),
                panel(PanelStyle::Card, 14.0, col(10.0, kids)),
            ],
        )
    }

    pub fn settings_page(&mut self) -> Vec<Node> {
        let s = self.core.settings.clone();
        let units = self.units();
        let season = crate::app_core::holiday_season();

        // Appearance
        let mut themes: Vec<String> = vec!["System (native look)".into()];
        themes.extend(self.retro.iter().map(|t| t.name.to_string()));
        let appearance = Appearance::ALL
            .iter()
            .position(|a| *a == s.appearance)
            .unwrap_or(0);
        let scene_sel = SCENES
            .iter()
            .position(|x| x.0 == s.holiday_scene)
            .unwrap_or(0);
        let mut look_rows = vec![
            self.setting_row(
                "Theme",
                choice_enabled("set-theme", themes, self.theme_pick, true),
                None,
            ),
            self.theme_preview(),
            self.setting_row(
                "Appearance",
                choice(
                    "set-appearance",
                    &Appearance::ALL.map(|a| a.label()),
                    appearance,
                ),
                None,
            ),
            self.setting_row(
                "Holiday scene",
                choice_enabled(
                    "set-scene",
                    SCENES.iter().map(|x| x.2.to_string()).collect(),
                    if season { scene_sel } else { 0 },
                    season,
                ),
                None,
            ),
        ];
        look_rows.push(text(
            if season {
                "Holiday scenes appear above every page from November 1 to January 31."
            } else {
                "Holiday scenes are available from November 1 to January 31."
            },
            TextStyle::Caption,
        ));

        // Units and time
        let clock = match s.clock12 {
            None => 0,
            Some(true) => 1,
            Some(false) => 2,
        };
        let refresh = REFRESH
            .iter()
            .position(|r| r.0 == s.refresh_mins)
            .unwrap_or(3);
        let labels = settings::quick_unit_labels(s.units, self.core.auto_units());
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        let mut unit_rows = vec![self.setting_row(
            "Quick select",
            choice("set-units", &labels, settings::quick_units(s.units)),
            None,
        )];
        for (k, kind) in units::KINDS.iter().enumerate() {
            let items: Vec<&str> = kind.choices.iter().map(|c| c.1).collect();
            unit_rows.push(self.setting_row(
                kind.title,
                choice(&format!("set-unit:{k}"), &items, units.get(k)),
                None,
            ));
        }
        let time_rows = vec![
            self.setting_row(
                "Clock",
                choice("set-clock", &["Automatic", "12-hour", "24-hour"], clock),
                None,
            ),
            self.setting_row(
                "US forecasts from",
                choice(
                    "set-us-source",
                    &[Source::OpenMeteo, Source::Nws].map(Source::name),
                    (s.us_source == Source::Nws) as usize,
                )
                .tip(self.tip("us_source")),
                None,
            ),
            self.setting_row(
                "Refresh forecast",
                choice("set-refresh", &REFRESH.map(|r| r.1), refresh),
                None,
            ),
            self.setting_row(
                "When the app starts, open",
                choice(
                    "set-startup",
                    &Startup::ALL.map(Startup::label),
                    Startup::ALL
                        .iter()
                        .position(|x| *x == s.startup)
                        .unwrap_or(0),
                ),
                None,
            ),
            check(
                "set-tooltips",
                "Explain weather terms when you hover over them",
                s.tooltips,
            ),
        ];

        // Notifications
        let delivery = match s.delivery {
            Delivery::System => 0,
            Delivery::BuiltIn => 1,
            Delivery::Both => 2,
            Delivery::Off => 3,
        };
        let rain = RAIN
            .iter()
            .position(|r| *r >= s.rain_threshold)
            .unwrap_or(RAIN.len() - 1);
        let on = s.delivery != Delivery::Off;
        let note_rows = vec![
            self.setting_row(
                "Show notifications",
                choice(
                    "set-delivery",
                    &["As system notifications", "In this window", "Both", "Off"],
                    delivery,
                ),
                None,
            ),
            check_enabled(
                "set-alerts",
                "Severe weather alerts (US)",
                s.notify_alerts,
                on,
            ),
            row(
                12.0,
                vec![
                    check_enabled("set-rain", "Rain starting soon", s.notify_rain, on),
                    spacer(),
                    choice_enabled(
                        "set-rain-threshold",
                        RAIN.iter()
                            .map(|r| format!("{r}% chance or more"))
                            .collect(),
                        rain,
                        on && s.notify_rain,
                    ),
                ],
            )
            .fill(),
            check_enabled(
                "set-freeze",
                "Freezing temperatures tonight",
                s.notify_freeze,
                on,
            ),
            check_enabled("set-uv", "High UV index today", s.notify_uv, on),
            check_enabled(
                "set-sound",
                "Play the system notification sound",
                s.sound,
                on,
            ),
            row(
                8.0,
                vec![button_kind(
                    "set-test",
                    "Send a test notification",
                    BtnKind::Normal,
                    on,
                )],
            ),
        ];

        // Natural events
        let nr = NOTIFY_RADII
            .iter()
            .position(|r| *r >= s.events_notify_km)
            .unwrap_or(NOTIFY_RADII.len() - 1);
        let er = EVENT_REFRESH
            .iter()
            .position(|r| *r >= s.events_refresh_mins)
            .unwrap_or(2);
        let ev_rows = vec![
            row(
                12.0,
                vec![
                    check(
                        "set-ev-notify",
                        "Notify me about new events near my places",
                        s.events_notify,
                    ),
                    spacer(),
                    choice_enabled(
                        "set-ev-km",
                        NOTIFY_RADII
                            .iter()
                            .map(|r| format!("Within {}", events::radius_text(*r, units)))
                            .collect(),
                        nr,
                        s.events_notify,
                    ),
                ],
            )
            .fill(),
            self.setting_row(
                "Check for new events",
                choice_enabled(
                    "set-ev-refresh",
                    EVENT_REFRESH
                        .iter()
                        .map(|m| {
                            if *m >= 60 {
                                format!("Every {} h", m / 60)
                            } else {
                                format!("Every {m} minutes")
                            }
                        })
                        .collect(),
                    er,
                    true,
                ),
                None,
            ),
        ];

        // Places
        self.places = self.place_list();
        let mut place_rows = Vec::new();
        let cur = self.core.current_fav();
        place_rows.push(
            row(
                8.0,
                vec![
                    text(
                        match &cur {
                            Some(c) => format!("Showing {}", c.name),
                            None => "No place loaded".into(),
                        },
                        TextStyle::Body,
                    ),
                    spacer(),
                    button_kind(
                        "set-home",
                        "Make this my home",
                        BtnKind::Normal,
                        cur.is_some(),
                    ),
                ],
            )
            .fill(),
        );
        if self.places.is_empty() {
            place_rows.push(text(
                "No favorites yet. Use the star in the toolbar to add the current place.",
                TextStyle::Secondary,
            ));
        }
        for (i, p) in self.places.iter().enumerate() {
            place_rows.push(
                row(
                    8.0,
                    vec![
                        text(
                            if p.home {
                                format!("{} (home)", p.fav.name)
                            } else {
                                p.fav.name.clone()
                            },
                            TextStyle::Body,
                        ),
                        spacer(),
                        button(&format!("set-go:{i}"), "Show"),
                        button(&format!("set-remove:{i}"), "Remove"),
                    ],
                )
                .fill(),
            );
        }

        // Updates
        let uv = self.core.updater.view(s.updates);
        let mode = UpdateMode::ALL
            .iter()
            .position(|m| *m == s.updates)
            .unwrap_or(0);
        let mut upd_buttons = Vec::new();
        if uv.can_check {
            upd_buttons.push(button("upd-check", "Check now"));
        }
        if uv.can_install {
            upd_buttons.push(button_kind(
                "upd-install",
                "Install now",
                BtnKind::Primary,
                true,
            ));
        }
        if uv.can_restart {
            upd_buttons.push(button_kind(
                "upd-restart",
                "Restart now",
                BtnKind::Primary,
                true,
            ));
        }
        if uv.notes.is_some() {
            upd_buttons.push(button("upd-notes", "Release notes"));
        }
        let update_rows = vec![
            self.setting_row(
                "New versions",
                choice(
                    "set-updates",
                    &UpdateMode::ALL.map(|m| m.label()),
                    mode,
                ),
                None,
            ),
            para(uv.status, TextStyle::Body),
            row(8.0, upd_buttons),
            para(
                "Updates come from the project's GitHub releases. Each download is checked against the SHA-256 checksum GitHub publishes for it before anything is replaced.",
                TextStyle::Caption,
            ),
        ];

        let about = vec![
            text(format!("Weather {}", env!("CARGO_PKG_VERSION")), TextStyle::Strong),
            para(
                "Forecasts and air quality: Open-Meteo. US alerts, and US forecasts if chosen in Settings: National Weather Service. Natural events: NASA EONET. Map and place names for My location: OpenStreetMap contributors. Location estimates: GeoJS. Radar: NOAA NWS via Iowa Environmental Mesonet, Environment and Climate Change Canada, Deutscher Wetterdienst.",
                TextStyle::Secondary,
            ),
        ];

        let mut out = vec![];
        if !self.mac {
            out.push(text("Settings", TextStyle::Title));
        }
        out.push(self.section("Appearance", look_rows));
        out.push(self.section("Units of measurement", unit_rows));
        out.push(self.section("Time and forecast", time_rows));
        out.push(self.section("Notifications", note_rows));
        out.push(self.section("Natural events", ev_rows));
        out.push(self.section("Places", place_rows));
        out.push(self.section("Updates", update_rows));
        out.push(self.section("About", about));
        out
    }

    // ------------------------------------------------------------- events

    fn save(&mut self) {
        self.core.save_settings();
    }

    /// Show everything in the units now chosen.
    fn units_changed(&mut self) {
        self.core.apply_units();
        self.map_surface.invalidate();
        self.scene.invalidate();
        self.chart.invalidate();
    }

    /// Picture and description of the theme picked in the list, with the
    /// button that switches to it.
    fn theme_preview(&mut self) -> Node {
        let picked = self
            .theme_pick
            .checked_sub(1)
            .and_then(|i| self.retro.get(i));
        let th = picked.unwrap_or(&self.th).clone();
        let system = th.id == theme::SYSTEM;
        let units = self.core.units();
        let clock12 = self.core.clock12();
        let w = (self.width - 80.0).clamp(420.0, 600.0).round();
        let key = hash((
            th.id,
            self.look.dark,
            format!("{:?}", self.look.accent),
            units,
            clock12,
            w as u32,
            (self.scale * 100.0) as u32,
        ));
        if self.preview.as_ref().map(|p| p.0) != Some(key) {
            const WINDOW: f32 = 250.0;
            const ICONS: f32 = 66.0;
            let opts = preview::Options {
                mac: self.mac,
                units,
                clock12,
            };
            let size = Vec2::new(w, WINDOW + ICONS + 26.0);
            let img = self
                .preview_surface
                .render(size, self.scale, None, |ui, r| {
                    let r = r.shrink2(Vec2::new(8.0, 6.0));
                    let win = r.with_max_y(r.top() + WINDOW);
                    preview::window(ui, win, &th, &opts);
                    preview::icon_strip(ui, r.with_min_y(r.bottom() - ICONS), &th);
                });
            self.preview = Some((key, img));
        }
        let img = self.preview.as_ref().expect("just painted").1.clone();
        let mut kids = vec![
            image(img),
            para(theme::describe(th.id), TextStyle::Body).fill(),
        ];
        kids.push(if system {
            text("This is the look you are using now.", TextStyle::Caption)
        } else {
            row(
                12.0,
                vec![
                    button_kind("use-theme", "Use this theme", BtnKind::Primary, true),
                    text("The app restarts to change its look.", TextStyle::Caption),
                ],
            )
        });
        col(10.0, kids).fill()
    }

    /// Handle an event from a control. `key` is the control's key.
    pub fn on(&mut self, key: &str, ev: Ev) -> Vec<Effect> {
        let mut fx = vec![Effect::Rebuild];
        let (base, arg) = key.split_once(':').unwrap_or((key, ""));
        let sel = |ev: &Ev| match ev {
            Ev::Select(i) | Ev::Activate(i) => Some(*i),
            _ => None,
        };
        let on = |ev: &Ev| match ev {
            Ev::Toggle(b) => *b,
            _ => false,
        };
        match base {
            // ---- toolbar and navigation
            "nav" => {
                let items = self.sidebar();
                match sel(&ev).and_then(|i| items.get(i)) {
                    Some(it) if it.page != self.page => {
                        self.page = it.page;
                        fx.push(Effect::Chrome);
                    }
                    _ => return Vec::new(),
                }
            }
            "page" => {
                if let Some(p) = Page::ALL.iter().find(|p| p.label() == arg) {
                    self.page = *p;
                    fx.push(Effect::Chrome);
                }
            }
            "tb-search" => match ev {
                Ev::Text(t) => {
                    self.core.query = t;
                    return Vec::new();
                }
                Ev::Submit(t) => {
                    self.core.query = t;
                    self.core.error = None;
                    self.core.search();
                    fx.push(Effect::Chrome);
                }
                _ => {}
            },
            "tb-refresh" => {
                self.core.error = None;
                self.core.refresh();
                fx.push(Effect::Chrome);
            }
            "tb-here" => {
                self.core.locate(crate::app_core::LocateFor::Weather);
                fx.push(Effect::Chrome);
            }
            "tb-fav" => {
                self.core.toggle_favorite();
                fx.push(Effect::Chrome);
            }
            "tb-place" => {
                if let Some(i) = sel(&ev) {
                    if let Some(p) = self.place_list().get(i) {
                        let f = p.fav.clone();
                        self.core.go_to(&f);
                    }
                }
                fx.push(Effect::Chrome);
            }
            "tb-settings" => fx.push(Effect::SettingsWindow),
            "welcome-search" => fx.push(Effect::FocusSearch),
            "banner-alerts" => {
                self.page = Page::Alerts;
                fx.push(Effect::Chrome);
            }
            "ov-hourly" => {
                self.page = Page::Hourly;
                fx.push(Effect::Chrome);
            }
            "ov-daily" => {
                self.page = Page::Daily;
                fx.push(Effect::Chrome);
            }
            "ov-events" => {
                self.page = Page::Events;
                fx.push(Effect::Chrome);
            }
            "ov-event" => {
                self.core.events.select(arg.to_string());
                self.page = Page::Events;
                fx.push(Effect::Chrome);
            }

            // ---- tables
            "hr-table" => self.hourly_sel = sel(&ev),
            "dl-table" => self.daily_sel = sel(&ev),
            "al-table" => self.alert_sel = sel(&ev).unwrap_or(0),

            // ---- map
            "map-zoom-in" => self.map_cmd(MapCmd::Zoom(1.0)),
            "map-zoom-out" => self.map_cmd(MapCmd::Zoom(-1.0)),
            "map-here" => match self.core.recent_position() {
                Some(p) => {
                    self.map.go_to(p.lat, p.lon, p.accuracy_m);
                    self.map_surface.invalidate();
                }
                None => {
                    self.core.locate(crate::app_core::LocateFor::Map);
                    fx.push(Effect::Chrome);
                }
            },
            "map-fit" => self.map_cmd(MapCmd::FitPlaces),
            "map-fit-events" => {
                self.core.settings.map_events = true;
                self.save();
                self.map_cmd(MapCmd::FitEvents);
            }
            "map-radar" => {
                self.map.radar = on(&ev);
                self.map_surface.invalidate();
            }
            "map-play" => {
                self.map.toggle_play();
                self.map_surface.invalidate();
            }
            "map-scrub" => {
                if let Ev::Value(v) = ev {
                    self.map.scrub(v);
                    self.map_surface.invalidate();
                }
            }
            "map-opacity" => {
                if let Ev::Value(v) = ev {
                    self.core.settings.radar_opacity = (10.0 + v * 90.0).round() as u32;
                    self.save();
                    self.map_surface.invalidate();
                }
                return Vec::new();
            }
            "map-events" => {
                self.core.settings.map_events = on(&ev);
                self.save();
                self.map_surface.invalidate();
            }

            // ---- natural events
            "ev-search" => {
                if let Ev::Text(t) | Ev::Submit(t) = ev {
                    self.core.events.set_search(t);
                }
            }
            "ev-cat" => {
                if let Some(i) = sel(&ev) {
                    self.core.settings.events_hidden = if i == 0 {
                        Vec::new()
                    } else {
                        CATEGORIES
                            .iter()
                            .enumerate()
                            .filter(|(k, _)| *k != i - 1)
                            .map(|(_, c)| c.0.to_string())
                            .collect()
                    };
                    self.save();
                    self.map_surface.invalidate();
                }
            }
            "ev-sort" => {
                self.core.events.sort = match sel(&ev) {
                    Some(1) => Sort::Nearest,
                    Some(2) => Sort::Type,
                    _ => Sort::Newest,
                };
            }
            "ev-near" => {
                self.core.settings.events_near = on(&ev);
                self.save();
            }
            "ev-radius" => {
                if let Some(i) = sel(&ev) {
                    self.core.settings.events_radius_km = RADII[i.min(RADII.len() - 1)];
                    self.save();
                }
            }
            "ev-refresh" => self.core.refresh_events(),
            "ev-table" => {
                if let Some(i) = sel(&ev) {
                    let here = self.core.here();
                    let settings = self.core.settings.clone();
                    let vis = self.core.events.visible(&settings, here.as_ref());
                    if let Some((k, _)) = vis.get(i) {
                        let id = self.core.events.feed.as_ref().expect("feed").events[*k]
                            .id
                            .clone();
                        self.core.events.selected = Some(id);
                        if matches!(ev, Ev::Activate(_)) {
                            self.show_selected_event_on_map();
                            fx.push(Effect::Chrome);
                        }
                    }
                }
            }
            "ev-show-map" => {
                self.show_selected_event_on_map();
                fx.push(Effect::Chrome);
            }
            "ev-src" => {
                if let Some(e) = self
                    .core
                    .events
                    .selected
                    .as_deref()
                    .and_then(|id| self.core.events.get(id))
                {
                    if let Some((_, url)) = arg.parse::<usize>().ok().and_then(|k| e.sources.get(k))
                    {
                        fx.push(Effect::OpenUrl(url.clone()));
                    }
                }
            }

            // ---- updates
            "set-updates" => {
                if let Some(i) = sel(&ev) {
                    self.core.settings.updates = UpdateMode::ALL[i.min(2)];
                    self.save();
                }
            }
            "upd-check" => {
                let auto = self.core.settings.updates == UpdateMode::Auto;
                self.core.updater.check_now(auto);
            }
            "upd-install" => self.core.updater.install_now(),
            "upd-restart" => {
                if let Some(p) = self.core.updater.restart_path() {
                    return vec![Effect::Restart(p)];
                }
            }
            "upd-notes" => {
                if let Some(u) = self.core.updater.view(self.core.settings.updates).notes {
                    fx.push(Effect::OpenUrl(u));
                }
            }

            // ---- settings
            "set-theme" => {
                if let Some(i) = sel(&ev) {
                    self.theme_pick = i.min(self.retro.len());
                }
            }
            "use-theme" => {
                if let Some(t) = self
                    .theme_pick
                    .checked_sub(1)
                    .and_then(|i| self.retro.get(i))
                {
                    self.core.cfg.theme = Some(t.id.to_string());
                    self.core.save_cfg();
                    return vec![Effect::Relaunch];
                }
            }
            "set-appearance" => {
                if let Some(i) = sel(&ev) {
                    self.core.settings.appearance = Appearance::ALL[i.min(2)];
                    self.save();
                    fx.push(Effect::Appearance);
                }
            }
            "set-scene" => {
                if let Some(i) = sel(&ev) {
                    self.core.settings.holiday_scene = SCENES[i.min(SCENES.len() - 1)].0;
                    self.save();
                    self.scene.invalidate();
                    fx.push(Effect::Chrome);
                }
            }
            "set-units" => {
                if let Some(i) = sel(&ev) {
                    self.core.settings.units = match i {
                        0 => None,
                        1 => Some(Units::IMPERIAL),
                        2 => Some(Units::METRIC),
                        _ => self.core.settings.units,
                    };
                    self.save();
                    self.units_changed();
                }
            }
            "set-unit" => {
                if let (Some(i), Ok(k)) = (sel(&ev), arg.parse::<usize>()) {
                    let mut u = self.core.units();
                    u.set(k, i);
                    self.core.settings.units = Some(u);
                    self.save();
                    self.units_changed();
                }
            }
            "set-us-source" => {
                if let Some(i) = sel(&ev) {
                    let pick = if i == 1 {
                        Source::Nws
                    } else {
                        Source::OpenMeteo
                    };
                    if pick != self.core.settings.us_source {
                        self.core.settings.us_source = pick;
                        self.save();
                        if self.core.data.is_some() {
                            self.core.refresh();
                        }
                    }
                }
            }
            "set-clock" => {
                if let Some(i) = sel(&ev) {
                    self.core.settings.clock12 = match i {
                        1 => Some(true),
                        2 => Some(false),
                        _ => None,
                    };
                    self.save();
                    self.chart.invalidate();
                    fx.push(Effect::Chrome);
                }
            }
            "set-refresh" => {
                if let Some(i) = sel(&ev) {
                    self.core.settings.refresh_mins = REFRESH[i.min(REFRESH.len() - 1)].0;
                    self.save();
                }
            }
            "set-startup" => {
                if let Some(i) = sel(&ev) {
                    self.core.settings.startup = Startup::ALL[i.min(Startup::ALL.len() - 1)];
                    self.save();
                }
            }
            "set-tooltips" => {
                self.core.settings.tooltips = on(&ev);
                glossary::set_enabled(self.core.settings.tooltips);
                self.save();
            }
            "set-delivery" => {
                if let Some(i) = sel(&ev) {
                    self.core.settings.delivery = match i {
                        0 => Delivery::System,
                        1 => Delivery::BuiltIn,
                        2 => Delivery::Both,
                        _ => Delivery::Off,
                    };
                    self.save();
                }
            }
            "set-alerts" => {
                self.core.settings.notify_alerts = on(&ev);
                self.save();
            }
            "set-rain" => {
                self.core.settings.notify_rain = on(&ev);
                self.save();
            }
            "set-rain-threshold" => {
                if let Some(i) = sel(&ev) {
                    self.core.settings.rain_threshold = RAIN[i.min(RAIN.len() - 1)];
                    self.save();
                }
            }
            "set-freeze" => {
                self.core.settings.notify_freeze = on(&ev);
                self.save();
            }
            "set-uv" => {
                self.core.settings.notify_uv = on(&ev);
                self.save();
            }
            "set-sound" => {
                self.core.settings.sound = on(&ev);
                self.save();
            }
            "set-test" => {
                let s = &self.core.settings;
                let os = s.delivery.system();
                fx.push(Effect::Notify {
                    note: Note {
                        title: "Test notification".into(),
                        body: "This is how weather notifications will look and sound.".into(),
                        severe: false,
                        is_alert: false,
                        event: None,
                        update: false,
                    },
                    os,
                    popup: s.delivery.builtin(),
                    sound: s.sound && !os,
                });
            }
            "set-ev-notify" => {
                self.core.settings.events_notify = on(&ev);
                self.save();
            }
            "set-ev-km" => {
                if let Some(i) = sel(&ev) {
                    self.core.settings.events_notify_km =
                        NOTIFY_RADII[i.min(NOTIFY_RADII.len() - 1)];
                    self.save();
                }
            }
            "set-ev-refresh" => {
                if let Some(i) = sel(&ev) {
                    self.core.settings.events_refresh_mins =
                        EVENT_REFRESH[i.min(EVENT_REFRESH.len() - 1)];
                    self.save();
                }
            }
            "set-home" => {
                self.core.save_home();
                fx.push(Effect::Chrome);
            }
            "set-go" => {
                if let Some(p) = arg.parse::<usize>().ok().and_then(|i| self.places.get(i)) {
                    let f = p.fav.clone();
                    self.core.go_to(&f);
                    if !self.mac {
                        self.page = Page::Overview;
                    }
                    fx.push(Effect::Chrome);
                }
            }
            "set-remove" => {
                if let Some(p) = arg.parse::<usize>().ok().and_then(|i| self.places.get(i)) {
                    let fav = p.fav.clone();
                    if p.home {
                        self.core.cfg.set_home(None);
                    }
                    self.core
                        .cfg
                        .favorites
                        .retain(|f| !settings::same_place(f, &fav));
                    self.core.save_cfg();
                    fx.push(Effect::Chrome);
                }
            }
            _ => return Vec::new(),
        }
        fx
    }

    fn map_cmd(&mut self, c: MapCmd) {
        self.map.command(c);
        self.map_surface.invalidate();
    }

    fn show_selected_event_on_map(&mut self) {
        let Some(id) = self.core.events.selected.clone() else {
            return;
        };
        let Some(e) = self.core.events.get(&id) else {
            return;
        };
        let pts: Vec<(f64, f64)> = e
            .fixes
            .iter()
            .map(|f| (f.lat, f.lon))
            .chain(e.outline.iter().copied())
            .collect();
        self.map.focus(&pts);
        self.map.selected_event = Some(id);
        if !self.core.settings.map_events {
            self.core.settings.map_events = true;
            self.save();
        }
        self.map_surface.invalidate();
        self.page = Page::Map;
    }

    /// A notification was clicked: show what it is about.
    /// Show what a clicked notification is about. Returns true when the
    /// front end should open its separate Settings window (macOS).
    pub fn open_note(&mut self, note: &Note) -> bool {
        if note.update {
            if self.mac {
                return true;
            }
            self.page = Page::Settings;
        } else if let Some(id) = note.event.as_ref().filter(|s| !s.is_empty()) {
            self.core.events.select(id.clone());
            self.page = Page::Events;
        } else if note.event.is_some() {
            self.page = Page::Events;
        } else if note.is_alert {
            self.page = Page::Alerts;
        } else {
            self.page = Page::Overview;
        }
        false
    }
}

fn cols(c: &[(&str, f32, bool)]) -> Vec<TableCol> {
    c.iter()
        .map(|(t, w, r)| TableCol {
            title: t.to_string(),
            width: *w,
            right: *r,
        })
        .collect()
}

fn kv(label: &str, value: String) -> Node {
    col(
        2.0,
        vec![
            text(label, TextStyle::Caption),
            text(value, TextStyle::Strong),
        ],
    )
}

fn empty(title: &str, body: &str) -> Node {
    panel(
        PanelStyle::Card,
        24.0,
        col(
            6.0,
            vec![
                text(title, TextStyle::Heading),
                para(body, TextStyle::Secondary),
            ],
        ),
    )
}

fn age(secs: f64) -> String {
    let m = (secs / 60.0) as i64;
    match m {
        0 => "just now".into(),
        1 => "1 minute ago".into(),
        2..=59 => format!("{m} minutes ago"),
        _ => format!("{} h ago", m / 60),
    }
}

/// A six-armed snowflake for the festive sidebar header.
fn snowflake(p: &eframe::egui::Painter, r: Rect, col: Color32) {
    use eframe::egui::Stroke;
    let c = r.center();
    let rad = r.width() * 0.45;
    let st = Stroke::new(r.width() / 12.0, col);
    for k in 0..6 {
        let a = k as f32 * std::f32::consts::PI / 3.0;
        let d = Vec2::new(a.cos(), a.sin());
        let tip = c + d * rad;
        p.line_segment([c, tip], st);
        let mid = c + d * rad * 0.6;
        for s in [-1.0f32, 1.0] {
            let b = a + s * 0.7;
            p.line_segment([mid, mid + Vec2::new(b.cos(), b.sin()) * rad * 0.3], st);
        }
    }
    let _ = Pos2::ZERO;
}
