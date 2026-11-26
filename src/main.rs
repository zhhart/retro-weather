//! weather - a lightweight terminal weather app built on open data.

mod render;

use render::Ctx;
use std::io::IsTerminal;
use std::process::ExitCode;
use weather::api::{AirQuality, Alert, Client};
use weather::config::Config;
use weather::location::{imperial_country, maybe_us, resolve_query, Location};
use weather::util;

const HELP: &str = "\
weather - current conditions, forecasts, air quality and alerts in your terminal

USAGE:
    weather [OPTIONS] [LOCATION]

LOCATION:
    A city name (\"London\", \"Paris, France\", \"Austin, TX\"), a postal code
    (\"10001\"), or coordinates (\"40.71,-74.01\"). If omitted, the saved
    default location is used (see --save).

VIEWS (default: current + 12 h hourly + 7-day + alerts):
    -n, --now              Current conditions only
    -H, --hourly [N]       Hourly forecast for N hours (default 24, max 384)
    -d, --daily [N]        Daily forecast for N days (default 7, max 16)
    -a, --air              Air quality and pollen
    -A, --alerts           Active NWS alerts with full text (US only)
    -f, --full             Everything, with extra detail
    -c, --compact          One-line summary (for status bars / scripts)
    -j, --json             Raw JSON from the data sources

OPTIONS:
    -u, --units <SYSTEM>   metric | imperial (default: imperial for US, else metric)
    -m, --metric           Shortcut for --units metric
    -i, --imperial         Shortcut for --units imperial
        --12h | --24h      Clock format (default: 12h for imperial, else 24h)
        --lat <DEG>        Latitude  (use with --lon)
        --lon <DEG>        Longitude (use with --lat)
    -s, --search <NAME>    List matching places with coordinates
        --save             Save the location (and units/clock flags) as default
        --no-color         Disable colours (also honours NO_COLOR)
        --no-icons         Disable emoji icons
    -h, --help             Show this help
    -V, --version          Show version

DATA SOURCES (free, open, no API key):
    Forecasts    Open-Meteo (open-meteo.com), best-match blend of national
                 weather service models: NOAA GFS/HRRR, ECMWF, DWD ICON,
                 Meteo-France, JMA, Environment Canada GEM and others.
    Places       Open-Meteo geocoding (GeoNames).
    Air quality  Copernicus Atmosphere Monitoring Service (CAMS).
    Alerts       NOAA National Weather Service (api.weather.gov).
    Weather data by Open-Meteo.com, licensed CC BY 4.0.

EXAMPLES:
    weather \"New York\" --save
    weather
    weather -d 14 Tokyo
    weather -H 48 -m \"Berlin, Germany\"
    weather -c 94103
";

#[derive(Default)]
struct Opts {
    location: Vec<String>,
    now: bool,
    hourly: Option<usize>,
    daily: Option<usize>,
    air: bool,
    alerts: bool,
    full: bool,
    compact: bool,
    json: bool,
    units: Option<String>,
    clock: Option<String>,
    lat: Option<f64>,
    lon: Option<f64>,
    search: Option<String>,
    save: bool,
    no_color: bool,
    no_icons: bool,
}

fn parse_args() -> Result<Option<Opts>, String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut o = Opts::default();
    let mut i = 0;

    // Value for a flag that takes a required argument ("--x v" or "--x=v").
    fn req(
        args: &[String],
        i: &mut usize,
        inline: Option<String>,
        flag: &str,
    ) -> Result<String, String> {
        if let Some(v) = inline {
            return Ok(v);
        }
        *i += 1;
        args.get(*i)
            .cloned()
            .ok_or(format!("{flag} requires a value"))
    }
    // Optional numeric value: consumed only if the next arg is a number in range.
    fn opt_num(
        args: &[String],
        i: &mut usize,
        inline: Option<String>,
        max: usize,
        flag: &str,
    ) -> Result<Option<usize>, String> {
        if let Some(v) = inline {
            return v
                .parse::<usize>()
                .ok()
                .filter(|n| (1..=max).contains(n))
                .map(Some)
                .ok_or(format!("{flag} expects a number from 1 to {max}"));
        }
        if let Some(n) = args.get(*i + 1).and_then(|a| a.parse::<usize>().ok()) {
            if (1..=max).contains(&n) {
                *i += 1;
                return Ok(Some(n));
            }
        }
        Ok(None)
    }

    while i < args.len() {
        let a = args[i].clone();
        let (flag, inline) = match a.split_once('=') {
            Some((f, v)) if f.starts_with('-') => (f.to_string(), Some(v.to_string())),
            _ => (a.clone(), None),
        };
        match flag.as_str() {
            "-h" | "--help" => {
                print!("{HELP}");
                return Ok(None);
            }
            "-V" | "--version" => {
                println!("weather {}", env!("CARGO_PKG_VERSION"));
                return Ok(None);
            }
            "-n" | "--now" => o.now = true,
            "-H" | "--hourly" => {
                o.hourly = Some(opt_num(&args, &mut i, inline, 384, "--hourly")?.unwrap_or(24))
            }
            "-d" | "--daily" => {
                o.daily = Some(opt_num(&args, &mut i, inline, 16, "--daily")?.unwrap_or(7))
            }
            "-a" | "--air" => o.air = true,
            "-A" | "--alerts" => o.alerts = true,
            "-f" | "--full" => o.full = true,
            "-c" | "--compact" => o.compact = true,
            "-j" | "--json" => o.json = true,
            "-m" | "--metric" => o.units = Some("metric".into()),
            "-i" | "--imperial" => o.units = Some("imperial".into()),
            "-u" | "--units" => {
                let v = req(&args, &mut i, inline, "--units")?.to_lowercase();
                match v.as_str() {
                    "metric" | "m" | "si" | "c" => o.units = Some("metric".into()),
                    "imperial" | "i" | "us" | "f" => o.units = Some("imperial".into()),
                    _ => {
                        return Err(format!(
                            "unknown unit system '{v}' (use metric or imperial)"
                        ))
                    }
                }
            }
            "--12h" => o.clock = Some("12".into()),
            "--24h" => o.clock = Some("24".into()),
            "--lat" => {
                let v = req(&args, &mut i, inline, "--lat")?;
                o.lat = Some(v.parse().map_err(|_| format!("invalid latitude '{v}'"))?);
            }
            "--lon" => {
                let v = req(&args, &mut i, inline, "--lon")?;
                o.lon = Some(v.parse().map_err(|_| format!("invalid longitude '{v}'"))?);
            }
            "-s" | "--search" => {
                let mut v = req(&args, &mut i, inline, "--search")?;
                // Allow unquoted multi-word searches.
                while let Some(next) = args.get(i + 1).filter(|n| !n.starts_with('-')) {
                    v.push(' ');
                    v.push_str(next);
                    i += 1;
                }
                o.search = Some(v);
            }
            "--save" => o.save = true,
            "--no-color" | "--no-colour" => o.no_color = true,
            "--no-icons" => o.no_icons = true,
            f if f.starts_with('-') && f.len() > 1 && f.parse::<f64>().is_err() => {
                return Err(format!("unknown option '{f}' (see --help)"))
            }
            _ => o.location.push(a),
        }
        i += 1;
    }
    Ok(Some(o))
}

fn resolve(client: &Client, o: &Opts, cfg: &Config) -> Result<Location, String> {
    if let (Some(lat), Some(lon)) = (o.lat, o.lon) {
        return Ok(Location {
            name: format!("{lat:.4}, {lon:.4}"),
            lat,
            lon,
            country_code: None,
        });
    }
    if o.lat.is_some() || o.lon.is_some() {
        return Err("--lat and --lon must be used together".into());
    }
    let q = o.location.join(" ");
    if !q.trim().is_empty() {
        return resolve_query(client, &q);
    }
    match (cfg.lat, cfg.lon) {
        (Some(lat), Some(lon)) => Ok(Location {
            name: cfg
                .name
                .clone()
                .unwrap_or_else(|| format!("{lat:.4}, {lon:.4}")),
            lat,
            lon,
            country_code: cfg.country_code.clone(),
        }),
        _ => Err("no location given and no default saved.\n  \
                  Try: weather \"London\"   or   weather \"Austin, TX\" --save"
            .into()),
    }
}

fn search(client: &Client, ctx: &Ctx, q: &str) -> Result<(), String> {
    let results = client.geocode(q, 10)?;
    if results.is_empty() {
        println!("No places found for '{q}'.");
        return Ok(());
    }
    for p in results {
        let pop = p
            .population
            .map(|n| format!("pop. {n}"))
            .unwrap_or_default();
        println!(
            "  {}  {}  {}",
            util::pad(&ctx.bold(&p.display_name()), 48),
            util::pad(&format!("{:.4},{:.4}", p.latitude, p.longitude), 20),
            ctx.dim(&format!("{} {pop}", p.timezone.clone().unwrap_or_default()))
        );
    }
    println!(
        "{}",
        ctx.dim("\nUse coordinates directly, e.g. weather 51.5085,-0.1257")
    );
    Ok(())
}

fn join<T>(h: std::thread::ScopedJoinHandle<'_, Result<T, String>>) -> Result<T, String> {
    h.join()
        .unwrap_or_else(|_| Err("worker thread failed".into()))
}

fn raw<T>(r: &Option<Result<(T, String), String>>) -> String {
    match r {
        Some(Ok((_, s))) => s.clone(),
        _ => "null".into(),
    }
}

fn run() -> Result<(), String> {
    let Some(o) = parse_args()? else {
        return Ok(());
    };
    let mut cfg = Config::load();
    let client = Client::new();

    let color = !o.no_color
        && std::env::var_os("NO_COLOR").is_none()
        && std::io::stdout().is_terminal()
        && !o.json;
    let width = std::env::var("COLUMNS")
        .ok()
        .and_then(|c| c.parse().ok())
        .unwrap_or(80usize);

    if let Some(q) = &o.search {
        let ctx = Ctx {
            color,
            icons: false,
            clock12: false,
            imperial: false,
            width,
        };
        return search(&client, &ctx, q);
    }

    let loc = resolve(&client, &o, &cfg)?;
    let imperial = match o.units.as_deref().or(cfg.units.as_deref()) {
        Some(u) => u == "imperial",
        None => imperial_country(loc.country_code.as_deref()),
    };
    let clock12 = match o.clock.as_deref().or(cfg.clock.as_deref()) {
        Some(c) => c == "12",
        None => imperial,
    };
    let ctx = Ctx {
        color,
        icons: !o.no_icons,
        clock12,
        imperial,
        width,
    };

    if o.save {
        cfg.name = Some(loc.name.clone());
        cfg.lat = Some(loc.lat);
        cfg.lon = Some(loc.lon);
        cfg.country_code = loc.country_code.clone();
        if o.units.is_some() {
            cfg.units = o.units.clone();
        }
        if o.clock.is_some() {
            cfg.clock = o.clock.clone();
        }
        let p = cfg.save()?;
        eprintln!(
            "{}",
            ctx.dim(&format!(
                "Saved default location '{}' to {}",
                loc.name,
                p.display()
            ))
        );
    }

    // Decide which sections to show.
    let explicit = o.now || o.hourly.is_some() || o.daily.is_some() || o.air || o.alerts;
    let (show_now, hourly, daily, show_air, show_alerts) = if o.compact {
        (false, None, None, false, false)
    } else if o.full {
        (
            true,
            Some(o.hourly.unwrap_or(24)),
            Some(o.daily.unwrap_or(10)),
            true,
            true,
        )
    } else if explicit {
        (o.now, o.hourly, o.daily, o.air, o.alerts)
    } else {
        (true, Some(12), Some(7), false, true)
    };
    let want_air = show_air || show_now || o.json;
    let want_alerts = (show_alerts || o.json) && maybe_us(&loc);

    let hours_needed = hourly.map(|h| h + 24).unwrap_or(0);
    let days = daily
        .unwrap_or(1)
        .max(hours_needed.div_ceil(24))
        .clamp(1, 16) as u32;

    // Fetch all sources concurrently.
    type R<T> = Option<Result<T, String>>;
    let (fc, aq, al): (
        Result<_, String>,
        R<(AirQuality, String)>,
        R<(Vec<Alert>, String)>,
    ) = std::thread::scope(|s| {
        let air = want_air.then(|| s.spawn(|| client.air_quality(loc.lat, loc.lon)));
        let alr = want_alerts.then(|| s.spawn(|| client.nws_alerts(loc.lat, loc.lon)));
        let fc = client.forecast(loc.lat, loc.lon, imperial, days);
        (fc, air.map(join), alr.map(join))
    });
    let (forecast, forecast_raw) = fc?;

    if o.json {
        let esc = serde_json::to_string(&loc.name).unwrap_or_default();
        println!(
            "{{\"location\":{{\"name\":{esc},\"latitude\":{},\"longitude\":{}}},\"forecast\":{},\"air_quality\":{},\"nws_alerts\":{}}}",
            loc.lat,
            loc.lon,
            forecast_raw.trim(),
            raw(&aq).trim(),
            raw(&al).trim()
        );
        return Ok(());
    }

    if o.compact {
        println!("{}", render::compact(&ctx, &loc.name, &forecast));
        return Ok(());
    }

    let mut out = render::header(&ctx, &loc.name, &forecast);
    let aq_ok = match &aq {
        Some(Ok((a, _))) => Some(a),
        _ => None,
    };
    if show_now {
        out.push('\n');
        out.push_str(&render::current(&ctx, &forecast, aq_ok));
    }
    if show_alerts {
        match &al {
            Some(Ok((alerts, _))) => {
                // In the default view, only show the section when something is active.
                if !alerts.is_empty() || o.alerts || o.full {
                    out.push_str(&render::alerts(&ctx, alerts, o.alerts || o.full));
                }
            }
            Some(Err(e)) => out.push_str(&ctx.dim(&format!("\n   NWS alerts unavailable: {e}\n"))),
            None if o.alerts => out.push_str(&ctx.dim(
                "\n   Weather alerts are provided by NOAA/NWS and cover US locations only.\n",
            )),
            None => {}
        }
    }
    if let Some(h) = hourly {
        out.push_str(&render::hourly(&ctx, &forecast, h));
    }
    if let Some(d) = daily {
        out.push_str(&render::daily(&ctx, &forecast, d, o.full));
    }
    if show_air {
        match &aq {
            Some(Ok((a, _))) => out.push_str(&render::air(&ctx, a)),
            Some(Err(e)) => out.push_str(&ctx.dim(&format!("\n   Air quality unavailable: {e}\n"))),
            None => {}
        }
    }
    out.push_str(&ctx.dim("\n Data: Open-Meteo.com (CC BY 4.0), CAMS, NOAA/NWS\n"));
    print!("{out}");
    Ok(())
}

/// Turn on ANSI escape processing in the legacy Windows console (conhost).
#[cfg(windows)]
fn enable_ansi() {
    type Handle = *mut std::ffi::c_void;
    extern "system" {
        fn GetStdHandle(n: u32) -> Handle;
        fn GetConsoleMode(h: Handle, mode: *mut u32) -> i32;
        fn SetConsoleMode(h: Handle, mode: u32) -> i32;
        fn SetConsoleOutputCP(cp: u32) -> i32;
    }
    const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
    const ENABLE_VIRTUAL_TERMINAL_PROCESSING: u32 = 0x0004;
    // SAFETY: plain Win32 calls on the process's own stdout handle.
    unsafe {
        SetConsoleOutputCP(65001); // UTF-8 for degree signs and box characters
        let h = GetStdHandle(STD_OUTPUT_HANDLE);
        let mut mode = 0;
        if GetConsoleMode(h, &mut mode) != 0 {
            SetConsoleMode(h, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING);
        }
    }
}

fn main() -> ExitCode {
    #[cfg(windows)]
    enable_ansi();
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("weather: {e}");
            ExitCode::FAILURE
        }
    }
}
