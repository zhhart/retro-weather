//! The "System" look: the app built from the operating system's own
//! controls (GTK 4 / libadwaita on Linux, Win32 on Windows, AppKit on macOS).
//!
//! `ui` describes screens, `shell` builds them from the shared app core and
//! handles what the user does, `canvas` + `raster` paint the custom-drawn
//! parts (map, charts, holiday scenes, icons) into bitmaps, and each platform
//! module turns the descriptions into real controls.

#![allow(dead_code)]

pub mod canvas;
pub mod raster;
pub mod shell;
pub mod ui;

#[cfg(target_os = "macos")]
mod mac;
#[cfg(windows)]
mod win;

use crate::theme;

/// With `WEATHER_WINDOW_INFO` set, print a window's screen rectangle
/// (top-left origin, points) whenever it changes, so scripts can capture it.
pub fn report_window(name: &str, x: f64, y: f64, w: f64, h: f64) {
    use std::cell::RefCell;
    use std::collections::HashMap;
    thread_local! {
        static LAST: RefCell<HashMap<String, (i64, i64, i64, i64)>> = RefCell::new(HashMap::new());
    }
    if std::env::var_os("WEATHER_WINDOW_INFO").is_none() {
        return;
    }
    let r = (
        x.round() as i64,
        y.round() as i64,
        w.round() as i64,
        h.round() as i64,
    );
    let changed = LAST.with(|l| l.borrow_mut().insert(name.to_string(), r) != Some(r));
    if changed {
        eprintln!("WINDOW {name} {} {} {} {}", r.0, r.1, r.2, r.3);
    }
}

/// Whether to start in the System look: it is the default unless a retro
/// theme was chosen (`WEATHER_RETRO=1` forces the retro app).
pub fn wanted(theme_arg: Option<&str>) -> bool {
    if std::env::var_os("WEATHER_RETRO").is_some() {
        return false;
    }
    let cfg_theme = weather::config::Config::load().theme;
    match theme_arg.map(String::from).or(cfg_theme) {
        None => true,
        // Big Sur was replaced by the System look.
        Some(t) => t == theme::SYSTEM || t == "mac-bigsur",
    }
}

/// Run the native front end. Ok(exit code) when it ran; Err(reason) when it
/// could not start, so the caller can fall back to a retro theme.
pub fn start(initial: Option<String>) -> Result<i32, String> {
    #[cfg(target_os = "macos")]
    {
        mac::run(initial)
    }
    #[cfg(windows)]
    {
        win::run(initial)
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        start_gtk(initial)
    }
}

/// Linux: the GTK front end is a separate program (`weather-gui-gtk`) so the
/// retro app still starts on systems without GTK 4 / libadwaita.
#[cfg(all(unix, not(target_os = "macos")))]
fn start_gtk(initial: Option<String>) -> Result<i32, String> {
    use std::os::unix::process::ExitStatusExt;
    use std::time::{Duration, Instant};
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let gtk = exe.with_file_name("weather-gui-gtk");
    if !gtk.exists() {
        return Err(
            "The System look is not installed (weather-gui-gtk is missing); using a retro theme."
                .into(),
        );
    }
    let mut cmd = std::process::Command::new(&gtk);
    if let Some(q) = initial {
        cmd.arg(q);
    }
    let started = Instant::now();
    let status = cmd
        .status()
        .map_err(|e| format!("Could not start the System look ({e}); using a retro theme."))?;
    if let Some(code) = status.code() {
        // 127: the dynamic loader could not find GTK / libadwaita.
        // 3: GTK could not open a display or libadwaita is too old.
        if code == 127 || code == 3 {
            return Err(
                "The System look needs GTK 4.14 and libadwaita 1.5 or newer; using a retro theme."
                    .into(),
            );
        }
        if code == 0 || started.elapsed() > Duration::from_secs(5) {
            return Ok(code);
        }
    } else if started.elapsed() > Duration::from_secs(5) {
        return Ok(128 + status.signal().unwrap_or(0));
    }
    Err("The System look stopped unexpectedly; using a retro theme.".into())
}
