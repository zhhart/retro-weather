//! Application state and logic shared by every front end: the retro (egui)
//! interface and the native macOS, Windows and GTK interfaces.
//!
//! The core owns the configuration, settings, current forecast, natural
//! events feed and notification rules. Front ends call `tick` regularly
//! (each frame or from a timer) and deliver the notes it returns.

use crate::events;
use crate::locate::{self, Position};
use crate::map;
use crate::notify::{self, Note};
use crate::settings::{self, Settings, Startup, LAST_PLACE};
use crate::updates::Updater;
use crate::views::Data;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};
use weather::api::Client;
use weather::config::{Config, Favorite};
use weather::location::{imperial_country, maybe_us, resolve_query, Location};
use weather::units::Units;

/// Called from worker threads when a result is ready, so the front end can
/// wake up (egui: request a repaint).
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// How long to show why "My location" failed.
const LOCATE_ERROR: Duration = Duration::from_secs(20);

/// What "My location" was pressed for.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum LocateFor {
    /// Show the forecast for where the computer is.
    Weather,
    /// Move the map there.
    Map,
}

pub enum Target {
    Query(String),
    Loc(Location),
}

/// What changed during a `tick`.
#[derive(Default)]
pub struct Update {
    pub data_changed: bool,
    pub events_changed: bool,
    pub error_changed: bool,
    /// "My location" finished (found or not).
    pub position_changed: bool,
    /// The map should move to `Core::position`.
    pub show_position: bool,
    /// Update check / download state changed.
    pub update_changed: bool,
    pub notes: Vec<Note>,
}

impl Update {
    #[allow(dead_code)]
    pub fn any(&self) -> bool {
        self.data_changed
            || self.events_changed
            || self.error_changed
            || self.position_changed
            || self.update_changed
            || !self.notes.is_empty()
    }
}

pub struct Core {
    pub cfg: Config,
    pub settings: Settings,
    pub client: Client,
    pub watcher: notify::Watcher,
    pub events: events::Events,
    /// Text in the location box.
    pub query: String,
    pub data: Option<Data>,
    rx: Option<Receiver<Result<Data, String>>>,
    /// Where the computer is, once "My location" has found it.
    pub position: Option<Position>,
    locating: Option<(Receiver<Result<Position, String>>, LocateFor)>,
    /// `error` is about "My location"; it goes away by itself.
    locate_failed: bool,
    pub loading_since: Option<Instant>,
    pub last_fetch: Option<Instant>,
    pub error: Option<(String, Instant)>,
    pub notice: Option<(String, Instant)>,
    /// New releases from GitHub.
    pub updater: Updater,
    wake: Wake,
}

pub fn fav_to_loc(f: &Favorite) -> Location {
    Location {
        name: f.name.clone(),
        lat: f.lat,
        lon: f.lon,
        country_code: f.country_code.clone(),
    }
}

pub fn loc_to_fav(l: &Location) -> Favorite {
    Favorite {
        name: l.name.clone(),
        lat: l.lat,
        lon: l.lon,
        country_code: l.country_code.clone(),
    }
}

/// "Wildfires" -> "wildfire" (for notification titles).
pub fn singular(category: &str) -> String {
    let c = category.to_lowercase();
    match c.as_str() {
        "wildfires" => "wildfire".into(),
        "severe storms" => "severe storm".into(),
        "volcanoes" => "volcano".into(),
        "floods" => "flood".into(),
        "earthquakes" => "earthquake".into(),
        "landslides" => "landslide".into(),
        "temperature extremes" => "temperature extreme".into(),
        "manmade" | "man-made" => "man-made event".into(),
        _ => format!("{c} event"),
    }
}

impl Core {
    pub fn new(wake: Wake) -> Self {
        let cfg = Config::load();
        let settings = Settings::load(&cfg);
        Core {
            cfg,
            settings,
            client: Client::new(),
            watcher: notify::Watcher::default(),
            events: events::Events::new(),
            query: String::new(),
            data: None,
            rx: None,
            position: None,
            locating: None,
            locate_failed: false,
            loading_since: None,
            last_fetch: None,
            error: None,
            notice: None,
            updater: Updater::new(wake.clone()),
            wake,
        }
    }

    /// Load the place given on the command line, else the one chosen in Settings.
    pub fn start(&mut self, initial: Option<String>) {
        if let Some(q) = initial {
            self.query = q.clone();
            self.fetch(Target::Query(q));
        } else if let Some(place) = self.settings.startup_place(&self.cfg) {
            self.go_to(&place);
        }
        // For screenshots: press "My location" at once.
        match std::env::var("WEATHER_LOCATE").as_deref() {
            Ok("weather") => self.locate(LocateFor::Weather),
            Ok("map") => self.locate(LocateFor::Map),
            _ => {}
        }
    }

    pub fn clock12(&self) -> bool {
        self.settings
            .clock12
            .unwrap_or_else(|| self.units().fahrenheit())
    }

    pub fn current_fav(&self) -> Option<Favorite> {
        self.data.as_ref().map(|d| loc_to_fav(&d.loc))
    }

    pub fn is_favorite(&self) -> bool {
        self.current_fav()
            .map(|c| {
                self.cfg
                    .favorites
                    .iter()
                    .any(|f| settings::same_place(f, &c))
            })
            .unwrap_or(false)
    }

    pub fn toggle_favorite(&mut self) {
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

    pub fn save_home(&mut self) {
        let Some(c) = self.current_fav() else { return };
        self.cfg.set_home(Some(&c));
        self.say(format!("{} is now your home location", c.name));
        self.save_cfg();
    }

    pub fn save_cfg(&mut self) {
        if let Err(e) = self.cfg.save() {
            self.say(e);
        }
    }

    pub fn save_settings(&mut self) {
        self.settings.store(&mut self.cfg);
        self.remember_place();
        self.save_cfg();
    }

    /// Keep the last open place up to date in the configuration (in memory),
    /// or drop it when the app is not set to reopen it. True if it is new.
    fn remember_place(&mut self) -> bool {
        if self.settings.startup != Startup::Last {
            self.cfg.extra.remove(LAST_PLACE);
            return false;
        }
        let Some(place) = self.current_fav().map(|f| f.encode()) else {
            return false;
        };
        let old = self.cfg.extra.insert(LAST_PLACE.into(), place.clone());
        old.as_ref() != Some(&place)
    }

    pub fn say(&mut self, msg: String) {
        self.notice = Some((msg, Instant::now()));
    }

    /// A notice shown for a few seconds, if one is current.
    pub fn current_notice(&self, secs: u64) -> Option<&str> {
        self.notice
            .as_ref()
            .filter(|(_, at)| at.elapsed() < Duration::from_secs(secs))
            .map(|(m, _)| m.as_str())
    }

    /// Markers for the map: the current place, home and favourites (deduplicated).
    pub fn map_markers(&self) -> Vec<map::Marker> {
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
        if let Some(p) = &self.position {
            push(loc_to_fav(&p.place), map::MarkerKind::Here);
        }
        out
    }

    /// Where natural-event distances are measured from: the place being
    /// viewed, else home.
    pub fn here(&self) -> Option<events::Here> {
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

    /// Units to show everything in: the user's choice, else by the country of
    /// the place shown (or of home, before any forecast has loaded).
    pub fn units(&self) -> Units {
        self.settings.units.unwrap_or_else(|| self.auto_units())
    }

    /// Units that the automatic setting stands for right now.
    pub fn auto_units(&self) -> Units {
        let country = match &self.data {
            Some(d) => d.loc.country_code.clone(),
            None => self.cfg.home().and_then(|h| h.country_code),
        };
        Units::preset(imperial_country(country.as_deref()))
    }

    /// Bring the loaded forecast into the units chosen in the settings.
    /// Nothing is downloaded, so this also works offline.
    pub fn apply_units(&mut self) {
        let to = self.units();
        if let Some(d) = &mut self.data {
            weather::units::convert(&mut d.f, d.units, to);
            d.units = to;
        }
    }

    pub fn is_loading(&self) -> bool {
        self.loading_since.is_some()
    }

    pub fn is_locating(&self) -> bool {
        self.locating.is_some()
    }

    /// Find out where the computer is, then show its forecast or move the map
    /// there (`Update::show_position`). Call on the main thread.
    pub fn locate(&mut self, why: LocateFor) {
        self.error = None;
        self.locate_failed = false;
        if let Some((_, w)) = &mut self.locating {
            // Already looking: just change what happens next.
            *w = why;
            return;
        }
        self.locating = Some((locate::find(&self.client, self.wake.clone()), why));
    }

    /// A position recent enough to move the map to without looking again.
    pub fn recent_position(&self) -> Option<&Position> {
        self.position
            .as_ref()
            .filter(|p| p.at.elapsed() < Duration::from_secs(5 * 60))
    }

    fn poll_position(&mut self, up: &mut Update) {
        let Some((rx, why)) = &self.locating else {
            return;
        };
        let why = *why;
        let res = match rx.try_recv() {
            Ok(r) => r,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("Your location could not be found.".into()),
        };
        self.locating = None;
        up.position_changed = true;
        match res {
            Ok(p) => {
                if p.estimate {
                    self.say("Approximate, from your internet address".into());
                }
                let place = loc_to_fav(&p.place);
                self.position = Some(p);
                match why {
                    LocateFor::Weather => self.go_to(&place),
                    LocateFor::Map => up.show_position = true,
                }
            }
            Err(e) => {
                self.error = Some((e, Instant::now()));
                self.locate_failed = true;
                up.error_changed = true;
            }
        }
    }

    pub fn go_to(&mut self, f: &Favorite) {
        self.query = f.name.clone();
        self.fetch(Target::Loc(fav_to_loc(f)));
    }

    pub fn search(&mut self) {
        let q = self.query.clone();
        self.fetch(Target::Query(q));
    }

    pub fn fetch(&mut self, target: Target) {
        // Choosing another place meanwhile wins over "My location".
        if matches!(self.locating, Some((_, LocateFor::Weather))) {
            self.locating = None;
        }
        let (tx, rx) = channel();
        let client = self.client.clone();
        let units = self.settings.units;
        let source = self.settings.us_source;
        let wake = self.wake.clone();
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
                let units = units.unwrap_or_else(|| {
                    Units::preset(imperial_country(loc.country_code.as_deref()))
                });
                let us = maybe_us(&loc);
                let (fc, aq, al) = std::thread::scope(|s| {
                    let aq = s.spawn(|| client.air_quality(loc.lat, loc.lon));
                    let al = us.then(|| s.spawn(|| client.nws_alerts(loc.lat, loc.lon)));
                    let fc = weather::nws::forecast_from(source, &client, &loc, units, 16);
                    let aq = aq.join().unwrap_or_else(|_| Err("worker failed".into()));
                    let al = al.map(|h| h.join().unwrap_or_else(|_| Err("worker failed".into())));
                    (fc, aq, al)
                });
                let (f, _) = fc?;
                Ok(Data {
                    loc,
                    units,
                    f,
                    aq: aq.map(|a| a.0),
                    alerts: al.map(|r| r.map(|a| a.0)),
                    fetched_unix: weather::util::now_unix(),
                })
            })();
            let _ = tx.send(res);
            wake();
        });
        self.rx = Some(rx);
        self.loading_since = Some(Instant::now());
    }

    pub fn refresh(&mut self) {
        if let Some(d) = &self.data {
            let loc = d.loc.clone();
            self.fetch(Target::Loc(loc));
        } else {
            let q = self.query.clone();
            self.fetch(Target::Query(q));
        }
    }

    /// Download natural events now.
    pub fn refresh_events(&mut self) {
        let client = self.client.clone();
        self.events.fetch(self.wake.clone(), &client);
    }

    /// Seconds until the next automatic refresh, if one is scheduled.
    #[allow(dead_code)]
    pub fn next_refresh_secs(&self) -> Option<u64> {
        let mins = self.settings.refresh_mins;
        if mins == 0 || self.data.is_none() {
            return None;
        }
        let t = self.last_fetch?;
        Some((mins as u64 * 60).saturating_sub(t.elapsed().as_secs()))
    }

    /// Collect finished downloads, start due refreshes and work out which
    /// notifications to show. Call this often (every frame or ~4 times a second).
    pub fn tick(&mut self) -> Update {
        let mut up = Update::default();
        self.poll_position(&mut up);
        // Forecast
        if let Some(rx) = &self.rx {
            if let Ok(res) = rx.try_recv() {
                self.rx = None;
                self.loading_since = None;
                self.last_fetch = Some(Instant::now());
                match res {
                    Ok(d) => {
                        self.query = d.loc.name.clone();
                        // A refresh in the background says nothing about the location.
                        if !self.locate_failed {
                            self.error = None;
                        }
                        self.data = Some(d);
                        // The units may have been changed during the download.
                        self.apply_units();
                        if let Some(d) = &self.data {
                            up.notes = self.watcher.check(d, &self.settings);
                        }
                        up.data_changed = true;
                        if self.remember_place() {
                            let place = &self.cfg.extra[LAST_PLACE];
                            if let Err(e) = Config::save_extra(LAST_PLACE, place) {
                                self.say(e);
                            }
                        }
                        // The previous forecast and response buffers were just freed.
                        crate::mem::trim();
                    }
                    Err(e) => {
                        self.error = Some((e.replace(" (try --search)", ""), Instant::now()));
                        self.locate_failed = false;
                    }
                }
                up.error_changed = true;
            }
        }
        if self.locate_failed
            && self
                .error
                .as_ref()
                .is_none_or(|(_, at)| at.elapsed() > LOCATE_ERROR)
        {
            self.locate_failed = false;
            self.error = None;
            up.error_changed = true;
        }
        // Automatic refresh
        let refresh = self.settings.refresh_mins;
        if refresh > 0
            && !self.locate_failed
            && self.rx.is_none()
            && self.data.is_some()
            && self
                .last_fetch
                .map(|t| t.elapsed() > Duration::from_secs(refresh as u64 * 60))
                .unwrap_or(false)
        {
            self.refresh();
        }
        // Natural events
        if self.events.due(self.settings.events_refresh_mins) {
            let client = self.client.clone();
            self.events.fetch(self.wake.clone(), &client);
        }
        let was = self.events.feed.as_ref().map(|f| f.fetched_unix);
        let fresh = self.events.poll();
        if self.events.feed.as_ref().map(|f| f.fetched_unix) != was {
            up.events_changed = true;
        }
        if !fresh.is_empty() && self.settings.events_notify {
            up.notes.extend(self.event_notes(&fresh));
        }
        // Updates
        let (changed, note) = self.updater.tick(self.settings.updates);
        up.update_changed = changed;
        up.notes.extend(note);
        up
    }

    fn event_notes(&self, fresh: &[weather::eonet::Event]) -> Vec<Note> {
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
        let units = self.units();
        let mut notes = Vec::new();
        for e in fresh {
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
                    weather::eonet::distance_text(e, p.lat, p.lon, units)
                );
                notes.push(Note {
                    title: format!("New {} near {place}", singular(e.category_name())),
                    body,
                    severe: false,
                    is_alert: false,
                    event: Some(e.id.clone()),
                    update: false,
                });
            }
        }
        let extra = notes.len().saturating_sub(3);
        notes.truncate(3);
        if extra > 0 {
            notes.push(Note {
                title: format!("{extra} more natural events nearby"),
                body: "Open the Natural Events page to see them all.".into(),
                severe: false,
                is_alert: false,
                event: Some(String::new()),
                update: false,
            });
        }
        notes
    }
}

// ----------------------------------------------------------------- relaunch

/// Start a fresh copy of `weather-gui` (after switching between the native
/// and retro looks) and exit this process.
pub fn relaunch() -> ! {
    // The path this program started from: after an update the running file
    // may have been moved aside.
    let exe = weather::update::program_path().unwrap_or_else(|| "weather-gui".into());
    let name = if cfg!(windows) {
        "weather-gui.exe"
    } else {
        "weather-gui"
    };
    let sibling = exe.with_file_name(name);
    let path = if sibling.exists() { sibling } else { exe };
    if let Err(e) = std::process::Command::new(&path).spawn() {
        eprintln!("weather-gui: could not restart {}: {e}", path.display());
    }
    std::process::exit(0)
}

/// Start the newly installed version (after an update) and exit.
pub fn restart(path: &std::path::Path) -> ! {
    if let Err(e) = weather::update::launch(path) {
        eprintln!("weather-gui: could not start {}: {e}", path.display());
    }
    std::process::exit(0)
}

// ------------------------------------------------------------ holiday season

/// Holiday themes and scenes are available from 1 November to 31 January
/// (local date).
pub fn holiday_season() -> bool {
    let (_, m, _) = local_date();
    in_season(m)
}

fn in_season(month: u32) -> bool {
    matches!(month, 11 | 12 | 1)
}

/// Today's local date as (year, month, day). Uses the forecast-independent
/// system clock and the local UTC offset where the platform reports one.
pub fn local_date() -> (i64, u32, u32) {
    let secs = weather::util::now_unix() + local_offset_secs() as f64;
    let days = (secs / 86400.0).floor() as i64;
    civil_from_days(days)
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let (y, m, d) = weather::util::civil_from_days(z);
    (y, m as u32, d as u32)
}

/// Local UTC offset in seconds (0 if unknown).
pub fn local_offset_secs() -> i64 {
    if let Ok(v) = std::env::var("WEATHER_UTC_OFFSET") {
        if let Ok(s) = v.parse::<i64>() {
            return s;
        }
    }
    #[cfg(unix)]
    {
        // `date +%z` is on every Unix; cached for the run.
        use std::sync::OnceLock;
        static OFF: OnceLock<i64> = OnceLock::new();
        *OFF.get_or_init(|| {
            std::process::Command::new("date")
                .arg("+%z")
                .output()
                .ok()
                .and_then(|o| String::from_utf8(o.stdout).ok())
                .and_then(|s| parse_offset(s.trim()))
                .unwrap_or(0)
        })
    }
    #[cfg(windows)]
    {
        windows_offset()
    }
    #[cfg(not(any(unix, windows)))]
    {
        0
    }
}

#[cfg(windows)]
fn windows_offset() -> i64 {
    #[repr(C)]
    struct SystemTime([u16; 8]);
    #[repr(C)]
    struct TimeZoneInformation {
        bias: i32,
        standard_name: [u16; 32],
        standard_date: SystemTime,
        standard_bias: i32,
        daylight_name: [u16; 32],
        daylight_date: SystemTime,
        daylight_bias: i32,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetTimeZoneInformation(tzi: *mut TimeZoneInformation) -> u32;
    }
    // SAFETY: the struct matches TIME_ZONE_INFORMATION and is fully written by the call.
    unsafe {
        let mut tzi: TimeZoneInformation = std::mem::zeroed();
        let r = GetTimeZoneInformation(&mut tzi);
        let extra = match r {
            1 => tzi.standard_bias,
            2 => tzi.daylight_bias,
            0 => 0,
            _ => return 0,
        };
        -((tzi.bias + extra) as i64) * 60
    }
}

#[cfg_attr(windows, allow(dead_code))]
fn parse_offset(s: &str) -> Option<i64> {
    // "+0530" / "-0800"
    let (sign, rest) = match s.as_bytes().first()? {
        b'+' => (1, &s[1..]),
        b'-' => (-1, &s[1..]),
        _ => return None,
    };
    let h: i64 = rest.get(0..2)?.parse().ok()?;
    let m: i64 = rest.get(2..4)?.parse().ok()?;
    Some(sign * (h * 3600 + m * 60))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn season_months() {
        assert!(in_season(11) && in_season(12) && in_season(1));
        assert!(!in_season(2) && !in_season(10) && !in_season(6));
    }

    #[test]
    fn civil_dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        // 2026-12-17
        assert_eq!(civil_from_days(20804), (2026, 12, 17));
        assert_eq!(parse_offset("-0800"), Some(-28800));
        assert_eq!(parse_offset("+0530"), Some(19800));
    }
}
