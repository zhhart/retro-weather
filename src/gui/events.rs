//! Natural Events tab: NASA EONET (Earth Observatory Natural Event Tracker)
//! events with category filters, a "near me" filter, search, sorting and a
//! details panel with links to the reporting agencies.

use crate::draw::{self, text, Btn};
use crate::glossary;
use crate::icons;
use crate::settings::Settings;
use crate::theme::{hex, mix, rgba, Style, Theme};
use eframe::egui::{
    self, Align2, Color32, Id, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, Ui, UiBuilder, Vec2,
};
use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};
use weather::api::Client;
use weather::eonet::{self, Event, Feed, CATEGORIES};
use weather::units::Units;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Sort {
    Newest,
    Nearest,
    Type,
}

/// The place distances are measured from.
#[derive(Clone)]
pub struct Here {
    pub name: String,
    pub lat: f64,
    pub lon: f64,
}

pub enum EvAction {
    /// Centre the map on this event.
    ShowOnMap(String),
    /// A filter stored in Settings changed; save it.
    SettingsChanged,
    Refresh,
}

pub struct Events {
    pub feed: Option<Feed>,
    rx: Option<Receiver<Result<Feed, String>>>,
    pub error: Option<String>,
    last_try: Option<Instant>,
    /// Event ids already seen, so only new ones trigger notifications.
    seen: HashSet<String>,
    primed: bool,
    search: String,
    pub sort: Sort,
    pub selected: Option<String>,
    /// Scroll the list to the selection on the next draw.
    scroll_to_selected: bool,
    /// Filtered, sorted indices into the feed, and the inputs they came from.
    view: Vec<usize>,
    view_key: u64,
    /// Distance (km) from `Here` per feed index, when known.
    dist: Vec<f64>,
    dist_key: u64,
}

fn hash_of(v: impl Hash) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}

/// "2026-12-10T18:00:00Z" -> "Thu 10 Dec"
pub fn day(iso: &str) -> String {
    weather::util::fmt_day(iso)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// "2026-12-10T18:00:00Z" -> "10 Dec, 18:00 UTC"
fn day_time(iso: &str, clock12: bool) -> String {
    let d = day(iso);
    format!(
        "{}, {} UTC",
        d.split_once(' ').map(|(_, r)| r).unwrap_or(&d),
        weather::util::fmt_time(iso, clock12).trim()
    )
}

/// Glossary key for a category.
pub fn glossary_key(category: &str) -> &'static str {
    match category {
        "wildfires" => "ev_wildfires",
        "severeStorms" => "ev_storms",
        "volcanoes" => "ev_volcanoes",
        "floods" => "ev_floods",
        "earthquakes" => "ev_earthquakes",
        "seaLakeIce" => "ev_ice",
        "drought" => "ev_drought",
        "dustHaze" => "ev_dust",
        "landslides" => "ev_landslides",
        "snow" => "ev_snow",
        "tempExtremes" => "ev_temp",
        "waterColor" => "ev_water",
        _ => "ev_manmade",
    }
}

/// Short size text for an event ("115 mph winds", "12,000 acres").
pub fn size_text(e: &Event, units: Units) -> Option<String> {
    e.magnitude()
        .map(|(v, u)| eonet::magnitude_text(v, u, units))
}

impl Events {
    pub fn new() -> Self {
        let feed = eonet::load_cache();
        let seen: HashSet<String> = feed
            .as_ref()
            .map(|f| f.events.iter().map(|e| e.id.clone()).collect())
            .unwrap_or_default();
        Events {
            primed: feed.is_some(),
            feed,
            rx: None,
            error: None,
            last_try: None,
            seen,
            search: String::new(),
            sort: Sort::Newest,
            selected: None,
            scroll_to_selected: false,
            view: Vec::new(),
            view_key: 0,
            dist: Vec::new(),
            dist_key: 0,
        }
    }

    pub fn loading(&self) -> bool {
        self.rx.is_some()
    }

    /// True when a refresh is due. A cached feed younger than the refresh
    /// interval counts as fresh at startup.
    pub fn due(&self, mins: u32) -> bool {
        if self.rx.is_some() {
            return false;
        }
        let every = Duration::from_secs(mins.max(5) as u64 * 60);
        match self.last_try {
            Some(t) => t.elapsed() > every,
            None => self
                .feed
                .as_ref()
                .map(|f| weather::util::now_unix() - f.fetched_unix > every.as_secs_f64())
                .unwrap_or(true),
        }
    }

    pub fn fetch(&mut self, wake: crate::app_core::Wake, client: &Client) {
        if self.rx.is_some() {
            return;
        }
        let (tx, rx) = channel();
        let client = client.clone();
        std::thread::Builder::new()
            .name("eonet".into())
            .spawn(move || {
                let res = client.eonet_events();
                if let Ok(f) = &res {
                    eonet::save_cache(f);
                }
                let _ = tx.send(res);
                wake();
            })
            .ok();
        self.rx = Some(rx);
        self.last_try = Some(Instant::now());
    }

    /// Collect a finished download. Returns the events that are new since the
    /// previous feed (none for the very first feed, so nothing is announced
    /// on first run).
    pub fn poll(&mut self) -> Vec<Event> {
        let Some(rx) = &self.rx else {
            return Vec::new();
        };
        let Ok(res) = rx.try_recv() else {
            return Vec::new();
        };
        self.rx = None;
        match res {
            Ok(feed) => {
                self.error = feed
                    .partial
                    .then(|| "Some categories could not be loaded; showing the rest.".into());
                let fresh: Vec<Event> = if self.primed {
                    feed.events
                        .iter()
                        .filter(|e| e.is_open() && !self.seen.contains(&e.id))
                        .cloned()
                        .collect()
                } else {
                    Vec::new()
                };
                self.seen = feed.events.iter().map(|e| e.id.clone()).collect();
                self.primed = true;
                self.feed = Some(feed);
                self.view_key = 0;
                self.dist_key = 0;
                fresh
            }
            Err(e) => {
                self.error = Some(e);
                Vec::new()
            }
        }
    }

    /// Select an event from elsewhere (map, notification, Overview card).
    pub fn select(&mut self, id: String) {
        self.selected = Some(id);
        self.scroll_to_selected = true;
    }

    pub fn get(&self, id: &str) -> Option<&Event> {
        self.feed.as_ref()?.events.iter().find(|e| e.id == id)
    }

    /// Ongoing events within `km` of a point, nearest first.
    pub fn nearby(&self, s: &Settings, lat: f64, lon: f64, km: f64) -> Vec<(&Event, f64)> {
        let Some(f) = &self.feed else {
            return Vec::new();
        };
        let mut v: Vec<(&Event, f64)> = f
            .events
            .iter()
            .filter(|e| e.is_open() && s.event_shown(&e.category))
            .map(|e| (e, eonet::event_distance_km(e, lat, lon)))
            .filter(|(_, d)| *d <= km)
            .collect();
        v.sort_by(|a, b| a.1.total_cmp(&b.1));
        v
    }

    fn distances(&mut self, here: Option<&Here>) {
        let Some(f) = &self.feed else { return };
        let key = hash_of((
            f.fetched_unix.to_bits(),
            f.events.len(),
            here.map(|h| (h.lat.to_bits(), h.lon.to_bits())),
        ));
        if key == self.dist_key && self.dist.len() == f.events.len() {
            return;
        }
        self.dist_key = key;
        self.dist = match here {
            Some(h) => f
                .events
                .iter()
                .map(|e| eonet::event_distance_km(e, h.lat, h.lon))
                .collect(),
            None => vec![f64::NAN; f.events.len()],
        };
    }

    fn refilter(&mut self, s: &Settings, here: Option<&Here>) {
        self.distances(here);
        let Some(f) = &self.feed else {
            self.view.clear();
            return;
        };
        let near = s.events_near && here.is_some();
        let key = hash_of((
            self.dist_key,
            &self.search,
            self.sort,
            &s.events_hidden,
            near,
            s.events_radius_km,
        ));
        if key == self.view_key {
            return;
        }
        self.view_key = key;
        let q = self.search.trim().to_lowercase();
        let radius = s.events_radius_km as f64;
        let mut v: Vec<usize> = (0..f.events.len())
            .filter(|&i| {
                let e = &f.events[i];
                s.event_shown(&e.category)
                    && (!near || self.dist[i] <= radius)
                    && (q.is_empty()
                        || e.title.to_lowercase().contains(&q)
                        || e.category_name().to_lowercase().contains(&q))
            })
            .collect();
        let ev = &f.events;
        let dist = &self.dist;
        match self.sort {
            Sort::Newest => v.sort_by(|a, b| ev[*b].updated().cmp(ev[*a].updated())),
            Sort::Nearest if here.is_some() => v.sort_by(|a, b| dist[*a].total_cmp(&dist[*b])),
            Sort::Nearest => {}
            Sort::Type => v.sort_by(|a, b| {
                let ca = CATEGORIES.iter().position(|c| c.0 == ev[*a].category);
                let cb = CATEGORIES.iter().position(|c| c.0 == ev[*b].category);
                ca.cmp(&cb)
                    .then_with(|| ev[*b].updated().cmp(ev[*a].updated()))
            }),
        }
        self.view = v;
    }

    /// Filtered, sorted feed indices and their distances (km, NaN if unknown).
    #[allow(dead_code)]
    pub fn visible(&mut self, s: &Settings, here: Option<&Here>) -> Vec<(usize, f64)> {
        self.refilter(s, here);
        self.view
            .iter()
            .map(|&i| (i, self.dist.get(i).copied().unwrap_or(f64::NAN)))
            .collect()
    }

    #[allow(dead_code)]
    pub fn search_text(&self) -> &str {
        &self.search
    }

    #[allow(dead_code)]
    pub fn set_search(&mut self, q: String) {
        self.search = q;
    }

    /// Feed age as "12 min ago".
    pub fn age_text(&self) -> String {
        let Some(f) = &self.feed else {
            return "never".into();
        };
        let mins = ((weather::util::now_unix() - f.fetched_unix) / 60.0).max(0.0) as i64;
        match mins {
            0 => "just now".into(),
            1..=59 => format!("{mins} min ago"),
            60..=1439 => format!("{} h ago", mins / 60),
            _ => format!("{} days ago", mins / 1440),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        th: &Theme,
        s: &mut Settings,
        here: Option<&Here>,
        units: Units,
        clock12: bool,
        now: f64,
    ) -> Option<EvAction> {
        let mut action = None;
        let p = ui.painter_at(rect);
        let tc = fg(th);
        let dim = dim(th);

        // ---- top bar: search, near filter, sort
        let y = rect.top();
        let search = Rect::from_min_size(Pos2::new(rect.left(), y), Vec2::new(190.0, 24.0));
        draw::text_field(ui, search, th, &mut self.search, "Search events");
        let mut x = search.right() + 14.0;
        let radius_label = radius_text(s.events_radius_km, units);
        match here {
            Some(h) => {
                let place = h.name.split(',').next().unwrap_or("").trim();
                let label = draw::fit(
                    &p,
                    &format!("Within {radius_label} of {place}"),
                    12.5,
                    false,
                    (rect.width() - 520.0).clamp(120.0, 300.0),
                );
                if draw::checkbox(
                    ui,
                    Pos2::new(x, y + 3.0),
                    Id::new("ev-near"),
                    &label,
                    &mut s.events_near,
                    th,
                ) {
                    action = Some(EvAction::SettingsChanged);
                }
                x += draw::text_width(&p, &label, 12.5, false) + 34.0;
            }
            None => {
                text(
                    &p,
                    Pos2::new(x, y + 12.0),
                    Align2::LEFT_CENTER,
                    "Look up a place to filter by distance",
                    12.0,
                    dim,
                    false,
                    th.shadow,
                );
            }
        }
        let sorts = [
            (Sort::Newest, "Newest"),
            (Sort::Nearest, "Nearest"),
            (Sort::Type, "Type"),
        ];
        let sort_w: f32 = sorts
            .iter()
            .map(|(_, l)| draw::text_width(&p, l, 12.5, false) + 30.0)
            .sum::<f32>()
            + 36.0;
        let mut sx = (rect.right() - sort_w).max(x);
        text(
            &p,
            Pos2::new(sx, y + 12.0),
            Align2::LEFT_CENTER,
            "Sort:",
            12.5,
            tc,
            false,
            th.shadow,
        );
        sx += 36.0;
        for (v, l) in sorts {
            if v == Sort::Nearest && here.is_none() {
                continue;
            }
            if draw::radio(
                ui,
                Pos2::new(sx, y + 3.0),
                Id::new(("ev-sort", l)),
                l,
                self.sort == v,
                th,
            ) {
                self.sort = v;
            }
            sx += draw::text_width(&p, l, 12.5, false) + 30.0;
        }

        self.refilter(s, here);

        // ---- status line
        let sy = y + 36.0;
        let total = self.feed.as_ref().map(|f| f.events.len()).unwrap_or(0);
        let status = if self.loading() && self.feed.is_none() {
            "Loading natural events from NASA EONET…".to_string()
        } else {
            let mut st = format!(
                "{} of {} events · updated {}",
                self.view.len(),
                total,
                self.age_text()
            );
            if self.loading() {
                st.push_str(" · refreshing…");
            }
            st
        };
        let sr = text(
            &p,
            Pos2::new(rect.left(), sy),
            Align2::LEFT_CENTER,
            &status,
            12.0,
            dim,
            false,
            th.shadow,
        );
        let src = text(
            &p,
            Pos2::new(sr.right() + 8.0, sy),
            Align2::LEFT_CENTER,
            "· Data: NASA EONET",
            12.0,
            dim,
            false,
            th.shadow,
        );
        glossary::term(&p, src, "eonet", dim);
        let rb = Rect::from_min_size(
            Pos2::new(rect.right() - 78.0, sy - 12.0),
            Vec2::new(78.0, 23.0),
        );
        if draw::button(ui, rb, Id::new("ev-refresh"), "Refresh", th, Btn::Normal).clicked() {
            action = Some(EvAction::Refresh);
        }

        let body = Rect::from_min_max(Pos2::new(rect.left(), sy + 18.0), rect.max);

        // ---- left: categories
        let wide = body.width() >= 700.0;
        let cat_w = if wide { 160.0 } else { 0.0 };
        if wide {
            let cr = Rect::from_min_size(body.min, Vec2::new(cat_w, body.height()));
            if self.categories(ui, cr, th, s) {
                action = Some(EvAction::SettingsChanged);
            }
        }

        // ---- right: details
        let det_w = (body.width() * 0.3).clamp(220.0, 290.0);
        let list = Rect::from_min_max(
            Pos2::new(
                body.left() + cat_w + if wide { 8.0 } else { 0.0 },
                body.top(),
            ),
            Pos2::new(body.right() - det_w - 8.0, body.bottom()),
        );
        let det = Rect::from_min_max(Pos2::new(list.right() + 8.0, body.top()), body.max);

        if self.feed.is_none() {
            let lp = ui.painter_at(list);
            match &self.error {
                Some(e) if !self.loading() => {
                    crate::views::message(&lp, list, th, "Could not load natural events.", e)
                }
                _ => {
                    crate::views::message(
                        &lp,
                        list,
                        th,
                        "Retrieving natural events...",
                        "Contacting NASA's Earth Observatory Natural Event Tracker (EONET).",
                    );
                    let bar = Rect::from_center_size(
                        Pos2::new(list.center().x, list.top() + 150.0),
                        Vec2::new((list.width() - 40.0).min(240.0), 18.0),
                    );
                    draw::progress(&lp, bar, th, now);
                }
            }
        } else {
            self.list(ui, list, th, units, here);
        }
        if let Some(a) = self.details(ui, det, th, here, units, clock12) {
            action = Some(a);
        }
        action
    }

    /// Category checkboxes with counts. Returns true when changed.
    fn categories(&mut self, ui: &mut Ui, r: Rect, th: &Theme, s: &mut Settings) -> bool {
        let p = ui.painter_at(r);
        frame(&p, r, th);
        let tc = fg(th);
        let head = Rect::from_min_size(r.min, Vec2::new(r.width(), 24.0));
        draw::header_strip(&p, head.shrink(1.0), th, [0.0; 4]);
        text(
            &p,
            Pos2::new(head.left() + 8.0, head.center().y),
            Align2::LEFT_CENTER,
            "Categories",
            12.0,
            th.header_text,
            true,
            th.shadow,
        );
        let mut counts = [0usize; 13];
        if let Some(f) = &self.feed {
            for e in &f.events {
                if let Some(i) = CATEGORIES.iter().position(|c| c.0 == e.category) {
                    counts[i] += 1;
                }
            }
        }
        let mut changed = false;
        let mut y = head.bottom() + 6.0;
        for (i, (id, name)) in CATEGORIES.iter().enumerate() {
            if y + 20.0 > r.bottom() - 26.0 {
                break;
            }
            let mut on = s.event_shown(id);
            let pos = Pos2::new(r.left() + 8.0, y);
            if draw::checkbox(ui, pos, Id::new(("ev-cat", *id)), "", &mut on, th) {
                s.set_event_shown(id, on);
                changed = true;
            }
            icons::event_icon(&p, Pos2::new(pos.x + 28.0, y + 9.0), 16.0, id);
            let col = if counts[i] == 0 {
                mix(tc, th.face, 0.45)
            } else {
                tc
            };
            let lr = text(
                &p,
                Pos2::new(pos.x + 40.0, y + 9.0),
                Align2::LEFT_CENTER,
                &draw::fit(&p, name, 12.0, false, r.width() - 76.0),
                12.0,
                col,
                false,
                th.shadow,
            );
            glossary::zone(lr, glossary_key(id));
            // Clicking the name toggles too.
            let hit = ui.interact(
                Rect::from_min_max(
                    Pos2::new(pos.x + 18.0, y),
                    Pos2::new(r.right() - 34.0, y + 18.0),
                ),
                Id::new(("ev-cat-l", *id)),
                Sense::click(),
            );
            if hit.clicked() {
                s.set_event_shown(id, !on);
                changed = true;
            }
            text(
                &p,
                Pos2::new(r.right() - 8.0, y + 9.0),
                Align2::RIGHT_CENTER,
                &counts[i].to_string(),
                11.5,
                mix(tc, th.face, 0.35),
                false,
                th.shadow,
            );
            y += 21.0;
        }
        // All / None
        let by = r.bottom() - 26.0;
        let bw = (r.width() - 22.0) / 2.0;
        let all = Rect::from_min_size(Pos2::new(r.left() + 7.0, by), Vec2::new(bw, 20.0));
        let none = all.translate(Vec2::new(bw + 8.0, 0.0));
        if draw::button(ui, all, Id::new("ev-all"), "All", th, Btn::Normal).clicked() {
            s.events_hidden.clear();
            changed = true;
        }
        if draw::button(ui, none, Id::new("ev-none"), "None", th, Btn::Normal).clicked() {
            s.events_hidden = CATEGORIES.iter().map(|c| c.0.to_string()).collect();
            changed = true;
        }
        changed
    }

    fn list(&mut self, ui: &mut Ui, r: Rect, th: &Theme, units: Units, here: Option<&Here>) {
        let p = ui.painter_at(r);
        frame(&p, r, th);
        if self.view.is_empty() {
            let msg = if self.search.trim().is_empty() {
                "No events match these filters."
            } else {
                "No events match your search."
            };
            text(
                &p,
                Pos2::new(r.center().x, r.top() + 40.0),
                Align2::CENTER_CENTER,
                msg,
                12.5,
                dim(th),
                false,
                th.shadow,
            );
            return;
        }
        let Some(f) = &self.feed else { return };
        let row_h = 46.0;
        let mut clicked = None;
        let inner = r.shrink(2.0);
        let view = &self.view;
        let dist = &self.dist;
        let selected = self.selected.clone();
        let jump = if std::mem::take(&mut self.scroll_to_selected) {
            selected
                .as_deref()
                .and_then(|id| view.iter().position(|&i| f.events[i].id == id))
                .map(|k| (k as f32 * row_h - inner.height() / 3.0).max(0.0))
        } else {
            None
        };
        ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let mut area = ScrollArea::vertical()
                .id_salt("ev-list")
                .auto_shrink([false, false]);
            if let Some(y) = jump {
                area = area.vertical_scroll_offset(y);
            }
            area.show_rows(ui, row_h, view.len(), |ui, range| {
                for k in range {
                    let i = view[k];
                    let e = &f.events[i];
                    let (rr, resp) = ui.allocate_exact_size(
                        Vec2::new(inner.width() - 14.0, row_h),
                        Sense::click(),
                    );
                    let sel = selected.as_deref() == Some(e.id.as_str());
                    let p = ui.painter();
                    let (tc, dc) = row_bg(p, rr, th, k, resp.hovered(), sel);
                    icons::event_icon(
                        p,
                        Pos2::new(rr.left() + 20.0, rr.center().y),
                        26.0,
                        &e.category,
                    );
                    let tx = rr.left() + 42.0;
                    let mut title_w = rr.right() - tx - 8.0;
                    if !e.is_open() {
                        let tag = "ended";
                        let tw = draw::text_width(p, tag, 10.5, true) + 10.0;
                        let tr = Rect::from_min_size(
                            Pos2::new(rr.right() - tw - 8.0, rr.top() + 7.0),
                            Vec2::new(tw, 15.0),
                        );
                        p.rect_filled(tr, draw::cr(3.0), mix(dc, Color32::WHITE, 0.6));
                        text(
                            p,
                            tr.center(),
                            Align2::CENTER_CENTER,
                            tag,
                            10.5,
                            hex(0x404040),
                            true,
                            None,
                        );
                        glossary::zone_in(ui, tr, "ev_ended");
                        title_w -= tw + 6.0;
                    }
                    text(
                        p,
                        Pos2::new(tx, rr.top() + 14.0),
                        Align2::LEFT_CENTER,
                        &draw::fit(p, &e.title, 13.0, true, title_w),
                        13.0,
                        tc,
                        true,
                        th.shadow,
                    );
                    let mut parts = vec![e.category_name().to_string(), day(e.updated())];
                    if let Some(sz) = size_text(e, units) {
                        parts.push(sz);
                    }
                    if let Some(h) = here.filter(|_| dist[i].is_finite()) {
                        parts.push(eonet::distance_text(e, h.lat, h.lon, units));
                    }
                    text(
                        p,
                        Pos2::new(tx, rr.top() + 32.0),
                        Align2::LEFT_CENTER,
                        &draw::fit(p, &parts.join(" · "), 11.5, false, rr.right() - tx - 8.0),
                        11.5,
                        dc,
                        false,
                        th.shadow,
                    );
                    if resp.clicked() {
                        clicked = Some(e.id.clone());
                    }
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                }
            });
        });
        if clicked.is_some() {
            self.selected = clicked;
        }
    }

    fn details(
        &mut self,
        ui: &mut Ui,
        r: Rect,
        th: &Theme,
        here: Option<&Here>,
        units: Units,
        clock12: bool,
    ) -> Option<EvAction> {
        let p = ui.painter_at(r);
        draw::card(&p, r, th, false);
        let tc = fg(th);
        let dc = dim(th);
        let Some(e) = self
            .selected
            .as_deref()
            .and_then(|id| self.get(id))
            .cloned()
        else {
            text(
                &p,
                Pos2::new(r.center().x, r.top() + 34.0),
                Align2::CENTER_CENTER,
                "Select an event to see details",
                12.5,
                dc,
                false,
                th.shadow,
            );
            let lines = [
                "Events come from agencies worldwide",
                "through NASA's Earth Observatory",
                "Natural Event Tracker (EONET).",
            ];
            for (i, l) in lines.iter().enumerate() {
                text(
                    &p,
                    Pos2::new(r.center().x, r.top() + 62.0 + i as f32 * 16.0),
                    Align2::CENTER_CENTER,
                    l,
                    11.5,
                    dc,
                    false,
                    th.shadow,
                );
            }
            return None;
        };
        let mut action = None;
        let inner = r.shrink(12.0);
        icons::event_icon(&p, inner.min + Vec2::new(18.0, 18.0), 36.0, &e.category);
        let cr = text(
            &p,
            Pos2::new(inner.left() + 44.0, inner.top() + 10.0),
            Align2::LEFT_CENTER,
            e.category_name(),
            12.0,
            dc,
            true,
            th.shadow,
        );
        glossary::term(&p, cr, glossary_key(&e.category), dc);
        text(
            &p,
            Pos2::new(inner.left() + 44.0, inner.top() + 27.0),
            Align2::LEFT_CENTER,
            if e.is_open() { "Ongoing" } else { "Ended" },
            12.0,
            if e.is_open() { hex(0x2E9A3A) } else { dc },
            true,
            th.shadow,
        );

        // Title, wrapped.
        let mut y = inner.top() + 48.0;
        let g = p.layout(e.title.clone(), draw::font(14.0, true), tc, inner.width());
        let gh = g.size().y;
        p.galley(Pos2::new(inner.left(), y), g, tc);
        y += gh + 10.0;

        let mut rows: Vec<(&str, String, Option<&'static str>)> = Vec::new();
        if let Some(st) = e.start() {
            rows.push(("Started", day_time(st, clock12), None));
        }
        if e.fixes.len() > 1 || !e.is_open() {
            rows.push(("Latest", day_time(e.updated(), clock12), None));
        }
        if let Some(c) = &e.closed {
            rows.push(("Ended", day_time(c, clock12), Some("ev_ended")));
        }
        if let Some(sz) = size_text(&e, units) {
            rows.push(("Size", sz, Some("ev_size")));
        }
        if let Some(h) = here {
            rows.push((
                "Distance",
                eonet::distance_text(&e, h.lat, h.lon, units),
                Some("ev_dist"),
            ));
        }
        if let Some(l) = e.latest() {
            rows.push((
                "Location",
                format!(
                    "{:.2}°{}, {:.2}°{}",
                    l.lat.abs(),
                    if l.lat >= 0.0 { "N" } else { "S" },
                    l.lon.abs(),
                    if l.lon >= 0.0 { "E" } else { "W" }
                ),
                None,
            ));
        }
        if e.fixes.len() > 1 {
            rows.push(("Track", format!("{} positions", e.fixes.len()), None));
        }
        for (k, v, gk) in &rows {
            let kr = text(
                &p,
                Pos2::new(inner.left(), y + 8.0),
                Align2::LEFT_CENTER,
                k,
                12.0,
                dc,
                false,
                th.shadow,
            );
            if let Some(gk) = gk {
                glossary::term(&p, kr, gk, dc);
            }
            text(
                &p,
                Pos2::new(inner.left() + 66.0, y + 8.0),
                Align2::LEFT_CENTER,
                &draw::fit(&p, v, 12.0, false, inner.width() - 66.0),
                12.0,
                tc,
                false,
                th.shadow,
            );
            y += 20.0;
        }

        // Buttons
        y += 6.0;
        let bw = (inner.width() - 8.0) / 2.0;
        let b1 = Rect::from_min_size(Pos2::new(inner.left(), y), Vec2::new(bw, 24.0));
        if draw::button(ui, b1, Id::new("ev-map"), "Show on map", th, Btn::Normal).clicked() {
            action = Some(EvAction::ShowOnMap(e.id.clone()));
        }
        let b2 = b1.translate(Vec2::new(bw + 8.0, 0.0));
        if draw::button(ui, b2, Id::new("ev-eonet"), "View at NASA", th, Btn::Normal).clicked() {
            ui.ctx().open_url(egui::OpenUrl::new_tab(format!(
                "https://eonet.gsfc.nasa.gov/api/v3/events/{}",
                e.id
            )));
        }
        y += 36.0;

        // Sources and description, scrollable.
        let rest = Rect::from_min_max(Pos2::new(inner.left(), y), inner.max);
        if rest.height() < 30.0 {
            return action;
        }
        ui.scope_builder(UiBuilder::new().max_rect(rest), |ui| {
            ScrollArea::vertical()
                .id_salt(("ev-det", e.id.as_str()))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(0.0, 4.0);
                    ui.set_max_width(rest.width() - 14.0);
                    ui.label(RichText::new("Sources").size(12.5).strong().color(tc));
                    if e.sources.is_empty() {
                        ui.label(RichText::new("None listed").size(12.0).color(dc));
                    }
                    for (id, url) in &e.sources {
                        let link = ui.add(
                            egui::Label::new(
                                RichText::new(format!("{} ↗", source_name(id)))
                                    .size(12.0)
                                    .underline()
                                    .color(link_color(th)),
                            )
                            .sense(Sense::click()),
                        );
                        if link.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if link.clicked() {
                            ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                        }
                        link.on_hover_text(url);
                    }
                    if let Some(d) = e.description.as_deref().filter(|d| !d.trim().is_empty()) {
                        ui.add_space(6.0);
                        ui.label(RichText::new("Description").size(12.5).strong().color(tc));
                        ui.add(egui::Label::new(RichText::new(d).size(12.0).color(tc)).wrap());
                    }
                });
        });
        action
    }
}

/// Full names for EONET source ids.
pub fn source_name(id: &str) -> String {
    match id {
        "InciWeb" => "InciWeb (US wildfire incidents)",
        "IRWIN" => "IRWIN (US wildland fire reports)",
        "CALFIRE" => "CAL FIRE",
        "BCWILDFIRE" => "BC Wildfire Service",
        "ABFIRE" => "Alberta Wildfire",
        "MBFIRE" => "Manitoba Wildfire Service",
        "JTWC" => "Joint Typhoon Warning Center",
        "NOAA_NHC" => "NOAA National Hurricane Center",
        "NOAA_CPC" => "NOAA Climate Prediction Center",
        "SIVolcano" => "Smithsonian Global Volcanism Program",
        "GDACS" => "GDACS (Global Disaster Alert System)",
        "EO" => "NASA Earth Observatory",
        "Earthdata" => "NASA Earthdata",
        "NASA_DISP" => "NASA Disasters Program",
        "NASA_ESRS" => "NASA Earth Science Disasters",
        "NASA_HURR" => "NASA Hurricane Portal",
        "USGS_EHP" => "USGS Earthquake Hazards Program",
        "USGS_CMT" => "USGS Earthquake Hazards Program",
        "PDC" => "Pacific Disaster Center",
        "ReliefWeb" => "ReliefWeb (UN OCHA)",
        "FloodList" => "FloodList",
        "BYU_ICE" => "BYU Antarctic Iceberg Tracking",
        "NATICE" => "US National Ice Center",
        "UNISYS" => "Unisys Weather",
        "AU_BOM" => "Australian Bureau of Meteorology",
        "MRR" => "LANCE Rapid Response",
        "HDDS" => "USGS Hazards Data Distribution",
        "CEMS" => "Copernicus Emergency Management",
        "IDC" => "Internal Displacement Monitoring Centre",
        other => return other.to_string(),
    }
    .to_string()
}

/// "500 mi" / "800 km" for a radius stored in km.
pub fn radius_text(km: u32, units: Units) -> String {
    if units.miles() {
        let mi = (km as f64 / 1.609344 / 50.0).round() * 50.0;
        let mi = if km < 200 {
            (km as f64 / 1.609344 / 10.0).round() * 10.0
        } else {
            mi
        };
        format!("{} mi", group(mi as i64))
    } else {
        format!("{} km", group(km as i64))
    }
}

fn group(n: i64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn fg(th: &Theme) -> Color32 {
    if th.style == Style::Broadcast {
        th.text
    } else {
        Color32::BLACK
    }
}

fn dim(th: &Theme) -> Color32 {
    if th.style == Style::Broadcast {
        th.dim
    } else {
        hex(0x555555)
    }
}

fn link_color(th: &Theme) -> Color32 {
    match th.style {
        Style::Broadcast => hex(0xFFD24A),
        Style::Classic => hex(0x0000EE),
        _ => hex(0x0645AD),
    }
}

fn frame(p: &egui::Painter, r: Rect, th: &Theme) {
    match th.style {
        Style::Classic => {
            p.rect_filled(r, 0, Color32::WHITE);
            draw::bevel(p, r, false, th);
        }
        Style::Xp => {
            p.rect_filled(r, 0, Color32::WHITE);
            p.rect_stroke(
                r,
                0,
                Stroke::new(1.0_f32, hex(0x7F9DB9)),
                egui::StrokeKind::Inside,
            );
        }
        Style::Aero => {
            p.rect_filled(r, draw::cr(2.0), Color32::WHITE);
            p.rect_stroke(
                r,
                draw::cr(2.0),
                Stroke::new(1.0_f32, hex(0x828790)),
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

/// Row background; returns (text, dim) colours.
fn row_bg(
    p: &egui::Painter,
    r: Rect,
    th: &Theme,
    idx: usize,
    hovered: bool,
    selected: bool,
) -> (Color32, Color32) {
    if selected {
        if th.style == Style::Aero && th.mac.is_none() {
            let tc = draw::aero_highlight(p, r.shrink2(Vec2::new(2.0, 0.5)));
            return (tc, hex(0x4C607A));
        }
        let col = if th.style == Style::Broadcast {
            mix(th.hot, Color32::BLACK, 0.2)
        } else if th.style == Style::Classic && th.mac.is_none() {
            hex(0x000080)
        } else if th.mac.is_some() {
            th.accent
        } else {
            hex(0x316AC5)
        };
        p.rect_filled(r, 0, col);
        return (Color32::WHITE, rgba(0xFFFFFF, 200));
    }
    if hovered {
        let col = if th.style == Style::Broadcast {
            rgba(0xFFFFFF, 28)
        } else {
            mix(th.hover, Color32::WHITE, 0.55)
        };
        p.rect_filled(r, 0, col);
    } else if idx % 2 == 1 {
        p.rect_filled(r, 0, th.row_alt);
    }
    (fg(th), dim(th))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn radius_labels() {
        assert_eq!(radius_text(160, Units::IMPERIAL), "100 mi");
        assert_eq!(radius_text(800, Units::IMPERIAL), "500 mi");
        assert_eq!(radius_text(1600, Units::IMPERIAL), "1,000 mi");
        assert_eq!(radius_text(1600, Units::METRIC), "1,600 km");
    }

    #[test]
    fn event_settings_round_trip() {
        let mut s = Settings::default();
        s.set_event_shown("wildfires", false);
        s.events_near = true;
        s.radar_opacity = 40;
        let mut cfg = weather::config::Config::default();
        s.store(&mut cfg);
        let back = Settings::load(&cfg);
        assert!(!back.event_shown("wildfires"));
        assert!(back.event_shown("volcanoes"));
        assert!(back.events_near);
        assert_eq!(back.radar_opacity, 40);
    }
}
