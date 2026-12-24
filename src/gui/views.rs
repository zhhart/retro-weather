//! Content views: task pane, tab pages, ticker.

use crate::draw::{self, text};
use crate::glossary;
use crate::theme::{hex, mix, rgba, Style, Theme};
use eframe::egui::{
    self, Align2, Color32, Pos2, Rect, RichText, ScrollArea, Sense, Shape, Stroke, Ui, UiBuilder,
    Vec2,
};
use weather::api::{at, AirQuality, Alert, Forecast, Num};
use weather::location::Location;
use weather::util;

pub struct Data {
    pub loc: Location,
    pub imperial: bool,
    pub f: Forecast,
    pub aq: Result<AirQuality, String>,
    /// None when the location is outside NWS coverage.
    pub alerts: Option<Result<Vec<Alert>, String>>,
    pub fetched_unix: f64,
}

impl Data {
    pub fn alert_list(&self) -> &[Alert] {
        match &self.alerts {
            Some(Ok(a)) => a,
            _ => &[],
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Map,
    Overview,
    Hourly,
    Daily,
    Air,
    Alerts,
    Events,
}

// ------------------------------------------------------------- formatting

pub fn temp(v: Num) -> String {
    match v {
        Some(x) => {
            let r = x.round();
            format!("{:.0}°", if r == 0.0 { 0.0 } else { r })
        }
        None => "--".into(),
    }
}
pub fn t_unit(imp: bool) -> &'static str {
    if imp {
        "°F"
    } else {
        "°C"
    }
}
pub fn w_unit(imp: bool) -> &'static str {
    if imp {
        "mph"
    } else {
        "km/h"
    }
}
pub fn precip(v: Num, imp: bool) -> String {
    match v {
        None => "--".into(),
        Some(p) if imp => format!("{p:.2} in"),
        Some(p) => format!("{p:.1} mm"),
    }
}
pub fn pct(v: Num) -> String {
    v.map(|p| format!("{p:.0}%")).unwrap_or_else(|| "--".into())
}
pub fn wind(speed: Num, dir: Num, imp: bool) -> String {
    match speed {
        None => "--".into(),
        Some(s) => format!(
            "{:.0} {}{}",
            s,
            w_unit(imp),
            dir.map(|d| format!(" {}", util::compass(d)))
                .unwrap_or_default()
        ),
    }
}
pub fn celsius(v: f64, imp: bool) -> f64 {
    if imp {
        (v - 32.0) * 5.0 / 9.0
    } else {
        v
    }
}

/// Colour ramp for temperatures (input in °C).
pub fn temp_color(c: f64) -> Color32 {
    let stops = [
        (-15.0, hex(0x6A5ACD)),
        (-5.0, hex(0x3B82F6)),
        (5.0, hex(0x22B8CF)),
        (14.0, hex(0x40C057)),
        (21.0, hex(0xFCC419)),
        (28.0, hex(0xFD7E14)),
        (36.0, hex(0xE03131)),
    ];
    if c <= stops[0].0 {
        return stops[0].1;
    }
    for w in stops.windows(2) {
        if c <= w[1].0 {
            return mix(w[0].1, w[1].1, ((c - w[0].0) / (w[1].0 - w[0].0)) as f32);
        }
    }
    stops[stops.len() - 1].1
}

/// Local wall-clock time at the forecast location.
pub fn local_clock(d: &Data, clock12: bool, secs: bool) -> String {
    let t = util::now_unix() as i64 + d.f.utc_offset_seconds;
    let s = t.rem_euclid(86400);
    let (h, m, sec) = (s / 3600, (s / 60) % 60, s % 60);
    let tail = if secs {
        format!(":{sec:02}")
    } else {
        String::new()
    };
    if clock12 {
        let h12 = if h % 12 == 0 { 12 } else { h % 12 };
        format!("{h12}:{m:02}{tail} {}", if h < 12 { "AM" } else { "PM" })
    } else {
        format!("{h:02}:{m:02}{tail}")
    }
}

pub fn short_time(iso: &str, clock12: bool) -> String {
    util::fmt_time(iso, clock12).trim().to_string()
}

pub fn wrap_lines(
    p: &egui::Painter,
    s: &str,
    size: f32,
    bold: bool,
    max_w: f32,
    max_lines: usize,
) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut cur = String::new();
    for w in s.split_whitespace() {
        let trial = if cur.is_empty() {
            w.to_string()
        } else {
            format!("{cur} {w}")
        };
        if draw::text_width(p, &trial, size, bold) > max_w && !cur.is_empty() {
            lines.push(std::mem::replace(&mut cur, w.to_string()));
        } else {
            cur = trial;
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    if lines.len() > max_lines {
        lines.truncate(max_lines);
        let last = lines.pop().unwrap_or_default();
        lines.push(draw::fit(p, &format!("{last}…"), size, bold, max_w));
    }
    lines
}

fn kv(p: &egui::Painter, r: Rect, y: f32, label: &str, value: &str, th: &Theme) {
    let lr = text(
        p,
        Pos2::new(r.left(), y),
        Align2::LEFT_CENTER,
        label,
        12.0,
        th.pane_dim,
        false,
        th.shadow,
    );
    if let Some(k) = glossary::key_for_label(label) {
        glossary::term(p, lr, k, th.pane_dim);
    }
    let v = draw::fit(p, value, 12.0, true, r.width() - 80.0);
    text(
        p,
        Pos2::new(r.right(), y),
        Align2::RIGHT_CENTER,
        &v,
        12.0,
        th.pane_text,
        true,
        th.shadow,
    );
}

// --------------------------------------------------------------- task pane

pub fn task_pane(ui: &mut Ui, rect: Rect, th: &Theme, data: Option<&Data>, clock12: bool) {
    let p = ui.painter_at(rect);
    match th.style {
        Style::Xp | Style::Aero => {
            draw::vgrad(&p, rect, [0.0; 4], &th.pane);
            if th.mac == Some(crate::theme::Mac::Aqua) {
                draw::pinstripes(&p, rect);
            }
            if th.mac.is_some() {
                p.line_segment(
                    [rect.right_top(), rect.right_bottom()],
                    Stroke::new(1.0_f32, crate::theme::hex(0xC4C4C4)),
                );
            }
        }
        Style::Classic => {}
        Style::Broadcast => {}
    }
    let inner = rect.shrink2(Vec2::new(12.0, 12.0));
    let Some(d) = data else {
        let g = Rect::from_min_size(inner.min, Vec2::new(inner.width(), 120.0));
        let c = draw::group_box(&p, g, "Getting Started", th);
        let lines = [
            "Type a city, ZIP code",
            "or lat,lon above and",
            "press Go.",
            "",
            "Example: Austin, TX",
        ];
        for (i, l) in lines.iter().enumerate() {
            text(
                &p,
                c.min + Vec2::new(0.0, i as f32 * 16.0),
                Align2::LEFT_TOP,
                l,
                12.0,
                th.pane_text,
                false,
                th.shadow,
            );
        }
        return;
    };
    let f = &d.f;
    let c = &f.current;
    let di = f.today_index();
    let imp = d.imperial;
    let is_day = c.is_day.unwrap_or(1.0) > 0.5;

    // Current conditions
    let g1 = Rect::from_min_size(inner.min, Vec2::new(inner.width(), 196.0));
    let r = draw::group_box(&p, g1, "Current Conditions", th);
    let name = d
        .loc
        .name
        .split(',')
        .next()
        .unwrap_or(&d.loc.name)
        .trim()
        .to_string();
    text(
        &p,
        r.min,
        Align2::LEFT_TOP,
        &draw::fit(&p, &name, 14.0, true, r.width()),
        14.0,
        th.pane_text,
        true,
        th.shadow,
    );
    text(
        &p,
        r.min + Vec2::new(0.0, 18.0),
        Align2::LEFT_TOP,
        &format!("Local time {}", local_clock(d, clock12, false)),
        11.5,
        th.pane_dim,
        false,
        th.shadow,
    );
    let icon_c = Pos2::new(r.left() + 40.0, r.top() + 76.0);
    draw::weather_icon(&p, icon_c, 80.0, c.weather_code, is_day);
    let tx = r.left() + 92.0;
    let tr = text(
        &p,
        Pos2::new(tx, r.top() + 44.0),
        Align2::LEFT_TOP,
        &temp(c.temperature_2m),
        40.0,
        th.pane_text,
        true,
        th.shadow,
    );
    text(
        &p,
        Pos2::new(tr.right() + 1.0, r.top() + 50.0),
        Align2::LEFT_TOP,
        t_unit(imp).trim_start_matches('°'),
        15.0,
        th.pane_dim,
        true,
        th.shadow,
    );
    let fl = text(
        &p,
        Pos2::new(tx, r.top() + 92.0),
        Align2::LEFT_TOP,
        &format!("Feels like {}", temp(c.apparent_temperature)),
        12.0,
        th.pane_dim,
        false,
        th.shadow,
    );
    glossary::term(&p, fl, "feels", th.pane_dim);
    let cond = util::wmo(c.weather_code).0;
    let cr = text(
        &p,
        Pos2::new(r.left(), r.top() + 122.0),
        Align2::LEFT_TOP,
        cond,
        14.0,
        th.pane_text,
        true,
        th.shadow,
    );
    glossary::term(&p, cr, glossary::wmo_key(c.weather_code), th.pane_text);
    let hl_y = r.top() + 142.0;
    let h = text(
        &p,
        Pos2::new(r.left(), hl_y),
        Align2::LEFT_TOP,
        "High ",
        12.0,
        th.pane_dim,
        false,
        th.shadow,
    );
    let h2 = text(
        &p,
        Pos2::new(h.right(), hl_y),
        Align2::LEFT_TOP,
        &temp(at(&f.daily.temperature_2m_max, di)),
        12.0,
        th.warm,
        true,
        th.shadow,
    );
    let l = text(
        &p,
        Pos2::new(h2.right() + 12.0, hl_y),
        Align2::LEFT_TOP,
        "Low ",
        12.0,
        th.pane_dim,
        false,
        th.shadow,
    );
    let lo = text(
        &p,
        Pos2::new(l.right(), hl_y),
        Align2::LEFT_TOP,
        &temp(at(&f.daily.temperature_2m_min, di)),
        12.0,
        th.cool,
        true,
        th.shadow,
    );
    glossary::zone(h.union(lo), "hilo");

    // Details
    let rows: Vec<(&str, String)> = vec![
        ("Wind", wind(c.wind_speed_10m, c.wind_direction_10m, imp)),
        (
            "Gusts",
            c.wind_gusts_10m
                .map(|g| format!("{g:.0} {}", w_unit(imp)))
                .unwrap_or("--".into()),
        ),
        ("Humidity", pct(c.relative_humidity_2m)),
        (
            "Dew point",
            format!(
                "{}{}",
                temp(c.dew_point_2m),
                t_unit(imp).trim_start_matches('°')
            ),
        ),
        (
            "Pressure",
            match c.pressure_msl {
                None => "--".into(),
                Some(v) if imp => format!("{:.2} inHg", v * 0.02953),
                Some(v) => format!("{v:.0} hPa"),
            },
        ),
        (
            "Visibility",
            c.visibility
                .map(|v| {
                    if imp {
                        format!("{:.1} mi", v / 1609.344)
                    } else {
                        format!("{:.1} km", v / 1000.0)
                    }
                })
                .unwrap_or("--".into()),
        ),
        ("Cloud cover", pct(c.cloud_cover)),
        (
            "UV index",
            c.uv_index
                .map(|u| format!("{u:.0} {}", util::uv_category(u)))
                .unwrap_or("--".into()),
        ),
        (
            "Rain today",
            format!(
                "{} · {}",
                pct(at(&f.daily.precipitation_probability_max, di)),
                precip(at(&f.daily.precipitation_sum, di), imp)
            ),
        ),
    ];
    let row_h = 19.0;
    let g2_top = g1.bottom() + 12.0;
    let g2_h = 25.0 + 18.0 + rows.len() as f32 * row_h;
    if g2_top + g2_h > rect.bottom() {
        return;
    }
    let g2 = Rect::from_min_size(
        Pos2::new(inner.left(), g2_top),
        Vec2::new(inner.width(), g2_h),
    );
    let r2 = draw::group_box(&p, g2, "Details", th);
    for (i, (k, v)) in rows.iter().enumerate() {
        let y = r2.top() + 8.0 + i as f32 * row_h;
        kv(&p, r2, y, k, v, th);
        if i == 0 {
            if let Some(dir) = c.wind_direction_10m {
                draw::wind_arrow(&p, Pos2::new(r2.left() + 46.0, y), 12.0, dir, th.accent);
            }
        }
    }

    // Sun & moon
    let g3_top = g2.bottom() + 12.0;
    let g3_h = 25.0 + 18.0 + 4.0 * row_h;
    if g3_top + g3_h > rect.bottom() {
        return;
    }
    let g3 = Rect::from_min_size(
        Pos2::new(inner.left(), g3_top),
        Vec2::new(inner.width(), g3_h),
    );
    let r3 = draw::group_box(&p, g3, "Sun & Moon", th);
    let sr = f
        .daily
        .sunrise
        .get(di)
        .cloned()
        .flatten()
        .map(|s| short_time(&s, clock12))
        .unwrap_or("--".into());
    let ss = f
        .daily
        .sunset
        .get(di)
        .cloned()
        .flatten()
        .map(|s| short_time(&s, clock12))
        .unwrap_or("--".into());
    let dl = at(&f.daily.daylight_duration, di)
        .map(util::fmt_duration)
        .unwrap_or("--".into());
    let (mname, _, illum) = util::moon_phase(util::now_unix());
    kv(&p, r3, r3.top() + 8.0, "Sunrise", &sr, th);
    kv(&p, r3, r3.top() + 8.0 + row_h, "Sunset", &ss, th);
    kv(&p, r3, r3.top() + 8.0 + row_h * 2.0, "Daylight", &dl, th);
    let my = r3.top() + 8.0 + row_h * 3.0;
    kv(
        &p,
        r3,
        my,
        "Moon",
        &format!("{mname} {:.0}%", illum * 100.0),
        th,
    );
    let phase =
        ((util::now_unix() - 947_182_440.0) / 86400.0).rem_euclid(29.530588853) / 29.530588853;
    draw::moon_phase_icon(&p, Pos2::new(r3.left() + 50.0, my), 6.5, phase as f32);
}

// ----------------------------------------------------------------- overview

pub fn overview(ui: &mut Ui, rect: Rect, th: &Theme, d: &Data, clock12: bool) -> Option<Tab> {
    let mut action = None;
    let p = ui.painter_at(rect);
    let f = &d.f;
    let mut y = rect.top();

    // Alert banner
    if let Some(a) = d.alert_list().first() {
        let b = Rect::from_min_size(Pos2::new(rect.left(), y), Vec2::new(rect.width(), 32.0));
        let resp = ui.interact(b, ui.id().with("alert-banner"), Sense::click());
        let base = severity_color(a.severity.as_deref());
        draw::rgrad(
            &p,
            b,
            if th.style == Style::Classic { 0.0 } else { 5.0 },
            &[
                (0.0, mix(base, Color32::WHITE, 0.35)),
                (0.5, base),
                (1.0, mix(base, Color32::BLACK, 0.25)),
            ],
        );
        if th.style == Style::Classic {
            draw::bevel(&p, b, true, th);
        } else {
            p.rect_stroke(
                b,
                draw::cr(5.0),
                Stroke::new(
                    if resp.hovered() { 2.0_f32 } else { 1.0_f32 },
                    mix(base, Color32::BLACK, 0.4),
                ),
                egui::StrokeKind::Inside,
            );
        }
        draw::warning_icon(&p, Pos2::new(b.left() + 18.0, b.center().y), 20.0);
        let until = a
            .ends
            .as_ref()
            .or(a.expires.as_ref())
            .map(|t| format!(" until {}", util::fmt_datetime(t, clock12)))
            .unwrap_or_default();
        let more = if d.alert_list().len() > 1 {
            format!("  (+{} more)", d.alert_list().len() - 1)
        } else {
            String::new()
        };
        let msg = format!("{}{}{}  ·  click for details", a.event, until, more);
        text(
            &p,
            Pos2::new(b.left() + 36.0, b.center().y),
            Align2::LEFT_CENTER,
            &draw::fit(&p, &msg, 13.0, true, b.width() - 50.0),
            13.0,
            Color32::WHITE,
            true,
            Some(rgba(0x000000, 140)),
        );
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if resp.clicked() {
            action = Some(Tab::Alerts);
        }
        y = b.bottom() + 10.0;
    }

    // Section: next hours
    let section = |p: &egui::Painter, y: f32, title: &str| -> f32 {
        let r = Rect::from_min_size(Pos2::new(rect.left(), y), Vec2::new(rect.width(), 22.0));
        match th.style {
            Style::Broadcast => {
                draw::header_strip(
                    p,
                    Rect::from_min_size(
                        r.min,
                        Vec2::new(draw::text_width(p, title, 13.5, true) + 28.0, 22.0),
                    ),
                    th,
                    [6.0, 6.0, 6.0, 6.0],
                );
                text(
                    p,
                    r.left_center() + Vec2::new(14.0, 0.0),
                    Align2::LEFT_CENTER,
                    title,
                    13.5,
                    th.header_text,
                    true,
                    th.shadow,
                );
            }
            _ => {
                text(
                    p,
                    r.left_center(),
                    Align2::LEFT_CENTER,
                    title,
                    13.5,
                    th.accent,
                    true,
                    None,
                );
                let tw = draw::text_width(p, title, 13.5, true);
                let ly = r.center().y + 1.0;
                p.line_segment(
                    [Pos2::new(r.left() + tw + 8.0, ly), Pos2::new(r.right(), ly)],
                    Stroke::new(1.0_f32, mix(th.accent, th.page[0].1, 0.6)),
                );
                if th.style == Style::Classic {
                    p.line_segment(
                        [
                            Pos2::new(r.left() + tw + 8.0, ly + 1.0),
                            Pos2::new(r.right(), ly + 1.0),
                        ],
                        Stroke::new(1.0_f32, th.hi),
                    );
                }
            }
        }
        r.bottom() + 6.0
    };

    y = section(&p, y, "Next Hours");
    let start = f.hourly_start();
    let n_h = ((rect.width() + 6.0) / 70.0).floor().clamp(4.0, 12.0) as usize;
    let gap = 6.0;
    let cw = (rect.width() - gap * (n_h as f32 - 1.0)) / n_h as f32;
    let ch = 112.0;
    for k in 0..n_h {
        let i = start + k;
        if i >= f.hourly.time.len() {
            break;
        }
        let r = Rect::from_min_size(
            Pos2::new(rect.left() + k as f32 * (cw + gap), y),
            Vec2::new(cw, ch),
        );
        draw::card(&p, r, th, k == 0);
        let label = if k == 0 {
            "Now".to_string()
        } else {
            util::fmt_hour(&f.hourly.time[i], clock12)
                .trim()
                .to_string()
        };
        text(
            &p,
            Pos2::new(r.center().x, r.top() + 12.0),
            Align2::CENTER_CENTER,
            &label,
            12.0,
            th.text,
            true,
            th.shadow,
        );
        let is_day = at(&f.hourly.is_day, i).unwrap_or(1.0) > 0.5;
        draw::weather_icon(
            &p,
            Pos2::new(r.center().x, r.top() + 46.0),
            44.0,
            at(&f.hourly.weather_code, i),
            is_day,
        );
        text(
            &p,
            Pos2::new(r.center().x, r.top() + 79.0),
            Align2::CENTER_CENTER,
            &temp(at(&f.hourly.temperature_2m, i)),
            16.0,
            th.text,
            true,
            th.shadow,
        );
        let rp = at(&f.hourly.precipitation_probability, i).unwrap_or(0.0);
        let rc = if th.style == Style::Broadcast {
            th.cool
        } else {
            hex(0x1F63D6)
        };
        let pr = text(
            &p,
            Pos2::new(r.center().x, r.top() + 98.0),
            Align2::CENTER_CENTER,
            &format!("{rp:.0}%"),
            11.5,
            if rp >= 20.0 { rc } else { th.dim },
            rp >= 20.0,
            th.shadow,
        );
        glossary::zone(pr.expand(3.0), "pop");
        glossary::zone(
            Rect::from_center_size(Pos2::new(r.center().x, r.top() + 46.0), Vec2::splat(44.0)),
            glossary::wmo_key(at(&f.hourly.weather_code, i)),
        );
    }
    y += ch + 14.0;

    // Section: extended forecast
    y = section(&p, y, "Extended Forecast");
    let di = f.today_index();
    let n_d = (f.daily.time.len().saturating_sub(di)).min(7);
    if n_d == 0 {
        return action;
    }
    let dw = (rect.width() - gap * (n_d as f32 - 1.0)) / n_d as f32;
    let dh = (rect.bottom() - y).clamp(150.0, 230.0);
    for k in 0..n_d {
        let i = di + k;
        let r = Rect::from_min_size(
            Pos2::new(rect.left() + k as f32 * (dw + gap), y),
            Vec2::new(dw, dh),
        );
        draw::card(&p, r, th, false);
        let head = Rect::from_min_size(r.min + Vec2::splat(1.0), Vec2::new(r.width() - 2.0, 36.0));
        let rr = match th.style {
            Style::Classic => 0.0,
            Style::Xp | Style::Aero => 5.0,
            Style::Broadcast => 6.0,
        };
        if th.style == Style::Classic {
            p.rect_filled(head, 0, th.accent);
        } else {
            draw::header_strip(&p, head, th, [rr, rr, 0.0, 0.0]);
        }
        let dname = match k {
            0 => "Today".to_string(),
            1 => "Tomorrow".to_string(),
            _ => util::fmt_day(&f.daily.time[i])
                .split_whitespace()
                .next()
                .unwrap_or("")
                .to_string(),
        };
        let date = util::fmt_day(&f.daily.time[i]);
        let date = date
            .split_whitespace()
            .skip(1)
            .collect::<Vec<_>>()
            .join(" ");
        let htc = if th.style == Style::Classic {
            Color32::WHITE
        } else {
            th.header_text
        };
        text(
            &p,
            Pos2::new(head.center().x, head.top() + 12.0),
            Align2::CENTER_CENTER,
            &draw::fit(&p, &dname, 13.0, true, dw - 6.0),
            13.0,
            htc,
            true,
            th.shadow,
        );
        text(
            &p,
            Pos2::new(head.center().x, head.top() + 27.0),
            Align2::CENTER_CENTER,
            &date,
            11.0,
            mix(htc, th.header_row[0].1, 0.25),
            false,
            th.shadow,
        );
        let icon_y = head.bottom() + 34.0;
        draw::weather_icon(
            &p,
            Pos2::new(r.center().x, icon_y),
            58.0,
            at(&f.daily.weather_code, i),
            true,
        );
        let cond = util::wmo(at(&f.daily.weather_code, i)).0;
        let mut ty = icon_y + 36.0;
        let ck = glossary::wmo_key(at(&f.daily.weather_code, i));
        glossary::zone(
            Rect::from_center_size(Pos2::new(r.center().x, icon_y), Vec2::splat(58.0)),
            ck,
        );
        for line in wrap_lines(&p, cond, 11.5, false, dw - 10.0, 2) {
            let lr = text(
                &p,
                Pos2::new(r.center().x, ty),
                Align2::CENTER_CENTER,
                &line,
                11.5,
                th.text,
                false,
                th.shadow,
            );
            glossary::zone(lr, ck);
            ty += 14.0;
        }
        let ty = (icon_y + 66.0).max(ty + 4.0);
        text(
            &p,
            Pos2::new(r.center().x - 3.0, ty + 8.0),
            Align2::RIGHT_CENTER,
            &temp(at(&f.daily.temperature_2m_max, i)),
            19.0,
            th.warm,
            true,
            th.shadow,
        );
        text(
            &p,
            Pos2::new(r.center().x + 3.0, ty + 10.0),
            Align2::LEFT_CENTER,
            &temp(at(&f.daily.temperature_2m_min, i)),
            14.0,
            th.cool,
            true,
            th.shadow,
        );
        if ty + 30.0 < r.bottom() {
            let rp = at(&f.daily.precipitation_probability_max, i).unwrap_or(0.0);
            let s = format!("Rain {rp:.0}%");
            let rr = text(
                &p,
                Pos2::new(r.center().x, ty + 31.0),
                Align2::CENTER_CENTER,
                &s,
                11.5,
                th.dim,
                false,
                th.shadow,
            );
            glossary::zone(rr, "pop");
        }
        // Extra detail lines when the card is tall enough.
        let extra = [
            at(&f.daily.wind_speed_10m_max, i)
                .map(|w| (format!("Wind {w:.0} {}", w_unit(d.imperial)), "wind")),
            at(&f.daily.uv_index_max, i)
                .map(|u| (format!("UV {u:.0} {}", util::uv_category(u)), "uv")),
        ];
        let mut ey = ty + 49.0;
        for (line, key) in extra.into_iter().flatten() {
            if ey + 8.0 > r.bottom() {
                break;
            }
            let line = draw::fit(&p, &line, 11.0, false, dw - 8.0);
            let lr = text(
                &p,
                Pos2::new(r.center().x, ey),
                Align2::CENTER_CENTER,
                &line,
                11.0,
                th.dim,
                false,
                th.shadow,
            );
            glossary::zone(lr, key);
            ey += 16.0;
        }
    }
    action
}

pub fn severity_color(sev: Option<&str>) -> Color32 {
    match sev {
        Some("Extreme") => hex(0x9C1AB0),
        Some("Severe") => hex(0xD62828),
        Some("Moderate") => hex(0xE07A10),
        Some("Minor") => hex(0xC9A100),
        _ => hex(0x2C6BD6),
    }
}

// -------------------------------------------------------------- list helpers

struct Cols {
    xs: Vec<f32>,
    ws: Vec<f32>,
}

fn columns(left: f32, width: f32, weights: &[f32]) -> Cols {
    let total: f32 = weights.iter().sum();
    let mut xs = Vec::new();
    let mut ws = Vec::new();
    let mut x = left;
    for w in weights {
        let px = w / total * width;
        xs.push(x);
        ws.push(px);
        x += px;
    }
    Cols { xs, ws }
}

fn list_header(p: &egui::Painter, r: Rect, th: &Theme, cols: &Cols, labels: &[&str]) {
    draw::header_strip(p, r, th, [0.0; 4]);
    match th.style {
        Style::Xp => {
            p.line_segment(
                [r.left_bottom(), r.right_bottom()],
                Stroke::new(1.0_f32, hex(0xD6D2C2)),
            );
        }
        Style::Aero => {
            p.line_segment(
                [r.left_bottom(), r.right_bottom()],
                Stroke::new(1.0_f32, hex(0xD5DFEA)),
            );
        }
        _ => {}
    }
    for (i, l) in labels.iter().enumerate() {
        let x = cols.xs[i];
        let lr = text(
            p,
            Pos2::new(x + 6.0, r.center().y),
            Align2::LEFT_CENTER,
            l,
            12.0,
            th.header_text,
            th.style == Style::Broadcast,
            th.shadow,
        );
        if let Some(k) = glossary::key_for_label(l) {
            glossary::term(p, lr, k, th.header_text);
        }
        if i > 0 && th.style == Style::Aero {
            p.line_segment(
                [Pos2::new(x, r.top() + 2.0), Pos2::new(x, r.bottom() - 2.0)],
                Stroke::new(1.0_f32, hex(0xE3E8EE)),
            );
        }
        if i > 0 && th.style == Style::Xp {
            p.line_segment(
                [Pos2::new(x, r.top() + 4.0), Pos2::new(x, r.bottom() - 4.0)],
                Stroke::new(1.0_f32, hex(0xC7C5B2)),
            );
            p.line_segment(
                [
                    Pos2::new(x + 1.0, r.top() + 4.0),
                    Pos2::new(x + 1.0, r.bottom() - 4.0),
                ],
                Stroke::new(1.0_f32, Color32::WHITE),
            );
        }
    }
}

fn list_frame(p: &egui::Painter, r: Rect, th: &Theme) {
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

fn row_bg(p: &egui::Painter, r: Rect, th: &Theme, idx: usize, hovered: bool) -> (Color32, Color32) {
    let list_text = if th.style == Style::Broadcast {
        th.text
    } else {
        Color32::BLACK
    };
    let list_dim = if th.style == Style::Broadcast {
        th.dim
    } else {
        hex(0x555555)
    };
    if hovered && th.mac.is_some() && th.mac != Some(crate::theme::Mac::Platinum) {
        // macOS selection: solid accent highlight with white text.
        let rad = if th.mac == Some(crate::theme::Mac::BigSur) {
            5.0
        } else {
            0.0
        };
        p.rect_filled(
            r.shrink2(Vec2::new(if rad > 0.0 { 3.0 } else { 0.0 }, 0.0)),
            draw::cr(rad),
            th.accent,
        );
        return (Color32::WHITE, mix(Color32::WHITE, th.accent, 0.25));
    }
    if hovered {
        if th.style == Style::Aero {
            let tc = draw::aero_highlight(p, r.shrink2(Vec2::new(2.0, 0.5)));
            return (tc, hex(0x4C607A));
        }
        p.rect_filled(r, 0, th.hover);
        return (th.hover_text, mix(th.hover_text, th.hover, 0.25));
    }
    if idx % 2 == 1 {
        p.rect_filled(r, 0, th.row_alt);
    }
    (list_text, list_dim)
}

fn scroll_in(ui: &mut Ui, rect: Rect, id: &str, add: impl FnOnce(&mut Ui)) {
    ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
        ScrollArea::vertical()
            .id_salt(id)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                add(ui)
            });
    });
}

/// Like `scroll_in`, but for uniform rows: only rows in view are built.
fn scroll_rows(
    ui: &mut Ui,
    rect: Rect,
    id: &str,
    row_h: f32,
    n: usize,
    add: impl FnOnce(&mut Ui, std::ops::Range<usize>),
) {
    ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        ScrollArea::vertical()
            .id_salt(id)
            .auto_shrink([false, false])
            .show_rows(ui, row_h, n, add);
    });
}

// ------------------------------------------------------------------ hourly

/// Temperature line and precipitation-chance bars for the next 48 hours.
pub fn hourly_chart(
    p: &egui::Painter,
    chart: Rect,
    th: &Theme,
    d: &Data,
    clock12: bool,
    card: bool,
) {
    let f = &d.f;
    let h = &f.hourly;
    let start = f.hourly_start();
    let end = (start + 48).min(h.time.len());
    if start >= end {
        return;
    }
    if card {
        draw::card(p, chart, th, false);
    }
    let plot = Rect::from_min_max(
        chart.min + Vec2::new(40.0, 22.0),
        chart.max - Vec2::new(14.0, 24.0),
    );
    let temps: Vec<Option<f64>> = (start..end).map(|i| at(&h.temperature_2m, i)).collect();
    let vals: Vec<f64> = temps.iter().flatten().copied().collect();
    if vals.is_empty() {
        return;
    }
    let lo = vals.iter().cloned().fold(f64::MAX, f64::min).floor() - 2.0;
    let hi = vals.iter().cloned().fold(f64::MIN, f64::max).ceil() + 2.0;
    let n = end - start;
    let dx = plot.width() / (n.max(2) - 1) as f32;
    let ypos = |v: f64| plot.bottom() - ((v - lo) / (hi - lo)) as f32 * plot.height();
    text(
        p,
        chart.min + Vec2::new(10.0, 5.0),
        Align2::LEFT_TOP,
        &format!("Temperature & chance of precipitation, next {n} hours"),
        12.0,
        th.text,
        true,
        th.shadow,
    );
    let grid = mix(th.text, th.card[0].1, 0.82);
    for k in 0..=4 {
        let v = lo + (hi - lo) * k as f64 / 4.0;
        let y = ypos(v);
        p.line_segment(
            [Pos2::new(plot.left(), y), Pos2::new(plot.right(), y)],
            Stroke::new(1.0_f32, grid),
        );
        text(
            p,
            Pos2::new(plot.left() - 6.0, y),
            Align2::RIGHT_CENTER,
            &temp(Some(v)),
            10.5,
            th.dim,
            false,
            th.shadow,
        );
    }
    // Precip probability bars
    let rain_col = if th.style == Style::Broadcast {
        rgba(0x9FD0FF, 120)
    } else {
        rgba(0x2F7BE6, 90)
    };
    for k in 0..n {
        if let Some(pp) = at(&h.precipitation_probability, start + k) {
            if pp > 0.0 {
                let bh = (pp as f32 / 100.0) * plot.height() * 0.45;
                let x = plot.left() + k as f32 * dx;
                p.rect_filled(
                    Rect::from_min_max(
                        Pos2::new(x - dx * 0.35, plot.bottom() - bh),
                        Pos2::new(x + dx * 0.35, plot.bottom()),
                    ),
                    0,
                    rain_col,
                );
            }
        }
    }
    // Day boundaries and hour labels
    for k in 0..n {
        let t = &h.time[start + k];
        let x = plot.left() + k as f32 * dx;
        if t.ends_with("T00:00") && k > 0 {
            p.line_segment(
                [Pos2::new(x, plot.top()), Pos2::new(x, plot.bottom())],
                Stroke::new(1.0_f32, mix(th.accent, th.card[0].1, 0.5)),
            );
            text(
                p,
                Pos2::new(x + 4.0, plot.top() + 2.0),
                Align2::LEFT_TOP,
                &util::fmt_day(t),
                10.5,
                th.accent,
                true,
                th.shadow,
            );
        }
        if k % 6 == 0 {
            text(
                p,
                Pos2::new(x, plot.bottom() + 11.0),
                Align2::CENTER_CENTER,
                util::fmt_hour(t, clock12).trim(),
                10.5,
                th.dim,
                false,
                th.shadow,
            );
        }
    }
    // Filled area + line
    let pts: Vec<Pos2> = temps
        .iter()
        .enumerate()
        .filter_map(|(k, v)| v.map(|v| Pos2::new(plot.left() + k as f32 * dx, ypos(v))))
        .collect();
    let mut mesh = egui::epaint::Mesh::default();
    for (k, pt) in pts.iter().enumerate() {
        mesh.colored_vertex(*pt, th.chart_fill);
        mesh.colored_vertex(Pos2::new(pt.x, plot.bottom()), Color32::TRANSPARENT);
        if k > 0 {
            let b = k as u32 * 2;
            mesh.add_triangle(b - 2, b - 1, b);
            mesh.add_triangle(b - 1, b, b + 1);
        }
    }
    p.add(Shape::mesh(mesh));
    p.add(Shape::line(
        pts.iter().map(|q| *q + Vec2::new(0.0, 1.5)).collect(),
        Stroke::new(3.0_f32, rgba(0x000000, 40)),
    ));
    p.add(Shape::line(
        pts.clone(),
        Stroke::new(2.5_f32, th.chart_line),
    ));
    for (k, pt) in pts.iter().enumerate() {
        if k % 6 == 0 {
            p.circle_filled(*pt, 3.5, Color32::WHITE);
            p.circle_stroke(*pt, 3.5, Stroke::new(1.5_f32, th.chart_line));
        }
    }
}

pub fn hourly(ui: &mut Ui, rect: Rect, th: &Theme, d: &Data, clock12: bool) {
    let p = ui.painter_at(rect);
    let f = &d.f;
    let h = &f.hourly;
    let start = f.hourly_start();
    let end = (start + 48).min(h.time.len());
    if start >= end {
        return;
    }

    let chart = Rect::from_min_size(rect.min, Vec2::new(rect.width(), 170.0));
    hourly_chart(&p, chart, th, d, clock12, true);

    // Table
    let table = Rect::from_min_max(Pos2::new(rect.left(), chart.bottom() + 10.0), rect.max);
    list_frame(&p, table, th);
    let inner = table.shrink(2.0);
    let cols = columns(
        inner.left(),
        inner.width() - 14.0,
        &[1.1, 0.5, 2.2, 0.8, 0.8, 0.8, 1.0, 1.6, 0.9, 0.5],
    );
    let head = Rect::from_min_size(inner.min, Vec2::new(inner.width(), 22.0));
    list_header(
        &p,
        head,
        th,
        &cols,
        &[
            "Time",
            "",
            "Conditions",
            "Temp",
            "Feels",
            "Rain",
            "Precip",
            "Wind",
            "Humidity",
            "UV",
        ],
    );
    let body = Rect::from_min_max(Pos2::new(inner.left(), head.bottom()), inner.max);
    // One entry per visual row: a day header (None) or an hour index. All rows
    // are the same height so only the visible ones are laid out each frame.
    // (Some(row index), hour) for an hour row, (None, first hour of day) for a day header.
    let mut rows: Vec<(Option<usize>, usize)> = Vec::with_capacity(end - start + 3);
    for (idx, i) in (start..end).enumerate() {
        if idx > 0 && h.time[i].ends_with("T00:00") {
            rows.push((None, i));
        }
        rows.push((Some(idx), i));
    }
    scroll_rows(ui, body, "hourly-list", 26.0, rows.len(), |ui, range| {
        for &(kind, i) in &rows[range] {
            let Some(idx) = kind else {
                let day = h.time[i].get(0..10).unwrap_or("").to_string();
                let (r, _) = ui.allocate_exact_size(Vec2::new(body.width(), 26.0), Sense::hover());
                let p = ui.painter();
                let c = if th.style == Style::Broadcast {
                    th.group_head[1].1
                } else {
                    mix(th.accent, Color32::WHITE, 0.85)
                };
                p.rect_filled(r, 0, c);
                text(
                    p,
                    r.left_center() + Vec2::new(8.0, 0.0),
                    Align2::LEFT_CENTER,
                    &util::fmt_day(&day),
                    12.0,
                    if th.style == Style::Broadcast {
                        th.header_text
                    } else {
                        th.accent
                    },
                    true,
                    th.shadow,
                );
                continue;
            };
            let t = &h.time[i];
            let (r, resp) = ui.allocate_exact_size(Vec2::new(body.width(), 26.0), Sense::hover());
            let p = ui.painter();
            let (tc, dc) = row_bg(p, r, th, idx, resp.hovered());
            let y = r.center().y;
            let cx = |c: usize| cols.xs[c] + 6.0;
            let is_day = at(&h.is_day, i).unwrap_or(1.0) > 0.5;
            text(
                p,
                Pos2::new(cx(0), y),
                Align2::LEFT_CENTER,
                util::fmt_hour(t, clock12).trim(),
                12.0,
                tc,
                true,
                th.shadow,
            );
            draw::weather_icon(
                p,
                Pos2::new(cols.xs[1] + cols.ws[1] / 2.0, y),
                24.0,
                at(&h.weather_code, i),
                is_day,
            );
            let cr = text(
                p,
                Pos2::new(cx(2), y),
                Align2::LEFT_CENTER,
                &draw::fit(
                    p,
                    util::wmo(at(&h.weather_code, i)).0,
                    12.0,
                    false,
                    cols.ws[2] - 8.0,
                ),
                12.0,
                tc,
                false,
                th.shadow,
            );
            glossary::zone_in(ui, cr, glossary::wmo_key(at(&h.weather_code, i)));
            let tv = at(&h.temperature_2m, i);
            let tcol = if resp.hovered() {
                tc
            } else {
                tv.map(|v| mix(temp_color(celsius(v, d.imperial)), tc, 0.35))
                    .unwrap_or(tc)
            };
            text(
                p,
                Pos2::new(cx(3), y),
                Align2::LEFT_CENTER,
                &temp(tv),
                12.5,
                tcol,
                true,
                th.shadow,
            );
            text(
                p,
                Pos2::new(cx(4), y),
                Align2::LEFT_CENTER,
                &temp(at(&h.apparent_temperature, i)),
                12.0,
                dc,
                false,
                th.shadow,
            );
            text(
                p,
                Pos2::new(cx(5), y),
                Align2::LEFT_CENTER,
                &pct(at(&h.precipitation_probability, i)),
                12.0,
                tc,
                false,
                th.shadow,
            );
            text(
                p,
                Pos2::new(cx(6), y),
                Align2::LEFT_CENTER,
                &precip(at(&h.precipitation, i), d.imperial),
                12.0,
                dc,
                false,
                th.shadow,
            );
            if let Some(dir) = at(&h.wind_direction_10m, i) {
                draw::wind_arrow(
                    p,
                    Pos2::new(cx(7) + 5.0, y),
                    11.0,
                    dir,
                    if resp.hovered() { tc } else { th.accent },
                );
            }
            text(
                p,
                Pos2::new(cx(7) + 16.0, y),
                Align2::LEFT_CENTER,
                &wind(
                    at(&h.wind_speed_10m, i),
                    at(&h.wind_direction_10m, i),
                    d.imperial,
                ),
                12.0,
                tc,
                false,
                th.shadow,
            );
            text(
                p,
                Pos2::new(cx(8), y),
                Align2::LEFT_CENTER,
                &pct(at(&h.relative_humidity_2m, i)),
                12.0,
                dc,
                false,
                th.shadow,
            );
            text(
                p,
                Pos2::new(cx(9), y),
                Align2::LEFT_CENTER,
                &at(&h.uv_index, i)
                    .map(|u| format!("{u:.0}"))
                    .unwrap_or("--".into()),
                12.0,
                dc,
                false,
                th.shadow,
            );
        }
    });
}

// ------------------------------------------------------------------- daily

pub fn daily(ui: &mut Ui, rect: Rect, th: &Theme, d: &Data, clock12: bool) {
    let p = ui.painter_at(rect);
    let f = &d.f;
    let dd = &f.daily;
    let start = f.today_index();
    let end = dd.time.len();
    if start >= end {
        return;
    }
    list_frame(&p, rect, th);
    let inner = rect.shrink(2.0);
    let cols = columns(
        inner.left(),
        inner.width() - 14.0,
        &[1.25, 0.6, 1.6, 0.55, 1.7, 0.55, 0.65, 0.85, 1.75, 0.45, 1.1],
    );
    let head = Rect::from_min_size(inner.min, Vec2::new(inner.width(), 22.0));
    list_header(
        &p,
        head,
        th,
        &cols,
        &[
            "Day",
            "",
            "Conditions",
            "Low",
            "",
            "High",
            "Rain",
            "Precip",
            "Wind",
            "UV",
            "Sun",
        ],
    );
    let lo = (start..end)
        .filter_map(|i| at(&dd.temperature_2m_min, i))
        .fold(f64::MAX, f64::min);
    let hi = (start..end)
        .filter_map(|i| at(&dd.temperature_2m_max, i))
        .fold(f64::MIN, f64::max);
    let body = Rect::from_min_max(Pos2::new(inner.left(), head.bottom()), inner.max);
    scroll_in(ui, body, "daily-list", |ui| {
        for (idx, i) in (start..end).enumerate() {
            let (r, resp) = ui.allocate_exact_size(Vec2::new(body.width(), 46.0), Sense::hover());
            let p = ui.painter();
            let (tc, dc) = row_bg(p, r, th, idx, resp.hovered());
            let y = r.center().y;
            let cx = |c: usize| cols.xs[c] + 6.0;
            let date = &dd.time[i];
            let name = match idx {
                0 => "Today".to_string(),
                1 => "Tomorrow".to_string(),
                _ => util::fmt_day(date)
                    .split_whitespace()
                    .next()
                    .unwrap_or("")
                    .to_string(),
            };
            let fd = util::fmt_day(date);
            text(
                p,
                Pos2::new(cx(0), y - 8.0),
                Align2::LEFT_CENTER,
                &name,
                12.5,
                tc,
                true,
                th.shadow,
            );
            text(
                p,
                Pos2::new(cx(0), y + 9.0),
                Align2::LEFT_CENTER,
                &fd.split_whitespace().skip(1).collect::<Vec<_>>().join(" "),
                11.0,
                dc,
                false,
                th.shadow,
            );
            draw::weather_icon(
                p,
                Pos2::new(cols.xs[1] + cols.ws[1] / 2.0, y),
                36.0,
                at(&dd.weather_code, i),
                true,
            );
            for (li, line) in wrap_lines(
                p,
                util::wmo(at(&dd.weather_code, i)).0,
                12.0,
                false,
                cols.ws[2] - 8.0,
                2,
            )
            .iter()
            .enumerate()
            {
                let lr = text(
                    p,
                    Pos2::new(cx(2), y - 7.0 + li as f32 * 15.0),
                    Align2::LEFT_CENTER,
                    line,
                    12.0,
                    tc,
                    false,
                    th.shadow,
                );
                glossary::zone_in(ui, lr, glossary::wmo_key(at(&dd.weather_code, i)));
            }
            let tmin = at(&dd.temperature_2m_min, i);
            let tmax = at(&dd.temperature_2m_max, i);
            text(
                p,
                Pos2::new(cx(3), y),
                Align2::LEFT_CENTER,
                &temp(tmin),
                13.0,
                if resp.hovered() { tc } else { th.cool },
                true,
                th.shadow,
            );
            text(
                p,
                Pos2::new(cx(5), y),
                Align2::LEFT_CENTER,
                &temp(tmax),
                13.0,
                if resp.hovered() { tc } else { th.warm },
                true,
                th.shadow,
            );
            // Range bar
            let track = Rect::from_min_max(
                Pos2::new(cols.xs[4] + 4.0, y - 4.0),
                Pos2::new(cols.xs[4] + cols.ws[4] - 6.0, y + 4.0),
            );
            glossary::zone_in(ui, track.expand2(Vec2::new(0.0, 8.0)), "range");
            match th.style {
                Style::Classic => {
                    p.rect_filled(track, 0, Color32::WHITE);
                    draw::bevel(p, track.expand(1.0), false, th);
                }
                _ => {
                    p.rect_filled(track, draw::cr(4.0), rgba(0x000000, 35));
                    p.rect_stroke(
                        track,
                        draw::cr(4.0),
                        Stroke::new(1.0_f32, rgba(0x000000, 50)),
                        egui::StrokeKind::Inside,
                    );
                }
            }
            if let (Some(a), Some(b)) = (tmin, tmax) {
                if hi > lo {
                    let x0 = track.left() + ((a - lo) / (hi - lo)) as f32 * track.width();
                    let x1 = track.left() + ((b - lo) / (hi - lo)) as f32 * track.width();
                    let bar = Rect::from_min_max(
                        Pos2::new(x0, track.top()),
                        Pos2::new(x1.max(x0 + 6.0), track.bottom()),
                    );
                    draw::hgrad(
                        p,
                        bar,
                        &[
                            (0.0, temp_color(celsius(a, d.imperial))),
                            (1.0, temp_color(celsius(b, d.imperial))),
                        ],
                    );
                    let gl = Rect::from_min_max(bar.min, Pos2::new(bar.right(), bar.center().y));
                    p.rect_filled(gl, 0, rgba(0xFFFFFF, 80));
                    if th.style != Style::Classic {
                        p.rect_stroke(
                            bar,
                            draw::cr(3.0),
                            Stroke::new(1.0_f32, rgba(0x000000, 70)),
                            egui::StrokeKind::Inside,
                        );
                    }
                }
            }
            text(
                p,
                Pos2::new(cx(6), y),
                Align2::LEFT_CENTER,
                &pct(at(&dd.precipitation_probability_max, i)),
                12.0,
                tc,
                false,
                th.shadow,
            );
            let mut pr = precip(at(&dd.precipitation_sum, i), d.imperial);
            if let Some(s) = at(&dd.snowfall_sum, i).filter(|s| *s > 0.0) {
                pr = format!("{s:.1} {} snow", if d.imperial { "in" } else { "cm" });
            }
            text(
                p,
                Pos2::new(cx(7), y),
                Align2::LEFT_CENTER,
                &draw::fit(p, &pr, 12.0, false, cols.ws[7] - 6.0),
                12.0,
                dc,
                false,
                th.shadow,
            );
            if let Some(dir) = at(&dd.wind_direction_10m_dominant, i) {
                draw::wind_arrow(
                    p,
                    Pos2::new(cx(8) + 5.0, y - 7.0),
                    11.0,
                    dir,
                    if resp.hovered() { tc } else { th.accent },
                );
            }
            text(
                p,
                Pos2::new(cx(8) + 16.0, y - 7.0),
                Align2::LEFT_CENTER,
                &wind(
                    at(&dd.wind_speed_10m_max, i),
                    at(&dd.wind_direction_10m_dominant, i),
                    d.imperial,
                ),
                12.0,
                tc,
                false,
                th.shadow,
            );
            if let Some(g) = at(&dd.wind_gusts_10m_max, i) {
                text(
                    p,
                    Pos2::new(cx(8) + 16.0, y + 9.0),
                    Align2::LEFT_CENTER,
                    &format!("gusts {g:.0}"),
                    11.0,
                    dc,
                    false,
                    th.shadow,
                );
            }
            text(
                p,
                Pos2::new(cx(9), y),
                Align2::LEFT_CENTER,
                &at(&dd.uv_index_max, i)
                    .map(|u| format!("{u:.0}"))
                    .unwrap_or("--".into()),
                12.0,
                tc,
                false,
                th.shadow,
            );
            let sr = dd
                .sunrise
                .get(i)
                .cloned()
                .flatten()
                .map(|s| short_time(&s, clock12))
                .unwrap_or_default();
            let ss = dd
                .sunset
                .get(i)
                .cloned()
                .flatten()
                .map(|s| short_time(&s, clock12))
                .unwrap_or_default();
            text(
                p,
                Pos2::new(cx(10), y - 8.0),
                Align2::LEFT_CENTER,
                &format!("↑ {sr}"),
                11.5,
                tc,
                false,
                th.shadow,
            );
            text(
                p,
                Pos2::new(cx(10), y + 9.0),
                Align2::LEFT_CENTER,
                &format!("↓ {ss}"),
                11.5,
                dc,
                false,
                th.shadow,
            );
        }
    });
}

// ------------------------------------------------------------- air quality

pub fn air(ui: &mut Ui, rect: Rect, th: &Theme, d: &Data) {
    let p = ui.painter_at(rect);
    let a = match &d.aq {
        Ok(a) => a,
        Err(e) => {
            message(&p, rect, th, "Air quality data is unavailable.", e);
            return;
        }
    };
    let c = &a.current;
    let gap = 12.0;
    let gw = (rect.width() - gap) / 2.0;
    let gh = 190.0;
    let now_key = c.time.get(0..13).unwrap_or("").to_string();
    let start = a
        .hourly
        .time
        .iter()
        .position(|t| t.get(0..13).map(|h| h >= now_key.as_str()).unwrap_or(false))
        .unwrap_or(0);
    let peak = |v: &[Num]| {
        (start..(start + 24).min(v.len()))
            .filter_map(|i| at(v, i))
            .fold(None, |m: Option<f64>, x| Some(m.map_or(x, |m| m.max(x))))
    };

    let us_bands = [
        (50.0, hex(0x2BB24C)),
        (100.0, hex(0xF2D21B)),
        (150.0, hex(0xF28C1B)),
        (200.0, hex(0xE0302A)),
        (300.0, hex(0x8F3F97)),
    ];
    let eu_bands = [
        (20.0, hex(0x50F0E6)),
        (40.0, hex(0x50CCAA)),
        (60.0, hex(0xF0E641)),
        (80.0, hex(0xFF5050)),
        (100.0, hex(0x960032)),
    ];
    let gauges: [(
        &str,
        Num,
        &[(f64, Color32)],
        f64,
        fn(f64) -> &'static str,
        Option<f64>,
    ); 2] = [
        (
            "US AQI (EPA)",
            c.us_aqi,
            &us_bands,
            300.0,
            util::us_aqi_category,
            peak(&a.hourly.us_aqi),
        ),
        (
            "European AQI (EEA)",
            c.european_aqi,
            &eu_bands,
            100.0,
            util::eu_aqi_category,
            peak(&a.hourly.european_aqi),
        ),
    ];
    for (k, (title, val, bands, max, cat, pk)) in gauges.iter().enumerate() {
        let r = Rect::from_min_size(
            rect.min + Vec2::new(k as f32 * (gw + gap), 0.0),
            Vec2::new(gw, gh),
        );
        let inner = draw::group_box(&p, r, title, th);
        glossary::zone(
            Rect::from_min_max(r.min, Pos2::new(r.right(), r.top() + 26.0)),
            if k == 0 { "us_aqi" } else { "eu_aqi" },
        );
        let tcol = if th.style == Style::Broadcast {
            th.text
        } else {
            th.pane_text
        };
        let Some(v) = val else {
            text(
                &p,
                inner.center(),
                Align2::CENTER_CENTER,
                "No data",
                13.0,
                tcol,
                false,
                th.shadow,
            );
            continue;
        };
        let rad = (inner.height() * 0.62).min(inner.width() * 0.32);
        let center = Pos2::new(inner.left() + rad + 14.0, inner.top() + rad + 10.0);
        draw::gauge(&p, center, rad, *v, bands, *max, th);
        let tx = center.x + rad + 22.0;
        text(
            &p,
            Pos2::new(tx, inner.top() + 14.0),
            Align2::LEFT_TOP,
            &format!("{v:.0}"),
            34.0,
            tcol,
            true,
            th.shadow,
        );
        let catc = bands
            .iter()
            .find(|(u, _)| *v <= *u)
            .map(|b| b.1)
            .unwrap_or(bands[bands.len() - 1].1);
        let cat_s = cat(*v);
        let lines = wrap_lines(&p, cat_s, 13.0, true, inner.right() - tx, 2);
        for (i, l) in lines.iter().enumerate() {
            let lr = text(
                &p,
                Pos2::new(tx + 16.0, inner.top() + 62.0 + i as f32 * 16.0),
                Align2::LEFT_TOP,
                l,
                13.0,
                tcol,
                true,
                th.shadow,
            );
            if i == 0 {
                p.circle_filled(Pos2::new(tx + 5.0, lr.center().y), 5.0, catc);
                p.circle_stroke(
                    Pos2::new(tx + 5.0, lr.center().y),
                    5.0,
                    Stroke::new(1.0_f32, rgba(0x000000, 90)),
                );
            }
        }
        if let Some(pk) = pk {
            text(
                &p,
                Pos2::new(tx, inner.bottom() - 18.0),
                Align2::LEFT_TOP,
                &format!("24 h peak: {pk:.0} ({})", cat(*pk)),
                11.5,
                if th.style == Style::Broadcast {
                    th.dim
                } else {
                    th.pane_dim
                },
                false,
                th.shadow,
            );
        }
    }

    // Pollutants
    let pr = Rect::from_min_max(Pos2::new(rect.left(), rect.top() + gh + gap), rect.max);
    let inner = draw::group_box(&p, pr, "Pollutants & Pollen (Copernicus CAMS)", th);
    let u = |k: &str| a.current_units.get(k).cloned().unwrap_or_default();
    // Reference scales: WHO 2021 24-hour / 8-hour guideline levels (µg/m³).
    let items: [(&str, Num, &str, f64); 6] = [
        ("PM2.5", c.pm2_5, "pm2_5", 15.0),
        ("PM10", c.pm10, "pm10", 45.0),
        ("Ozone (O₃)", c.ozone, "ozone", 100.0),
        ("NO₂", c.nitrogen_dioxide, "nitrogen_dioxide", 25.0),
        ("SO₂", c.sulphur_dioxide, "sulphur_dioxide", 40.0),
        ("CO", c.carbon_monoxide, "carbon_monoxide", 4000.0),
    ];
    let tcol = if th.style == Style::Broadcast {
        th.text
    } else {
        th.pane_text
    };
    let dcol = if th.style == Style::Broadcast {
        th.dim
    } else {
        th.pane_dim
    };
    let row_h = 22.0;
    let colw = inner.width() / 2.0;
    for (k, (name, v, key, who)) in items.iter().enumerate() {
        let col = (k % 2) as f32;
        let row = (k / 2) as f32;
        let x = inner.left() + col * colw;
        let y = inner.top() + 8.0 + row * row_h;
        if y > inner.bottom() {
            break;
        }
        let nr = text(
            &p,
            Pos2::new(x, y),
            Align2::LEFT_CENTER,
            name,
            12.0,
            tcol,
            true,
            th.shadow,
        );
        if let Some(k) = glossary::key_for_label(name) {
            glossary::term(&p, nr, k, tcol);
        }
        let bar = Rect::from_min_max(
            Pos2::new(x + 82.0, y - 5.0),
            Pos2::new(x + colw - 120.0, y + 5.0),
        );
        p.rect_filled(bar, draw::cr(3.0), rgba(0x000000, 30));
        if let Some(v) = v {
            let frac = (*v / (who * 2.0)).clamp(0.0, 1.0) as f32;
            let col = if *v <= *who {
                hex(0x2BB24C)
            } else if *v <= who * 2.0 {
                hex(0xF28C1B)
            } else {
                hex(0xE0302A)
            };
            let fill = Rect::from_min_max(
                bar.min,
                Pos2::new(bar.left() + bar.width() * frac.max(0.02), bar.bottom()),
            );
            draw::vgrad(
                &p,
                fill,
                [3.0; 4],
                &[(0.0, mix(col, Color32::WHITE, 0.45)), (1.0, col)],
            );
            // WHO guideline tick at the midpoint
            let mx = bar.center().x;
            p.line_segment(
                [
                    Pos2::new(mx, bar.top() - 2.0),
                    Pos2::new(mx, bar.bottom() + 2.0),
                ],
                Stroke::new(1.0_f32, dcol),
            );
            text(
                &p,
                Pos2::new(bar.right() + 8.0, y),
                Align2::LEFT_CENTER,
                &format!("{v:.1} {}", u(key)),
                12.0,
                tcol,
                false,
                th.shadow,
            );
        } else {
            text(
                &p,
                Pos2::new(bar.right() + 8.0, y),
                Align2::LEFT_CENTER,
                "--",
                12.0,
                dcol,
                false,
                th.shadow,
            );
        }
    }
    let py = inner.top() + 8.0 + 3.0 * row_h + 6.0;
    let pollen = [
        ("Alder", c.alder_pollen),
        ("Birch", c.birch_pollen),
        ("Grass", c.grass_pollen),
        ("Mugwort", c.mugwort_pollen),
        ("Olive", c.olive_pollen),
        ("Ragweed", c.ragweed_pollen),
    ];
    let pol: Vec<String> = pollen
        .iter()
        .filter_map(|(n, v)| v.map(|v| format!("{n} {v:.0}")))
        .collect();
    let ps = if pol.is_empty() {
        "Pollen: not available for this region (Europe only)".to_string()
    } else {
        format!("Pollen (grains/m³): {}", pol.join(", "))
    };
    if py < inner.bottom() {
        let pr = text(
            &p,
            Pos2::new(inner.left(), py),
            Align2::LEFT_CENTER,
            &draw::fit(&p, &ps, 12.0, false, inner.width()),
            12.0,
            tcol,
            false,
            th.shadow,
        );
        glossary::zone(pr, "pollen");
        let wr = text(
            &p,
            Pos2::new(inner.left(), py + 20.0),
            Align2::LEFT_CENTER,
            "Bar midpoint marks the WHO 2021 air quality guideline level.",
            11.0,
            dcol,
            false,
            th.shadow,
        );
        glossary::term(&p, wr, "who", dcol);
    }
}

// ------------------------------------------------------------------ alerts

pub fn alerts(ui: &mut Ui, rect: Rect, th: &Theme, d: &Data, clock12: bool) {
    let p = ui.painter_at(rect);
    match &d.alerts {
        None => {
            message(&p, rect, th, "Weather alerts cover US locations only.", "Alerts come from the NOAA National Weather Service, which issues them for the United States and its territories.");
            return;
        }
        Some(Err(e)) => {
            message(&p, rect, th, "Could not load NWS alerts.", e);
            return;
        }
        Some(Ok(a)) if a.is_empty() => {
            message(&p, rect, th, "No active weather alerts.", "The National Weather Service has no watches, warnings or advisories in effect for this location.");
            return;
        }
        _ => {}
    }
    list_frame(&p, rect, th);
    let text_col = if th.style == Style::Broadcast {
        th.text
    } else {
        Color32::BLACK
    };
    let dim_col = if th.style == Style::Broadcast {
        th.dim
    } else {
        hex(0x555555)
    };
    let w = rect.width() - 34.0;
    scroll_in(ui, rect.shrink(6.0), "alerts-list", |ui| {
        for a in d.alert_list() {
            let (r, _) =
                ui.allocate_exact_size(Vec2::new(rect.width() - 26.0, 34.0), Sense::hover());
            let p = ui.painter();
            let base = severity_color(a.severity.as_deref());
            draw::rgrad(
                p,
                r,
                if th.style == Style::Classic { 0.0 } else { 5.0 },
                &[
                    (0.0, mix(base, Color32::WHITE, 0.35)),
                    (0.5, base),
                    (1.0, mix(base, Color32::BLACK, 0.25)),
                ],
            );
            draw::warning_icon(p, Pos2::new(r.left() + 18.0, r.center().y), 20.0);
            let er = text(
                p,
                Pos2::new(r.left() + 36.0, r.center().y),
                Align2::LEFT_CENTER,
                &a.event,
                14.0,
                Color32::WHITE,
                true,
                Some(rgba(0x000000, 140)),
            );
            glossary::zone_in(ui, er, "alerts");
            let until = a
                .ends
                .as_ref()
                .or(a.expires.as_ref())
                .map(|t| {
                    format!(
                        "{} · until {}",
                        a.severity.clone().unwrap_or_default(),
                        util::fmt_datetime(t, clock12)
                    )
                })
                .unwrap_or_default();
            let ur = text(
                p,
                Pos2::new(r.right() - 10.0, r.center().y),
                Align2::RIGHT_CENTER,
                &until,
                12.0,
                Color32::WHITE,
                false,
                Some(rgba(0x000000, 140)),
            );
            glossary::zone_in(ui, ur, "severity");
            ui.add_space(8.0);
            ui.set_max_width(w);
            let body = |ui: &mut Ui, s: &str, bold: bool, col: Color32| {
                let mut rt = RichText::new(s).size(13.0).color(col);
                if bold {
                    rt = rt.strong();
                }
                ui.add(egui::Label::new(rt).wrap());
            };
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(0.0, 6.0);
                    if let Some(h) = &a.headline {
                        body(ui, h, true, text_col);
                    }
                    if let Some(desc) = &a.description {
                        body(ui, &paragraphs(desc), false, text_col);
                    }
                    if let Some(ins) = &a.instruction {
                        body(ui, "What to do", true, text_col);
                        body(ui, &paragraphs(ins), false, text_col);
                    }
                    if let Some(area) = &a.area_desc {
                        body(ui, &format!("Areas: {area}"), false, dim_col);
                    }
                    if let Some(s) = &a.sender_name {
                        body(ui, &format!("Issued by {s}"), false, dim_col);
                    }
                });
            });
            ui.add_space(14.0);
        }
    });
}

/// NWS text is hard-wrapped; join lines within paragraphs.
pub fn paragraphs(s: &str) -> String {
    s.replace("\r\n", "\n")
        .split("\n\n")
        .map(|p| p.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// Centered message-box style notice.
pub fn message(p: &egui::Painter, rect: Rect, th: &Theme, title: &str, body: &str) {
    let w = rect.width().min(460.0);
    let lines = wrap_lines(p, body, 12.0, false, w - 90.0, 6);
    let h = 70.0 + lines.len() as f32 * 16.0;
    let r = Rect::from_center_size(
        Pos2::new(rect.center().x, rect.top() + 40.0 + h / 2.0),
        Vec2::new(w, h),
    );
    draw::card(p, r, th, false);
    let info = title.starts_with("No active")
        || title.contains("US locations")
        || title.starts_with("Retrieving");
    if info {
        let c = Pos2::new(r.left() + 36.0, r.top() + 36.0);
        draw::info_icon(p, c, 16.0);
    } else {
        draw::error_icon(p, Pos2::new(r.left() + 36.0, r.top() + 36.0), 16.0);
    }
    let tc = if th.style == Style::Broadcast {
        th.text
    } else {
        Color32::BLACK
    };
    text(
        p,
        Pos2::new(r.left() + 66.0, r.top() + 22.0),
        Align2::LEFT_TOP,
        title,
        13.5,
        tc,
        true,
        th.shadow,
    );
    for (i, l) in lines.iter().enumerate() {
        text(
            p,
            Pos2::new(r.left() + 66.0, r.top() + 44.0 + i as f32 * 16.0),
            Align2::LEFT_TOP,
            l,
            12.0,
            tc,
            false,
            th.shadow,
        );
    }
}

// ------------------------------------------------------------------ ticker

pub fn ticker_text(d: &Data) -> String {
    let f = &d.f;
    let c = &f.current;
    let di = f.today_index();
    let imp = d.imperial;
    let name = d.loc.name.split(',').next().unwrap_or("").trim();
    let mut parts = vec![format!(
        "Currently in {name}: {}{} and {}",
        temp(c.temperature_2m),
        t_unit(imp).trim_start_matches('°'),
        util::wmo(c.weather_code).0.to_lowercase()
    )];
    parts.push(format!("Feels like {}", temp(c.apparent_temperature)));
    parts.push(format!("Humidity {}", pct(c.relative_humidity_2m)));
    parts.push(format!(
        "Wind {}",
        wind(c.wind_speed_10m, c.wind_direction_10m, imp)
    ));
    for a in d.alert_list() {
        let until = a
            .ends
            .as_ref()
            .or(a.expires.as_ref())
            .map(|t| format!(" until {}", util::fmt_datetime(t, imp)))
            .unwrap_or_default();
        parts.push(format!("{}{}", a.event.to_uppercase(), until));
    }
    parts.push(format!(
        "Today: {}, high {} low {}, {} chance of precipitation",
        util::wmo(at(&f.daily.weather_code, di)).0,
        temp(at(&f.daily.temperature_2m_max, di)),
        temp(at(&f.daily.temperature_2m_min, di)),
        pct(at(&f.daily.precipitation_probability_max, di))
    ));
    if di + 1 < f.daily.time.len() {
        parts.push(format!(
            "Tomorrow: {}, high {} low {}",
            util::wmo(at(&f.daily.weather_code, di + 1)).0,
            temp(at(&f.daily.temperature_2m_max, di + 1)),
            temp(at(&f.daily.temperature_2m_min, di + 1))
        ));
    }
    if let Ok(a) = &d.aq {
        if let Some(v) = a.current.us_aqi {
            parts.push(format!(
                "Air quality: {v:.0} ({})",
                util::us_aqi_category(v)
            ));
        }
    }
    parts.join("   •   ")
}

pub fn ticker(p: &egui::Painter, rect: Rect, th: &Theme, msg: &str, t: f64) {
    draw::vgrad(p, rect, [0.0; 4], &th.ticker_bg);
    p.line_segment(
        [rect.left_top(), rect.right_top()],
        Stroke::new(2.0_f32, th.hot),
    );
    let label = Rect::from_min_size(
        rect.min + Vec2::new(0.0, 2.0),
        Vec2::new(150.0, rect.height() - 2.0),
    );
    let crawl = Rect::from_min_max(Pos2::new(label.right() + 8.0, rect.top()), rect.max);
    let w = draw::text_width(p, msg, 14.0, true) + 120.0;
    let off = ((t * 80.0) as f32) % (w + crawl.width());
    let pc = p.with_clip_rect(crawl);
    let x = crawl.right() - off;
    text(
        &pc,
        Pos2::new(x, rect.center().y + 1.0),
        Align2::LEFT_CENTER,
        msg,
        14.0,
        th.ticker_text,
        true,
        th.shadow,
    );
    draw::vgrad(p, label, [0.0; 4], &th.ticker_label);
    let gloss = Rect::from_min_max(label.min, Pos2::new(label.right(), label.center().y));
    p.rect_filled(gloss, 0, rgba(0xFFFFFF, 60));
    text(
        p,
        label.center(),
        Align2::CENTER_CENTER,
        "WEATHER UPDATE",
        13.0,
        Color32::WHITE,
        true,
        th.shadow,
    );
}
