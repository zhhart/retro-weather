//! Pure helpers: WMO weather codes, compass, dates, moon phase, text layout.

use std::time::{SystemTime, UNIX_EPOCH};

/// WMO weather interpretation code -> (description, day icon, night icon).
pub fn wmo(code: Option<f64>) -> (&'static str, &'static str, &'static str) {
    match code.map(|c| c as i32) {
        Some(0) => ("Clear sky", "☀️", "🌙"),
        Some(1) => ("Mainly clear", "🌤️", "🌙"),
        Some(2) => ("Partly cloudy", "⛅", "☁️"),
        Some(3) => ("Overcast", "☁️", "☁️"),
        Some(45) => ("Fog", "🌫️", "🌫️"),
        Some(48) => ("Freezing fog", "🌫️", "🌫️"),
        Some(51) => ("Light drizzle", "🌦️", "🌧️"),
        Some(53) => ("Drizzle", "🌦️", "🌧️"),
        Some(55) => ("Heavy drizzle", "🌧️", "🌧️"),
        Some(56) => ("Light freezing drizzle", "🌧️", "🌧️"),
        Some(57) => ("Freezing drizzle", "🌧️", "🌧️"),
        Some(61) => ("Light rain", "🌦️", "🌧️"),
        Some(63) => ("Rain", "🌧️", "🌧️"),
        Some(65) => ("Heavy rain", "🌧️", "🌧️"),
        Some(66) => ("Light freezing rain", "🌧️", "🌧️"),
        Some(67) => ("Freezing rain", "🌧️", "🌧️"),
        Some(71) => ("Light snow", "🌨️", "🌨️"),
        Some(73) => ("Snow", "🌨️", "🌨️"),
        Some(75) => ("Heavy snow", "❄️", "❄️"),
        Some(77) => ("Snow grains", "🌨️", "🌨️"),
        Some(80) => ("Light showers", "🌦️", "🌧️"),
        Some(81) => ("Showers", "🌧️", "🌧️"),
        Some(82) => ("Violent showers", "⛈️", "⛈️"),
        Some(85) => ("Light snow showers", "🌨️", "🌨️"),
        Some(86) => ("Snow showers", "❄️", "❄️"),
        Some(95) => ("Thunderstorm", "⛈️", "⛈️"),
        Some(96) => ("Thunderstorm, light hail", "⛈️", "⛈️"),
        Some(99) => ("Thunderstorm, heavy hail", "⛈️", "⛈️"),
        _ => ("Unknown", "?", "?"),
    }
}

pub fn compass(deg: f64) -> &'static str {
    const P: [&str; 16] = [
        "N", "NNE", "NE", "ENE", "E", "ESE", "SE", "SSE", "S", "SSW", "SW", "WSW", "W", "WNW",
        "NW", "NNW",
    ];
    P[(((deg.rem_euclid(360.0)) / 22.5).round() as usize) % 16]
}

/// Arrow pointing where the wind blows TO (meteorological direction is FROM).
pub fn wind_arrow(deg: f64) -> &'static str {
    const A: [&str; 8] = ["↓", "↙", "←", "↖", "↑", "↗", "→", "↘"];
    A[(((deg.rem_euclid(360.0)) / 45.0).round() as usize) % 8]
}

pub fn uv_category(uv: f64) -> &'static str {
    match uv {
        u if u < 3.0 => "Low",
        u if u < 6.0 => "Moderate",
        u if u < 8.0 => "High",
        u if u < 11.0 => "Very high",
        _ => "Extreme",
    }
}

/// US EPA AQI categories.
pub fn us_aqi_category(aqi: f64) -> &'static str {
    match aqi {
        a if a <= 50.0 => "Good",
        a if a <= 100.0 => "Moderate",
        a if a <= 150.0 => "Unhealthy for sensitive groups",
        a if a <= 200.0 => "Unhealthy",
        a if a <= 300.0 => "Very unhealthy",
        _ => "Hazardous",
    }
}

/// European Environment Agency EAQI bands.
pub fn eu_aqi_category(aqi: f64) -> &'static str {
    match aqi {
        a if a <= 20.0 => "Good",
        a if a <= 40.0 => "Fair",
        a if a <= 60.0 => "Moderate",
        a if a <= 80.0 => "Poor",
        a if a <= 100.0 => "Very poor",
        _ => "Extremely poor",
    }
}

// ------------------------------------------------------------------ dates

/// Days since 1970-01-01 for a civil date (Howard Hinnant's algorithm).
pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// Civil date for a number of days since 1970-01-01 (the inverse of
/// `days_from_civil`).
pub fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + (m <= 2) as i64, m, d)
}

/// Parse "YYYY-MM-DD..." into (y, m, d).
pub fn parse_date(s: &str) -> Option<(i64, i64, i64)> {
    let y = s.get(0..4)?.parse().ok()?;
    let m = s.get(5..7)?.parse().ok()?;
    let d = s.get(8..10)?.parse().ok()?;
    Some((y, m, d))
}

const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// "2026-11-25" -> "Wed 25 Nov"
pub fn fmt_day(iso: &str) -> String {
    match parse_date(iso) {
        Some((y, m, d)) => {
            let wd = (days_from_civil(y, m, d) + 4).rem_euclid(7) as usize;
            format!("{} {:>2} {}", WEEKDAYS[wd], d, MONTHS[(m - 1) as usize])
        }
        None => iso.to_string(),
    }
}

/// Extract "HH:MM" from an ISO timestamp and format for a 12 or 24 hour clock.
pub fn fmt_time(iso: &str, clock12: bool) -> String {
    let t = iso.split('T').nth(1).unwrap_or(iso);
    let (h, m) = match (t.get(0..2).and_then(|s| s.parse::<u32>().ok()), t.get(3..5)) {
        (Some(h), Some(m)) => (h, m),
        _ => return t.to_string(),
    };
    if clock12 {
        let suffix = if h < 12 { "am" } else { "pm" };
        let h12 = match h % 12 {
            0 => 12,
            x => x,
        };
        format!("{h12:>2}:{m}{suffix}")
    } else {
        format!("{h:02}:{m}")
    }
}

/// Hour label for hourly tables ("3pm" / "15:00").
pub fn fmt_hour(iso: &str, clock12: bool) -> String {
    let t = iso.split('T').nth(1).unwrap_or(iso);
    let h: u32 = t.get(0..2).and_then(|s| s.parse().ok()).unwrap_or(0);
    if clock12 {
        let suffix = if h < 12 { "am" } else { "pm" };
        let h12 = match h % 12 {
            0 => 12,
            x => x,
        };
        format!("{h12:>2}{suffix}")
    } else {
        format!("{h:02}:00")
    }
}

/// "2026-11-26T06:00:00-05:00" -> "Thu 26 Nov 06:00"
pub fn fmt_datetime(iso: &str, clock12: bool) -> String {
    format!("{} {}", fmt_day(iso), fmt_time(iso, clock12).trim())
}

pub fn fmt_duration(secs: f64) -> String {
    let m = (secs / 60.0).round() as i64;
    format!("{}h {:02}m", m / 60, m % 60)
}

// ------------------------------------------------------------------- moon

/// Returns (phase name, icon, illuminated fraction 0..1) for the given unix time.
pub fn moon_phase(unix: f64) -> (&'static str, &'static str, f64) {
    const SYNODIC: f64 = 29.530588853;
    const KNOWN_NEW: f64 = 947_182_440.0; // 2000-01-06 18:14 UTC
    let age = ((unix - KNOWN_NEW) / 86400.0).rem_euclid(SYNODIC);
    let illum = (1.0 - (2.0 * std::f64::consts::PI * age / SYNODIC).cos()) / 2.0;
    let (name, icon) = match age {
        a if a < 1.84566 => ("New moon", "🌑"),
        a if a < 5.53699 => ("Waxing crescent", "🌒"),
        a if a < 9.22831 => ("First quarter", "🌓"),
        a if a < 12.91963 => ("Waxing gibbous", "🌔"),
        a if a < 16.61096 => ("Full moon", "🌕"),
        a if a < 20.30228 => ("Waning gibbous", "🌖"),
        a if a < 23.99361 => ("Last quarter", "🌗"),
        a if a < 27.68493 => ("Waning crescent", "🌘"),
        _ => ("New moon", "🌑"),
    };
    (name, icon, illum)
}

pub fn now_unix() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

// ------------------------------------------------------------------- text

/// Display width approximation: counts chars, treating emoji / wide symbols
/// as width 2 and variation selectors / ANSI escapes as width 0.
pub fn width(s: &str) -> usize {
    let mut w = 0;
    let mut in_esc = false;
    for c in s.chars() {
        if in_esc {
            if c == 'm' {
                in_esc = false;
            }
            continue;
        }
        match c as u32 {
            0x1b => in_esc = true,
            0xFE0F | 0x200D => {}
            0x1F300..=0x1FAFF | 0x2600..=0x27BF => w += 2,
            _ => w += 1,
        }
    }
    w
}

pub fn pad(s: &str, w: usize) -> String {
    let cw = width(s);
    if cw >= w {
        s.to_string()
    } else {
        format!("{s}{}", " ".repeat(w - cw))
    }
}

pub fn rpad(s: &str, w: usize) -> String {
    let cw = width(s);
    if cw >= w {
        s.to_string()
    } else {
        format!("{}{s}", " ".repeat(w - cw))
    }
}

/// Greedy word wrap. Blank lines separate paragraphs; single newlines inside
/// a paragraph are treated as spaces (NWS text is hard-wrapped at ~70 cols).
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let text = text.replace("\r\n", "\n");
    let mut out = Vec::new();
    for para in text.split("\n\n") {
        let words: Vec<&str> = para.split_whitespace().collect();
        if words.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push(String::new());
        }
        let mut line = String::new();
        for word in words {
            if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > width {
                out.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
        if !line.is_empty() {
            out.push(line);
        }
    }
    out
}

/// Unicode sparkline for a series.
pub fn sparkline(vals: &[f64]) -> String {
    const B: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    let (lo, hi) = vals
        .iter()
        .fold((f64::MAX, f64::MIN), |(l, h), &v| (l.min(v), h.max(v)));
    let span = (hi - lo).max(1e-9);
    vals.iter()
        .map(|v| B[(((v - lo) / span) * 7.0).round() as usize])
        .collect()
}

/// US state / territory postal abbreviations, used to resolve "Austin, TX".
pub fn us_state_name(abbr: &str) -> Option<&'static str> {
    const S: [(&str, &str); 56] = [
        ("AL", "Alabama"),
        ("AK", "Alaska"),
        ("AZ", "Arizona"),
        ("AR", "Arkansas"),
        ("CA", "California"),
        ("CO", "Colorado"),
        ("CT", "Connecticut"),
        ("DE", "Delaware"),
        ("DC", "District of Columbia"),
        ("FL", "Florida"),
        ("GA", "Georgia"),
        ("HI", "Hawaii"),
        ("ID", "Idaho"),
        ("IL", "Illinois"),
        ("IN", "Indiana"),
        ("IA", "Iowa"),
        ("KS", "Kansas"),
        ("KY", "Kentucky"),
        ("LA", "Louisiana"),
        ("ME", "Maine"),
        ("MD", "Maryland"),
        ("MA", "Massachusetts"),
        ("MI", "Michigan"),
        ("MN", "Minnesota"),
        ("MS", "Mississippi"),
        ("MO", "Missouri"),
        ("MT", "Montana"),
        ("NE", "Nebraska"),
        ("NV", "Nevada"),
        ("NH", "New Hampshire"),
        ("NJ", "New Jersey"),
        ("NM", "New Mexico"),
        ("NY", "New York"),
        ("NC", "North Carolina"),
        ("ND", "North Dakota"),
        ("OH", "Ohio"),
        ("OK", "Oklahoma"),
        ("OR", "Oregon"),
        ("PA", "Pennsylvania"),
        ("RI", "Rhode Island"),
        ("SC", "South Carolina"),
        ("SD", "South Dakota"),
        ("TN", "Tennessee"),
        ("TX", "Texas"),
        ("UT", "Utah"),
        ("VT", "Vermont"),
        ("VA", "Virginia"),
        ("WA", "Washington"),
        ("WV", "West Virginia"),
        ("WI", "Wisconsin"),
        ("WY", "Wyoming"),
        ("PR", "Puerto Rico"),
        ("GU", "Guam"),
        ("VI", "U.S. Virgin Islands"),
        ("AS", "American Samoa"),
        ("MP", "Northern Mariana Islands"),
    ];
    S.iter()
        .find(|(a, _)| a.eq_ignore_ascii_case(abbr))
        .map(|(_, n)| *n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weekday_known_dates() {
        assert_eq!(fmt_day("1970-01-01"), "Thu  1 Jan");
        assert_eq!(fmt_day("2026-11-25"), "Wed 25 Nov");
        assert_eq!(fmt_day("2024-02-29"), "Thu 29 Feb");
    }

    #[test]
    fn time_formats() {
        assert_eq!(fmt_time("2026-11-25T00:05", true), "12:05am");
        assert_eq!(fmt_time("2026-11-25T13:30", true), " 1:30pm");
        assert_eq!(fmt_time("2026-11-25T13:30", false), "13:30");
        assert_eq!(fmt_hour("2026-11-25T12:00", true), "12pm");
    }

    #[test]
    fn compass_points() {
        assert_eq!(compass(0.0), "N");
        assert_eq!(compass(359.0), "N");
        assert_eq!(compass(225.0), "SW");
    }

    #[test]
    fn moon_reference() {
        // 2000-01-21 04:40 UTC was a full moon.
        let (name, _, illum) = moon_phase(948_429_600.0);
        assert_eq!(name, "Full moon");
        assert!(illum > 0.97);
    }

    #[test]
    fn wrapping() {
        let w = wrap("one two three four five", 9);
        assert_eq!(w, vec!["one two", "three", "four five"]);
        let w = wrap("a b\nc\n\nd", 20);
        assert_eq!(w, vec!["a b c", "", "d"]);
    }
}
