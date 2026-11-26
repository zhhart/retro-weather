//! Terminal rendering of forecast data.

use weather::api::{at, AirQuality, Alert, Forecast, Num};
use weather::util::*;

pub struct Ctx {
    pub color: bool,
    pub icons: bool,
    pub clock12: bool,
    pub imperial: bool,
    pub width: usize,
}

impl Ctx {
    pub fn paint(&self, code: &str, s: &str) -> String {
        if self.color {
            format!("\x1b[{code}m{s}\x1b[0m")
        } else {
            s.to_string()
        }
    }
    pub fn bold(&self, s: &str) -> String {
        self.paint("1", s)
    }
    pub fn dim(&self, s: &str) -> String {
        self.paint("2", s)
    }
    fn heading(&self, s: &str) -> String {
        self.paint("1;36", s)
    }

    fn celsius(&self, v: f64) -> f64 {
        if self.imperial {
            (v - 32.0) * 5.0 / 9.0
        } else {
            v
        }
    }

    /// Temperature with colour by value, e.g. "48°".
    pub fn temp(&self, v: Num) -> String {
        match v {
            None => "--".into(),
            Some(t) => {
                let c = self.celsius(t);
                let code = match c {
                    c if c <= -10.0 => "38;5;111",
                    c if c <= 0.0 => "38;5;39",
                    c if c < 10.0 => "38;5;51",
                    c if c < 20.0 => "38;5;48",
                    c if c < 27.0 => "38;5;226",
                    c if c < 33.0 => "38;5;208",
                    _ => "38;5;196",
                };
                // Avoid printing "-0°" for values like -0.3.
                let r = t.round();
                let r = if r == 0.0 { 0.0 } else { r };
                self.paint(code, &format!("{r:.0}°"))
            }
        }
    }

    pub fn temp_unit(&self) -> &'static str {
        if self.imperial {
            "F"
        } else {
            "C"
        }
    }
    pub fn wind_unit(&self) -> &'static str {
        if self.imperial {
            "mph"
        } else {
            "km/h"
        }
    }

    pub fn wind(&self, speed: Num, dir: Num) -> String {
        match speed {
            None => "--".into(),
            Some(s) => {
                let d = dir.map(|d| format!(" {}", compass(d))).unwrap_or_default();
                let a = match (self.icons, dir) {
                    (true, Some(d)) => format!(" {}", wind_arrow(d)),
                    _ => String::new(),
                };
                format!("{:.0} {}{d}{a}", s, self.wind_unit())
            }
        }
    }

    pub fn precip(&self, v: Num) -> String {
        match v {
            None => "--".into(),
            Some(p) if self.imperial => format!("{p:.2} in"),
            Some(p) => format!("{p:.1} mm"),
        }
    }

    pub fn snow(&self, v: f64) -> String {
        if self.imperial {
            format!("{v:.1} in")
        } else {
            format!("{v:.1} cm")
        }
    }

    pub fn pct(&self, v: Num) -> String {
        v.map(|p| format!("{p:.0}%")).unwrap_or_else(|| "--".into())
    }

    fn rain_pct(&self, v: Num) -> String {
        match v {
            None => "--".into(),
            Some(p) => {
                let s = format!("{p:.0}%");
                match p {
                    p if p >= 70.0 => self.paint("1;34", &s),
                    p if p >= 40.0 => self.paint("34", &s),
                    p if p >= 15.0 => self.paint("36", &s),
                    _ => self.dim(&s),
                }
            }
        }
    }

    fn uv(&self, v: Num) -> String {
        match v {
            None => "--".into(),
            Some(u) => {
                let s = format!("{u:.0}");
                let code = match u {
                    u if u < 3.0 => "32",
                    u if u < 6.0 => "33",
                    u if u < 8.0 => "38;5;208",
                    u if u < 11.0 => "31",
                    _ => "35",
                };
                self.paint(code, &s)
            }
        }
    }

    pub fn icon(&self, code: Num, is_day: bool) -> String {
        if !self.icons {
            return String::new();
        }
        let (_, d, n) = wmo(code);
        format!("{} ", if is_day { d } else { n })
    }

    fn conditions(&self, code: Num, is_day: bool) -> String {
        format!("{}{}", self.icon(code, is_day), wmo(code).0)
    }

    fn aqi_colored(&self, aqi: f64, us: bool) -> String {
        let s = format!("{aqi:.0}");
        let level = if us {
            match aqi {
                a if a <= 50.0 => 0,
                a if a <= 100.0 => 1,
                a if a <= 150.0 => 2,
                a if a <= 200.0 => 3,
                a if a <= 300.0 => 4,
                _ => 5,
            }
        } else {
            match aqi {
                a if a <= 20.0 => 0,
                a if a <= 40.0 => 0,
                a if a <= 60.0 => 1,
                a if a <= 80.0 => 2,
                a if a <= 100.0 => 3,
                _ => 4,
            }
        };
        let code = ["32", "33", "38;5;208", "31", "35", "38;5;88"][level];
        self.paint(code, &s)
    }
}

fn kv(ctx: &Ctx, label: &str, value: String) -> String {
    format!("{} {}", ctx.dim(&pad(label, 12)), value)
}

fn two_col(ctx: &Ctx, a: (&str, String), b: Option<(&str, String)>) -> String {
    let left = kv(ctx, a.0, a.1);
    match b {
        Some(b) => format!("   {}{}", pad(&left, 36), kv(ctx, b.0, b.1)),
        None => format!("   {left}"),
    }
}

fn hourly_start(f: &Forecast) -> usize {
    f.hourly_start()
}

fn today_index(f: &Forecast) -> usize {
    f.today_index()
}

// ------------------------------------------------------------------ header

pub fn header(ctx: &Ctx, name: &str, f: &Forecast) -> String {
    let lat = format!(
        "{:.2}°{}",
        f.latitude.abs(),
        if f.latitude >= 0.0 { "N" } else { "S" }
    );
    let lon = format!(
        "{:.2}°{}",
        f.longitude.abs(),
        if f.longitude >= 0.0 { "E" } else { "W" }
    );
    let elev = f
        .elevation
        .map(|e| {
            if ctx.imperial {
                format!(", {:.0} ft", e * 3.28084)
            } else {
                format!(", {e:.0} m")
            }
        })
        .unwrap_or_default();
    let tz = f.timezone_abbreviation.clone().unwrap_or_default();
    format!(
        "\n {}  {}\n {}\n",
        ctx.paint("1;37", name),
        ctx.dim(&format!("({lat}, {lon}{elev})")),
        ctx.dim(&format!(
            "{} {} {} ({})",
            fmt_day(&f.current.time),
            fmt_time(&f.current.time, ctx.clock12).trim(),
            tz,
            f.timezone
        )),
    )
}

// ----------------------------------------------------------------- current

pub fn current(ctx: &Ctx, f: &Forecast, aq: Option<&AirQuality>) -> String {
    let c = &f.current;
    let is_day = c.is_day.unwrap_or(1.0) > 0.5;
    let di = today_index(f);
    let d = &f.daily;
    let mut out = Vec::new();

    out.push(format!(
        "   {}{}",
        ctx.icon(c.weather_code, is_day),
        ctx.bold(wmo(c.weather_code).0)
    ));
    out.push(format!(
        "   {}{}   {} {}{}     {} {}  {} {}",
        ctx.paint("1", &ctx.temp(c.temperature_2m)),
        ctx.temp_unit(),
        ctx.dim("feels like"),
        ctx.temp(c.apparent_temperature),
        ctx.temp_unit(),
        ctx.dim("H"),
        ctx.temp(at(&d.temperature_2m_max, di)),
        ctx.dim("L"),
        ctx.temp(at(&d.temperature_2m_min, di)),
    ));
    out.push(String::new());

    let gusts = c
        .wind_gusts_10m
        .map(|g| format!(", gusts {:.0} {}", g, ctx.wind_unit()))
        .unwrap_or_default();
    out.push(two_col(
        ctx,
        (
            "Wind",
            format!(
                "{}{gusts}",
                ctx.wind(c.wind_speed_10m, c.wind_direction_10m)
            ),
        ),
        None,
    ));
    out.push(two_col(
        ctx,
        ("Humidity", ctx.pct(c.relative_humidity_2m)),
        Some((
            "Dew point",
            format!("{}{}", ctx.temp(c.dew_point_2m), ctx.temp_unit()),
        )),
    ));

    let pressure = match c.pressure_msl {
        None => "--".into(),
        Some(p) if ctx.imperial => format!("{:.2} inHg", p * 0.0295300),
        Some(p) => format!("{p:.0} hPa"),
    };
    out.push(two_col(
        ctx,
        ("Pressure", pressure),
        Some(("Cloud cover", ctx.pct(c.cloud_cover))),
    ));

    let vis_unit = f
        .current_units
        .get("visibility")
        .map(String::as_str)
        .unwrap_or("m");
    let vis = match c.visibility {
        None => "--".into(),
        Some(v) => {
            let meters = if vis_unit == "ft" { v * 0.3048 } else { v };
            if ctx.imperial {
                format!("{:.1} mi", meters / 1609.344)
            } else {
                format!("{:.1} km", meters / 1000.0)
            }
        }
    };
    let uv = c
        .uv_index
        .map(|u| format!("{} ({})", ctx.uv(Some(u)), uv_category(u)))
        .unwrap_or_else(|| "--".into());
    out.push(two_col(ctx, ("Visibility", vis), Some(("UV index", uv))));

    let mut precip_now = ctx.precip(c.precipitation);
    if let Some(s) = c.snowfall.filter(|s| *s > 0.0) {
        precip_now.push_str(&format!(" (snow {})", ctx.snow(s)));
    }
    let today_precip = format!(
        "{} / {}",
        ctx.rain_pct(at(&d.precipitation_probability_max, di)),
        ctx.precip(at(&d.precipitation_sum, di))
    );
    out.push(two_col(
        ctx,
        ("Precip now", precip_now),
        Some(("Today", today_precip)),
    ));

    let sunrise = d
        .sunrise
        .get(di)
        .cloned()
        .flatten()
        .map(|s| fmt_time(&s, ctx.clock12).trim().to_string())
        .unwrap_or_else(|| "--".into());
    let sunset = d
        .sunset
        .get(di)
        .cloned()
        .flatten()
        .map(|s| fmt_time(&s, ctx.clock12).trim().to_string())
        .unwrap_or_else(|| "--".into());
    out.push(two_col(ctx, ("Sunrise", sunrise), Some(("Sunset", sunset))));
    let daylight = at(&d.daylight_duration, di)
        .map(fmt_duration)
        .unwrap_or_else(|| "--".into());
    let (mname, micon, millum) = moon_phase(now_unix());
    let moon = if ctx.icons {
        format!("{micon} {mname} ({:.0}%)", millum * 100.0)
    } else {
        format!("{mname} ({:.0}% lit)", millum * 100.0)
    };
    out.push(two_col(ctx, ("Daylight", daylight), Some(("Moon", moon))));

    if let Some(a) = aq {
        if let Some(v) = a.current.us_aqi {
            out.push(two_col(
                ctx,
                (
                    "Air quality",
                    format!(
                        "{} US AQI ({})",
                        ctx.aqi_colored(v, true),
                        us_aqi_category(v)
                    ),
                ),
                None,
            ));
        }
    }
    out.join("\n") + "\n"
}

// ------------------------------------------------------------------ hourly

pub fn hourly(ctx: &Ctx, f: &Forecast, hours: usize) -> String {
    let h = &f.hourly;
    let start = hourly_start(f);
    let end = (start + hours).min(h.time.len());
    if start >= end {
        return format!("\n {}\n   no hourly data\n", ctx.heading("Hourly forecast"));
    }
    let mut out = vec![format!(
        "\n {}",
        ctx.heading(&format!("Hourly forecast ({} h)", end - start))
    )];

    let temps: Vec<f64> = (start..end)
        .filter_map(|i| at(&h.temperature_2m, i))
        .collect();
    if temps.len() > 2 {
        let lo = temps.iter().cloned().fold(f64::MAX, f64::min);
        let hi = temps.iter().cloned().fold(f64::MIN, f64::max);
        let spark: String = sparkline(&temps)
            .chars()
            .take(ctx.width.saturating_sub(30))
            .collect();
        out.push(format!(
            "   {} {}  {} {} to {}",
            ctx.dim("Trend"),
            ctx.paint("33", &spark),
            ctx.dim("range"),
            ctx.temp(Some(lo)),
            ctx.temp(Some(hi))
        ));
    }
    out.push(ctx.dim(&format!(
        "   {}{}{}{}{}{}{}{}{}",
        pad("Time", 8),
        rpad("Temp", 5),
        rpad("Feels", 7),
        rpad("Rain", 6),
        rpad("Precip", 10),
        "   ",
        pad("Wind", 18),
        pad("Hum", 6),
        "UV  Conditions"
    )));

    let mut last_day = h.time[start].get(0..10).unwrap_or("").to_string();
    for i in start..end {
        let t = &h.time[i];
        let day = t.get(0..10).unwrap_or("");
        if day != last_day {
            out.push(ctx.dim(&format!("   ── {} ──", fmt_day(day))));
            last_day = day.to_string();
        }
        let is_day = at(&h.is_day, i).unwrap_or(1.0) > 0.5;
        let mut precip = ctx.precip(at(&h.precipitation, i));
        if at(&h.snowfall, i).unwrap_or(0.0) > 0.0 {
            precip = format!("{}*", ctx.snow(at(&h.snowfall, i).unwrap_or(0.0)));
        }
        out.push(format!(
            "   {}{}{}{}{}   {}{}{}  {}",
            pad(&fmt_hour(t, ctx.clock12), 8),
            rpad(&ctx.temp(at(&h.temperature_2m, i)), 5),
            rpad(&ctx.temp(at(&h.apparent_temperature, i)), 7),
            rpad(&ctx.rain_pct(at(&h.precipitation_probability, i)), 6),
            rpad(&precip, 10),
            pad(
                &ctx.wind(at(&h.wind_speed_10m, i), at(&h.wind_direction_10m, i)),
                18
            ),
            pad(&ctx.pct(at(&h.relative_humidity_2m, i)), 6),
            pad(&ctx.uv(at(&h.uv_index, i)), 2),
            ctx.conditions(at(&h.weather_code, i), is_day),
        ));
    }
    if (start..end).any(|i| at(&h.snowfall, i).unwrap_or(0.0) > 0.0) {
        out.push(ctx.dim("   * snowfall amount"));
    }
    out.join("\n") + "\n"
}

// ------------------------------------------------------------------- daily

pub fn daily(ctx: &Ctx, f: &Forecast, days: usize, detail: bool) -> String {
    let d = &f.daily;
    let start = today_index(f);
    let end = (start + days).min(d.time.len());
    let mut out = vec![format!(
        "\n {}",
        ctx.heading(&format!("{}-day forecast", end - start))
    )];

    let lo = (start..end)
        .filter_map(|i| at(&d.temperature_2m_min, i))
        .fold(f64::MAX, f64::min);
    let hi = (start..end)
        .filter_map(|i| at(&d.temperature_2m_max, i))
        .fold(f64::MIN, f64::max);
    const BAR: usize = 16;

    out.push(ctx.dim(&format!(
        "   {}{}  {}  {}{}{}   {}{}",
        pad("Day", 11),
        rpad("Low", 4),
        pad("", BAR),
        pad("High", 5),
        rpad("Rain", 5),
        rpad("Precip", 10),
        pad("Wind", 15),
        "UV  Conditions"
    )));

    for i in start..end {
        let date = &d.time[i];
        let label = if i == start {
            "Today".to_string()
        } else if i == start + 1 {
            "Tomorrow".to_string()
        } else {
            fmt_day(date)
        };
        let tmin = at(&d.temperature_2m_min, i);
        let tmax = at(&d.temperature_2m_max, i);
        let bar = match (tmin, tmax) {
            (Some(a), Some(b)) if hi > lo => {
                let s = (((a - lo) / (hi - lo)) * (BAR - 1) as f64).round() as usize;
                let e = (((b - lo) / (hi - lo)) * (BAR - 1) as f64).round() as usize;
                let mut bar = String::new();
                bar.push_str(&ctx.dim(&"·".repeat(s)));
                bar.push_str(&ctx.paint("33", &"━".repeat(e.saturating_sub(s) + 1)));
                bar.push_str(&ctx.dim(&"·".repeat(BAR.saturating_sub(e + 1))));
                bar
            }
            _ => " ".repeat(BAR),
        };
        let mut precip = ctx.precip(at(&d.precipitation_sum, i));
        if let Some(s) = at(&d.snowfall_sum, i).filter(|s| *s > 0.0) {
            precip = format!("{}*", ctx.snow(s));
        }
        out.push(format!(
            "   {}{}  {}  {}{}{}   {}{}  {}",
            pad(&label, 11),
            rpad(&ctx.temp(tmin), 4),
            bar,
            pad(&ctx.temp(tmax), 5),
            rpad(&ctx.rain_pct(at(&d.precipitation_probability_max, i)), 5),
            rpad(&precip, 10),
            pad(
                &ctx.wind(
                    at(&d.wind_speed_10m_max, i),
                    at(&d.wind_direction_10m_dominant, i)
                ),
                15
            ),
            pad(&ctx.uv(at(&d.uv_index_max, i)), 2),
            ctx.conditions(at(&d.weather_code, i), true),
        ));
        if detail {
            let sr = d.sunrise.get(i).cloned().flatten().unwrap_or_default();
            let ss = d.sunset.get(i).cloned().flatten().unwrap_or_default();
            let mut parts = vec![
                format!(
                    "feels {}/{}",
                    ctx.temp(at(&d.apparent_temperature_min, i)),
                    ctx.temp(at(&d.apparent_temperature_max, i))
                ),
                format!(
                    "sun {} to {}",
                    fmt_time(&sr, ctx.clock12).trim(),
                    fmt_time(&ss, ctx.clock12).trim()
                ),
            ];
            if let Some(dl) = at(&d.daylight_duration, i) {
                parts.push(format!("daylight {}", fmt_duration(dl)));
            }
            if let Some(g) = at(&d.wind_gusts_10m_max, i) {
                parts.push(format!("gusts {:.0} {}", g, ctx.wind_unit()));
            }
            if let Some(ph) = at(&d.precipitation_hours, i).filter(|p| *p > 0.0) {
                parts.push(format!("{ph:.0} h of precip"));
            }
            out.push(format!(
                "   {}{}",
                " ".repeat(11),
                ctx.dim(&parts.join(" · "))
            ));
        }
    }
    if (start..end).any(|i| at(&d.snowfall_sum, i).unwrap_or(0.0) > 0.0) {
        out.push(ctx.dim("   * snowfall amount"));
    }
    out.join("\n") + "\n"
}

// ------------------------------------------------------------- air quality

pub fn air(ctx: &Ctx, a: &AirQuality) -> String {
    let c = &a.current;
    let u = |k: &str| a.current_units.get(k).cloned().unwrap_or_default();
    let mut out = vec![format!(
        "\n {}",
        ctx.heading("Air quality (Copernicus CAMS)")
    )];

    // Maximum forecast AQI over the next 24 hours.
    let now_key = c.time.get(0..13).unwrap_or("");
    let start = a
        .hourly
        .time
        .iter()
        .position(|t| t.get(0..13).map(|h| h >= now_key).unwrap_or(false))
        .unwrap_or(0);
    let max24 = |v: &[Num]| {
        (start..(start + 24).min(v.len()))
            .filter_map(|i| at(v, i))
            .fold(None, |m: Option<f64>, x| Some(m.map_or(x, |m| m.max(x))))
    };

    if let Some(v) = c.us_aqi {
        let mut s = format!("{} {}", ctx.aqi_colored(v, true), us_aqi_category(v));
        if let Some(m) = max24(&a.hourly.us_aqi) {
            s.push_str(&ctx.dim(&format!("   (24 h peak {m:.0}, {})", us_aqi_category(m))));
        }
        out.push(format!("   {}", kv(ctx, "US AQI", s)));
    }
    if let Some(v) = c.european_aqi {
        let mut s = format!("{} {}", ctx.aqi_colored(v, false), eu_aqi_category(v));
        if let Some(m) = max24(&a.hourly.european_aqi) {
            s.push_str(&ctx.dim(&format!("   (24 h peak {m:.0}, {})", eu_aqi_category(m))));
        }
        out.push(format!("   {}", kv(ctx, "European AQI", s)));
    }
    let pollutants = [
        ("PM2.5", c.pm2_5, "pm2_5"),
        ("PM10", c.pm10, "pm10"),
        ("Ozone", c.ozone, "ozone"),
        ("NO2", c.nitrogen_dioxide, "nitrogen_dioxide"),
        ("SO2", c.sulphur_dioxide, "sulphur_dioxide"),
        ("CO", c.carbon_monoxide, "carbon_monoxide"),
    ];
    let cells: Vec<(&str, String)> = pollutants
        .iter()
        .filter_map(|(n, v, k)| v.map(|v| (*n, format!("{v:.1} {}", u(k)))))
        .collect();
    for pair in cells.chunks(2) {
        out.push(two_col(
            ctx,
            (pair[0].0, pair[0].1.clone()),
            pair.get(1).map(|p| (p.0, p.1.clone())),
        ));
    }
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
    if pol.is_empty() {
        out.push(format!(
            "   {}",
            kv(ctx, "Pollen", ctx.dim("not available here (Europe only)"))
        ));
    } else {
        out.push(format!(
            "   {}",
            kv(
                ctx,
                "Pollen",
                format!("{} {}", pol.join(", "), ctx.dim("grains/m³"))
            )
        ));
    }
    out.join("\n") + "\n"
}

// ------------------------------------------------------------------ alerts

fn indent(l: &str) -> String {
    if l.is_empty() {
        String::new()
    } else {
        format!("      {l}")
    }
}

pub fn alerts(ctx: &Ctx, alerts: &[Alert], full: bool) -> String {
    let mut out = vec![format!("\n {}", ctx.heading("Weather alerts (NOAA / NWS)"))];
    if alerts.is_empty() {
        out.push(format!("   {}", ctx.paint("32", "No active alerts.")));
        return out.join("\n") + "\n";
    }
    let wrap_w = ctx.width.saturating_sub(8).max(30);
    for a in alerts {
        let sev = a.severity.clone().unwrap_or_else(|| "Unknown".into());
        let code = match sev.as_str() {
            "Extreme" => "1;35",
            "Severe" => "1;31",
            "Moderate" => "1;33",
            _ => "1;36",
        };
        let until = a
            .ends
            .as_ref()
            .or(a.expires.as_ref())
            .map(|t| format!("  until {}", fmt_datetime(t, ctx.clock12)))
            .unwrap_or_default();
        let warn = if ctx.icons { "⚠️  " } else { "! " };
        out.push(format!(
            "   {}{} {}{}",
            warn,
            ctx.paint(code, &a.event),
            ctx.dim(&format!("[{sev}]")),
            ctx.dim(&until)
        ));
        if let Some(h) = &a.headline {
            for l in wrap(h, wrap_w) {
                out.push(format!("      {l}"));
            }
        }
        if full {
            if let Some(d) = &a.description {
                out.push(String::new());
                for l in wrap(d, wrap_w) {
                    out.push(indent(&l));
                }
            }
            if let Some(i) = &a.instruction {
                out.push(String::new());
                out.push(format!("      {}", ctx.bold("What to do:")));
                for l in wrap(i, wrap_w) {
                    out.push(indent(&l));
                }
            }
            if let Some(area) = &a.area_desc {
                for l in wrap(&format!("Areas: {area}"), wrap_w) {
                    out.push(format!("      {}", ctx.dim(&l)));
                }
            }
            if let Some(s) = &a.sender_name {
                out.push(format!("      {}", ctx.dim(&format!("Issued by {s}"))));
            }
            out.push(String::new());
        }
    }
    if !full {
        out.push(ctx.dim("   Use --alerts for full alert text and instructions."));
    }
    out.join("\n") + "\n"
}

// ----------------------------------------------------------------- compact

pub fn compact(ctx: &Ctx, name: &str, f: &Forecast) -> String {
    let c = &f.current;
    let is_day = c.is_day.unwrap_or(1.0) > 0.5;
    let di = today_index(f);
    format!(
        "{}: {}{}{} (feels {}{}), {}, H {} L {}, rain {}, wind {}",
        name,
        ctx.icon(c.weather_code, is_day),
        ctx.temp(c.temperature_2m),
        ctx.temp_unit(),
        ctx.temp(c.apparent_temperature),
        ctx.temp_unit(),
        wmo(c.weather_code).0,
        ctx.temp(at(&f.daily.temperature_2m_max, di)),
        ctx.temp(at(&f.daily.temperature_2m_min, di)),
        ctx.pct(at(&f.daily.precipitation_probability_max, di)),
        ctx.wind(c.wind_speed_10m, c.wind_direction_10m),
    )
}
