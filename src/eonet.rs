//! NASA EONET (Earth Observatory Natural Event Tracker) v3.
//!
//! EONET publishes curated natural events (wildfires, severe storms,
//! volcanoes, floods, sea and lake ice, ...) as open data with no API key:
//! <https://eonet.gsfc.nasa.gov/docs/v3>.
//!
//! The app shows events that are still open and were updated in the last
//! [`OPEN_DAYS`] days, plus events that closed in the last [`CLOSED_DAYS`]
//! days. Many sources never close their events, so "open" alone would return
//! thousands of stale wildfires.
//!
//! Requests go to `/events` first. When that endpoint fails (it has had
//! outages while the per-category endpoints kept working), the same data is
//! fetched from `/categories/{id}` for every category instead.

use crate::api::Client;
use crate::units::Units;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub const OPEN_DAYS: u32 = 90;
pub const CLOSED_DAYS: u32 = 30;
/// Most points kept per polygon outline (flood extents can have thousands).
const MAX_POLY: usize = 96;

/// EONET category ids and display names, in display order.
pub const CATEGORIES: [(&str, &str); 13] = [
    ("wildfires", "Wildfires"),
    ("severeStorms", "Severe Storms"),
    ("volcanoes", "Volcanoes"),
    ("floods", "Floods"),
    ("earthquakes", "Earthquakes"),
    ("seaLakeIce", "Sea and Lake Ice"),
    ("drought", "Drought"),
    ("dustHaze", "Dust and Haze"),
    ("landslides", "Landslides"),
    ("snow", "Snow"),
    ("tempExtremes", "Temperature Extremes"),
    ("waterColor", "Water Color"),
    ("manmade", "Manmade"),
];

pub fn category_name(id: &str) -> &'static str {
    CATEGORIES
        .iter()
        .find(|(c, _)| *c == id)
        .map(|(_, n)| *n)
        .unwrap_or("Other")
}

/// One dated observation of an event (a storm track point, a fire report...).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Fix {
    pub date: String,
    pub lat: f64,
    pub lon: f64,
    pub mag: Option<f64>,
    pub unit: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Event {
    pub id: String,
    pub title: String,
    pub description: Option<String>,
    /// Date the event was closed, if it has ended.
    pub closed: Option<String>,
    /// Category id (see [`CATEGORIES`]).
    pub category: String,
    /// (source id, url)
    pub sources: Vec<(String, String)>,
    /// Observations in date order. Polygons contribute their centre.
    pub fixes: Vec<Fix>,
    /// Latest outline for area events (floods), as (lat, lon), simplified.
    pub outline: Vec<(f64, f64)>,
}

impl Event {
    pub fn latest(&self) -> Option<&Fix> {
        self.fixes.last()
    }
    pub fn start(&self) -> Option<&str> {
        self.fixes.first().map(|f| f.date.as_str())
    }
    pub fn updated(&self) -> &str {
        self.fixes
            .last()
            .map(|f| f.date.as_str())
            .or(self.closed.as_deref())
            .unwrap_or("")
    }
    /// Latest observation that carries a size (wind speed, area, magnitude).
    pub fn magnitude(&self) -> Option<(f64, &str)> {
        self.fixes
            .iter()
            .rev()
            .find_map(|f| Some((f.mag?, f.unit.as_deref().unwrap_or(""))))
    }
    pub fn is_open(&self) -> bool {
        self.closed.is_none()
    }
    pub fn category_name(&self) -> &'static str {
        category_name(&self.category)
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct Feed {
    pub events: Vec<Event>,
    pub fetched_unix: f64,
    /// True when some categories could not be loaded.
    #[serde(default)]
    pub partial: bool,
}

// ------------------------------------------------------------------ parsing

#[derive(Deserialize)]
struct RawList {
    #[serde(default)]
    events: Vec<RawEvent>,
}

#[derive(Deserialize)]
struct RawEvent {
    id: String,
    title: String,
    description: Option<String>,
    closed: Option<String>,
    #[serde(default)]
    categories: Vec<RawRef>,
    #[serde(default)]
    sources: Vec<RawSource>,
    #[serde(default)]
    geometry: Vec<RawGeom>,
}

#[derive(Deserialize)]
struct RawRef {
    id: String,
}

#[derive(Deserialize)]
struct RawSource {
    id: String,
    url: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawGeom {
    #[serde(default)]
    date: String,
    #[serde(rename = "type")]
    kind: String,
    coordinates: serde_json::Value,
    magnitude_value: Option<f64>,
    magnitude_unit: Option<String>,
}

fn ring(v: &serde_json::Value) -> Vec<(f64, f64)> {
    // Polygon coordinates: [[[lon, lat], ...], holes...]; take the outer ring.
    v.get(0)
        .and_then(|r| r.as_array())
        .map(|pts| {
            pts.iter()
                .filter_map(|p| Some((p.get(1)?.as_f64()?, p.get(0)?.as_f64()?)))
                .collect()
        })
        .unwrap_or_default()
}

fn simplify(pts: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    if pts.len() <= MAX_POLY {
        return pts;
    }
    let step = pts.len() as f64 / MAX_POLY as f64;
    (0..MAX_POLY)
        .map(|i| pts[((i as f64 * step) as usize).min(pts.len() - 1)])
        .collect()
}

fn convert(r: RawEvent) -> Option<Event> {
    let mut fixes = Vec::new();
    let mut outline = Vec::new();
    for g in r.geometry {
        let (lat, lon) = match g.kind.as_str() {
            "Point" => (
                g.coordinates.get(1)?.as_f64()?,
                g.coordinates.get(0)?.as_f64()?,
            ),
            "Polygon" => {
                let pts = ring(&g.coordinates);
                if pts.is_empty() {
                    continue;
                }
                // Rings repeat the first point at the end; skip it for the centre.
                let body = if pts.len() > 1 && pts[0] == pts[pts.len() - 1] {
                    &pts[..pts.len() - 1]
                } else {
                    &pts[..]
                };
                let n = body.len() as f64;
                let c = (
                    body.iter().map(|p| p.0).sum::<f64>() / n,
                    body.iter().map(|p| p.1).sum::<f64>() / n,
                );
                outline = simplify(pts);
                c
            }
            _ => continue,
        };
        fixes.push(Fix {
            date: g.date,
            lat,
            lon,
            mag: g.magnitude_value,
            unit: g.magnitude_unit,
        });
    }
    if fixes.is_empty() {
        return None;
    }
    fixes.sort_by(|a, b| a.date.cmp(&b.date));
    Some(Event {
        id: r.id,
        title: r.title.trim().to_string(),
        description: r.description.filter(|d| !d.trim().is_empty()),
        closed: r.closed,
        category: r
            .categories
            .first()
            .map(|c| c.id.clone())
            .unwrap_or_default(),
        sources: r
            .sources
            .into_iter()
            .map(|s| (s.id, s.url.unwrap_or_default()))
            .collect(),
        fixes,
        outline,
    })
}

/// Parse an EONET v3 event list (from `/events` or `/categories/{id}`).
pub fn parse(text: &str) -> Result<Vec<Event>, String> {
    let raw: RawList =
        serde_json::from_str(text).map_err(|e| format!("bad EONET response: {e}"))?;
    Ok(raw.events.into_iter().filter_map(convert).collect())
}

// ------------------------------------------------------------------ fetching

fn base() -> String {
    std::env::var("WEATHER_EONET_URL")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| "https://eonet.gsfc.nasa.gov/api/v3".to_string())
        .trim_end_matches('/')
        .to_string()
}

fn queries() -> [Vec<(&'static str, String)>; 2] {
    [
        vec![("status", "open".into()), ("days", OPEN_DAYS.to_string())],
        vec![
            ("status", "closed".into()),
            ("days", CLOSED_DAYS.to_string()),
        ],
    ]
}

impl Client {
    /// Open and recently closed natural events, worldwide.
    pub fn eonet_events(&self) -> Result<Feed, String> {
        let base = base();
        let mut events = Vec::new();
        let mut fallback = false;
        for q in queries() {
            match self.get_text(&format!("{base}/events"), &q, "application/json") {
                Ok(t) => events.extend(parse(&t)?),
                Err(_) => {
                    fallback = true;
                    break;
                }
            }
        }
        let mut partial = false;
        if fallback {
            events.clear();
            let (ev, failed) = self.eonet_by_category(&base);
            if ev.is_empty() && failed > 0 {
                return Err("NASA EONET is not responding right now".into());
            }
            partial = failed > 0;
            events = ev;
        }
        // An event can appear in both lists (closed during the window) or in
        // several categories; keep the first copy.
        let mut seen = HashSet::new();
        events.retain(|e| seen.insert(e.id.clone()));
        Ok(Feed {
            events,
            fetched_unix: crate::util::now_unix(),
            partial,
        })
    }

    /// Fetch every category separately, four requests at a time. Returns the
    /// events and how many requests failed.
    fn eonet_by_category(&self, base: &str) -> (Vec<Event>, usize) {
        let jobs: Vec<(String, Vec<(&'static str, String)>)> = CATEGORIES
            .iter()
            .flat_map(|(id, _)| {
                queries()
                    .into_iter()
                    .map(move |q| (format!("{base}/categories/{id}"), q))
            })
            .collect();
        let next = std::sync::atomic::AtomicUsize::new(0);
        let out = std::sync::Mutex::new((Vec::new(), 0usize));
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    let Some((url, q)) = jobs.get(i) else { break };
                    let res = self
                        .get_text(url, q, "application/json")
                        .and_then(|t| parse(&t));
                    let mut o = out.lock().unwrap();
                    match res {
                        Ok(ev) => o.0.extend(ev),
                        Err(_) => o.1 += 1,
                    }
                });
            }
        });
        let (mut ev, failed) = out.into_inner().unwrap();
        // Stable order regardless of which thread finished first.
        ev.sort_by(|a: &Event, b: &Event| b.updated().cmp(a.updated()).then(a.id.cmp(&b.id)));
        (ev, failed)
    }
}

// -------------------------------------------------------------------- cache

fn cache_path() -> Option<std::path::PathBuf> {
    crate::config::cache_dir().map(|d| d.join("eonet.json"))
}

/// Last feed saved on disk, for offline start-up.
pub fn load_cache() -> Option<Feed> {
    let text = std::fs::read_to_string(cache_path()?).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn save_cache(feed: &Feed) {
    if let Some(p) = cache_path() {
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(text) = serde_json::to_string(feed) {
            let _ = std::fs::write(p, text);
        }
    }
}

// --------------------------------------------------------------- geography

/// Great-circle distance in km.
pub fn distance_km(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let (p1, p2) = (lat1.to_radians(), lat2.to_radians());
    let dp = p2 - p1;
    let dl = (lon2 - lon1).to_radians();
    let a = (dp / 2.0).sin().powi(2) + p1.cos() * p2.cos() * (dl / 2.0).sin().powi(2);
    6371.0 * 2.0 * a.sqrt().min(1.0).asin()
}

/// Initial bearing in degrees from point 1 to point 2.
pub fn bearing(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let (p1, p2) = (lat1.to_radians(), lat2.to_radians());
    let dl = (lon2 - lon1).to_radians();
    let y = dl.sin() * p2.cos();
    let x = p1.cos() * p2.sin() - p1.sin() * p2.cos() * dl.cos();
    y.atan2(x).to_degrees().rem_euclid(360.0)
}

/// Nearest distance from a place to an event (any of its observations).
pub fn event_distance_km(e: &Event, lat: f64, lon: f64) -> f64 {
    e.fixes
        .iter()
        .map(|f| distance_km(lat, lon, f.lat, f.lon))
        .fold(f64::INFINITY, f64::min)
}

/// "42 mi NW" / "68 km NW" from a place to the event's latest position.
pub fn distance_text(e: &Event, lat: f64, lon: f64, units: Units) -> String {
    let Some(f) = e.latest() else {
        return String::new();
    };
    let km = distance_km(lat, lon, f.lat, f.lon);
    let dir = crate::util::compass(bearing(lat, lon, f.lat, f.lon));
    let (v, u) = if units.miles() {
        (km / 1.609_344, "mi")
    } else {
        (km, "km")
    };
    if v < 10.0 {
        format!("{v:.1} {u} {dir}")
    } else {
        format!("{} {u} {dir}", group(v.round() as u64))
    }
}

fn group(v: u64) -> String {
    let s = v.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Event size in the user's units: storm winds in the wind unit, areas in
/// acres or hectares, square nautical miles in sq mi or km²; earthquake
/// magnitudes unchanged.
pub fn magnitude_text(value: f64, unit: &str, units: Units) -> String {
    let n = |v: f64| {
        if v >= 100.0 {
            group(v.round() as u64)
        } else if v >= 10.0 {
            format!("{v:.0}")
        } else {
            format!("{v:.1}")
        }
    };
    match unit.to_ascii_lowercase().as_str() {
        "kts" | "kt" | "knots" => {
            let v = units.wind_from_kmh(value * 1.852);
            format!("{} {} winds", n(v), units.wind_label())
        }
        "acres" | "acre" => {
            if units.miles() {
                format!("{} acres", n(value))
            } else {
                format!("{} ha", n(value * 0.404_686))
            }
        }
        "hectare" | "hectares" | "ha" => {
            if units.miles() {
                format!("{} acres", n(value * 2.471_05))
            } else {
                format!("{} ha", n(value))
            }
        }
        "nm^2" => {
            if units.miles() {
                format!("{} sq mi", n(value * 1.325_08))
            } else {
                format!("{} km²", n(value * 3.429_904))
            }
        }
        "" => n(value),
        u if u.starts_with('m') => format!("magnitude {value:.1}"),
        _ => format!("{} {unit}", n(value)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{"events":[
      {"id":"EONET_1","title":"Tropical Cyclone Test","description":null,"closed":null,
       "categories":[{"id":"severeStorms","title":"Severe Storms"}],
       "sources":[{"id":"JTWC","url":"https://example.org/tc"}],
       "geometry":[
         {"magnitudeValue":50.0,"magnitudeUnit":"kts","date":"2026-12-12T12:00:00Z","type":"Point","coordinates":[-169.7,-7.8]},
         {"magnitudeValue":35.0,"magnitudeUnit":"kts","date":"2026-12-11T18:00:00Z","type":"Point","coordinates":[-171.5,-7.7]}]},
      {"id":"EONET_2","title":"Flood","description":"","closed":"2026-12-01T00:00:00Z",
       "categories":[{"id":"floods","title":"Floods"}],"sources":[],
       "geometry":[{"magnitudeValue":null,"magnitudeUnit":null,"date":"2026-11-20T00:00:00Z","type":"Polygon",
         "coordinates":[[[10.0,1.0],[12.0,1.0],[12.0,3.0],[10.0,3.0],[10.0,1.0]]]}]},
      {"id":"EONET_3","title":"No geometry","closed":null,"categories":[],"sources":[],"geometry":[]}
    ]}"#;

    #[test]
    fn parses_points_polygons_and_sorts_fixes() {
        let ev = parse(SAMPLE).unwrap();
        assert_eq!(ev.len(), 2);
        let tc = &ev[0];
        assert_eq!(tc.category_name(), "Severe Storms");
        assert_eq!(tc.start(), Some("2026-12-11T18:00:00Z"));
        assert_eq!(tc.magnitude(), Some((50.0, "kts")));
        assert!(tc.is_open());
        let fl = &ev[1];
        assert!(fl.description.is_none());
        assert_eq!(fl.outline.len(), 5);
        let c = fl.latest().unwrap();
        assert!((c.lat - 2.0).abs() < 1e-9 && (c.lon - 11.0).abs() < 1e-9);
    }

    #[test]
    fn distances_and_units() {
        let d = distance_km(30.2672, -97.7431, 32.7767, -96.797);
        assert!((d - 293.0).abs() < 5.0, "{d}");
        assert_eq!(util_compass(bearing(0.0, 0.0, 1.0, 0.0)), "N");
        assert_eq!(
            magnitude_text(100.0, "kts", Units::IMPERIAL),
            "115 mph winds"
        );
        assert_eq!(
            magnitude_text(100.0, "kts", Units::METRIC),
            "185 km/h winds"
        );
        assert_eq!(magnitude_text(1000.0, "acres", Units::METRIC), "405 ha");
        assert_eq!(
            magnitude_text(12000.0, "acres", Units::IMPERIAL),
            "12,000 acres"
        );
        assert_eq!(magnitude_text(5.4, "Mb", Units::IMPERIAL), "magnitude 5.4");
    }

    fn util_compass(d: f64) -> &'static str {
        crate::util::compass(d)
    }

    #[test]
    fn simplify_caps_outline() {
        let pts: Vec<(f64, f64)> = (0..1000).map(|i| (i as f64, 0.0)).collect();
        assert_eq!(simplify(pts).len(), MAX_POLY);
    }
}
