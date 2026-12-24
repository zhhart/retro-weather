//! Forecasts from the US National Weather Service API (api.weather.gov), an
//! alternative to Open-Meteo for places in the United States and its
//! territories.
//!
//! The local forecast office's grid ("gridpoint data") and the nearest
//! station's observations are mapped into the same `Forecast` structure the
//! Open-Meteo client returns, so every view works with either source.
//!
//! What the service does not offer stays empty: there is no UV index, and the
//! forecast reaches about seven days.

use crate::api::{at, Brief, Client, Current, Daily, Forecast, Hourly, Num, Source};
use crate::location::{maybe_us, Location};
use crate::units::Units;
use crate::util::{civil_from_days, days_from_civil, now_unix};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

const API: &str = "https://api.weather.gov";
const HOUR: i64 = 3600;
const DAY: i64 = 86400;
/// Observations older than this are not shown as current conditions.
const OBS_MAX_AGE: i64 = 100 * 60;
/// Nearby stations tried when the closest one reports no temperature.
const STATIONS_TRIED: usize = 6;
/// Below this chance of precipitation an hour is shown by its sky cover, the
/// same limit the NWS uses between "slight chance" and "chance".
const POP_SHOWN: f64 = 25.0;

// ------------------------------------------------------------------- times

/// "2026-12-23T04:00:00+00:00", "...Z" or "...-07:00" to (unix time, offset).
fn parse_time(s: &str) -> Option<(i64, i64)> {
    let (y, m, d) = crate::util::parse_date(s)?;
    let n = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
    let (h, mi) = (n(11..13)?, n(14..16)?);
    let se = n(17..19).unwrap_or(0);
    let tail = s.get(19..).unwrap_or("");
    let off = match tail.find(['+', '-']) {
        Some(i) => {
            let t = &tail[i..];
            let v = t.get(1..3)?.parse::<i64>().ok()? * HOUR
                + t.get(4..6).and_then(|x| x.parse::<i64>().ok()).unwrap_or(0) * 60;
            if t.starts_with('-') {
                -v
            } else {
                v
            }
        }
        None => 0,
    };
    Some((
        days_from_civil(y, m, d) * DAY + h * HOUR + mi * 60 + se - off,
        off,
    ))
}

/// ISO 8601 duration such as "PT2H" or "P7DT13H" in seconds.
fn parse_duration(s: &str) -> Option<i64> {
    let mut rest = s.strip_prefix('P')?;
    let (mut total, mut time) = (0, false);
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix('T') {
            time = true;
            rest = r;
            continue;
        }
        let n = rest.find(|c: char| !c.is_ascii_digit())?;
        let v: i64 = rest[..n].parse().ok()?;
        total += v * match (&rest[n..n + 1], time) {
            ("W", false) => 7 * DAY,
            ("D", false) => DAY,
            ("H", true) => HOUR,
            ("M", true) => 60,
            ("S", true) => 1,
            _ => return None,
        };
        rest = &rest[n + 1..];
    }
    Some(total)
}

/// Local wall-clock rules for a place: its standard offset, and whether it
/// follows US daylight saving time.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Zone {
    std: i64,
    dst: bool,
}

impl Zone {
    /// `offset` is the UTC offset the API reported for the moment `at`.
    fn new(name: &str, at: i64, offset: i64) -> Zone {
        const FIXED: [&str; 8] = [
            "America/Phoenix",
            "America/Puerto_Rico",
            "America/St_Thomas",
            "Pacific/Honolulu",
            "Pacific/Guam",
            "Pacific/Saipan",
            "Pacific/Pago_Pago",
            "Pacific/Midway",
        ];
        let dst = !FIXED.contains(&name);
        let mut z = Zone { std: offset, dst };
        // `summer` needs a standard offset; trying the one an hour west tells
        // whether the reported offset already includes daylight saving time.
        let west = Zone {
            std: offset - HOUR,
            dst,
        };
        if dst && west.summer(at) {
            z = west;
        }
        z
    }

    /// US rule: second Sunday in March to first Sunday in November, 2 am.
    fn summer(&self, t: i64) -> bool {
        if !self.dst {
            return false;
        }
        let local = t + self.std;
        let (y, _, _) = civil_from_days(local.div_euclid(DAY));
        let sunday = |m: i64, nth: i64| {
            let first = days_from_civil(y, m, 1);
            let wd = (first + 4).rem_euclid(7); // 0 = Sunday
            first + (7 - wd) % 7 + 7 * (nth - 1)
        };
        // Both in local standard time: 2 am, and 2 am daylight time.
        let start = sunday(3, 2) * DAY + 2 * HOUR;
        let end = sunday(11, 1) * DAY + HOUR;
        (start..end).contains(&local)
    }

    fn offset(&self, t: i64) -> i64 {
        self.std + if self.summer(t) { HOUR } else { 0 }
    }

    /// Local calendar day (days since 1970-01-01) of a moment.
    fn day(&self, t: i64) -> i64 {
        (t + self.offset(t)).div_euclid(DAY)
    }

    /// Unix time of local midnight at the start of a day.
    fn midnight(&self, day: i64) -> i64 {
        let guess = day * DAY - self.std;
        day * DAY - self.offset(guess)
    }

    /// "YYYY-MM-DDTHH:MM" in local time, as Open-Meteo writes it.
    fn stamp(&self, t: i64) -> String {
        let l = t + self.offset(t);
        let s = l.rem_euclid(DAY);
        format!(
            "{}T{:02}:{:02}",
            date(l.div_euclid(DAY)),
            s / HOUR,
            s % HOUR / 60
        )
    }
}

fn date(day: i64) -> String {
    let (y, m, d) = civil_from_days(day);
    format!("{y:04}-{m:02}-{d:02}")
}

// --------------------------------------------------------------------- sun

enum Sun {
    /// Unix times of sunrise and sunset.
    Times(i64, i64),
    /// The sun stays above (true) or below (false) the horizon all day.
    Always(bool),
}

/// Sunrise and sunset for a local calendar day (standard sunrise equation,
/// good to about a minute at US latitudes).
fn sun(lat: f64, lon: f64, day: i64) -> Sun {
    let rad = |d: f64| d.to_radians();
    // Days since the J2000 epoch (2000-01-01 12:00 UTC) at local solar noon.
    let n = (day - days_from_civil(2000, 1, 1)) as f64 + 0.0008 - lon / 360.0;
    let m = (357.5291 + 0.98560028 * n).rem_euclid(360.0);
    let c = 1.9148 * rad(m).sin() + 0.02 * rad(2.0 * m).sin() + 0.0003 * rad(3.0 * m).sin();
    let l = (m + c + 180.0 + 102.9372).rem_euclid(360.0);
    let noon = n + 0.0053 * rad(m).sin() - 0.0069 * rad(2.0 * l).sin();
    let sin_d = rad(l).sin() * rad(23.4397).sin();
    let cos_d = sin_d.asin().cos();
    let cos_h = (rad(-0.833).sin() - rad(lat).sin() * sin_d) / (rad(lat).cos() * cos_d);
    if cos_h.abs() > 1.0 {
        return Sun::Always(cos_h < 0.0);
    }
    let h = cos_h.acos().to_degrees() / 360.0;
    let j2000 = (days_from_civil(2000, 1, 1) * DAY + 12 * HOUR) as f64;
    let unix = |d: f64| (j2000 + d * DAY as f64).round() as i64;
    Sun::Times(unix(noon - h), unix(noon + h))
}

fn daylight(lat: f64, lon: f64, day: i64, t: i64) -> bool {
    match sun(lat, lon, day) {
        Sun::Times(a, b) => (a..b).contains(&t),
        Sun::Always(up) => up,
    }
}

// ----------------------------------------------------------- weather codes

/// WMO code for a sky cover percentage.
fn sky_code(cover: f64) -> f64 {
    match cover {
        c if c < 13.0 => 0.0,
        c if c < 38.0 => 1.0,
        c if c < 70.0 => 2.0,
        _ => 3.0,
    }
}

/// WMO code for an NWS weather term, from either the forecast grid
/// ("snow_showers") or an observation ("snow" with the modifier "showers").
fn weather_code(term: &str, intensity: &str, modifier: &str) -> Option<f64> {
    let level = match intensity {
        "very_light" | "light" => 0,
        "heavy" => 2,
        _ => 1,
    };
    let showers = modifier == "showers" || term.ends_with("_showers");
    let freezing = modifier == "freezing" || term.starts_with("freezing_");
    let pick = |v: [i32; 3]| Some(v[level] as f64);
    match term {
        "thunderstorms" => pick([95, 95, 95]),
        "hail" => pick([96, 96, 99]),
        "rain" | "rain_showers" | "freezing_rain" | "drizzle" | "freezing_drizzle" => {
            let drizzle = term.ends_with("drizzle");
            match (drizzle, freezing, showers) {
                (true, true, _) => pick([56, 57, 57]),
                (true, false, _) => pick([51, 53, 55]),
                (false, true, _) => pick([66, 67, 67]),
                (false, false, true) => pick([80, 81, 82]),
                (false, false, false) => pick([61, 63, 65]),
            }
        }
        // WMO's forecast codes have no entry for sleet; freezing rain is the
        // closest in meaning for people on the road.
        "sleet" | "ice_pellets" => pick([66, 67, 67]),
        "snow" | "snow_showers" if showers => pick([85, 86, 86]),
        "snow" => pick([71, 73, 75]),
        "blowing_snow" => pick([71, 73, 75]),
        "snow_grains" | "snow_pellets" | "ice_crystals" => pick([77, 77, 77]),
        "freezing_fog" | "ice_fog" => pick([48, 48, 48]),
        "fog" if freezing => pick([48, 48, 48]),
        "fog" => pick([45, 45, 45]),
        _ => None,
    }
}

fn is_wet(code: f64) -> bool {
    code >= 51.0
}

/// How much a code matters when several apply to the same time.
fn rank(code: f64) -> i32 {
    match code as i32 {
        99 => 100,
        95 | 96 => 90,
        66 | 67 | 56 | 57 => 80,
        75 | 86 => 75,
        73 => 70,
        71 | 85 => 65,
        77 => 55,
        c if c >= 51 => c - 20,
        c => c / 10,
    }
}

// ------------------------------------------------------------- grid series

/// Value with its unit converted to degrees C, km/h, mm, hPa or metres.
fn quantity(v: &Value) -> Num {
    let x = v.get("value")?.as_f64()?;
    let unit = v.get("unitCode").and_then(Value::as_str).unwrap_or("");
    Some(convert(x, unit))
}

fn convert(x: f64, unit: &str) -> f64 {
    match unit.rsplit(':').next().unwrap_or("") {
        "degF" => (x - 32.0) / 1.8,
        "K" => x - 273.15,
        "m_s-1" => x * 3.6,
        "Pa" => x / 100.0,
        _ => x,
    }
}

/// Start and end (unix) of a "time/duration" interval.
fn interval(v: &Value) -> Option<(i64, i64)> {
    let (t, d) = v.get("validTime")?.as_str()?.split_once('/')?;
    let (start, _) = parse_time(t)?;
    Some((start, start + parse_duration(d)?))
}

struct Series(Vec<(i64, i64, f64)>);

impl Series {
    fn new(grid: &Value, name: &str) -> Series {
        let s = &grid[name];
        let unit = s["uom"].as_str().unwrap_or("");
        Series(
            s["values"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| {
                    let (a, b) = interval(v)?;
                    Some((a, b, convert(v["value"].as_f64()?, unit)))
                })
                .collect(),
        )
    }

    fn at(&self, t: i64) -> Num {
        self.0
            .iter()
            .find(|(a, b, _)| (*a..*b).contains(&t))
            .map(|v| v.2)
    }

    /// An amount for the hour starting at `t`, when the series gives totals
    /// for longer blocks (rain and snow come in blocks of up to six hours).
    fn share(&self, t: i64) -> Num {
        self.0
            .iter()
            .find(|(a, b, _)| (*a..*b).contains(&t))
            .map(|(a, b, v)| v * HOUR as f64 / (b - a).max(HOUR) as f64)
    }
}

/// Weather terms as (start, end, code).
fn weather_series(grid: &Value) -> Vec<(i64, i64, f64)> {
    let mut out = Vec::new();
    for v in grid["weather"]["values"].as_array().into_iter().flatten() {
        let Some((a, b)) = interval(v) else { continue };
        let code = v["value"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|w| {
                weather_code(
                    w["weather"].as_str()?,
                    w["intensity"].as_str().unwrap_or(""),
                    "",
                )
            })
            .max_by_key(|c| rank(*c));
        if let Some(c) = code {
            out.push((a, b, c));
        }
    }
    out
}

// ------------------------------------------------------------ observations

#[derive(Default, Debug, Clone, PartialEq)]
struct Obs {
    station: String,
    temp: Num,
    dew: Num,
    humidity: Num,
    feels: Num,
    wind: Num,
    gust: Num,
    wind_dir: Num,
    pressure: Num,
    visibility: Num,
    precip: Num,
    cover: Num,
    code: Num,
    /// (time, temperature) of every report, newest first.
    temps: Vec<(i64, f64)>,
}

/// Merge a station's recent reports: stations often send short reports with
/// fields missing, so each value comes from the newest report that has it.
fn read_obs(v: &Value, station: &str, now: i64) -> Obs {
    let mut o = Obs {
        station: station.to_string(),
        ..Default::default()
    };
    let mut newest_wx = false;
    for f in v["features"].as_array().into_iter().flatten() {
        let p = &f["properties"];
        let Some((t, _)) = p["timestamp"].as_str().and_then(parse_time) else {
            continue;
        };
        let q = |k: &str| quantity(&p[k]);
        let temp = q("temperature");
        if let Some(c) = temp {
            o.temps.push((t, c));
        }
        if now - t > OBS_MAX_AGE {
            continue;
        }
        if o.temp.is_none() && temp.is_some() {
            o.temp = temp;
            o.feels = q("windChill").or_else(|| q("heatIndex")).or(temp);
        }
        let set = |slot: &mut Num, v: Num| {
            if slot.is_none() {
                *slot = v;
            }
        };
        set(&mut o.dew, q("dewpoint"));
        set(&mut o.humidity, q("relativeHumidity"));
        if o.wind.is_none() {
            // Speed, gust and direction belong together.
            o.wind = q("windSpeed");
            if o.wind.is_some() {
                o.gust = q("windGust");
                o.wind_dir = q("windDirection");
            }
        }
        set(
            &mut o.pressure,
            q("seaLevelPressure").or_else(|| q("barometricPressure")),
        );
        set(&mut o.visibility, q("visibility"));
        set(&mut o.precip, q("precipitationLastHour"));
        let layers = p["cloudLayers"].as_array();
        let text = p["textDescription"].as_str().unwrap_or("");
        // Only a report that says something about the sky counts as weather.
        if !newest_wx && (layers.is_some_and(|l| !l.is_empty()) || !text.is_empty()) {
            newest_wx = true;
            o.cover = layers
                .into_iter()
                .flatten()
                .filter_map(|l| {
                    Some(match l["amount"].as_str()? {
                        "FEW" => 25.0,
                        "SCT" => 45.0,
                        "BKN" => 75.0,
                        "OVC" | "VV" => 100.0,
                        "SKC" | "CLR" => 0.0,
                        _ => return None,
                    })
                })
                .reduce(f64::max)
                .or((text == "Clear").then_some(0.0));
            let vis = q("visibility");
            o.code = p["presentWeather"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|w| {
                    let term = match w["weather"].as_str()? {
                        // Mist; fog only when it really cuts visibility.
                        "fog_mist" if vis.is_some_and(|v| v < 1000.0) => "fog",
                        t => t,
                    };
                    weather_code(
                        term,
                        w["intensity"].as_str().unwrap_or(""),
                        w["modifier"].as_str().unwrap_or(""),
                    )
                })
                .max_by_key(|c| rank(*c))
                .or(o.cover.map(sky_code));
        }
    }
    o
}

// ---------------------------------------------------------------- requests

#[derive(Clone, Debug)]
struct Point {
    grid: String,
    zone_name: String,
    zone: Zone,
    /// (id, name), nearest first.
    stations: Vec<(String, String)>,
}

/// Why the service could not be used for a place.
#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    /// Outside the area the NWS forecasts for.
    NotCovered,
    Failed(String),
}

fn get(client: &Client, url: &str) -> Result<Value, Error> {
    let text = client
        .get_text(url, &[], "application/geo+json")
        .map_err(|e| {
            if e.contains("HTTP 404") {
                Error::NotCovered
            } else {
                Error::Failed(e)
            }
        })?;
    serde_json::from_str(&text).map_err(|e| Error::Failed(format!("bad NWS response: {e}")))
}

/// The API answers coordinates with trailing zeros by a redirect.
fn coord(v: f64) -> String {
    let s = format!("{v:.4}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Which forecast grid cell and stations serve a point. This hardly ever
/// changes, so it is looked up once per run.
fn point(client: &Client, lat: f64, lon: f64) -> Result<Point, Error> {
    static CACHE: OnceLock<Mutex<HashMap<String, Point>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    let key = format!("{},{}", coord(lat), coord(lon));
    if let Some(p) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
        return Ok(p.clone());
    }
    let v = get(client, &format!("{API}/points/{key}"))?;
    let p = &v["properties"];
    // Links from the reply are only followed back to the API itself.
    let link = |k: &str| {
        p[k].as_str()
            .filter(|u| u.starts_with("https://api.weather.gov/"))
            .map(str::to_owned)
    };
    let grid = link("forecastGridData").ok_or(Error::NotCovered)?;
    let zone_name = p["timeZone"].as_str().unwrap_or("UTC").to_string();
    let (t, off) = p["astronomicalData"]["transit"]
        .as_str()
        .and_then(parse_time)
        .ok_or_else(|| Error::Failed("NWS reply has no local time".into()))?;
    let stations = link("observationStations")
        .and_then(|u| get(client, &u).ok())
        .map(|s| {
            s["features"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|f| {
                    let p = &f["properties"];
                    let id = p["stationIdentifier"].as_str()?;
                    id.chars().all(|c| c.is_ascii_alphanumeric()).then(|| {
                        let name = p["name"].as_str().unwrap_or(id);
                        (id.to_string(), name.to_string())
                    })
                })
                .take(STATIONS_TRIED)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let out = Point {
        zone: Zone::new(&zone_name, t, off),
        grid,
        zone_name,
        stations,
    };
    if !out.stations.is_empty() {
        cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key, out.clone());
    }
    Ok(out)
}

/// Nearest town to a US place, from the same service as its forecast.
pub fn place_name(client: &Client, loc: &Location) -> Option<(String, Option<String>)> {
    if !crate::location::maybe_us(loc) {
        return None;
    }
    let url = format!("{API}/points/{},{}", coord(loc.lat), coord(loc.lon));
    let v = get(client, &url).ok()?;
    let p = &v["properties"]["relativeLocation"]["properties"];
    let (city, st) = (p["city"].as_str()?, p["state"].as_str()?);
    let state = crate::util::us_state_name(st).unwrap_or(st);
    Some((format!("{city}, {state}, United States"), Some("US".into())))
}

/// Recent observations from the nearest station that reports a temperature.
fn observations(client: &Client, p: &Point, now: i64) -> Option<Obs> {
    p.stations.iter().find_map(|(id, name)| {
        let v = get(
            client,
            &format!("{API}/stations/{id}/observations?limit=24"),
        )
        .ok()?;
        let o = read_obs(&v, &format!("{name} ({id})"), now);
        o.temp.is_some().then_some(o)
    })
}

/// Temperatures a station has reported since `from`.
fn temps_since(client: &Client, p: &Point, from: i64) -> Vec<(i64, f64)> {
    let Some((id, _)) = p.stations.first() else {
        return Vec::new();
    };
    let utc = Zone { std: 0, dst: false };
    let url = format!(
        "{API}/stations/{id}/observations?start={}:00Z",
        utc.stamp(from)
    );
    get(client, &url)
        .map(|v| read_obs(&v, id, i64::MAX / 2).temps)
        .unwrap_or_default()
}

// ---------------------------------------------------------------- forecast

/// Forecast for a place in the United States or its territories.
pub fn forecast(
    client: &Client,
    lat: f64,
    lon: f64,
    units: Units,
    days: u32,
) -> Result<Forecast, Error> {
    let now = now_unix() as i64;
    let p = point(client, lat, lon)?;
    let (grid, mut obs) = std::thread::scope(|s| {
        let o = s.spawn(|| observations(client, &p, now));
        (get(client, &p.grid), o.join().ok().flatten())
    });
    let grid = grid?;
    let grid = &grid["properties"];
    // Late in the day the grid no longer holds today's high; take it from
    // what the station measured.
    let today = p.zone.day(now);
    let has_high = Series::new(grid, "maxTemperature")
        .0
        .iter()
        .any(|v| p.zone.day(v.0) == today);
    if !has_high {
        let t = temps_since(client, &p, p.zone.midnight(today));
        obs.get_or_insert_with(Obs::default).temps.extend(t);
    }
    build(grid, &p, obs, lat, lon, units, days, now)
}

#[allow(clippy::too_many_arguments)]
fn build(
    grid: &Value,
    p: &Point,
    obs: Option<Obs>,
    lat: f64,
    lon: f64,
    units: Units,
    days: u32,
    now: i64,
) -> Result<Forecast, Error> {
    let z = p.zone;
    let s = |n: &str| Series::new(grid, n);
    let temperature = s("temperature");
    let last = temperature.0.iter().map(|v| v.1).max().unwrap_or(0);
    if last <= now {
        return Err(Error::Failed(
            "the NWS forecast for this place is out of date".into(),
        ));
    }
    let (feels, rh, dew, sky) = (
        s("apparentTemperature"),
        s("relativeHumidity"),
        s("dewpoint"),
        s("skyCover"),
    );
    let (pop, qpf, snow) = (
        s("probabilityOfPrecipitation"),
        s("quantitativePrecipitation"),
        s("snowfallAmount"),
    );
    let (wind, gust, dir) = (s("windSpeed"), s("windGust"), s("windDirection"));
    let (tmax, tmin) = (s("maxTemperature"), s("minTemperature"));
    let wx = weather_series(grid);

    // Units: the grid is metric; Open-Meteo gives metric snowfall in cm.
    let temp = |v: Num| v.map(|c| units.from_celsius(c));
    let speed = |v: Num| v.map(|k| units.wind_from_kmh(k));
    let rain = |v: Num| v.map(|m| units.rain_from_mm(m));
    let snow_u = |v: Num| v.map(|m| units.snow_from_mm(m));

    let code_at = |t: i64| -> Num {
        let likely = pop.at(t).unwrap_or(0.0) >= POP_SHOWN;
        wx.iter()
            .find(|(a, b, c)| (*a..*b).contains(&t) && (likely || !is_wet(*c)))
            .map(|v| v.2)
            .or(sky.at(t).map(sky_code))
    };

    let today = z.day(now);
    let first = z.midnight(today);
    let mut h = Hourly::default();
    let mut slots: Vec<i64> = Vec::new();
    let end = z.midnight(today + days.clamp(1, 16) as i64).min(last);
    let mut t = first;
    while t < end {
        slots.push(t);
        let day = z.day(t);
        h.time.push(z.stamp(t));
        h.temperature_2m.push(temp(temperature.at(t)));
        h.apparent_temperature
            .push(temp(feels.at(t).or(temperature.at(t))));
        h.relative_humidity_2m.push(rh.at(t));
        h.precipitation_probability.push(pop.at(t));
        h.precipitation.push(rain(qpf.share(t)));
        h.snowfall.push(snow_u(snow.share(t)));
        h.weather_code.push(code_at(t));
        h.wind_speed_10m.push(speed(wind.at(t)));
        h.wind_direction_10m.push(dir.at(t));
        h.wind_gusts_10m.push(speed(gust.at(t)));
        h.uv_index.push(None);
        h.is_day
            .push(Some(daylight(lat, lon, day, t) as i32 as f64));
        t += HOUR;
    }

    let mut d = Daily::default();
    for day in today..=z.day(end - 1) {
        let idx: Vec<usize> = (0..slots.len())
            .filter(|i| z.day(slots[*i]) == day)
            .collect();
        // The last day is usually cut short; half a day has no useful high.
        if day != today && idx.len() < 18 {
            break;
        }
        let vals = |v: &[Num]| -> Vec<f64> { idx.iter().filter_map(|i| at(v, *i)).collect() };
        let max = |v: Vec<f64>| v.into_iter().reduce(f64::max);
        let min = |v: Vec<f64>| v.into_iter().reduce(f64::min);
        let sum = |v: Vec<f64>| (!v.is_empty()).then(|| v.iter().sum::<f64>());

        // Highs run from morning to evening and lows overnight, so a high
        // belongs to the day it starts on and a low to the day it ends on.
        let mut hi = vals(&h.temperature_2m);
        let mut lo = hi.clone();
        hi.extend(
            tmax.0
                .iter()
                .filter(|v| z.day(v.0) == day)
                .filter_map(|v| temp(Some(v.2))),
        );
        lo.extend(
            tmin.0
                .iter()
                .filter(|v| z.day(v.1) == day)
                .filter_map(|v| temp(Some(v.2))),
        );
        if day == today {
            if let Some(o) = &obs {
                let seen = o.temps.iter().filter(|(t, _)| z.day(*t) == today);
                for v in seen.filter_map(|(_, c)| temp(Some(*c))) {
                    hi.push(v);
                    lo.push(v);
                }
            }
        }

        // The day's icon: the most significant wet weather, fog that lasts,
        // or else the average sky while the sun is up.
        let codes = vals(&h.weather_code);
        let wet = codes
            .iter()
            .copied()
            .filter(|c| is_wet(*c))
            .max_by_key(|c| rank(*c));
        let fog = codes.iter().filter(|c| **c == 45.0 || **c == 48.0);
        let cover: Vec<f64> = {
            let lit = |i: &&usize| at(&h.is_day, **i) == Some(1.0);
            let v: Vec<f64> = idx
                .iter()
                .filter(lit)
                .filter_map(|i| sky.at(slots[*i]))
                .collect();
            if v.is_empty() {
                idx.iter().filter_map(|i| sky.at(slots[*i])).collect()
            } else {
                v
            }
        };
        let code = wet.or((fog.count() >= 6).then_some(45.0)).or_else(|| {
            let n = cover.len() as f64;
            (n > 0.0).then(|| sky_code(cover.iter().sum::<f64>() / n))
        });

        // Dominant wind direction: average of the hourly wind vectors.
        let (mut u, mut v) = (0.0, 0.0);
        for i in &idx {
            if let (Some(a), Some(sp)) = (at(&h.wind_direction_10m, *i), at(&h.wind_speed_10m, *i))
            {
                u += a.to_radians().sin() * sp;
                v += a.to_radians().cos() * sp;
            }
        }
        let main_dir = (u != 0.0 || v != 0.0).then(|| u.atan2(v).to_degrees().rem_euclid(360.0));

        let (rise, set, light) = match sun(lat, lon, day) {
            Sun::Times(a, b) => (Some(z.stamp(a)), Some(z.stamp(b)), (b - a) as f64),
            Sun::Always(up) => (None, None, if up { DAY as f64 } else { 0.0 }),
        };
        d.time.push(date(day));
        d.weather_code.push(code);
        d.temperature_2m_max.push(max(hi));
        d.temperature_2m_min.push(min(lo));
        d.apparent_temperature_max
            .push(max(vals(&h.apparent_temperature)));
        d.apparent_temperature_min
            .push(min(vals(&h.apparent_temperature)));
        d.sunrise.push(rise);
        d.sunset.push(set);
        d.daylight_duration.push(Some(light));
        d.uv_index_max.push(None);
        d.precipitation_sum.push(sum(vals(&h.precipitation)));
        d.snowfall_sum.push(sum(vals(&h.snowfall)));
        // Amounts come in blocks of several hours, so the number of wet
        // hours is not known.
        d.precipitation_hours.push(None);
        d.precipitation_probability_max
            .push(max(vals(&h.precipitation_probability)));
        d.wind_speed_10m_max.push(max(vals(&h.wind_speed_10m)));
        d.wind_gusts_10m_max.push(max(vals(&h.wind_gusts_10m)));
        d.wind_direction_10m_dominant.push(main_dir);
    }

    // Current conditions: what the station measured, and the forecast for
    // this hour for anything it did not report.
    let station = obs
        .as_ref()
        .filter(|o| o.temp.is_some())
        .map(|o| o.station.clone());
    let o = obs.unwrap_or_default();
    let measured = o.temp.is_some();
    let current = Current {
        time: z.stamp(now),
        temperature_2m: temp(o.temp.or(temperature.at(now))),
        relative_humidity_2m: o.humidity.or(rh.at(now)).map(f64::round),
        apparent_temperature: temp(o.feels.or(feels.at(now)).or(temperature.at(now))),
        dew_point_2m: temp(o.dew.or(dew.at(now))),
        is_day: Some(daylight(lat, lon, today, now) as i32 as f64),
        precipitation: rain(o.precip),
        weather_code: o.code.or(code_at(now)),
        cloud_cover: o.cover.or(sky.at(now)),
        pressure_msl: o.pressure,
        wind_speed_10m: speed(o.wind.or(wind.at(now))),
        wind_direction_10m: if o.wind.is_some() {
            o.wind_dir
        } else {
            dir.at(now)
        },
        // A station that reports wind without gusts measured none.
        wind_gusts_10m: if measured && o.wind.is_some() {
            speed(o.gust)
        } else {
            speed(gust.at(now))
        },
        visibility: o.visibility,
        ..Default::default()
    };
    Ok(Forecast {
        latitude: lat,
        longitude: lon,
        elevation: quantity(&grid["elevation"]),
        timezone: p.zone_name.clone(),
        timezone_abbreviation: None,
        utc_offset_seconds: z.offset(now),
        current_units: HashMap::from([("visibility".to_string(), "m".to_string())]),
        current,
        hourly: h,
        daily: d,
        source: Source::Nws,
        station,
        note: None,
    })
}

/// Current temperature and sky for a map marker.
pub fn brief(client: &Client, lat: f64, lon: f64, units: Units) -> Option<Brief> {
    let now = now_unix() as i64;
    let p = point(client, lat, lon).ok()?;
    let o = observations(client, &p, now)?;
    Some(Brief {
        temp: o.temp.map(|c| units.from_celsius(c)),
        code: o.code,
        is_day: daylight(lat, lon, p.zone.day(now), now),
    })
}

/// Forecast from the chosen source, with the raw JSON for scripts. The NWS is
/// only asked about US places; if it cannot answer, Open-Meteo stands in and
/// `Forecast::note` says so.
pub fn forecast_from(
    source: Source,
    client: &Client,
    loc: &Location,
    units: Units,
    days: u32,
) -> Result<(Forecast, String), String> {
    let open_meteo = || client.forecast(loc.lat, loc.lon, units, days);
    if source != Source::Nws || !maybe_us(loc) {
        return open_meteo();
    }
    match forecast(client, loc.lat, loc.lon, units, days) {
        Ok(f) => {
            let json = serde_json::to_string(&f).map_err(|e| e.to_string())?;
            Ok((f, json))
        }
        Err(Error::NotCovered) => open_meteo(),
        Err(Error::Failed(e)) => {
            let (mut f, json) =
                open_meteo().map_err(|o| format!("{e}\nOpen-Meteo did not answer either: {o}"))?;
            f.note = Some(format!(
                "The National Weather Service did not answer ({e}), so this forecast is from Open-Meteo."
            ));
            Ok((f, json))
        }
    }
}

/// Current conditions for map markers, each from the chosen source.
pub fn briefs(
    source: Source,
    client: &Client,
    places: &[Location],
    units: Units,
) -> Vec<Option<Brief>> {
    let mut out: Vec<Option<Brief>> = vec![None; places.len()];
    if source == Source::Nws {
        let us: Vec<usize> = (0..places.len())
            .filter(|i| maybe_us(&places[*i]))
            .collect();
        // A few at a time, to go easy on the service.
        for group in us.chunks(4) {
            let got: Vec<Option<Brief>> = std::thread::scope(|s| {
                let jobs: Vec<_> = group
                    .iter()
                    .map(|i| {
                        let l = &places[*i];
                        s.spawn(move || brief(client, l.lat, l.lon, units))
                    })
                    .collect();
                jobs.into_iter().map(|j| j.join().ok().flatten()).collect()
            });
            for (i, b) in group.iter().zip(got) {
                out[*i] = b;
            }
        }
    }
    let rest: Vec<usize> = (0..places.len()).filter(|i| out[*i].is_none()).collect();
    let pts: Vec<(f64, f64)> = rest
        .iter()
        .map(|i| (places[*i].lat, places[*i].lon))
        .collect();
    if let Ok(b) = client.current_brief(&pts, units) {
        for (i, b) in rest.into_iter().zip(b) {
            out[i] = Some(b);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: &str = "2026-12-23T16:30:00Z";

    fn denver() -> Point {
        Point {
            grid: String::new(),
            zone_name: "America/Denver".into(),
            zone: Zone {
                std: -7 * HOUR,
                dst: true,
            },
            stations: Vec::new(),
        }
    }

    fn t(s: &str) -> i64 {
        parse_time(s).unwrap().0
    }

    #[test]
    fn times_and_durations() {
        assert_eq!(
            t("2026-12-23T07:00:00-07:00"),
            t("2026-12-23T14:00:00+00:00")
        );
        assert_eq!(parse_time("2026-12-22T17:59:24+10:00").unwrap().1, 36000);
        assert_eq!(parse_duration("PT2H"), Some(7200));
        assert_eq!(parse_duration("P7DT13H"), Some(7 * DAY + 13 * HOUR));
        assert_eq!(parse_duration("P1W"), Some(7 * DAY));
        assert_eq!(parse_duration("2H"), None);
        assert_eq!(parse_duration("PT5X"), None);
    }

    #[test]
    fn daylight_saving_changes_inside_a_forecast() {
        // Offset learned in winter, and the same zone learned in summer.
        let w = Zone::new("America/Denver", t("2026-12-22T19:00:00Z"), -7 * HOUR);
        let s = Zone::new("America/Denver", t("2026-07-01T19:00:00Z"), -6 * HOUR);
        assert_eq!(w, s);
        // 2026: starts 8 March, ends 1 November, at 2 am local time.
        assert_eq!(w.stamp(t("2026-03-08T08:59:00Z")), "2026-03-08T01:59");
        assert_eq!(w.stamp(t("2026-03-08T09:00:00Z")), "2026-03-08T03:00");
        assert_eq!(w.stamp(t("2026-11-01T07:59:00Z")), "2026-11-01T01:59");
        assert_eq!(w.stamp(t("2026-11-01T08:00:00Z")), "2026-11-01T01:00");
        for day in [w.day(t("2026-03-08T18:00:00Z")), w.day(t(NOW))] {
            assert!(w.stamp(w.midnight(day)).ends_with("T00:00"));
        }
        let hi = Zone::new("Pacific/Honolulu", t("2026-07-01T19:00:00Z"), -10 * HOUR);
        assert_eq!(hi.offset(t("2026-07-01T19:00:00Z")), -10 * HOUR);
    }

    #[test]
    fn sunrise_matches_the_service() {
        // Values from the NWS points endpoint (which uses local dates).
        for (lat, lon, rise, set) in [
            (
                42.36,
                -71.06,
                "2026-12-23T07:11:00-05:00",
                "2026-12-23T16:15:47-05:00",
            ),
            (
                61.2,
                -149.9,
                "2026-12-22T10:14:19-09:00",
                "2026-12-22T15:42:24-09:00",
            ),
            (
                13.45,
                144.75,
                "2026-12-22T06:39:19+10:00",
                "2026-12-22T17:59:24+10:00",
            ),
        ] {
            let (y, m, d) = crate::util::parse_date(rise).unwrap();
            let Sun::Times(a, b) = sun(lat, lon, days_from_civil(y, m, d)) else {
                panic!("no sunrise")
            };
            assert!((a - t(rise)).abs() < 240, "sunrise {} s off", a - t(rise));
            assert!((b - t(set)).abs() < 240, "sunset {} s off", b - t(set));
        }
        // Utqiagvik, Alaska: polar night and midnight sun.
        let dec = days_from_civil(2026, 12, 23);
        assert!(matches!(sun(71.29, -156.79, dec), Sun::Always(false)));
        assert!(matches!(sun(71.29, -156.79, dec + 180), Sun::Always(true)));
    }

    #[test]
    fn weather_terms_become_wmo_codes() {
        assert_eq!(weather_code("snow_showers", "light", ""), Some(85.0));
        assert_eq!(weather_code("snow", "heavy", "showers"), Some(86.0));
        assert_eq!(weather_code("rain", "moderate", ""), Some(63.0));
        assert_eq!(weather_code("rain", "light", "freezing"), Some(66.0));
        assert_eq!(weather_code("rain_showers", "", ""), Some(81.0));
        assert_eq!(weather_code("thunderstorms", "", ""), Some(95.0));
        assert_eq!(weather_code("freezing_fog", "", ""), Some(48.0));
        assert_eq!(weather_code("fog_mist", "", ""), None);
        assert_eq!(weather_code("haze", "", ""), None);
    }

    fn grid() -> Value {
        serde_json::json!({
            "elevation": {"unitCode": "wmoUnit:m", "value": 1600.0},
            "temperature": {"uom": "wmoUnit:degC", "values": [
                {"validTime": "2026-12-23T10:00:00+00:00/PT8H", "value": -5.0},
                {"validTime": "2026-12-23T18:00:00+00:00/PT13H", "value": 0.0},
                {"validTime": "2026-12-24T07:00:00+00:00/PT24H", "value": 5.0},
                {"validTime": "2026-12-25T07:00:00+00:00/PT6H", "value": 1.0}]},
            "maxTemperature": {"uom": "wmoUnit:degC", "values": [
                {"validTime": "2026-12-23T14:00:00+00:00/PT13H", "value": 2.0}]},
            "minTemperature": {"uom": "wmoUnit:degC", "values": [
                {"validTime": "2026-12-24T02:00:00+00:00/PT14H", "value": -10.0}]},
            "skyCover": {"uom": "wmoUnit:percent", "values": [
                {"validTime": "2026-12-23T10:00:00+00:00/P3D", "value": 50}]},
            "windSpeed": {"uom": "wmoUnit:km_h-1", "values": [
                {"validTime": "2026-12-23T10:00:00+00:00/P3D", "value": 16.09344}]},
            "windDirection": {"uom": "wmoUnit:degree_(angle)", "values": [
                {"validTime": "2026-12-23T10:00:00+00:00/P3D", "value": 350}]},
            "probabilityOfPrecipitation": {"uom": "wmoUnit:percent", "values": [
                {"validTime": "2026-12-23T10:00:00+00:00/PT21H", "value": 20},
                {"validTime": "2026-12-24T07:00:00+00:00/PT24H", "value": 70}]},
            "quantitativePrecipitation": {"uom": "wmoUnit:mm", "values": [
                {"validTime": "2026-12-24T12:00:00+00:00/PT6H", "value": 25.4}]},
            "snowfallAmount": {"uom": "wmoUnit:mm", "values": [
                {"validTime": "2026-12-24T12:00:00+00:00/PT6H", "value": 254}]},
            "weather": {"values": [
                {"validTime": "2026-12-23T10:00:00+00:00/P2D", "value": [
                    {"coverage": "chance", "weather": "snow", "intensity": "light"}]}]}
        })
    }

    #[test]
    fn grid_becomes_a_forecast() {
        let f = build(
            &grid(),
            &denver(),
            None,
            39.74,
            -104.98,
            Units::IMPERIAL,
            7,
            t(NOW),
        )
        .unwrap();
        assert_eq!(f.current.time, "2026-12-23T09:30");
        assert_eq!(f.current.temperature_2m, Some(23.0));
        assert_eq!(f.current.is_day, Some(1.0));
        assert_eq!(f.utc_offset_seconds, -7 * HOUR);
        // Local midnight first; hours before the grid starts are empty.
        assert_eq!(f.hourly.time[0], "2026-12-23T00:00");
        assert_eq!(f.hourly.temperature_2m[0], None);
        assert_eq!(f.hourly.time[f.hourly_start()], "2026-12-23T09:00");
        // The 25th has six hours of data, too few for a daily entry.
        assert_eq!(f.daily.time, ["2026-12-23", "2026-12-24"]);
        let d = &f.daily;
        assert!((d.temperature_2m_max[0].unwrap() - 35.6).abs() < 1e-9);
        // The overnight low belongs to the morning it ends on.
        assert_eq!(d.temperature_2m_min[0], Some(23.0));
        assert_eq!(d.temperature_2m_min[1], Some(14.0));
        // A 20% chance shows the sky, 70% shows the snow.
        assert_eq!(d.weather_code[0], Some(2.0));
        assert_eq!(d.weather_code[1], Some(71.0));
        // Six-hour totals are spread out, and add up to the same amount.
        assert!((d.precipitation_sum[1].unwrap() - 1.0).abs() < 1e-9);
        assert!((d.snowfall_sum[1].unwrap() - 10.0).abs() < 1e-9);
        assert!((d.wind_speed_10m_max[0].unwrap() - 10.0).abs() < 1e-9);
        assert!((d.wind_direction_10m_dominant[0].unwrap() - 350.0).abs() < 1e-6);
        // Metric snowfall is in centimetres, as from Open-Meteo.
        let m = build(
            &grid(),
            &denver(),
            None,
            39.74,
            -104.98,
            Units::METRIC,
            7,
            t(NOW),
        )
        .unwrap();
        assert!((m.daily.snowfall_sum[1].unwrap() - 25.4).abs() < 1e-9);
        // An expired grid is an error, not an empty forecast.
        let late = t("2027-01-05T00:00:00Z");
        assert!(build(
            &grid(),
            &denver(),
            None,
            39.74,
            -104.98,
            Units::IMPERIAL,
            7,
            late
        )
        .is_err());
    }

    #[test]
    fn observations_fill_in_from_earlier_reports() {
        let q = |v: Value, u: &str| serde_json::json!({"value": v, "unitCode": u});
        let v = serde_json::json!({"features": [
            {"properties": {"timestamp": "2026-12-23T16:20:00+00:00",
                "temperature": q(Value::Null, "wmoUnit:degC"),
                "textDescription": "Light Snow",
                "cloudLayers": [{"amount": "FEW"}, {"amount": "OVC"}],
                "presentWeather": [{"weather": "snow", "intensity": "light", "modifier": null}],
                "visibility": q(1609.into(), "wmoUnit:m")}},
            {"properties": {"timestamp": "2026-12-23T15:53:00+00:00",
                "temperature": q((-2).into(), "wmoUnit:degC"),
                "windChill": q((-7).into(), "wmoUnit:degC"),
                "windSpeed": q(20.into(), "wmoUnit:km_h-1"),
                "windDirection": q(90.into(), "wmoUnit:degree_(angle)"),
                "seaLevelPressure": q(101300.into(), "wmoUnit:Pa"),
                "textDescription": "Clear", "cloudLayers": []}},
            {"properties": {"timestamp": "2026-12-23T09:53:00+00:00",
                "temperature": q((-12).into(), "wmoUnit:degC")}}
        ]});
        let o = read_obs(&v, "Test (KTST)", t(NOW));
        assert_eq!((o.temp, o.feels), (Some(-2.0), Some(-7.0)));
        assert_eq!((o.code, o.cover), (Some(71.0), Some(100.0)));
        assert_eq!((o.pressure, o.visibility), (Some(1013.0), Some(1609.0)));
        assert_eq!(o.temps.len(), 2);
        let f = build(
            &grid(),
            &denver(),
            Some(o),
            39.7,
            -105.0,
            Units::METRIC,
            7,
            t(NOW),
        )
        .unwrap();
        assert_eq!(f.station.as_deref(), Some("Test (KTST)"));
        assert_eq!(f.current.temperature_2m, Some(-2.0));
        assert_eq!(f.current.wind_gusts_10m, None);
        // The colder early morning counts towards today's low.
        assert_eq!(f.daily.temperature_2m_min[0], Some(-12.0));
        // Nothing recent: the values are not passed off as current.
        let old = read_obs(&v, "x", t("2026-12-23T20:00:00Z"));
        assert_eq!(old.temp, None);
    }
}
