//! HTTP clients for the open data sources used by the app.
//!
//! * Open-Meteo forecast API  - blends national weather service models
//!   (NOAA GFS/HRRR, ECMWF IFS, DWD ICON, Meteo-France, JMA, GEM, ...) and
//!   picks the best model for the location ("best_match").
//! * Open-Meteo geocoding API - GeoNames based place and postal code search.
//! * Open-Meteo air quality   - CAMS (Copernicus Atmosphere Monitoring Service).
//! * NOAA / National Weather Service alerts API (US locations). Forecasts from
//!   the same service are in the `nws` module.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Duration;

const USER_AGENT: &str = concat!(
    "weather-cli/",
    env!("CARGO_PKG_VERSION"),
    " (open-source terminal weather app)"
);

pub type Num = Option<f64>;

/// API endpoint, overridable with an environment variable (for example to use
/// a self-hosted Open-Meteo server, which the project publishes as open source).
fn endpoint(var: &str, default: &str) -> String {
    std::env::var(var)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| default.to_string())
}

#[derive(Clone)]
pub struct Client {
    /// Uses the HTTPS proxy from the environment, if any.
    agent: ureq::Agent,
    /// Direct connections: plain HTTP and hosts listed in NO_PROXY.
    direct: ureq::Agent,
    no_proxy: Vec<String>,
}

impl Client {
    pub fn new() -> Self {
        let builder = || {
            ureq::AgentBuilder::new()
                .timeout_connect(Duration::from_secs(10))
                .timeout(Duration::from_secs(20))
                // Map tiles are fetched by a few threads per host; let each
                // keep its connection instead of reconnecting every time.
                .max_idle_connections_per_host(4)
                .user_agent(USER_AGENT)
        };
        let no_proxy = std::env::var("NO_PROXY")
            .or_else(|_| std::env::var("no_proxy"))
            .unwrap_or_default()
            .split(',')
            .map(|h| h.trim().trim_start_matches('.').to_ascii_lowercase())
            .filter(|h| !h.is_empty())
            .collect();
        Client {
            agent: builder().try_proxy_from_env(true).build(),
            direct: builder().build(),
            no_proxy,
        }
    }

    /// ureq applies a proxy to every request; honour NO_PROXY and keep plain
    /// HTTP (e.g. a local self-hosted server) off the HTTPS proxy.
    fn agent_for(&self, url: &str) -> &ureq::Agent {
        let host = url
            .split("://")
            .nth(1)
            .unwrap_or("")
            .split(['/', ':', '?'])
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        let local = matches!(host.as_str(), "localhost" | "127.0.0.1" | "::1");
        let bypass = url.starts_with("http://")
            || local
            || self
                .no_proxy
                .iter()
                .any(|n| n == "*" || host == *n || host.ends_with(&format!(".{n}")));
        if bypass {
            &self.direct
        } else {
            &self.agent
        }
    }

    pub(crate) fn get_text(
        &self,
        url: &str,
        query: &[(&str, String)],
        accept: &str,
    ) -> Result<String, String> {
        // Retry transient transport failures (DNS hiccups, resets) and 5xx/429.
        let mut attempt = 0;
        loop {
            attempt += 1;
            let mut req = self.agent_for(url).get(url).set("Accept", accept);
            for (k, v) in query {
                req = req.query(k, v);
            }
            let retryable = match req.call() {
                Ok(resp) => {
                    return resp
                        .into_string()
                        .map_err(|e| format!("failed reading response from {url}: {e}"))
                }
                Err(ureq::Error::Status(code, resp)) => {
                    let body = resp.into_string().unwrap_or_default();
                    let reason = serde_json::from_str::<serde_json::Value>(&body)
                        .ok()
                        .and_then(|v| {
                            v.get("reason")
                                .or_else(|| v.get("detail"))
                                .and_then(|r| r.as_str().map(str::to_owned))
                        })
                        .unwrap_or(body);
                    let msg = format!("{url} returned HTTP {code}: {}", reason.trim());
                    if code != 429 && code < 500 {
                        return Err(msg);
                    }
                    msg
                }
                Err(e) => format!("network error contacting {url}: {e}"),
            };
            if attempt >= 3 {
                return Err(retryable);
            }
            std::thread::sleep(Duration::from_millis(400 * attempt));
        }
    }

    /// Download a binary resource (map tiles), refusing bodies over `cap` bytes.
    pub fn get_bytes(&self, url: &str, cap: u64, timeout: Duration) -> Result<Vec<u8>, String> {
        use std::io::Read;
        let req = self.agent_for(url).get(url).timeout(timeout);
        let resp = req.call().map_err(|e| match e {
            ureq::Error::Status(code, _) => format!("HTTP {code}"),
            e => e.to_string(),
        })?;
        let mut buf = Vec::with_capacity(32 * 1024);
        resp.into_reader()
            .take(cap + 1)
            .read_to_end(&mut buf)
            .map_err(|e| e.to_string())?;
        if buf.len() as u64 > cap {
            return Err("response too large".into());
        }
        Ok(buf)
    }

    /// Current conditions for several points in one request.
    pub fn current_brief(&self, pts: &[(f64, f64)], imperial: bool) -> Result<Vec<Brief>, String> {
        if pts.is_empty() {
            return Ok(Vec::new());
        }
        let join = |f: fn(&(f64, f64)) -> f64| {
            pts.iter()
                .map(|p| format!("{:.4}", f(p)))
                .collect::<Vec<_>>()
                .join(",")
        };
        let mut q = vec![
            ("latitude", join(|p| p.0)),
            ("longitude", join(|p| p.1)),
            ("current", "temperature_2m,weather_code,is_day".to_string()),
            ("timezone", "auto".to_string()),
        ];
        if imperial {
            q.push(("temperature_unit", "fahrenheit".into()));
        }
        let text = self.get_text(
            &endpoint(
                "WEATHER_FORECAST_URL",
                "https://api.open-meteo.com/v1/forecast",
            ),
            &q,
            "application/json",
        )?;
        // One location returns an object, several return an array.
        let v: serde_json::Value =
            serde_json::from_str(&text).map_err(|e| format!("bad response: {e}"))?;
        let items = match v {
            serde_json::Value::Array(a) => a,
            other => vec![other],
        };
        Ok(items
            .iter()
            .map(|it| {
                let c = &it["current"];
                Brief {
                    temp: c["temperature_2m"].as_f64(),
                    code: c["weather_code"].as_f64(),
                    is_day: c["is_day"].as_f64().map(|d| d > 0.5).unwrap_or(true),
                }
            })
            .collect())
    }

    /// Place name for coordinates, from OpenStreetMap's Nominatim. The caller
    /// rounds them; the service only needs to know the town.
    pub fn place_name(&self, lat: f64, lon: f64) -> Result<(String, Option<String>), String> {
        let q = [
            ("format", "jsonv2".to_string()),
            ("lat", format!("{lat:.2}")),
            ("lon", format!("{lon:.2}")),
            ("zoom", "13".into()),
            ("layer", "address".into()),
            ("accept-language", "en".into()),
        ];
        let text = self.get_text(
            &endpoint(
                "WEATHER_REVERSE_URL",
                "https://nominatim.openstreetmap.org/reverse",
            ),
            &q,
            "application/json",
        )?;
        parse_place_name(&text).ok_or_else(|| "no place name here".into())
    }

    /// Rough position from the internet address, by GeoJS (open source).
    pub fn locate_by_address(&self) -> Result<AddressEstimate, String> {
        let text = self.get_text(
            &endpoint("WEATHER_ADDRESS_URL", "https://get.geojs.io/v1/ip/geo.json"),
            &[],
            "application/json",
        )?;
        parse_address_estimate(&text).ok_or_else(|| "no position for this address".into())
    }

    pub fn geocode(&self, name: &str, count: u32) -> Result<Vec<Place>, String> {
        let q = [
            ("name", name.to_string()),
            ("count", count.to_string()),
            ("language", "en".into()),
            ("format", "json".into()),
        ];
        let text = self.get_text(
            &endpoint(
                "WEATHER_GEOCODE_URL",
                "https://geocoding-api.open-meteo.com/v1/search",
            ),
            &q,
            "application/json",
        )?;
        let r: GeoResponse =
            serde_json::from_str(&text).map_err(|e| format!("bad geocoding response: {e}"))?;
        Ok(r.results.unwrap_or_default())
    }

    /// Returns the parsed forecast and the raw JSON text.
    pub fn forecast(
        &self,
        lat: f64,
        lon: f64,
        imperial: bool,
        days: u32,
    ) -> Result<(Forecast, String), String> {
        let mut q = vec![
            ("latitude", format!("{lat:.4}")),
            ("longitude", format!("{lon:.4}")),
            ("timezone", "auto".into()),
            ("forecast_days", days.clamp(1, 16).to_string()),
            (
                "current",
                "temperature_2m,relative_humidity_2m,apparent_temperature,dew_point_2m,is_day,\
                 precipitation,rain,showers,snowfall,weather_code,cloud_cover,pressure_msl,\
                 wind_speed_10m,wind_direction_10m,wind_gusts_10m,visibility,uv_index"
                    .into(),
            ),
            (
                "hourly",
                "temperature_2m,apparent_temperature,relative_humidity_2m,precipitation_probability,\
                 precipitation,snowfall,weather_code,wind_speed_10m,wind_direction_10m,\
                 wind_gusts_10m,uv_index,is_day"
                    .into(),
            ),
            (
                "daily",
                "weather_code,temperature_2m_max,temperature_2m_min,apparent_temperature_max,\
                 apparent_temperature_min,sunrise,sunset,daylight_duration,uv_index_max,\
                 precipitation_sum,snowfall_sum,precipitation_hours,precipitation_probability_max,\
                 wind_speed_10m_max,wind_gusts_10m_max,wind_direction_10m_dominant"
                    .into(),
            ),
        ];
        if imperial {
            q.push(("temperature_unit", "fahrenheit".into()));
            q.push(("wind_speed_unit", "mph".into()));
            q.push(("precipitation_unit", "inch".into()));
        } else {
            q.push(("wind_speed_unit", "kmh".into()));
        }
        let text = self.get_text(
            &endpoint(
                "WEATHER_FORECAST_URL",
                "https://api.open-meteo.com/v1/forecast",
            ),
            &q,
            "application/json",
        )?;
        let mut f: Forecast =
            serde_json::from_str(&text).map_err(|e| format!("bad forecast response: {e}"))?;
        // With imperial units visibility arrives in feet; the app works in
        // metres and converts for display.
        if f.current_units.get("visibility").map(String::as_str) == Some("ft") {
            f.current.visibility = f.current.visibility.map(|v| v * 0.3048);
            f.current_units.insert("visibility".into(), "m".into());
        }
        Ok((f, text))
    }

    pub fn air_quality(&self, lat: f64, lon: f64) -> Result<(AirQuality, String), String> {
        let q = [
            ("latitude", format!("{lat:.4}")),
            ("longitude", format!("{lon:.4}")),
            ("timezone", "auto".into()),
            ("forecast_days", "2".into()),
            (
                "current",
                "us_aqi,european_aqi,pm2_5,pm10,ozone,nitrogen_dioxide,sulphur_dioxide,\
                 carbon_monoxide,alder_pollen,birch_pollen,grass_pollen,mugwort_pollen,\
                 olive_pollen,ragweed_pollen"
                    .into(),
            ),
            ("hourly", "us_aqi,european_aqi".into()),
        ];
        let text = self.get_text(
            &endpoint(
                "WEATHER_AIR_URL",
                "https://air-quality-api.open-meteo.com/v1/air-quality",
            ),
            &q,
            "application/json",
        )?;
        let a: AirQuality =
            serde_json::from_str(&text).map_err(|e| format!("bad air quality response: {e}"))?;
        Ok((a, text))
    }

    /// Active NWS alerts for a point. Only meaningful for US territory.
    pub fn nws_alerts(&self, lat: f64, lon: f64) -> Result<(Vec<Alert>, String), String> {
        let q = [("point", format!("{lat:.4},{lon:.4}"))];
        let text = self.get_text(
            "https://api.weather.gov/alerts/active",
            &q,
            "application/geo+json",
        )?;
        let r: AlertResponse =
            serde_json::from_str(&text).map_err(|e| format!("bad NWS alert response: {e}"))?;
        Ok((r.features.into_iter().map(|f| f.properties).collect(), text))
    }
}

/// Minimal current conditions used for map markers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Brief {
    pub temp: Num,
    pub code: Num,
    pub is_day: bool,
}

// ---------------------------------------------------------------- geocoding

#[derive(Deserialize)]
struct GeoResponse {
    results: Option<Vec<Place>>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct Place {
    pub name: String,
    pub latitude: f64,
    pub longitude: f64,
    pub country: Option<String>,
    pub country_code: Option<String>,
    pub admin1: Option<String>,
    pub admin2: Option<String>,
    pub timezone: Option<String>,
    pub population: Option<u64>,
}

impl Place {
    pub fn display_name(&self) -> String {
        let mut parts = vec![self.name.clone()];
        if let Some(a) = self.admin1.as_ref().filter(|a| **a != self.name) {
            parts.push(a.clone());
        }
        if let Some(c) = &self.country {
            parts.push(c.clone());
        }
        parts.join(", ")
    }
}

/// Estimates with a larger radius than this are not used.
const MAX_ESTIMATE_KM: f64 = 200.0;

/// A position worked out from the internet address.
#[derive(Debug, Clone)]
pub struct AddressEstimate {
    pub place: crate::location::Location,
    pub accuracy_km: f64,
}

/// "Town, State, Country", leaving out repeats ("Berlin, Germany").
fn join_place(parts: &[Option<&str>]) -> Option<String> {
    let mut out: Vec<&str> = Vec::new();
    for p in parts.iter().flatten() {
        if !p.is_empty() && !out.contains(p) {
            out.push(p);
        }
    }
    (!out.is_empty()).then(|| out.join(", "))
}

fn parse_place_name(text: &str) -> Option<(String, Option<String>)> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    let a = &v["address"];
    let get = |k: &str| a[k].as_str();
    let town = [
        "city",
        "town",
        "village",
        "municipality",
        "hamlet",
        "suburb",
        "county",
    ]
    .iter()
    .find_map(|k| get(k));
    let name = join_place(&[town, get("state"), get("country")])?;
    Some((name, get("country_code").map(str::to_uppercase)))
}

fn parse_address_estimate(text: &str) -> Option<AddressEstimate> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    // Numbers arrive as strings, and unknown fields are missing or "nil".
    let num = |k: &str| {
        v[k].as_f64()
            .or_else(|| v[k].as_str().and_then(|s| s.parse().ok()))
            .filter(|n: &f64| n.is_finite())
    };
    let get = |k: &str| v[k].as_str().filter(|s| !s.is_empty() && *s != "nil");
    let (lat, lon) = (num("latitude")?, num("longitude")?);
    if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
        return None;
    }
    // Often only the country is known, and the position is its middle. A
    // forecast for that would mislead.
    let accuracy_km = num("accuracy").filter(|a| *a > 0.0).unwrap_or(50.0);
    if get("city").is_none() || accuracy_km > MAX_ESTIMATE_KM {
        return None;
    }
    let name = join_place(&[get("city"), get("region"), get("country")])?;
    Some(AddressEstimate {
        place: crate::location::Location {
            name,
            lat,
            lon,
            country_code: get("country_code").map(str::to_uppercase),
        },
        accuracy_km,
    })
}

// ----------------------------------------------------------------- forecast

/// Where US forecasts come from. Places elsewhere always use Open-Meteo.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Source {
    #[default]
    OpenMeteo,
    Nws,
}

impl Source {
    /// Value in the configuration file.
    pub fn key(self) -> &'static str {
        match self {
            Source::OpenMeteo => "open-meteo",
            Source::Nws => "nws",
        }
    }

    pub fn parse(s: &str) -> Option<Source> {
        match s.trim().to_ascii_lowercase().as_str() {
            "open-meteo" | "openmeteo" | "om" => Some(Source::OpenMeteo),
            "nws" | "noaa" | "weather.gov" => Some(Source::Nws),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Source::OpenMeteo => "Open-Meteo",
            Source::Nws => "National Weather Service",
        }
    }
}

#[derive(Serialize, Deserialize, Debug)]
pub struct Forecast {
    pub latitude: f64,
    pub longitude: f64,
    pub elevation: Option<f64>,
    pub timezone: String,
    pub timezone_abbreviation: Option<String>,
    #[serde(default)]
    pub utc_offset_seconds: i64,
    #[serde(default)]
    pub current_units: HashMap<String, String>,
    pub current: Current,
    #[serde(default)]
    pub hourly: Hourly,
    #[serde(default)]
    pub daily: Daily,
    #[serde(skip_deserializing)]
    pub source: Source,
    /// Station the current conditions were measured at, when known.
    #[serde(skip_deserializing)]
    pub station: Option<String>,
    /// Set when the chosen source could not be used and another stood in.
    #[serde(skip_deserializing)]
    pub note: Option<String>,
}

impl Forecast {
    /// Short source label, with the observing station when there is one.
    pub fn credit(&self) -> String {
        match (self.source, &self.station) {
            (Source::Nws, Some(s)) => format!("NWS, {s}"),
            (Source::Nws, None) => "National Weather Service".into(),
            _ if self.note.is_some() => "Open-Meteo (NWS unavailable)".into(),
            _ => "Open-Meteo".into(),
        }
    }

    /// Index of the first hourly slot at or after the current observation hour.
    pub fn hourly_start(&self) -> usize {
        let key = self.current.time.get(0..13).unwrap_or("");
        self.hourly
            .time
            .iter()
            .position(|t| t.get(0..13).map(|h| h >= key).unwrap_or(false))
            .unwrap_or(0)
    }

    /// Index of today's entry in the daily series.
    pub fn today_index(&self) -> usize {
        let d = self.current.time.get(0..10).unwrap_or("");
        self.daily.time.iter().position(|t| t == d).unwrap_or(0)
    }
}

#[derive(Serialize, Deserialize, Debug, Default)]
#[serde(default)]
pub struct Current {
    pub time: String,
    pub temperature_2m: Num,
    pub relative_humidity_2m: Num,
    pub apparent_temperature: Num,
    pub dew_point_2m: Num,
    pub is_day: Num,
    pub precipitation: Num,
    pub rain: Num,
    pub showers: Num,
    pub snowfall: Num,
    pub weather_code: Num,
    pub cloud_cover: Num,
    pub pressure_msl: Num,
    pub wind_speed_10m: Num,
    pub wind_direction_10m: Num,
    pub wind_gusts_10m: Num,
    pub visibility: Num,
    pub uv_index: Num,
}

#[derive(Serialize, Deserialize, Debug, Default)]
#[serde(default)]
pub struct Hourly {
    pub time: Vec<String>,
    pub temperature_2m: Vec<Num>,
    pub apparent_temperature: Vec<Num>,
    pub relative_humidity_2m: Vec<Num>,
    pub precipitation_probability: Vec<Num>,
    pub precipitation: Vec<Num>,
    pub snowfall: Vec<Num>,
    pub weather_code: Vec<Num>,
    pub wind_speed_10m: Vec<Num>,
    pub wind_direction_10m: Vec<Num>,
    pub wind_gusts_10m: Vec<Num>,
    pub uv_index: Vec<Num>,
    pub is_day: Vec<Num>,
}

#[derive(Serialize, Deserialize, Debug, Default)]
#[serde(default)]
pub struct Daily {
    pub time: Vec<String>,
    pub weather_code: Vec<Num>,
    pub temperature_2m_max: Vec<Num>,
    pub temperature_2m_min: Vec<Num>,
    pub apparent_temperature_max: Vec<Num>,
    pub apparent_temperature_min: Vec<Num>,
    pub sunrise: Vec<Option<String>>,
    pub sunset: Vec<Option<String>>,
    pub daylight_duration: Vec<Num>,
    pub uv_index_max: Vec<Num>,
    pub precipitation_sum: Vec<Num>,
    pub snowfall_sum: Vec<Num>,
    pub precipitation_hours: Vec<Num>,
    pub precipitation_probability_max: Vec<Num>,
    pub wind_speed_10m_max: Vec<Num>,
    pub wind_gusts_10m_max: Vec<Num>,
    pub wind_direction_10m_dominant: Vec<Num>,
}

/// Safe indexed access into an API series (missing index or null -> None).
pub fn at(v: &[Num], i: usize) -> Num {
    v.get(i).copied().flatten()
}

// -------------------------------------------------------------- air quality

#[derive(Deserialize, Debug)]
pub struct AirQuality {
    #[serde(default)]
    pub current_units: HashMap<String, String>,
    #[serde(default)]
    pub current: AirCurrent,
    #[serde(default)]
    pub hourly: AirHourly,
}

#[derive(Deserialize, Debug, Default)]
#[serde(default)]
pub struct AirCurrent {
    pub time: String,
    pub us_aqi: Num,
    pub european_aqi: Num,
    pub pm2_5: Num,
    pub pm10: Num,
    pub ozone: Num,
    pub nitrogen_dioxide: Num,
    pub sulphur_dioxide: Num,
    pub carbon_monoxide: Num,
    pub alder_pollen: Num,
    pub birch_pollen: Num,
    pub grass_pollen: Num,
    pub mugwort_pollen: Num,
    pub olive_pollen: Num,
    pub ragweed_pollen: Num,
}

#[derive(Deserialize, Debug, Default)]
#[serde(default)]
pub struct AirHourly {
    pub time: Vec<String>,
    pub us_aqi: Vec<Num>,
    pub european_aqi: Vec<Num>,
}

// ------------------------------------------------------------------- alerts

#[derive(Deserialize)]
struct AlertResponse {
    #[serde(default)]
    features: Vec<AlertFeature>,
}

#[derive(Deserialize)]
struct AlertFeature {
    properties: Alert,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Alert {
    pub id: Option<String>,
    pub event: String,
    pub severity: Option<String>,
    pub headline: Option<String>,
    pub description: Option<String>,
    pub instruction: Option<String>,
    pub expires: Option<String>,
    pub ends: Option<String>,
    pub area_desc: Option<String>,
    pub sender_name: Option<String>,
}

#[cfg(test)]
mod place_tests {
    use super::*;

    #[test]
    fn place_names_from_nominatim() {
        let us = r#"{"address":{"suburb":"LoDo","city":"Denver","state":"Colorado","country":"United States","country_code":"us"}}"#;
        assert_eq!(
            parse_place_name(us),
            Some(("Denver, Colorado, United States".into(), Some("US".into())))
        );
        let berlin = r#"{"address":{"city":"Berlin","state":"Berlin","country":"Germany","country_code":"de"}}"#;
        assert_eq!(parse_place_name(berlin).unwrap().0, "Berlin, Germany");
        let rural = r#"{"address":{"county":"Park County","state":"Wyoming","country":"United States","country_code":"us"}}"#;
        assert!(parse_place_name(rural)
            .unwrap()
            .0
            .starts_with("Park County"));
        assert_eq!(parse_place_name(r#"{"error":"Unable to geocode"}"#), None);
    }

    #[test]
    fn estimates_from_geojs() {
        let full = r#"{"latitude":"39.7388","longitude":"-104.9868","accuracy":20,"city":"Denver","region":"Colorado","country":"United States","country_code":"US"}"#;
        let e = parse_address_estimate(full).unwrap();
        assert_eq!(e.place.name, "Denver, Colorado, United States");
        assert_eq!((e.place.lat, e.accuracy_km), (39.7388, 20.0));
        let country = r#"{"latitude":"37.751","longitude":"-97.822","accuracy":1000,"country":"United States","country_code":"US"}"#;
        assert!(parse_address_estimate(country).is_none());
        let vague = full.replace("\"accuracy\":20", "\"accuracy\":500");
        assert!(parse_address_estimate(&vague).is_none());
        assert!(parse_address_estimate(r#"{"latitude":"nil","longitude":"nil"}"#).is_none());
        assert!(parse_address_estimate("<html>").is_none());
    }
}
