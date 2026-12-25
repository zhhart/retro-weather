//! Animated holiday scenes for the "Holiday" themes.
//!
//! Each scene is painted procedurally every frame from the current weather and
//! the location's local time: the sky follows sunrise/sunset (sun, moon phase,
//! stars, dusk colours), clouds follow cloud cover, and rain, drizzle, snow,
//! sleet, fog and lightning follow the weather code. Wind sets the drift of
//! clouds and precipitation. Particles are positioned from a hash of their
//! index and the animation clock, so nothing about them is stored between
//! frames; only the front yard's inflatable remembers how full it is.

use crate::draw::{self, text};
use crate::theme::{hex, mix, rgba, Scene};
use crate::views::{self, Data};
use eframe::egui::{
    Align2, Color32, CursorIcon, Id, Mesh, Painter, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2,
};
use std::f32::consts::{PI, TAU};
use std::time::Instant;
use weather::{api::Forecast, util};

// ------------------------------------------------------------- yard lights

/// Hours the yard lights come on before sunset and stay on after sunrise.
const LIGHTS_MARGIN: f32 = 1.0;

/// Seconds the penguin takes to fill up and to sink down.
const INFLATE_SECS: f32 = 8.0;
const DEFLATE_SECS: f32 = 6.0;

/// The switch was used: the lights stay `on` (or off) until this time, when
/// the schedule would have changed them anyway.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct LightsHold {
    pub on: bool,
    pub until: f64,
}

impl LightsHold {
    pub fn encode(&self) -> String {
        format!("{}@{:.0}", if self.on { "on" } else { "off" }, self.until)
    }

    pub fn parse(s: &str) -> Option<LightsHold> {
        let (on, until) = s.split_once('@')?;
        Some(LightsHold {
            on: match on {
                "on" => true,
                "off" => false,
                _ => return None,
            },
            until: until.parse().ok()?,
        })
    }
}

/// Whether the schedule has the yard lights on at `unix`: from an hour before
/// sunset to an hour after sunrise, and all day from December 24 to 26, in
/// the place's own time.
fn lights_scheduled(f: &Forecast, unix: f64) -> bool {
    let local = unix as i64 + f.utc_offset_seconds;
    let (y, m, d) = util::civil_from_days(local.div_euclid(86400));
    if m == 12 && (24..=26).contains(&d) {
        return true;
    }
    let tod = local.rem_euclid(86400) as f32 / 3600.0;
    let date = format!("{y:04}-{m:02}-{d:02}");
    let di = f
        .daily
        .time
        .iter()
        .position(|t| *t == date)
        .unwrap_or_else(|| f.today_index());
    let (sunrise, sunset) = sun_times(f, di);
    tod < sunrise + LIGHTS_MARGIN || tod >= sunset - LIGHTS_MARGIN
}

/// Whether the yard lights are on now, with the switch taken into account.
fn lights_now(f: &Forecast, hold: Option<LightsHold>, unix: f64) -> bool {
    match hold {
        Some(h) if unix < h.until => h.on,
        _ => lights_scheduled(f, unix),
    }
}

/// Use the switch: the other state, held until the schedule's next change.
fn flip_lights(f: &Forecast, hold: Option<LightsHold>, unix: f64) -> Option<LightsHold> {
    let on = !lights_now(f, hold, unix);
    let scheduled = lights_scheduled(f, unix);
    if on == scheduled {
        return None;
    }
    const STEP: f64 = 300.0;
    let until = (1..=6 * 288)
        .map(|k| unix + k as f64 * STEP)
        .find(|t| lights_scheduled(f, *t) != scheduled)
        .unwrap_or(unix + 6.0 * 86400.0);
    Some(LightsHold { on, until })
}

/// How full the inflatable is, 0 (flat on the lawn) to 1.
#[derive(Default)]
pub struct Inflatable {
    /// Unset until first shown, so the app starts in the right state.
    level: Option<f32>,
    at: Option<Instant>,
    rising: bool,
}

impl Inflatable {
    /// Move towards `on`. `still` jumps there (reduced motion).
    fn step(&mut self, on: bool, still: bool, now: Instant) {
        let target = if on { 1.0 } else { 0.0 };
        let dt = self
            .at
            .map_or(0.0, |t| now.saturating_duration_since(t).as_secs_f32());
        self.at = Some(now);
        self.rising = on;
        let level = match self.level {
            Some(l) if !still => l,
            _ => target,
        };
        self.level = Some(if on {
            (level + dt / INFLATE_SECS).min(1.0)
        } else {
            (level - dt / DEFLATE_SECS).max(0.0)
        });
    }
}

/// The front yard's switch and inflatable, kept by the app.
pub struct Yard<'a> {
    pub hold: &'a mut Option<LightsHold>,
    pub inflatable: &'a mut Inflatable,
    /// Skip the filling and sinking (reduced motion).
    pub still: bool,
}

// ------------------------------------------------------------ environment

#[derive(Clone, Copy, PartialEq, Debug)]
enum Precip {
    None,
    Drizzle,
    Rain,
    Snow,
    Sleet,
}

/// Everything the scenes need to know about "outside right now".
struct Env {
    /// Animation clock in seconds.
    t: f32,
    /// Local time of day in hours.
    tod: f32,
    sunrise: f32,
    sunset: f32,
    /// 1 in full daylight, 0 at night, blended through twilight.
    day: f32,
    /// Peaks around sunrise and sunset.
    dusk: f32,
    /// Cloud cover 0..1.
    cloud: f32,
    precip: Precip,
    /// Precipitation intensity 0..1.
    amount: f32,
    storm: bool,
    fog: f32,
    /// Signed horizontal wind in km/h (+ blows to the right).
    wind: f32,
    snow_ground: bool,
    /// Moon phase 0..1 (0 new, 0.5 full).
    moon: f32,
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn hours(iso: Option<&str>) -> Option<f32> {
    let s = iso?;
    let h: f32 = s.get(11..13)?.parse().ok()?;
    let m: f32 = s.get(14..16)?.parse().ok()?;
    Some(h + m / 60.0)
}

fn sun_times(f: &Forecast, day: usize) -> (f32, f32) {
    (
        hours(f.daily.sunrise.get(day).and_then(|v| v.as_deref())).unwrap_or(6.5),
        hours(f.daily.sunset.get(day).and_then(|v| v.as_deref())).unwrap_or(17.5),
    )
}

impl Env {
    fn new(d: Option<&Data>, t: f32) -> Env {
        let now = util::now_unix();
        let moon =
            (((now - 947_182_440.0) / 86400.0).rem_euclid(29.530_588_853) / 29.530_588_853) as f32;
        let Some(d) = d else {
            // No location yet: a calm, clear evening.
            return Env::finish(Env {
                t,
                tod: 19.0,
                sunrise: 7.0,
                sunset: 17.0,
                day: 0.0,
                dusk: 0.0,
                cloud: 0.15,
                precip: Precip::None,
                amount: 0.0,
                storm: false,
                fog: 0.0,
                wind: 6.0,
                snow_ground: false,
                moon,
            });
        };
        let f = &d.f;
        let c = &f.current;
        let tod = ((now as i64 + f.utc_offset_seconds).rem_euclid(86400)) as f32 / 3600.0;
        let (sunrise, sunset) = sun_times(f, f.today_index());
        let code = c.weather_code.unwrap_or(0.0).round() as i32;
        let mut cloud = (c.cloud_cover.unwrap_or(match code {
            0 => 0.0,
            1 => 20.0,
            2 => 50.0,
            _ => 90.0,
        }) / 100.0) as f32;
        let (precip, amount) = match code {
            51 | 56 => (Precip::Drizzle, 0.35),
            53 => (Precip::Drizzle, 0.5),
            55 | 57 => (Precip::Drizzle, 0.7),
            61 | 80 => (Precip::Rain, 0.4),
            63 | 81 => (Precip::Rain, 0.7),
            65 | 82 => (Precip::Rain, 1.0),
            66 => (Precip::Sleet, 0.5),
            67 => (Precip::Sleet, 0.85),
            71 | 77 => (Precip::Snow, 0.35),
            73 | 85 => (Precip::Snow, 0.65),
            75 | 86 => (Precip::Snow, 1.0),
            95 => (Precip::Rain, 0.8),
            96 | 99 => (Precip::Sleet, 0.9),
            _ => (Precip::None, 0.0),
        };
        if precip != Precip::None || code == 3 || code == 45 || code == 48 {
            cloud = cloud.max(0.85);
        }
        let mut fog = if code == 45 || code == 48 { 0.75 } else { 0.0 };
        if let Some(v) = c.visibility {
            if v < 1000.0 {
                fog = f32::max(fog, 0.7);
            } else if v < 4000.0 {
                fog = f32::max(fog, 0.35);
            }
        }
        let speed = c.wind_speed_10m.map_or(8.0, |w| d.units.wind_to_kmh(w)) as f32;
        let dir = c.wind_direction_10m.unwrap_or(270.0) as f32;
        // Direction is where the wind comes from; blowing east moves right.
        let wind = -(dir.to_radians()).sin() * speed;
        let snowing = matches!(precip, Precip::Snow);
        let snow_ground = snowing || c.snowfall.unwrap_or(0.0) > 0.0;
        Env::finish(Env {
            t,
            tod,
            sunrise,
            sunset,
            day: 0.0,
            dusk: 0.0,
            cloud,
            precip,
            amount,
            storm: matches!(code, 95 | 96 | 99),
            fog,
            wind,
            snow_ground,
            moon,
        })
    }

    fn finish(mut e: Env) -> Env {
        // Signed hours from the nearer of sunrise/sunset (negative at night).
        let d = (e.tod - e.sunrise).min(e.sunset - e.tod);
        e.day = smooth(-0.75, 0.75, d);
        e.dusk = (1.0 - (d.abs() / 1.1)).clamp(0.0, 1.0) * (1.0 - e.cloud * 0.6);
        e
    }

    /// How grey the sky is from cloud and precipitation.
    fn grey(&self) -> f32 {
        let p = if self.precip == Precip::None {
            0.0
        } else {
            0.25
        };
        (((self.cloud - 0.45).max(0.0) * 1.8) + p).min(0.95)
    }

    /// Lights seen through a window, and the porch lamp, come on around dusk.
    fn lights_on(&self) -> bool {
        self.day < 0.85
    }

    /// Lightning flash brightness 0..1.
    fn flash(&self) -> f32 {
        if !self.storm {
            return 0.0;
        }
        let period = 5.5;
        let k = (self.t / period).floor();
        let ph = self.t - k * period - h(k as u32, 91) * 3.5;
        if (0.0..0.07).contains(&ph) {
            1.0
        } else if (0.14..0.2).contains(&ph) {
            0.6
        } else {
            0.0
        }
    }

    /// Outdoor surface colour under the current light.
    fn out(&self, c: Color32) -> Color32 {
        let g = self.grey();
        let k = (0.22 + 0.78 * self.day) * (1.0 - 0.22 * g * self.day);
        let k = k + self.flash() * 0.5;
        let night = 1.0 - self.day;
        let warm = self.dusk * 0.12;
        Color32::from_rgb(
            ch(c.r() as f32 * (k + warm)),
            ch(c.g() as f32 * (k + warm * 0.4) + night * 4.0),
            ch(c.b() as f32 * k + night * 16.0),
        )
    }

    /// Indoor surface colour: daylight through the windows by day, warm lamp
    /// light at night. `fire` adds extra warm light (fireplace scenes).
    fn inside(&self, c: Color32, fire: f32) -> Color32 {
        let dl = self.day * (1.0 - 0.35 * self.grey());
        let k = 0.3 + 0.7 * dl;
        let warm = (1.0 - dl) * 0.22 + fire;
        Color32::from_rgb(
            ch(c.r() as f32 * (k + warm)),
            ch(c.g() as f32 * (k + warm * 0.72)),
            ch(c.b() as f32 * (k + warm * 0.3)),
        )
    }
}

fn ch(v: f32) -> u8 {
    v.clamp(0.0, 255.0) as u8
}

/// Stateless hash to 0..1, used to scatter particles, stars and bricks.
fn h(i: u32, salt: u32) -> f32 {
    let mut x =
        i.wrapping_mul(0x9E37_79B1) ^ salt.wrapping_mul(0x85EB_CA77).wrapping_add(0x1234_5678);
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    x = x.wrapping_mul(0x297A_2D39);
    x ^= x >> 15;
    (x & 0x00FF_FFFF) as f32 / 16_777_216.0
}

// ------------------------------------------------------------ primitives

/// Soft radial glow (opaque centre fading to transparent).
fn glow(p: &Painter, c: Pos2, r: f32, col: Color32) {
    if r < 0.5 || col.a() == 0 {
        return;
    }
    let n = 20u32;
    let mut m = Mesh::default();
    m.reserve_vertices(n as usize + 2);
    m.reserve_triangles(n as usize);
    m.colored_vertex(c, col);
    for k in 0..=n {
        m.colored_vertex(
            c + Vec2::angled(k as f32 / n as f32 * TAU) * r,
            Color32::TRANSPARENT,
        );
    }
    for k in 0..n {
        m.add_triangle(0, k + 1, k + 2);
    }
    p.add(Shape::mesh(m));
}

/// Quad with per-corner colours (top-left, top-right, bottom-right, bottom-left).
fn quad(p: &Painter, pts: [Pos2; 4], cols: [Color32; 4]) {
    let mut m = Mesh::default();
    for (pt, c) in pts.iter().zip(cols) {
        m.colored_vertex(*pt, c);
    }
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    p.add(Shape::mesh(m));
}

/// Filled shape that is star-shaped around `centre` (flames, stockings).
fn fan(p: &Painter, centre: Pos2, pts: &[Pos2], col: Color32) {
    let mut m = Mesh::default();
    m.colored_vertex(centre, col);
    for pt in pts {
        m.colored_vertex(*pt, col);
    }
    let n = pts.len() as u32;
    for k in 0..n {
        m.add_triangle(0, k + 1, (k + 1) % n + 1);
    }
    p.add(Shape::mesh(m));
}

fn ellipse(p: &Painter, c: Pos2, rx: f32, ry: f32, col: Color32) {
    let pts: Vec<Pos2> = (0..24)
        .map(|k| {
            c + Vec2::new(
                (k as f32 / 24.0 * TAU).cos() * rx,
                (k as f32 / 24.0 * TAU).sin() * ry,
            )
        })
        .collect();
    p.add(Shape::convex_polygon(pts, col, Stroke::NONE));
}

const BULBS: [u32; 6] = [0xFF3B30, 0x34C759, 0x2F7BFF, 0xFF9F0A, 0xBF5AF2, 0xFFD60A];

/// One Christmas light bulb. `lit` 0..1 controls the glow.
fn bulb(p: &Painter, c: Pos2, r: f32, i: u32, t: f32, lit: f32) {
    let col = hex(BULBS[(i % 6) as usize]);
    let tw = 0.72 + 0.28 * (t * (0.9 + h(i, 7) * 1.6) + h(i, 8) * TAU).sin();
    if lit > 0.0 {
        let a = (lit * tw * 110.0) as u8;
        glow(p, c, r * 4.2, rgba(col.to_hex_u32(), a));
        p.circle_filled(c, r, mix(col, Color32::WHITE, 0.25 * tw * lit));
        p.circle_filled(
            c + Vec2::new(-r * 0.3, -r * 0.35),
            r * 0.35,
            rgba(0xFFFFFF, (150.0 * lit) as u8),
        );
    } else {
        p.circle_filled(c, r, mix(col, Color32::from_rgb(40, 40, 40), 0.35));
    }
}

trait HexU32 {
    fn to_hex_u32(&self) -> u32;
}
impl HexU32 for Color32 {
    fn to_hex_u32(&self) -> u32 {
        ((self.r() as u32) << 16) | ((self.g() as u32) << 8) | self.b() as u32
    }
}

/// String of bulbs along a polyline with a dark wire.
fn light_string(p: &Painter, pts: &[Pos2], spacing: f32, r: f32, seed: u32, t: f32, lit: f32) {
    p.add(Shape::line(
        pts.to_vec(),
        Stroke::new((r * 0.35).max(0.6), hex(0x1F3A22)),
    ));
    let mut i = seed;
    let mut carry = spacing * 0.5;
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let len = (b - a).length();
        let mut s = carry;
        while s < len {
            let c = a + (b - a) * (s / len) + Vec2::new(0.0, r * 0.6);
            bulb(p, c, r, i, t, lit);
            i += 1;
            s += spacing;
        }
        carry = s - len;
    }
}

// ------------------------------------------------------------- sky & weather

fn sky_colors(e: &Env) -> (Color32, Color32) {
    let mut top = mix(hex(0x070B1E), hex(0x3F86D6), e.day);
    let mut hor = mix(hex(0x1E2A4F), hex(0xB8DBF2), e.day);
    top = mix(top, hex(0x4A5590), e.dusk * 0.55);
    hor = mix(hor, hex(0xF2A577), e.dusk * 0.8);
    let g = e.grey();
    top = mix(top, mix(hex(0x14171D), hex(0x8E969F), e.day), g);
    hor = mix(hor, mix(hex(0x262A31), hex(0xC3C8CD), e.day), g);
    let f = e.flash();
    if f > 0.0 {
        top = mix(top, hex(0xE8ECFF), f * 0.6);
        hor = mix(hor, hex(0xE8ECFF), f * 0.6);
    }
    (top, hor)
}

/// Sky gradient, stars, sun or moon, and clouds above `horizon`.
fn sky(p: &Painter, r: Rect, horizon: f32, e: &Env, u: f32) {
    let (top, hor) = sky_colors(e);
    let hz = Rect::from_min_max(r.min, Pos2::new(r.right(), horizon.max(r.top() + 1.0)));
    quad(
        p,
        [
            hz.left_top(),
            hz.right_top(),
            hz.right_bottom(),
            hz.left_bottom(),
        ],
        [top, top, hor, hor],
    );
    p.rect_filled(
        Rect::from_min_max(Pos2::new(r.left(), horizon), r.max),
        0.0,
        hor,
    );
    let span = (horizon - r.top()).max(1.0);
    let clear = 1.0 - e.grey();

    // Stars
    let star_a = (1.0 - e.day * 2.2).clamp(0.0, 1.0) * clear;
    if star_a > 0.02 {
        let n = ((r.width() * span) / (900.0 * u * u)).min(160.0) as u32;
        for i in 0..n {
            let pos = Pos2::new(
                r.left() + h(i, 1) * r.width(),
                r.top() + h(i, 2) * span * 0.9,
            );
            let tw = 0.55 + 0.45 * (e.t * (0.6 + h(i, 3) * 2.0) + h(i, 4) * TAU).sin();
            let a = (star_a * tw * 230.0) as u8;
            p.circle_filled(pos, (0.5 + h(i, 5) * 0.9) * u, rgba(0xFFFFFF, a));
        }
    }

    // Sun along its arc between sunrise and sunset
    if e.day > 0.02 {
        let fr = ((e.tod - e.sunrise) / (e.sunset - e.sunrise).max(1.0)).clamp(0.0, 1.0);
        let c = Pos2::new(
            r.left() + r.width() * (0.12 + 0.76 * fr),
            horizon - (fr * PI).sin() * span * 0.78 + 6.0 * u,
        );
        let a = (1.0 - e.cloud * 0.92).max(0.0) * e.day.min(1.0);
        let col = mix(hex(0xFFF3C4), hex(0xFF9A4D), e.dusk);
        glow(p, c, 34.0 * u, rgba(col.to_hex_u32(), (a * 140.0) as u8));
        p.circle_filled(c, 9.0 * u, rgba(col.to_hex_u32(), (a * 255.0) as u8));
    }

    // Moon with its real phase
    let moon_a = (1.0 - e.day / 0.75).max(0.0) * (1.0 - e.cloud * 0.85).max(0.0) * (1.0 - e.grey());
    if moon_a > 0.03 {
        let night_len = (24.0 - (e.sunset - e.sunrise)).max(1.0);
        let fr = ((e.tod - e.sunset).rem_euclid(24.0) / night_len).clamp(0.0, 1.0);
        let c = Pos2::new(
            r.left() + r.width() * (0.2 + 0.6 * fr),
            r.top() + span * (0.42 - 0.24 * (fr * PI).sin()),
        );
        let a = moon_a;
        let mr = 6.5 * u;
        let illum = (1.0 - (e.moon * TAU).cos()) / 2.0;
        glow(p, c, mr * 4.0, rgba(0xF3EFD8, (a * illum * 90.0) as u8));
        p.circle_filled(c, mr, rgba(0xF6F2DE, (a * 255.0) as u8));
        // Shadow: a sky-coloured disc slid across (waxing lit on the right).
        let sky_at = mix(top, hor, (c.y - r.top()) / span);
        let off = 2.0 * mr * illum * if e.moon < 0.5 { -1.0 } else { 1.0 };
        if illum < 0.97 {
            let sp = p.with_clip_rect(Rect::from_center_size(c, Vec2::splat(mr * 2.0 + 2.0)));
            sp.circle_filled(
                c + Vec2::new(off, 0.0),
                mr * 1.02,
                rgba(sky_at.to_hex_u32(), (a * 255.0) as u8),
            );
        }
    }

    clouds(p, r, horizon, e, u);
}

fn clouds(p: &Painter, r: Rect, horizon: f32, e: &Env, u: f32) {
    let span = (horizon - r.top()).max(1.0);
    let n =
        ((e.cloud * 9.0).round() as u32) * ((r.width() / (300.0 * u)).ceil().max(1.0) as u32) / 2;
    if n == 0 {
        return;
    }
    let base = mix(hex(0x343B4B), hex(0xF7F9FB), e.day);
    let base = mix(base, hex(0xF0B9A0), e.dusk * 0.5);
    let base = mix(
        base,
        mix(hex(0x22262E), hex(0xA9B0B8), e.day),
        e.grey() * 0.8,
    );
    let under = mix(base, Color32::BLACK, 0.18);
    let dir = if e.wind < 0.0 { -1.0 } else { 1.0 };
    for i in 0..n {
        let w = (50.0 + 55.0 * h(i, 11)) * u;
        let y = r.top() + span * (0.12 + 0.55 * h(i, 12));
        let speed = (2.0 + e.wind.abs() * 0.35) * u * (0.6 + 0.8 * h(i, 13)) * dir;
        let lane = r.width() + 2.0 * w;
        let x = r.left() - w + (h(i, 14) * lane + e.t * speed).rem_euclid(lane);
        let a = (200.0 + 40.0 * e.grey()) as u8;
        let col = rgba(base.to_hex_u32(), a);
        let ucol = rgba(under.to_hex_u32(), a);
        p.rect_filled(
            Rect::from_min_max(
                Pos2::new(x - 0.42 * w, y),
                Pos2::new(x + 0.42 * w, y + 0.13 * w),
            ),
            0.06 * w,
            ucol,
        );
        for (dx, dy, rr) in [
            (-0.26, 0.02, 0.17),
            (0.25, 0.03, 0.18),
            (0.02, -0.06, 0.24),
            (-0.06, 0.04, 0.17),
        ] {
            p.circle_filled(Pos2::new(x + dx * w, y + dy * w), rr * w, col);
        }
    }
}

/// Rain, drizzle, snow or sleet over `r`, plus fog and lightning.
fn weather_fx(p: &Painter, r: Rect, e: &Env, u: f32) {
    if e.precip != Precip::None {
        let area = (r.width() * r.height()) / (40_000.0 * u * u);
        let n = (e.amount * 140.0 * area).min(700.0) as u32;
        let h_tot = r.height() + 20.0 * u;
        for i in 0..n {
            let snow = match e.precip {
                Precip::Snow => true,
                Precip::Sleet => i % 2 == 0,
                _ => false,
            };
            let sp = 0.7 + 0.6 * h(i, 21);
            let fall = if snow {
                26.0
            } else if e.precip == Precip::Drizzle {
                160.0
            } else {
                380.0
            } * u
                * sp;
            let drift = e.wind * if snow { 1.1 } else { 2.0 } * u * sp;
            let y = r.top() - 10.0 * u + (h(i, 22) * h_tot + e.t * fall).rem_euclid(h_tot);
            let sway = if snow {
                (e.t * (0.8 + h(i, 23)) + h(i, 24) * TAU).sin() * 5.0 * u
            } else {
                0.0
            };
            let x = r.left() + (h(i, 25) * r.width() + e.t * drift + sway).rem_euclid(r.width());
            if snow {
                let rad = (0.7 + 1.3 * h(i, 26)) * u;
                p.circle_filled(Pos2::new(x, y), rad, rgba(0xFFFFFF, 225));
            } else {
                let len = if e.precip == Precip::Drizzle {
                    4.0
                } else {
                    9.0
                } * u
                    * sp;
                let dx = drift / fall * len;
                let a = mix(rgba(0x9FB3C8, 150), rgba(0xDDE7F2, 150), e.day);
                p.line_segment(
                    [Pos2::new(x, y), Pos2::new(x - dx, y - len)],
                    Stroke::new(0.9 * u, a),
                );
            }
        }
    }
    if e.fog > 0.0 {
        let fc = mix(hex(0x3A3F48), hex(0xD9DDE1), e.day);
        p.rect_filled(r, 0.0, rgba(fc.to_hex_u32(), (e.fog * 60.0) as u8));
        for k in 0..3u32 {
            let y = r.top() + r.height() * (0.45 + 0.17 * k as f32);
            let bh = r.height() * 0.22;
            let x = (e.t * (3.0 + k as f32) * u).rem_euclid(r.width());
            for dx in [-r.width(), 0.0] {
                let band = Rect::from_min_size(
                    Pos2::new(r.left() + x + dx, y - bh / 2.0),
                    Vec2::new(r.width(), bh),
                );
                let c = rgba(fc.to_hex_u32(), (e.fog * 70.0) as u8);
                draw::vgrad(
                    p,
                    band,
                    [0.0; 4],
                    &[
                        (0.0, Color32::TRANSPARENT),
                        (0.5, c),
                        (1.0, Color32::TRANSPARENT),
                    ],
                );
            }
        }
    }
    let f = e.flash();
    if f > 0.0 {
        p.rect_filled(r, 0.0, rgba(0xEEF2FF, (f * 70.0) as u8));
        if f > 0.9 {
            let k = (e.t / 5.5).floor() as u32;
            let mut x = r.left() + r.width() * (0.15 + 0.7 * h(k, 92));
            let mut y = r.top();
            let mut pts = vec![Pos2::new(x, y)];
            while y < r.top() + r.height() * 0.55 {
                y += 9.0 * u;
                x += (h(k * 31 + pts.len() as u32, 93) - 0.5) * 14.0 * u;
                pts.push(Pos2::new(x, y));
            }
            p.add(Shape::line(pts, Stroke::new(1.6 * u, rgba(0xFFFFFF, 230))));
        }
    }
}

// ------------------------------------------------------------- entry point

/// Paints the scene into `r` with a caption of the place, time and weather.
/// The front yard also gets a switch for its lights when `yard` is given.
/// True when the switch was used.
#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut Ui,
    r: Rect,
    scene: Scene,
    data: Option<&Data>,
    t: f32,
    clock12: bool,
    frame: Color32,
    yard: Option<Yard>,
) -> bool {
    let e = Env::new(data, t);
    let now = util::now_unix();
    let mut yard = yard.filter(|_| scene == Scene::FrontYard);
    let mut on = data.is_none_or(|d| {
        let hold = yard.as_ref().and_then(|y| *y.hold);
        lights_now(&d.f, hold, now)
    });
    // The switch sits in the corner across from the caption.
    let mut used = false;
    let switch = Rect::from_min_size(
        Pos2::new(r.right() - 10.0 - 96.0, r.bottom() - 32.0),
        Vec2::new(96.0, 22.0),
    );
    let mut hovered = false;
    if let (Some(y), Some(d)) = (yard.as_mut(), data) {
        let resp = ui
            .interact(switch, Id::new("yard-lights"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        crate::glossary::zone(switch, "yard_lights");
        hovered = resp.hovered();
        if resp.clicked() {
            *y.hold = flip_lights(&d.f, *y.hold, now);
            on = !on;
            used = true;
        }
    }
    let (level, rising) = match yard.as_mut() {
        Some(y) => {
            y.inflatable.step(on, y.still, Instant::now());
            (y.inflatable.level.unwrap_or(1.0), y.inflatable.rising)
        }
        None => (if on { 1.0 } else { 0.0 }, on),
    };
    let p = ui.painter_at(r);
    let u = r.height() / 200.0;
    match scene {
        Scene::FrontYard => front_yard(&p, r, &e, u, on, level, rising),
        Scene::LivingRoom => living_room(&p, r, &e, u),
        Scene::Fireside => fireside(&p, r, &e, u),
    }
    // Inner shadow and frame
    for k in 0..4 {
        let a = 50 - k * 12;
        p.rect_stroke(
            r.shrink(k as f32),
            0.0,
            Stroke::new(1.0_f32, rgba(0x000000, a as u8)),
            eframe::egui::StrokeKind::Inside,
        );
    }
    ui.painter().rect_stroke(
        r,
        0.0,
        Stroke::new(1.0_f32, frame),
        eframe::egui::StrokeKind::Outside,
    );

    if let Some(d) = data {
        let place = d.loc.name.split(',').next().unwrap_or("").trim();
        let cond = util::wmo(d.f.current.weather_code).0;
        let unit = d.units.temp_letter();
        let s = format!(
            "{place}  ·  {}  ·  {cond}, {}{unit}",
            views::local_clock(d, clock12, false),
            views::temp(d.f.current.temperature_2m)
        );
        let w = draw::text_width(&p, &s, 12.5, true) + 20.0;
        let pill = Rect::from_min_size(
            Pos2::new(r.left() + 10.0, r.bottom() - 32.0),
            Vec2::new(w, 22.0),
        );
        p.rect_filled(pill, 11.0, rgba(0x000000, 120));
        text(
            &p,
            pill.center(),
            Align2::CENTER_CENTER,
            &s,
            12.5,
            Color32::WHITE,
            true,
            None,
        );
        if yard.is_some() {
            lights_switch(&p, switch, on, hovered);
        }
    }
    used
}

/// "Lights" with a small sliding switch, styled like the caption.
fn lights_switch(p: &Painter, r: Rect, on: bool, hovered: bool) {
    p.rect_filled(r, 11.0, rgba(0x000000, if hovered { 175 } else { 120 }));
    text(
        p,
        Pos2::new(r.left() + 11.0, r.center().y),
        Align2::LEFT_CENTER,
        "Lights",
        12.5,
        Color32::WHITE,
        true,
        None,
    );
    let track = Rect::from_center_size(
        Pos2::new(r.right() - 24.0, r.center().y),
        Vec2::new(28.0, 14.0),
    );
    let fill = if on { hex(0x34A853) } else { hex(0x6B7078) };
    p.rect_filled(track, 7.0, fill);
    p.rect_stroke(
        track,
        7.0,
        Stroke::new(1.0_f32, rgba(0xFFFFFF, 130)),
        eframe::egui::StrokeKind::Inside,
    );
    let x = if on {
        track.right() - 7.0
    } else {
        track.left() + 7.0
    };
    p.circle_filled(Pos2::new(x, track.center().y), 5.0, Color32::WHITE);
}

// ------------------------------------------------------------- front yard

/// The front of a single-storey ranch house with board-and-batten siding,
/// a painted-brick wainscot, a porch, a front gable, lights along the eaves,
/// lit shrubs and an inflatable penguin. `on` lights the Christmas lights and
/// `level` is how full the penguin is.
fn front_yard(p: &Painter, r: Rect, e: &Env, u: f32, on: bool, level: f32, rising: bool) {
    let cx = r.center().x;
    let gy = r.top() + 150.0 * u;
    let q = |x: f32, y: f32| Pos2::new(cx + x * u, gy + y * u);
    let rr = |x0: f32, y0: f32, x1: f32, y1: f32| Rect::from_min_max(q(x0, y0), q(x1, y1));
    let o = |c: u32| e.out(hex(c));
    // Bright enough to see in daylight too.
    let lit = if on { (1.0 - e.day).max(0.6) } else { 0.0 };
    let half = (r.width() / 2.0) / u + 4.0;

    sky(p, r, gy - 40.0 * u, e, u);

    // Utility line across the sky
    let line: Vec<Pos2> = (0..=24)
        .map(|k| {
            let x = -half + 2.0 * half * k as f32 / 24.0;
            let sag = ((k as f32 / 24.0) * PI * 3.0).sin().abs() * 6.0;
            q(x, -150.0 + sag)
        })
        .collect();
    p.add(Shape::line(line, Stroke::new(0.8 * u, rgba(0x202020, 120))));

    // Neighbours: white stucco with a tile roof on the left, grey on the right
    p.rect_filled(rr(-half, -62.0, -262.0, 0.0), 0.0, o(0xE7E3DA));
    p.rect_filled(rr(-half, -68.0, -258.0, -60.0), 0.0, o(0xB0523C));
    let arch = rr(-330.0, -42.0, -292.0, 0.0);
    if arch.right() > r.left() {
        p.rect_filled(arch, draw::cr(0.0), o(0x3B3B3B));
        p.circle_filled(
            Pos2::new(arch.center().x, arch.top()),
            arch.width() / 2.0,
            o(0x3B3B3B),
        );
    }
    p.rect_filled(rr(246.0, -70.0, half, 0.0), 0.0, o(0xB8B6B0));
    p.add(Shape::convex_polygon(
        vec![
            q(240.0, -70.0),
            q(half, -70.0),
            q(half, -96.0),
            q(300.0, -96.0),
        ],
        o(0x4B4E54),
        Stroke::NONE,
    ));
    let nw = rr(282.0, -56.0, 318.0, -24.0);
    p.rect_filled(
        nw,
        0.0,
        mix(o(0x56636B), hex(0xF0C878), (1.0 - e.day) * 0.7),
    );
    p.rect_stroke(
        nw,
        0.0,
        Stroke::new(1.5 * u, o(0xF2F2F2)),
        eframe::egui::StrokeKind::Inside,
    );

    // Gates and pillar
    let gate = |x0: f32, x1: f32| {
        p.rect_filled(rr(x0, -44.0, x1, 0.0), 0.0, o(0x7FA5AE));
        let mut x = x0 + 3.0;
        while x < x1 {
            p.line_segment([q(x, -44.0), q(x, 0.0)], Stroke::new(0.8 * u, o(0x66909A)));
            x += 4.0;
        }
        p.rect_filled(rr(x0, -46.0, x1, -43.0), 0.0, o(0x6E96A0));
    };
    gate(-262.0, -238.0);
    gate(194.0, 226.0);
    p.rect_filled(rr(226.0, -52.0, 246.0, 0.0), 0.0, o(0xC9B496));
    for k in 0..6 {
        let y = -52.0 + k as f32 * 9.0;
        p.line_segment(
            [q(226.0, y), q(246.0, y)],
            Stroke::new(0.7 * u, o(0xA8927A)),
        );
    }

    // Walls: board-and-batten siding
    p.rect_filled(rr(-235.0, -80.0, 58.0, -26.0), 0.0, o(0x7BA3AD));
    p.rect_filled(rr(56.0, -82.0, 190.0, -26.0), 0.0, o(0x84ACB5));
    let mut x = -232.0;
    while x < 190.0 {
        p.line_segment(
            [q(x, -80.0), q(x, -26.0)],
            Stroke::new(0.9 * u, o(0x6A919B)),
        );
        x += 7.0;
    }
    // Gable wall
    p.add(Shape::convex_polygon(
        vec![q(56.0, -82.0), q(192.0, -82.0), q(124.0, -124.0)],
        o(0x84ACB5),
        Stroke::NONE,
    ));
    let mut x: f32 = 62.0;
    while x < 188.0 {
        let top = -82.0 - 42.0 * (1.0 - ((x - 124.0) / 68.0).abs());
        p.line_segment([q(x, -82.0), q(x, top)], Stroke::new(0.9 * u, o(0x6A919B)));
        x += 7.0;
    }
    p.rect_filled(rr(118.0, -108.0, 130.0, -100.0), 0.0, o(0xEDEDED));

    // Painted brick wainscot
    p.rect_filled(rr(-235.0, -26.0, 190.0, 0.0), 0.0, o(0xD3C6B8));
    let bh = 3.6;
    for row in 0..7 {
        let y0 = -26.0 + row as f32 * bh;
        let mut x: f32 = -235.0 - if row % 2 == 0 { 0.0 } else { 4.5 };
        let mut k = 0u32;
        while x < 190.0 {
            let x0 = x.max(-235.0);
            let x1 = (x + 8.6).min(190.0);
            let v = h(row * 97 + k, 31);
            let c = if v < 0.33 {
                0xE6DDD3
            } else if v < 0.66 {
                0xB56A57
            } else {
                0x9A5545
            };
            p.rect_filled(rr(x0 + 0.4, y0 + 0.4, x1 - 0.4, y0 + bh - 0.4), 0.0, o(c));
            x += 9.0;
            k += 1;
        }
    }

    // Windows (lit from inside at night)
    let glass = |rect: Rect, panes: u32| {
        let refl = mix(o(0x4E616C), sky_colors(e).1, 0.25);
        let warm = hex(0xF4C36A);
        let c = mix(refl, warm, (1.0 - e.day) * 0.85);
        p.rect_filled(rect, 0.0, c);
        if e.day < 0.6 {
            glow(
                p,
                rect.center(),
                rect.width() * 0.7,
                rgba(0xF7C66E, ((0.6 - e.day) * 90.0) as u8),
            );
        }
        // blinds
        let mut y = rect.top() + 2.0 * u;
        while y < rect.bottom() {
            p.line_segment(
                [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
                Stroke::new(0.5 * u, rgba(0x000000, 25)),
            );
            y += 2.5 * u;
        }
        for k in 1..panes {
            let x = rect.left() + rect.width() * k as f32 / panes as f32;
            p.line_segment(
                [Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())],
                Stroke::new(2.0 * u, o(0xF4F4F4)),
            );
        }
        p.rect_stroke(
            rect,
            0.0,
            Stroke::new(3.0 * u, o(0xF4F4F4)),
            eframe::egui::StrokeKind::Outside,
        );
    };
    glass(rr(-127.0, -72.0, -49.0, -32.0), 3);
    glass(rr(8.0, -77.0, 40.0, -61.0), 1);
    glass(rr(100.0, -72.0, 146.0, -36.0), 2);
    // window shelf
    p.rect_filled(rr(92.0, -32.0, 154.0, -29.0), 0.0, o(0xF2F2F2));
    for bx in [100.0, 146.0] {
        p.add(Shape::convex_polygon(
            vec![q(bx - 2.0, -29.0), q(bx + 2.0, -29.0), q(bx, -24.0)],
            o(0xF2F2F2),
            Stroke::NONE,
        ));
    }
    // Porch light
    let pl = q(-14.0, -58.0);
    p.rect_filled(
        Rect::from_center_size(pl, Vec2::new(4.0 * u, 6.0 * u)),
        1.0,
        o(0x2B2B2B),
    );
    if e.lights_on() {
        let lamp = (1.0 - e.day).max(0.35);
        glow(p, pl, 30.0 * u, rgba(0xFFC66B, (lamp * 150.0) as u8));
        p.circle_filled(pl, 1.8 * u, hex(0xFFE3A0));
    }
    // Downspout
    p.line_segment(
        [q(57.0, -80.0), q(57.0, 0.0)],
        Stroke::new(1.6 * u, o(0xEDEDED)),
    );

    // Roofs
    let rl = o(0x9B9EA3);
    let rd = o(0x7C7F84);
    quad(
        p,
        [
            q(-165.0, -110.0),
            q(28.0, -110.0),
            q(70.0, -80.0),
            q(-244.0, -80.0),
        ],
        [rl, rl, rd, rd],
    );
    for k in 1..8 {
        let f = k as f32 / 8.0;
        let y = -110.0 + 30.0 * f;
        p.line_segment(
            [q(-165.0 - 79.0 * f, y), q(28.0 + 42.0 * f, y)],
            Stroke::new(0.6 * u, rgba(0x000000, 35)),
        );
    }
    // vent pipes
    p.rect_filled(rr(-22.0, -122.0, -19.0, -110.0), 0.0, o(0x8A8A8A));
    p.rect_filled(rr(10.0, -128.0, 12.5, -110.0), 0.0, o(0x6E6E6E));
    // gable roof edges
    quad(
        p,
        [
            q(48.0, -79.0),
            q(124.0, -133.0),
            q(124.0, -126.0),
            q(56.0, -79.0),
        ],
        [rd, rl, rl, rd],
    );
    quad(
        p,
        [
            q(124.0, -133.0),
            q(200.0, -79.0),
            q(192.0, -79.0),
            q(124.0, -126.0),
        ],
        [rl, rd, rd, rl],
    );
    let trim = Stroke::new(2.4 * u, o(0xF4F4F4));
    p.add(Shape::line(
        vec![q(54.0, -80.0), q(124.0, -127.0), q(194.0, -80.0)],
        trim,
    ));
    p.rect_filled(rr(-244.0, -81.0, 60.0, -77.0), 0.0, o(0xF4F4F4));
    p.rect_filled(rr(54.0, -83.0, 196.0, -80.0), 0.0, o(0xF4F4F4));

    // Porch posts with braces
    for (px, dir) in [(-217.0, 1.0), (-114.0, -1.0)] {
        p.rect_filled(rr(px - 2.0, -78.0, px + 2.0, 2.0), 0.0, o(0xF4F4F4));
        p.line_segment(
            [q(px, -64.0), q(px + 12.0 * dir, -77.0)],
            Stroke::new(2.0 * u, o(0xF4F4F4)),
        );
        p.line_segment(
            [q(px, -64.0), q(px - 12.0 * dir, -77.0)],
            Stroke::new(2.0 * u, o(0xF4F4F4)),
        );
    }

    // Planter ledge and lawn (snow covered when it has snowed)
    p.rect_filled(rr(-238.0, 0.0, 194.0, 6.0), 0.0, o(0xA0503E));
    p.rect_filled(rr(-238.0, -1.0, 194.0, 1.5), 0.0, o(0xB8644F));
    let lawn = Rect::from_min_max(Pos2::new(r.left(), q(0.0, 6.0).y), r.max);
    let (g0, g1) = if e.snow_ground {
        (0xF4F7FA, 0xDCE4EC)
    } else {
        (0x5C8A32, 0x3F6A22)
    };
    quad(
        p,
        [
            lawn.left_top(),
            lawn.right_top(),
            lawn.right_bottom(),
            lawn.left_bottom(),
        ],
        [o(g0), o(g0), o(g1), o(g1)],
    );
    p.add(Shape::convex_polygon(
        vec![
            q(-half, 6.0),
            q(-262.0, 6.0),
            q(-300.0, 60.0),
            q(-half, 60.0),
        ],
        o(if e.snow_ground { 0xE6EBF0 } else { 0xBDB8AE }),
        Stroke::NONE,
    ));
    if !e.snow_ground {
        for k in 0..((r.width() / (14.0 * u)) as u32) {
            let x = r.left() + k as f32 * 14.0 * u + h(k, 41) * 6.0 * u;
            let y = lawn.top() + (4.0 + h(k, 42) * 36.0) * u;
            p.line_segment(
                [Pos2::new(x, y), Pos2::new(x + 1.0 * u, y - 3.0 * u)],
                Stroke::new(0.7 * u, rgba(0x2C4F16, 90)),
            );
        }
    }
    if e.snow_ground {
        // Snow on roofs and ledges
        quad(
            p,
            [
                q(-160.0, -110.0),
                q(26.0, -110.0),
                q(64.0, -84.0),
                q(-238.0, -84.0),
            ],
            [
                rgba(0xFFFFFF, 220),
                rgba(0xFFFFFF, 220),
                rgba(0xF0F4F8, 200),
                rgba(0xF0F4F8, 200),
            ],
        );
        p.add(Shape::line(
            vec![q(50.0, -82.0), q(124.0, -134.0), q(198.0, -82.0)],
            Stroke::new(4.0 * u, rgba(0xFFFFFF, 230)),
        ));
        p.rect_filled(rr(-238.0, -2.5, 194.0, 0.5), 2.0, rgba(0xFFFFFF, 235));
    }

    // Shrubs (the ones in front of the porch are wrapped in lights)
    let sway = |i: u32| (e.t * 1.3 + i as f32).sin() * (e.wind.abs() / 40.0).min(1.0) * 1.2;
    for (i, (bx, w, hh, lights)) in [
        (-197.0, 30.0, 22.0, true),
        (-142.0, 24.0, 18.0, true),
        (-81.0, 26.0, 20.0, true),
        (-31.0, 30.0, 23.0, true),
        (22.0, 24.0, 21.0, true),
        (87.0, 22.0, 14.0, false),
        (142.0, 22.0, 13.0, false),
        (178.0, 18.0, 14.0, false),
    ]
    .into_iter()
    .enumerate()
    {
        let i = i as u32;
        let c = q(bx + sway(i), -hh / 2.0 + 1.0);
        ellipse(p, c, w / 2.0 * u, hh / 2.0 * u, o(0x2F5A22));
        ellipse(
            p,
            c + Vec2::new(-3.0 * u, -3.0 * u),
            w / 2.6 * u,
            hh / 2.8 * u,
            o(0x41762D),
        );
        if e.snow_ground {
            ellipse(
                p,
                c + Vec2::new(0.0, -hh * 0.32 * u),
                w / 2.4 * u,
                hh / 6.0 * u,
                rgba(0xFFFFFF, 230),
            );
        }
        if lights {
            for k in 0..14 {
                let a = h(i * 50 + k, 51) * TAU;
                let rad = h(i * 50 + k, 52).sqrt() * 0.9;
                let bp = c + Vec2::new(a.cos() * rad * w / 2.0 * u, a.sin() * rad * hh / 2.0 * u);
                bulb(p, bp, 1.1 * u, i * 50 + k, e.t, lit);
            }
        }
    }

    // Eave lights
    let s = 7.5 * u;
    light_string(
        p,
        &[q(-243.0, -77.0), q(56.0, -77.0)],
        s,
        1.6 * u,
        0,
        e.t,
        lit,
    );
    light_string(
        p,
        &[q(56.0, -80.0), q(194.0, -80.0), q(192.0, -2.0)],
        s,
        1.6 * u,
        3,
        e.t,
        lit,
    );
    light_string(
        p,
        &[q(-217.0, -76.0), q(-217.0, -2.0)],
        s,
        1.6 * u,
        5,
        e.t,
        lit,
    );

    penguin(p, q(42.0, 6.0), 50.0 * u, e, level, rising);

    weather_fx(p, r, e, u);
}

/// Inflatable penguin with a red bow tie and mittens, swaying and waving.
/// `level` is how full of air it is: 1 stands, 0 is a heap of fabric. On the
/// way it folds over sideways, sinks, and wobbles.
fn penguin(p: &Painter, base: Pos2, hh: f32, e: &Env, level: f32, rising: bool) {
    let u = hh / 50.0;
    let air = smooth(0.0, 1.0, level);
    let limp = 1.0 - air;
    // Fabric flutters while air moves in or out.
    let moving = (level * (1.0 - level) * 4.0).clamp(0.0, 1.0);
    let flutter = (e.t * if rising { 9.0 } else { 6.0 }).sin() * 0.05 * moving;
    let lean = ((e.t * 0.9).sin() * 0.03
        + (e.t * 2.3).sin() * (e.wind.abs() / 50.0).min(1.0) * 0.06
        + e.wind.signum() * (e.wind.abs() / 60.0).min(0.08))
        * air
        + flutter;
    // The body bends over by this angle at the top, and flattens.
    let bend = 1.75 * limp;
    let flat = 0.25 + 0.75 * smooth(0.0, 0.75, air);
    // Point `v` of a part centred `at` units up, moved with that part.
    let place = |at: f32, v: Vec2| -> Pos2 {
        const TALL: f32 = 48.0;
        let a = bend * at / TALL;
        let (cx, cy) = if bend > 0.001 {
            let rad = TALL / bend;
            (rad * (1.0 - a.cos()), -rad * a.sin())
        } else {
            (0.0, -at)
        };
        let (s, c) = a.sin_cos();
        let d = Vec2::new(v.x, v.y + at);
        let w = Vec2::new(
            cx - 6.0 * limp + d.x * c - d.y * s,
            (cy + d.x * s + d.y * c) * flat,
        );
        let (s, c) = lean.sin_cos();
        base + Vec2::new(w.x * c - w.y * s, w.x * s + w.y * c) * u
    };
    const BODY: f32 = 21.0;
    const HEAD: f32 = 37.0;
    let oval = |at: f32, cx: f32, cy: f32, rx: f32, ry: f32, col: Color32| {
        let pts: Vec<Pos2> = (0..24)
            .map(|k| {
                let a = k as f32 / 24.0 * TAU;
                place(at, Vec2::new(cx + a.cos() * rx, cy + a.sin() * ry))
            })
            .collect();
        p.add(Shape::convex_polygon(pts, col, Stroke::NONE));
    };
    let patch = |at: f32, pts: [(f32, f32); 3], col: Color32| {
        p.add(Shape::convex_polygon(
            pts.iter()
                .map(|(x, y)| place(at, Vec2::new(*x, *y)))
                .collect(),
            col,
            Stroke::NONE,
        ));
    };
    let o = |c: u32| e.out(hex(c));
    // shadow and feet
    ellipse(
        p,
        base + Vec2::new(7.0 * limp * u, 1.0 * u),
        (16.0 + 9.0 * limp) * u,
        3.0 * u,
        rgba(0x000000, 60),
    );
    for x in [-7.0, 7.0] {
        ellipse(
            p,
            base + Vec2::new((x - 5.0 * limp) * u, -1.0 * u),
            6.0 * u,
            (2.6 - 0.9 * limp) * u,
            o(0xF29A1C),
        );
    }
    oval(BODY, 0.0, -22.0, 14.0, 20.0, o(0x1E2026));
    oval(HEAD, 0.0, -37.0, 11.0, 11.0, o(0x1E2026));
    oval(BODY, 0.0, -20.0, 10.5, 16.0, o(0xF2F2F2));
    oval(HEAD, 0.0, -37.0, 7.5, 7.0, o(0xF2F2F2));
    // eyes and beak
    oval(HEAD, -3.0, -39.0, 1.4, 1.8, o(0x111111));
    oval(HEAD, 3.0, -39.0, 1.4, 1.8, o(0x111111));
    patch(
        HEAD,
        [(-2.5, -35.0), (2.5, -35.0), (0.0, -31.0)],
        o(0xF29A1C),
    );
    // bow tie
    for x in [-6.0, 6.0] {
        patch(HEAD, [(0.0, -28.0), (x, -31.0), (x, -25.0)], o(0xD62F27));
    }
    // creases in the slack fabric
    if limp > 0.15 {
        let col = rgba(0x000000, (90.0 * (limp - 0.15)) as u8);
        for (x, y) in [(-6.0, -12.0), (1.0, -19.0), (6.0, -27.0)] {
            p.line_segment(
                [
                    place(BODY, Vec2::new(x - 4.0, y + 3.0)),
                    place(BODY, Vec2::new(x + 4.0, y - 3.0)),
                ],
                Stroke::new(1.2 * u, col),
            );
        }
    }
    // arms: one waving, one resting; both drop (outwards) as the air goes
    let wave = (-2.2 + (e.t * 2.0).sin() * 0.35) * air - 4.1 * limp;
    let sh = Vec2::new(-12.0, -27.0);
    let hand = sh + Vec2::angled(wave) * 13.0;
    let arm = Stroke::new((5.0 - 2.0 * limp) * u, o(0x1E2026));
    p.line_segment([place(BODY, sh), place(BODY, hand)], arm);
    oval(BODY, hand.x, hand.y, 3.6, 3.6, o(0xD62F27));
    let sh2 = Vec2::new(12.0, -25.0);
    let hand2 = sh2 + Vec2::new(4.0, 11.0);
    p.line_segment([place(BODY, sh2), place(BODY, hand2)], arm);
    oval(BODY, hand2.x, hand2.y, 3.4, 3.4, o(0xD62F27));
    // inflatable sheen
    oval(
        BODY,
        -6.0,
        -30.0,
        2.0,
        7.0,
        rgba(0xFFFFFF, ((30.0 + 40.0 * e.day) * air) as u8),
    );
}

// ------------------------------------------------------------- interiors

/// What you see through a window: the street out front or the back yard.
#[derive(Clone, Copy)]
enum View {
    Street,
    Backyard,
}

fn outdoor_view(p: &Painter, g: Rect, e: &Env, u: f32, view: View) {
    let p = p.with_clip_rect(g.intersect(p.clip_rect()));
    let horizon = g.top() + g.height() * 0.58;
    let wu = u * 0.8;
    sky(&p, g, horizon, e, wu);
    let o = |c: u32| e.out(hex(c));
    let lit = if e.lights_on() {
        (1.0 - e.day).max(0.35)
    } else {
        0.0
    };
    let snow = e.snow_ground;
    match view {
        View::Street => {
            // Houses across the street
            let mut x = g.left() - 20.0 * u;
            let mut i = 0u32;
            while x < g.right() {
                let w = (60.0 + 30.0 * h(i, 61)) * u;
                let hh = (24.0 + 10.0 * h(i, 62)) * u;
                let body = Rect::from_min_max(
                    Pos2::new(x, horizon - hh),
                    Pos2::new(x + w, horizon + 4.0 * u),
                );
                let wall = [0xE5DED0, 0xC9D6DB, 0xE8D3B8, 0xD7D7D2][(i % 4) as usize];
                p.rect_filled(body, 0.0, o(wall));
                let roof = o(if i % 2 == 0 { 0x5E6166 } else { 0x8A4B3A });
                p.add(Shape::convex_polygon(
                    vec![
                        Pos2::new(x - 4.0 * u, body.top()),
                        Pos2::new(x + w + 4.0 * u, body.top()),
                        Pos2::new(x + w * 0.5, body.top() - hh * 0.55),
                    ],
                    if snow { o(0xF2F5F8) } else { roof },
                    Stroke::NONE,
                ));
                for k in 0..2 {
                    let wr = Rect::from_min_size(
                        Pos2::new(x + w * (0.18 + 0.45 * k as f32), body.top() + hh * 0.3),
                        Vec2::new(w * 0.2, hh * 0.35),
                    );
                    p.rect_filled(
                        wr,
                        0.0,
                        mix(o(0x4E616C), hex(0xF4C36A), (1.0 - e.day) * 0.8),
                    );
                }
                light_string(
                    &p,
                    &[
                        Pos2::new(x, body.top() + 1.0 * u),
                        Pos2::new(x + w, body.top() + 1.0 * u),
                    ],
                    6.0 * u,
                    1.1 * u,
                    i * 7,
                    e.t,
                    lit,
                );
                x += w + (16.0 + 20.0 * h(i, 63)) * u;
                i += 1;
            }
            // street, sidewalk, lawn
            let street = Rect::from_min_max(
                Pos2::new(g.left(), horizon + 4.0 * u),
                Pos2::new(g.right(), horizon + 18.0 * u),
            );
            p.rect_filled(street, 0.0, if snow { o(0xC9CED4) } else { o(0x4A4C50) });
            p.rect_filled(
                Rect::from_min_max(
                    Pos2::new(g.left(), street.bottom()),
                    Pos2::new(g.right(), street.bottom() + 5.0 * u),
                ),
                0.0,
                o(if snow { 0xF0F3F6 } else { 0xBDB8AE }),
            );
            let lawn = Rect::from_min_max(Pos2::new(g.left(), street.bottom() + 5.0 * u), g.max);
            p.rect_filled(lawn, 0.0, o(if snow { 0xF4F7FA } else { 0x4F7D2A }));
            // our own eave lights hanging across the top of the window
            let top = g.top() + 3.0 * u;
            light_string(
                &p,
                &[Pos2::new(g.left(), top), Pos2::new(g.right(), top)],
                9.0 * u,
                1.8 * u,
                11,
                e.t,
                lit,
            );
            // and the lit shrubs just outside
            for k in 0..4u32 {
                let c = Pos2::new(
                    g.left() + g.width() * (0.12 + 0.26 * k as f32),
                    g.bottom() - 2.0 * u,
                );
                ellipse(&p, c, 16.0 * u, 10.0 * u, o(0x2F5A22));
                for j in 0..8 {
                    let a = PI + h(k * 20 + j, 71) * PI;
                    let bp = c + Vec2::new(
                        a.cos() * 12.0 * u * h(k * 20 + j, 72).sqrt(),
                        a.sin() * 8.0 * u * h(k * 20 + j, 73).sqrt(),
                    );
                    bulb(&p, bp, 1.1 * u, k * 20 + j, e.t, lit);
                }
            }
        }
        View::Backyard => {
            // distant trees
            for k in 0..((g.width() / (14.0 * u)) as u32 + 2) {
                let c = Pos2::new(
                    g.left() + k as f32 * 14.0 * u,
                    horizon - (4.0 + 8.0 * h(k, 81)) * u,
                );
                p.circle_filled(c, (9.0 + 5.0 * h(k, 82)) * u, o(0x3C5A35));
            }
            // fence
            let ft = horizon - 6.0 * u;
            let fb = horizon + 14.0 * u;
            p.rect_filled(
                Rect::from_min_max(Pos2::new(g.left(), ft), Pos2::new(g.right(), fb)),
                0.0,
                o(0xA97C52),
            );
            let mut x = g.left();
            while x < g.right() {
                p.line_segment(
                    [Pos2::new(x, ft), Pos2::new(x, fb)],
                    Stroke::new(0.8 * u, o(0x7E5A3A)),
                );
                x += 5.0 * u;
            }
            if snow {
                p.rect_filled(
                    Rect::from_min_max(
                        Pos2::new(g.left(), ft - 1.5 * u),
                        Pos2::new(g.right(), ft + 1.0 * u),
                    ),
                    0.0,
                    rgba(0xFFFFFF, 235),
                );
            }
            // fence lights
            light_string(
                &p,
                &[
                    Pos2::new(g.left(), ft + 2.0 * u),
                    Pos2::new(g.right(), ft + 2.0 * u),
                ],
                8.0 * u,
                1.3 * u,
                17,
                e.t,
                lit,
            );
            let lawn = Rect::from_min_max(Pos2::new(g.left(), fb), g.max);
            p.rect_filled(lawn, 0.0, o(if snow { 0xF4F7FA } else { 0x58873A }));
            // patio
            p.add(Shape::convex_polygon(
                vec![
                    Pos2::new(g.left(), g.bottom() - 10.0 * u),
                    Pos2::new(g.left() + g.width() * 0.45, g.bottom() - 10.0 * u),
                    Pos2::new(g.left() + g.width() * 0.55, g.bottom()),
                    Pos2::new(g.left(), g.bottom()),
                ],
                o(if snow { 0xE9EEF2 } else { 0xB9A88F }),
                Stroke::NONE,
            ));
            // a citrus tree swaying in the wind
            let tx = g.left() + g.width() * 0.72;
            let sw = (e.t * 1.1).sin() * (e.wind.abs() / 30.0).min(1.0) * 2.0 * u;
            p.line_segment(
                [
                    Pos2::new(tx, fb + 12.0 * u),
                    Pos2::new(tx + sw * 0.5, fb - 8.0 * u),
                ],
                Stroke::new(3.0 * u, o(0x5A4030)),
            );
            let crown = Pos2::new(tx + sw, fb - 18.0 * u);
            p.circle_filled(crown, 15.0 * u, o(0x2F6A2A));
            p.circle_filled(crown + Vec2::new(-6.0 * u, -4.0 * u), 9.0 * u, o(0x3F7F34));
            for k in 0..7 {
                let a = h(k, 85) * TAU;
                let pt = crown + Vec2::angled(a) * 10.0 * u * h(k, 86).sqrt();
                p.circle_filled(pt, 1.8 * u, o(0xF2B22E));
            }
            if snow {
                ellipse(
                    &p,
                    crown + Vec2::new(0.0, -11.0 * u),
                    11.0 * u,
                    3.5 * u,
                    rgba(0xFFFFFF, 230),
                );
            }
        }
    }
    weather_fx(&p, g, e, wu);
}

/// White window frame with mullions and a sill.
fn window_frame(p: &Painter, g: Rect, cols: u32, rows: u32, u: f32, e: &Env, fire: f32) {
    let white = e.inside(hex(0xF6F3EC), fire);
    let w = 2.2 * u;
    for k in 1..cols {
        let x = g.left() + g.width() * k as f32 / cols as f32;
        p.line_segment(
            [Pos2::new(x, g.top()), Pos2::new(x, g.bottom())],
            Stroke::new(w, white),
        );
    }
    for k in 1..rows {
        let y = g.top() + g.height() * k as f32 / rows as f32;
        p.line_segment(
            [Pos2::new(g.left(), y), Pos2::new(g.right(), y)],
            Stroke::new(w, white),
        );
    }
    p.rect_stroke(
        g,
        0.0,
        Stroke::new(5.0 * u, white),
        eframe::egui::StrokeKind::Outside,
    );
    let sill = Rect::from_min_max(
        Pos2::new(g.left() - 9.0 * u, g.bottom() + 4.0 * u),
        Pos2::new(g.right() + 9.0 * u, g.bottom() + 9.0 * u),
    );
    p.rect_filled(sill, 1.0, white);
    p.rect_filled(
        Rect::from_min_max(
            Pos2::new(sill.left(), sill.bottom()),
            Pos2::new(sill.right(), sill.bottom() + 1.5 * u),
        ),
        0.0,
        rgba(0x000000, 40),
    );
}

/// A decorated tree with twinkling lights, ornaments, a star and presents.
fn tree(p: &Painter, base: Pos2, hh: f32, e: &Env, fire: f32, seed: u32) {
    let u = hh / 120.0;
    let ins = |c: u32| e.inside(hex(c), fire);
    // glow around the tree (stronger at night)
    let night = 1.0 - e.day * (1.0 - 0.35 * e.grey());
    glow(
        p,
        base + Vec2::new(0.0, -hh * 0.45),
        hh * 0.75,
        rgba(0xFFD58A, (25.0 + 55.0 * night) as u8),
    );
    // skirt and trunk
    ellipse(
        p,
        base + Vec2::new(0.0, -2.0 * u),
        34.0 * u,
        7.0 * u,
        ins(0xB3261E),
    );
    ellipse(
        p,
        base + Vec2::new(0.0, -3.0 * u),
        30.0 * u,
        5.0 * u,
        ins(0xF2F2F2),
    );
    p.rect_filled(
        Rect::from_center_size(
            base + Vec2::new(0.0, -10.0 * u),
            Vec2::new(8.0 * u, 12.0 * u),
        ),
        0.0,
        ins(0x5A3A22),
    );
    // tiers
    let tiers = [
        (0.0, 46.0, 40.0),
        (26.0, 38.0, 36.0),
        (50.0, 29.0, 32.0),
        (72.0, 20.0, 30.0),
        (92.0, 11.0, 26.0),
    ];
    for (k, (y0, hw, th)) in tiers.iter().enumerate() {
        let yb = base.y - (12.0 + y0) * u;
        let c = if k % 2 == 0 {
            ins(0x1F5E32)
        } else {
            ins(0x24703A)
        };
        p.add(Shape::convex_polygon(
            vec![
                Pos2::new(base.x - hw * u, yb),
                Pos2::new(base.x + hw * u, yb),
                Pos2::new(base.x, yb - th * u),
            ],
            c,
            Stroke::NONE,
        ));
        p.add(Shape::convex_polygon(
            vec![
                Pos2::new(base.x, yb),
                Pos2::new(base.x + hw * u, yb),
                Pos2::new(base.x, yb - th * u),
            ],
            rgba(0x000000, 30),
            Stroke::NONE,
        ));
    }
    // garland swirls
    for k in 0..4 {
        let y = base.y - (24.0 + k as f32 * 22.0) * u;
        let hw = 40.0 - k as f32 * 8.5;
        let pts: Vec<Pos2> = (0..=10)
            .map(|j| {
                let f = j as f32 / 10.0;
                Pos2::new(
                    base.x + (f * 2.0 - 1.0) * hw * u,
                    y + (f * PI).sin() * 5.0 * u - (f - 0.5) * 8.0 * u,
                )
            })
            .collect();
        p.add(Shape::line(pts, Stroke::new(1.4 * u, ins(0xE3B53B))));
    }
    // inside the silhouette: random point in a tier triangle
    let point_in_tree = |i: u32, salt: u32| -> Pos2 {
        let k = (h(i, salt) * 5.0) as usize;
        let (y0, hw, th) = tiers[k.min(4)];
        let fy = h(i, salt + 1).sqrt();
        let yb = base.y - (12.0 + y0) * u;
        let y = yb - th * u * (1.0 - fy) * 0.95;
        let half = hw * u * fy * 0.88;
        Pos2::new(base.x + (h(i, salt + 2) * 2.0 - 1.0) * half, y)
    };
    // ornaments
    let orn = [0xC8102E, 0xE3B53B, 0x2F6FD6, 0xD9D9D9, 0x9B2DB5];
    for i in 0..16 {
        let c = point_in_tree(seed + i, 101);
        let r = (2.6 + 1.2 * h(i, 104)) * u;
        p.circle_filled(c, r, ins(orn[(i % 5) as usize]));
        p.circle_filled(
            c + Vec2::new(-r * 0.35, -r * 0.35),
            r * 0.35,
            rgba(0xFFFFFF, 160),
        );
    }
    // lights (always on indoors)
    for i in 0..44 {
        let c = point_in_tree(seed + i, 111);
        bulb(p, c, 1.3 * u, i + seed, e.t, 0.55 + 0.45 * night);
    }
    // star
    let top = Pos2::new(base.x, base.y - (12.0 + 92.0 + 26.0) * u);
    let pulse = 0.8 + 0.2 * (e.t * 1.6).sin();
    glow(
        p,
        top,
        18.0 * u * pulse,
        rgba(0xFFE27A, (120.0 * pulse) as u8),
    );
    let pts: Vec<Pos2> = (0..10)
        .map(|k| {
            let a = -PI / 2.0 + k as f32 * PI / 5.0;
            top + Vec2::angled(a) * if k % 2 == 0 { 7.0 * u } else { 3.0 * u }
        })
        .collect();
    fan(p, top, &pts, hex(0xFFD24A));
    // presents
    let gifts = [
        (-30.0, 16.0, 12.0, 0xC8102E, 0xE3B53B),
        (-12.0, 14.0, 16.0, 0x2F6FD6, 0xF2F2F2),
        (8.0, 18.0, 10.0, 0x1F7A3A, 0xC8102E),
        (27.0, 12.0, 13.0, 0xE3B53B, 0xC8102E),
    ];
    for (dx, w, hh2, c, ribbon) in gifts {
        let r = Rect::from_min_max(
            Pos2::new(base.x + dx * u - w * u / 2.0, base.y - hh2 * u),
            Pos2::new(base.x + dx * u + w * u / 2.0, base.y + 1.0 * u),
        );
        p.rect_filled(r, 1.0, ins(c));
        p.rect_filled(
            Rect::from_center_size(r.center(), Vec2::new(2.0 * u, r.height())),
            0.0,
            ins(ribbon),
        );
        p.rect_filled(
            Rect::from_center_size(r.center(), Vec2::new(r.width(), 2.0 * u)),
            0.0,
            ins(ribbon),
        );
        p.circle_filled(
            Pos2::new(r.center().x - 2.0 * u, r.top()),
            2.0 * u,
            ins(ribbon),
        );
        p.circle_filled(
            Pos2::new(r.center().x + 2.0 * u, r.top()),
            2.0 * u,
            ins(ribbon),
        );
    }
}

fn floor(p: &Painter, r: Rect, fy: f32, cx: f32, e: &Env, fire: f32, u: f32) {
    let fl = Rect::from_min_max(Pos2::new(r.left(), fy), r.max);
    let a = e.inside(hex(0x9A6A45), fire);
    let b = e.inside(hex(0x7A5034), fire);
    quad(
        p,
        [
            fl.left_top(),
            fl.right_top(),
            fl.right_bottom(),
            fl.left_bottom(),
        ],
        [a, a, b, b],
    );
    // planks converging toward the centre
    let mut k = -40;
    while k <= 40 {
        let x0 = cx + k as f32 * 22.0 * u;
        let x1 = cx + k as f32 * 34.0 * u;
        p.line_segment(
            [Pos2::new(x0, fy), Pos2::new(x1, r.bottom())],
            Stroke::new(0.7 * u, rgba(0x3A2414, 60)),
        );
        k += 1;
    }
    // baseboard
    p.rect_filled(
        Rect::from_min_max(Pos2::new(r.left(), fy - 5.0 * u), Pos2::new(r.right(), fy)),
        0.0,
        e.inside(hex(0xF3EFE6), fire),
    );
}

/// Living room: a big front window onto the street, red curtains with a lit
/// garland, the tree beside it, a sofa and a floor lamp.
fn living_room(p: &Painter, r: Rect, e: &Env, u: f32) {
    let cx = r.center().x;
    let top = r.top();
    let q = |x: f32, y: f32| Pos2::new(cx + x * u, top + y * u);
    let rr = |x0: f32, y0: f32, x1: f32, y1: f32| Rect::from_min_max(q(x0, y0), q(x1, y1));
    let ins = |c: u32| e.inside(hex(c), 0.0);
    let fy = top + 158.0 * u;
    let night = 1.0 - e.day;

    // wall with a subtle stripe wallpaper and crown moulding
    p.rect_filled(
        Rect::from_min_max(r.min, Pos2::new(r.right(), fy)),
        0.0,
        ins(0xE8D8BA),
    );
    let mut x = r.left();
    while x < r.right() {
        p.rect_filled(
            Rect::from_min_max(Pos2::new(x, top), Pos2::new(x + 8.0 * u, fy)),
            0.0,
            rgba(0xFFFFFF, 16),
        );
        x += 16.0 * u;
    }
    p.rect_filled(
        Rect::from_min_max(r.min, Pos2::new(r.right(), top + 6.0 * u)),
        0.0,
        ins(0xF6F1E6),
    );
    floor(p, r, fy, cx, e, 0.0, u);

    // window to the street
    let g = rr(-150.0, 30.0, 70.0, 118.0);
    outdoor_view(p, g, e, u, View::Street);
    window_frame(p, g, 3, 1, u, e, 0.0);
    // daylight pooling on the floor
    if e.day > 0.05 {
        let a = (e.day * (1.0 - 0.6 * e.grey()) * 40.0) as u8;
        p.add(Shape::convex_polygon(
            vec![
                q(-150.0, 158.0),
                q(70.0, 158.0),
                q(110.0, 200.0),
                q(-170.0, 200.0),
            ],
            rgba(0xFFF6DC, a),
            Stroke::NONE,
        ));
    }

    // curtains
    let sway = (e.t * 0.5).sin() * 0.6 * u;
    for (x0, x1) in [(-182.0, -146.0), (66.0, 102.0)] {
        let c = rr(x0, 20.0, x1, 150.0).translate(Vec2::new(sway, 0.0));
        p.rect_filled(c, 2.0, ins(0x9E1B24));
        let mut x = c.left() + 4.0 * u;
        while x < c.right() {
            p.line_segment(
                [Pos2::new(x, c.top()), Pos2::new(x, c.bottom())],
                Stroke::new(2.4 * u, rgba(0x000000, 40)),
            );
            x += 7.0 * u;
        }
        p.rect_filled(
            Rect::from_min_max(
                Pos2::new(c.left(), c.top() + 70.0 * u),
                Pos2::new(c.right(), c.top() + 74.0 * u),
            ),
            1.0,
            ins(0xE3B53B),
        );
    }
    p.rect_filled(rr(-190.0, 18.0, 110.0, 21.0), 1.0, ins(0x6B4A2B));
    // garland swag with lights along the curtain rod
    let swag: Vec<Pos2> = (0..=30)
        .map(|k| {
            let f = k as f32 / 30.0;
            let x = -190.0 + 300.0 * f;
            q(x, 22.0 + ((f * 3.0 * PI).sin().abs()) * 9.0)
        })
        .collect();
    p.add(Shape::line(
        swag.clone(),
        Stroke::new(4.0 * u, ins(0x24603A)),
    ));
    light_string(p, &swag, 8.0 * u, 1.4 * u, 23, e.t, 0.6 + 0.4 * night);

    // sofa on the left
    p.rect_filled(rr(-330.0, 104.0, -200.0, 140.0), 6.0 * u, ins(0x6F7F5A));
    p.rect_filled(rr(-336.0, 120.0, -194.0, 156.0), 5.0 * u, ins(0x5E6D4B));
    for (k, c) in [0xC8102E, 0xF2E6CC, 0x1F6B3B].iter().enumerate() {
        let x = -318.0 + k as f32 * 40.0;
        p.rect_filled(rr(x, 108.0, x + 24.0, 128.0), 4.0 * u, ins(*c));
    }
    // floor lamp
    let lamp = q(-360.0, 70.0);
    p.line_segment(
        [q(-360.0, 76.0), q(-360.0, 157.0)],
        Stroke::new(1.8 * u, ins(0x3A2A1C)),
    );
    ellipse(p, q(-360.0, 157.0), 9.0 * u, 2.0 * u, ins(0x3A2A1C));
    if night > 0.2 {
        glow(
            p,
            lamp + Vec2::new(0.0, 6.0 * u),
            70.0 * u,
            rgba(0xFFD58A, (night * 70.0) as u8),
        );
    }
    p.add(Shape::convex_polygon(
        vec![
            q(-368.0, 62.0),
            q(-352.0, 62.0),
            q(-346.0, 76.0),
            q(-374.0, 76.0),
        ],
        mix(ins(0xEAD9B4), hex(0xFFE6B0), night),
        Stroke::NONE,
    ));

    // picture frame on the right wall
    let pf = rr(240.0, 40.0, 300.0, 84.0);
    p.rect_filled(pf, 1.0, ins(0x6B4A2B));
    p.rect_filled(pf.shrink(4.0 * u), 0.0, ins(0xA9C0C9));
    p.add(Shape::convex_polygon(
        vec![
            pf.left_bottom() + Vec2::new(4.0 * u, -4.0 * u),
            pf.center() + Vec2::new(-4.0 * u, -2.0 * u),
            pf.right_bottom() + Vec2::new(-4.0 * u, -4.0 * u),
        ],
        ins(0x6E8F5E),
        Stroke::NONE,
    ));
    // side table with a candle
    p.rect_filled(rr(300.0, 120.0, 350.0, 124.0), 1.0, ins(0x6B4A2B));
    p.rect_filled(rr(306.0, 124.0, 310.0, 158.0), 0.0, ins(0x6B4A2B));
    p.rect_filled(rr(340.0, 124.0, 344.0, 158.0), 0.0, ins(0x6B4A2B));
    candle(p, q(325.0, 120.0), u, e);

    tree(p, q(170.0, 160.0), 120.0 * u, e, 0.0, 300);
}

fn candle(p: &Painter, base: Pos2, u: f32, e: &Env) {
    p.rect_filled(
        Rect::from_min_max(
            base + Vec2::new(-3.0 * u, -14.0 * u),
            base + Vec2::new(3.0 * u, 0.0),
        ),
        1.0,
        e.inside(hex(0xC8102E), 0.0),
    );
    let fl = (e.t * 9.0).sin() * 0.6 * u + (e.t * 13.7).sin() * 0.4 * u;
    let tip = base + Vec2::new(fl, -22.0 * u);
    glow(
        p,
        base + Vec2::new(0.0, -17.0 * u),
        16.0 * u,
        rgba(0xFFC66B, 110),
    );
    fan(
        p,
        base + Vec2::new(0.0, -16.0 * u),
        &[
            base + Vec2::new(-1.8 * u, -15.0 * u),
            tip,
            base + Vec2::new(1.8 * u, -15.0 * u),
            base + Vec2::new(0.0, -14.0 * u),
        ],
        hex(0xFFD26B),
    );
}

/// Fireside: brick fireplace with a live fire and stockings, the tree beside
/// it, a wreath, and a window onto the back yard.
fn fireside(p: &Painter, r: Rect, e: &Env, u: f32) {
    let cx = r.center().x;
    let top = r.top();
    let q = |x: f32, y: f32| Pos2::new(cx + x * u, top + y * u);
    let rr = |x0: f32, y0: f32, x1: f32, y1: f32| Rect::from_min_max(q(x0, y0), q(x1, y1));
    let flick =
        0.85 + 0.15 * (((e.t * 7.3).sin() + (e.t * 11.1 + 1.0).sin() + (e.t * 3.7).sin()) / 3.0);
    let fire = 0.18 * flick;
    let ins = |c: u32| e.inside(hex(c), fire * 0.5);
    let fy = top + 158.0 * u;

    // wall: green wallpaper above cream wainscoting
    p.rect_filled(
        Rect::from_min_max(r.min, Pos2::new(r.right(), fy)),
        0.0,
        ins(0x6E8466),
    );
    let mut x = r.left();
    let mut k = 0u32;
    while x < r.right() {
        for j in 0..8 {
            let c = Pos2::new(
                x + if j % 2 == 0 { 0.0 } else { 9.0 * u },
                top + (12.0 + j as f32 * 13.0) * u,
            );
            p.circle_filled(c, 1.3 * u, rgba(0xE8DFC0, 40));
        }
        x += 18.0 * u;
        k += 1;
    }
    let _ = k;
    p.rect_filled(
        Rect::from_min_max(
            Pos2::new(r.left(), top + 112.0 * u),
            Pos2::new(r.right(), fy),
        ),
        0.0,
        ins(0xEFE6D2),
    );
    p.rect_filled(
        Rect::from_min_max(
            Pos2::new(r.left(), top + 110.0 * u),
            Pos2::new(r.right(), top + 114.0 * u),
        ),
        0.0,
        ins(0xF8F3E8),
    );
    floor(p, r, fy, cx, e, fire * 0.5, u);

    // firelight on the room
    let fc = q(-60.0, 130.0);
    glow(
        p,
        fc,
        210.0 * u,
        rgba(0xFF9A3C, (40.0 + 30.0 * (1.0 - e.day)) as u8),
    );

    // window to the back yard
    let g = rr(175.0, 32.0, 285.0, 112.0);
    outdoor_view(p, g, e, u, View::Backyard);
    window_frame(p, g, 2, 2, u, e, fire * 0.5);

    // rug
    ellipse(p, q(-60.0, 176.0), 110.0 * u, 16.0 * u, ins(0x8E1B1B));
    ellipse(p, q(-60.0, 176.0), 96.0 * u, 12.0 * u, ins(0xA83A2C));

    // fireplace
    p.rect_filled(rr(-150.0, 44.0, 30.0, 156.0), 0.0, ins(0x9A4A38));
    for row in 0..((112.0 / 5.0) as u32) {
        let y = 44.0 + row as f32 * 5.0;
        p.line_segment(
            [q(-150.0, y), q(30.0, y)],
            Stroke::new(0.6 * u, rgba(0xE8D0C0, 60)),
        );
        let off = if row % 2 == 0 { 0.0 } else { 6.0 };
        let mut x = -150.0 + off;
        while x < 30.0 {
            p.line_segment(
                [q(x, y), q(x, y + 5.0)],
                Stroke::new(0.6 * u, rgba(0xE8D0C0, 50)),
            );
            x += 12.0;
        }
    }
    // firebox with an arched top
    let fb = rr(-108.0, 92.0, -12.0, 156.0);
    p.rect_filled(fb, 0.0, hex(0x1A1110));
    p.circle_filled(
        Pos2::new(fb.center().x, fb.top()),
        fb.width() / 2.0,
        hex(0x1A1110),
    );
    // hearth
    p.rect_filled(rr(-166.0, 154.0, 46.0, 162.0), 1.0, ins(0x8C8580));
    // logs
    let lb = q(-60.0, 152.0);
    p.add(Shape::line(
        vec![
            lb + Vec2::new(-30.0 * u, 0.0),
            lb + Vec2::new(26.0 * u, -6.0 * u),
        ],
        Stroke::new(6.0 * u, hex(0x4A2E1C)),
    ));
    p.add(Shape::line(
        vec![
            lb + Vec2::new(-24.0 * u, -6.0 * u),
            lb + Vec2::new(30.0 * u, 0.0),
        ],
        Stroke::new(6.0 * u, hex(0x5A3A24)),
    ));
    // fire
    glow(
        p,
        lb + Vec2::new(0.0, -14.0 * u),
        46.0 * u * flick,
        rgba(0xFF8A2A, 170),
    );
    for (k, (dx, base_h)) in [
        (-24.0, 22.0),
        (-12.0, 32.0),
        (0.0, 38.0),
        (12.0, 30.0),
        (24.0, 20.0),
    ]
    .iter()
    .enumerate()
    {
        let k = k as u32;
        let n1 = (e.t * (5.0 + k as f32 * 0.7) + k as f32 * 1.7).sin();
        let n2 = (e.t * (8.3 + k as f32 * 0.9) + k as f32).sin();
        let hgt = base_h * (0.78 + 0.14 * n1 + 0.08 * n2) * u;
        let b = lb + Vec2::new(dx * u, -4.0 * u);
        let w = 7.5 * u;
        for (scale, col) in [(1.0, 0xFF6A1A), (0.7, 0xFFA230), (0.42, 0xFFE07A)] {
            let hh = hgt * scale;
            let ww = w * scale;
            let tip = b + Vec2::new(n2 * 3.0 * u * scale, -hh);
            let pts = [
                b + Vec2::new(-ww, 0.0),
                b + Vec2::new(-ww * 0.9, -hh * 0.4),
                tip,
                b + Vec2::new(ww * 0.9, -hh * 0.4),
                b + Vec2::new(ww, 0.0),
            ];
            fan(p, b + Vec2::new(0.0, -hh * 0.2), &pts, hex(col));
        }
    }
    // embers rising up the flue
    for i in 0..14u32 {
        let life = 2.4;
        let ph = (e.t / life + h(i, 131)).fract();
        let pos = lb
            + Vec2::new(
                (h(i, 132) - 0.5) * 40.0 * u + (e.t * 2.0 + i as f32).sin() * 3.0 * u,
                -10.0 * u - ph * 60.0 * u,
            );
        if pos.y > fb.top() - fb.width() / 2.0 + 4.0 * u {
            p.circle_filled(pos, 0.9 * u, rgba(0xFFB347, ((1.0 - ph) * 230.0) as u8));
        }
    }
    // mantel with garland and lights
    p.rect_filled(rr(-168.0, 36.0, 48.0, 46.0), 1.0, ins(0xF3EFE6));
    p.rect_filled(rr(-168.0, 45.0, 48.0, 47.0), 0.0, rgba(0x000000, 40));
    let gar: Vec<Pos2> = (0..=24)
        .map(|k| {
            let f = k as f32 / 24.0;
            q(-168.0 + 216.0 * f, 46.0 + (f * 4.0 * PI).sin().abs() * 7.0)
        })
        .collect();
    p.add(Shape::line(
        gar.clone(),
        Stroke::new(4.5 * u, ins(0x24603A)),
    ));
    light_string(p, &gar, 7.0 * u, 1.3 * u, 41, e.t, 0.85);
    // candles on the mantel
    candle(p, q(-150.0, 36.0), u * 0.8, e);
    candle(p, q(30.0, 36.0), u * 0.8, e);
    // stockings
    for (k, (sx, col, cuff)) in [
        (-130.0, 0xC8102E, 0xF4F4F4),
        (-80.0, 0x1F7A3A, 0xF4F4F4),
        (-30.0, 0xC8102E, 0xE3B53B),
    ]
    .iter()
    .enumerate()
    {
        let a = (e.t * 0.8 + k as f32 * 1.3).sin() * 0.05;
        let hang = q(*sx, 50.0);
        let rot = |v: Vec2| -> Pos2 {
            let (s, c) = a.sin_cos();
            hang + Vec2::new(v.x * c - v.y * s, v.x * s + v.y * c) * u
        };
        let body = [
            Vec2::new(-6.0, 0.0),
            Vec2::new(6.0, 0.0),
            Vec2::new(6.0, 24.0),
            Vec2::new(14.0, 30.0),
            Vec2::new(12.0, 36.0),
            Vec2::new(-2.0, 34.0),
            Vec2::new(-6.0, 28.0),
        ];
        let pts: Vec<Pos2> = body.iter().map(|v| rot(*v)).collect();
        fan(p, rot(Vec2::new(0.0, 20.0)), &pts, ins(*col));
        p.add(Shape::convex_polygon(
            vec![
                rot(Vec2::new(-7.0, 0.0)),
                rot(Vec2::new(7.0, 0.0)),
                rot(Vec2::new(7.0, 7.0)),
                rot(Vec2::new(-7.0, 7.0)),
            ],
            ins(*cuff),
            Stroke::NONE,
        ));
    }
    // wreath above the mantel
    let wc = q(-60.0, 20.0);
    for k in 0..16 {
        let a = k as f32 / 16.0 * TAU;
        p.circle_filled(
            wc + Vec2::angled(a) * 9.0 * u,
            4.0 * u,
            ins(if k % 2 == 0 { 0x24603A } else { 0x2F7A44 }),
        );
    }
    for k in 0..6 {
        let a = k as f32 / 6.0 * TAU + 0.3;
        p.circle_filled(wc + Vec2::angled(a) * 9.0 * u, 1.4 * u, ins(0xC8102E));
    }
    p.add(Shape::convex_polygon(
        vec![
            wc + Vec2::new(0.0, 9.0 * u),
            wc + Vec2::new(-6.0 * u, 5.0 * u),
            wc + Vec2::new(-6.0 * u, 13.0 * u),
        ],
        ins(0xC8102E),
        Stroke::NONE,
    ));
    p.add(Shape::convex_polygon(
        vec![
            wc + Vec2::new(0.0, 9.0 * u),
            wc + Vec2::new(6.0 * u, 5.0 * u),
            wc + Vec2::new(6.0 * u, 13.0 * u),
        ],
        ins(0xC8102E),
        Stroke::NONE,
    ));

    // armchair on the left
    p.rect_filled(rr(-290.0, 92.0, -220.0, 150.0), 8.0 * u, ins(0x7A2E2A));
    p.rect_filled(rr(-298.0, 116.0, -212.0, 156.0), 6.0 * u, ins(0x6A2522));
    p.rect_filled(rr(-276.0, 104.0, -234.0, 124.0), 4.0 * u, ins(0xE3D3B0));

    tree(p, q(100.0, 160.0), 118.0 * u, e, fire * 0.5, 500);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A place 7 hours behind UTC with sunrise at 7:20 and sunset at 16:40.
    fn place() -> Forecast {
        let days = ["19", "20", "23", "24", "25", "26", "27", "28"];
        let list = |t: &str| -> String {
            let v: Vec<String> = days.iter().map(|d| format!("\"2026-12-{d}{t}\"")).collect();
            format!("[{}]", v.join(","))
        };
        let json = format!(
            r#"{{"latitude":40,"longitude":-105,"timezone":"X","utc_offset_seconds":-25200,
            "current_units":{{}},"current":{{"time":"2026-12-19T12:00"}},"hourly":{{"time":[]}},
            "daily":{{"time":{},"sunrise":{},"sunset":{}}}}}"#,
            list(""),
            list("T07:20"),
            list("T16:40")
        );
        serde_json::from_str(&json).unwrap()
    }

    /// Unix time of a local clock time in December 2026 at that place.
    fn at(day: i64, h: i64, m: i64) -> f64 {
        let days = util::days_from_civil(2026, 12, day);
        (days * 86400 + h * 3600 + m * 60 + 25200) as f64
    }

    #[test]
    fn lights_follow_the_sun() {
        let f = place();
        for (h, m, on) in [
            (0, 0, true),
            (8, 19, true),
            (8, 21, false),
            (12, 0, false),
            (15, 39, false),
            (15, 41, true),
            (23, 59, true),
        ] {
            assert_eq!(lights_scheduled(&f, at(19, h, m)), on, "{h}:{m:02}");
        }
    }

    #[test]
    fn lights_stay_on_over_christmas() {
        let f = place();
        assert!(!lights_scheduled(&f, at(23, 12, 0)));
        for d in 24..=26 {
            for h in 0..24 {
                assert!(lights_scheduled(&f, at(d, h, 30)), "Dec {d} {h}:30");
            }
        }
        assert!(!lights_scheduled(&f, at(27, 12, 0)));
    }

    #[test]
    fn switch_holds_until_the_next_change() {
        let f = place();
        // On at noon: until the lights would come on anyway.
        let hold = flip_lights(&f, None, at(19, 12, 0));
        assert!(hold.unwrap().on);
        assert!(lights_now(&f, hold, at(19, 14, 0)));
        assert!(!lights_now(&f, hold, at(20, 12, 0)), "back to the schedule");
        // Using it again goes back to the schedule.
        assert_eq!(flip_lights(&f, hold, at(19, 13, 0)), None);
        // Off in the evening: dark all night, on again the next evening.
        let hold = flip_lights(&f, None, at(19, 20, 0));
        assert!(!lights_now(&f, hold, at(19, 23, 0)));
        assert!(!lights_now(&f, hold, at(20, 6, 0)));
        assert!(lights_now(&f, hold, at(20, 18, 0)));
        // Off on Christmas Eve: off until the morning of the 27th is over.
        let hold = flip_lights(&f, None, at(24, 12, 0));
        assert!(!lights_now(&f, hold, at(26, 20, 0)));
        assert!(!lights_now(&f, hold, at(27, 12, 0)));
        assert!(lights_now(&f, hold, at(27, 18, 0)));
    }

    #[test]
    fn hold_survives_the_config_file() {
        let h = LightsHold {
            on: false,
            until: 1_798_000_000.0,
        };
        assert_eq!(LightsHold::parse(&h.encode()), Some(h));
        assert_eq!(LightsHold::parse("maybe@5"), None);
    }

    #[test]
    fn inflatable_fills_and_sinks_slowly() {
        use std::time::Duration;
        let t0 = Instant::now();
        let sec = |s: f32| t0 + Duration::from_secs_f32(s);
        let mut i = Inflatable::default();
        i.step(false, false, t0);
        assert_eq!(i.level, Some(0.0), "starts in the right state");
        i.step(true, false, sec(INFLATE_SECS / 2.0));
        assert!((i.level.unwrap() - 0.5).abs() < 0.01);
        i.step(true, false, sec(INFLATE_SECS * 1.1));
        assert_eq!(i.level, Some(1.0));
        i.step(false, false, sec(INFLATE_SECS * 1.1 + DEFLATE_SECS / 2.0));
        assert!((i.level.unwrap() - 0.5).abs() < 0.01);
        i.step(false, true, sec(INFLATE_SECS * 1.1 + DEFLATE_SECS / 2.0));
        assert_eq!(i.level, Some(0.0), "no animation with reduced motion");
    }

    /// Low on the lawn when empty, standing when full.
    #[test]
    fn inflatable_stands_and_lies() {
        let ctx = eframe::egui::Context::default();
        let mut e = Env::new(None, 1.0);
        for day in [0.0, 1.0] {
            e.day = day;
            for k in 0..=10 {
                let out = ctx.run(Default::default(), |ctx| {
                    let p = ctx.debug_painter();
                    penguin(&p, Pos2::new(100.0, 100.0), 50.0, &e, k as f32 / 10.0, true);
                });
                let b = out
                    .shapes
                    .iter()
                    .map(|s| s.shape.visual_bounding_rect())
                    .fold(Rect::NOTHING, |a, r| a.union(r));
                assert!(b.is_finite());
                if k == 0 {
                    assert!(b.height() < 22.0, "flat when empty, not {}", b.height());
                } else if k == 10 {
                    assert!(b.height() > 45.0, "tall when full, not {}", b.height());
                }
            }
        }
    }
}
