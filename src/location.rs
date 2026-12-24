//! Location resolution shared by the CLI and GUI.

use crate::api::{Client, Place};
use crate::util;

#[derive(Debug, Clone)]
pub struct Location {
    pub name: String,
    pub lat: f64,
    pub lon: f64,
    pub country_code: Option<String>,
}

pub fn parse_coords(s: &str) -> Option<(f64, f64)> {
    let (a, b) = s.split_once(',')?;
    let lat: f64 = a.trim().parse().ok()?;
    let lon: f64 = b.trim().parse().ok()?;
    ((-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon)).then_some((lat, lon))
}

fn matches_qualifier(p: &Place, q: &str) -> bool {
    let q = q.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    let eq = |s: &Option<String>| s.as_ref().map(|s| s.to_lowercase() == q).unwrap_or(false);
    let starts = |s: &Option<String>| {
        s.as_ref()
            .map(|s| s.to_lowercase().starts_with(&q))
            .unwrap_or(false)
    };
    if eq(&p.country_code) || starts(&p.country) || starts(&p.admin1) || starts(&p.admin2) {
        return true;
    }
    if let Some(state) = util::us_state_name(&q) {
        return p.country_code.as_deref() == Some("US")
            && p.admin1
                .as_deref()
                .map(|a| a.eq_ignore_ascii_case(state))
                .unwrap_or(false);
    }
    matches!(q.as_str(), "usa" | "us" | "america") && p.country_code.as_deref() == Some("US")
        || matches!(
            q.as_str(),
            "uk" | "britain" | "england" | "scotland" | "wales"
        ) && p.country_code.as_deref() == Some("GB")
}

pub fn geocode(client: &Client, query: &str) -> Result<Place, String> {
    let mut parts = query.split(',').map(str::trim);
    let head = parts.next().unwrap_or("").to_string();
    let quals: Vec<&str> = parts.filter(|p| !p.is_empty()).collect();
    if head.chars().count() < 2 {
        return Err(format!("location '{query}' is too short"));
    }
    let results = client.geocode(&head, if quals.is_empty() { 1 } else { 20 })?;
    if results.is_empty() {
        return Err(format!("no place found for '{head}' (try --search)"));
    }
    let filtered: Vec<&Place> = results
        .iter()
        .filter(|p| quals.iter().all(|q| matches_qualifier(p, q)))
        .collect();
    match filtered.first() {
        Some(p) => Ok((*p).clone()),
        None => {
            let sugg: Vec<String> = results.iter().take(5).map(|p| p.display_name()).collect();
            Err(format!(
                "no match for '{query}'. Places named '{head}' include:\n  {}",
                sugg.join("\n  ")
            ))
        }
    }
}

/// Rough check for US territory (for NWS alerts) when no country code is known.
pub fn maybe_us(loc: &Location) -> bool {
    match loc.country_code.as_deref() {
        Some(cc) => matches!(cc, "US" | "PR" | "GU" | "VI" | "AS" | "MP"),
        None => {
            let (la, lo) = (loc.lat, loc.lon);
            (18.0..=72.0).contains(&la) && (-180.0..=-64.0).contains(&lo)
                || (13.0..=21.0).contains(&la) && (144.0..=146.0).contains(&lo)
        }
    }
}

/// Resolve free text (city, "City, ST", postal code, or "lat,lon") to a location.
pub fn resolve_query(client: &Client, q: &str) -> Result<Location, String> {
    let q = q.trim();
    if let Some((lat, lon)) = parse_coords(q) {
        return Ok(Location {
            name: format!("{lat:.4}, {lon:.4}"),
            lat,
            lon,
            country_code: None,
        });
    }
    let p = geocode(client, q)?;
    Ok(Location {
        name: p.display_name(),
        lat: p.latitude,
        lon: p.longitude,
        country_code: p.country_code.clone(),
    })
}

/// The named place at these coordinates, rounded to 0.01 degrees (about 1 km).
/// Always succeeds: without a name, the coordinates stand in for it.
pub fn place_at(client: &Client, lat: f64, lon: f64) -> Location {
    let round = |v: f64| (v * 100.0).round() / 100.0;
    let mut loc = Location {
        name: String::new(),
        lat: round(lat),
        lon: round(lon),
        country_code: None,
    };
    let named = client
        .place_name(loc.lat, loc.lon)
        .ok()
        .or_else(|| crate::nws::place_name(client, &loc));
    match named {
        Some((name, cc)) => {
            loc.name = name;
            loc.country_code = cc;
        }
        None => loc.name = format!("{:.2}, {:.2}", loc.lat, loc.lon),
    }
    loc
}

/// Countries that use Fahrenheit / imperial units by default.
pub fn imperial_country(cc: Option<&str>) -> bool {
    matches!(cc, Some("US" | "LR" | "MM" | "PR"))
}
