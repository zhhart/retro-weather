# weather

A lightweight weather app written in Rust, in two forms that share one data layer:

- `weather`: terminal app (~1.9 MB)
- `weather-gui`: desktop app (~5.9 MB) with retro skeuomorphic themes

No API key or account needed.

![XP Blue theme](screenshots/xp-blue-overview.png)

## Desktop app (`weather-gui`)

Every widget is hand-painted (gradients, glossy buttons, 3D bevels, vector weather icons), so the
look is the same on Windows, macOS and Linux. The window draws its own title bar and frame: drag the
title bar to move it, double-click to maximise, and drag the edges to resize.

**Themes** (Theme menu, top right, or Settings; your choice is remembered):

| Group | Themes |
|---|---|
| Windows XP style | XP Blue, XP Olive Green, XP Silver |
| Windows Vista / 7 style | Aero Sky, Aero Twilight, Aero Leaf (translucent glass frame where the desktop supports transparency) |
| Windows 95 style | Classic 95 Standard, Teal, Desert, Eggplant, Brick, Rose, Spruce |
| TV weather broadcast style | Local Forecast 2000s, Local Forecast 90s (with a scrolling "Weather Update" ticker and station clock) |

**Icons match the theme style.** Weather icons, toolbar and menu icons, alert/info/error icons, the
moon phase, wind arrows and the air-quality gauges are drawn by one of four renderers:

- XP: glossy gradients with highlights
- Vista / 7: luminous glass with soft glows, drop shadows and large highlights
- Windows 95: real pixel art (16x16 / 32x32 grids, 16-colour VGA palette, black outlines, dithering)
- TV broadcast: flat, saturated colours with thick outlines and a white "sticker" rim

**Views:**
- Task pane: current conditions, details (wind, gusts, humidity, dew point, pressure,
  visibility, clouds, UV, rain today), and sun & moon
- Overview: alert banner, next-hours cards, extended forecast cards
- Hourly: 48-hour temperature chart with precipitation-chance bars, plus a scrolling hourly table
- 16-Day: daily table with temperature range bars, rain, wind, gusts, UV, and sunrise/sunset
- Air Quality: US EPA and European AQI gauges with 24-hour peaks, pollutant bars against WHO
  guideline levels, and pollen
- Alerts: full NWS alert text, instructions, and affected areas (US only)

**Locations:** search by city, ZIP/postal code or coordinates. Click the star to save a place as a
favorite; the Places menu switches between your home location and favorites, and can set the
current place as home. Settings > Locations reorders, removes and re-homes favorites.

**Auto refresh:** off, or every 5, 10, 15 (default), 30 or 60 minutes. The status bar shows when the
next update is due. F5 or the refresh button updates immediately.

**Notifications** (checked after every refresh, for the location you are viewing):
- New NWS weather alerts (US), each announced once
- Rain or snow likely to start within 1-3 hours, at a chance you choose (40/60/80%)
- Freezing temperatures in the next 12 hours
- Very high UV index (8+) today (off by default)

They can appear as pop-ups inside the window (styled per theme: XP-style pop-up, Windows 95 dialog,
or a TV "Weather Alert" lower third), as system notifications, or both. System notifications use
PowerShell's built-in toast API on Windows, Notification Center via `osascript` on macOS, and
`notify-send` on Linux.

**Sounds:** each theme style has its own default alert and notification sound (glassy chimes for XP,
airy glass notes with an echo for Vista / 7, square-wave PC beeps and a chord for Windows 95, an
electric-piano roll and a brass stinger for the broadcast themes). These are original sounds synthesised by the app. You can choose your own WAV,
MP3, OGG Vorbis or FLAC files (first 15 seconds play) and set the volume. Preview the defaults with
`weather-gui --export-sounds DIR`.

**Tooltips:** hover over weather terms (dew point, UV index, chance of precipitation, AQI, PM2.5,
freezing rain, watches vs warnings, and so on) for a plain-language explanation. Terms with an
explanation have a dotted underline. Turn this off in Settings.

**Settings** dialog (toolbar): units, clock format, auto refresh, theme, tooltips, start-up location,
favorites, notification rules and delivery, and sounds. Everything is saved to the config file
shared with the CLI.

```bash
weather-gui                      # opens your saved home location
weather-gui "Austin, TX"         # open a specific place
weather-gui --theme cast-2000s   # pick a theme (see weather-gui --help for IDs)
```

Fonts: the app uses Tahoma or Verdana if they are installed (Windows, macOS), otherwise DejaVu Sans
or Liberation Sans, otherwise egui's built-in font.

More screenshots are in [`screenshots/`](screenshots).

## Data sources

| Data | Source | Notes |
|---|---|---|
| Current conditions, hourly (up to 16 days) and daily forecasts | [Open-Meteo](https://open-meteo.com) forecast API | "best match" blend of national weather service models: NOAA GFS/HRRR, ECMWF IFS, DWD ICON, Meteo-France, JMA, Environment Canada GEM, and others. Open-source server, CC BY 4.0 data. |
| Place / postal code search | Open-Meteo geocoding | GeoNames database |
| Air quality and pollen | Open-Meteo air quality API | Copernicus Atmosphere Monitoring Service (CAMS). Pollen is Europe only. |
| Severe weather alerts | [NOAA National Weather Service](https://www.weather.gov/documentation/services-web-api) | Official US alerts (watches, warnings, advisories). US locations only. |

## Terminal app features

- Current conditions: temperature, feels-like, today's high/low, wind speed, direction and gusts,
  humidity, dew point, pressure, cloud cover, visibility, UV index with category, precipitation
- Sunrise, sunset, daylight duration, moon phase and illumination
- Hourly forecast (up to 384 h) with temperature trend sparkline, precipitation chance and amount,
  wind, humidity, UV, conditions, day separators
- Daily forecast (up to 16 days) with a min/max temperature range bar, precipitation chance and
  totals, snowfall, wind, UV; `--full` adds feels-like range, sun times, gusts, precipitation hours
- Air quality: US AQI and European AQI with categories and 24 h peak, PM2.5, PM10, O3, NO2, SO2, CO, pollen
- Active NWS weather alerts with severity, expiry, full text, instructions and affected areas
- Location by city ("Paris", "Austin, TX", "Paris, France"), postal code, or coordinates;
  `--search` to disambiguate; saved default location
- Metric / imperial (auto-detected from country), 12 h / 24 h clock
- Coloured output (auto-disabled when piped, honours `NO_COLOR`), emoji icons (`--no-icons`)
- One-line `--compact` mode for status bars, `--json` for scripting
- Concurrent requests, automatic retry on transient network errors, honours `HTTPS_PROXY`
  and the system certificate store

## Build

Requires Rust 1.80+.

```bash
cargo build --release                                  # both apps
cargo build --release --no-default-features --bin weather   # terminal app only
```

Binaries are in `target/release/`. Copy them anywhere on your `PATH`.

### Windows

Native build on Windows (needs Rust with the MSVC toolchain, i.e. Visual Studio Build Tools):

```powershell
cargo build --release
```

Cross-compile from Linux (Debian/Ubuntu):

```bash
sudo apt install gcc-mingw-w64-x86-64
rustup target add x86_64-pc-windows-gnu
cargo build --release --target x86_64-pc-windows-gnu
```

The `.exe` files land in `target/x86_64-pc-windows-gnu/release/`. `.cargo/config.toml` sets the
MinGW linker and links its runtime statically, so the executables only depend on standard Windows
DLLs. `build.rs` embeds the icon and version info (`assets/`) into Windows builds.

Linux desktop builds need the usual runtime libraries for windowed OpenGL apps (present on
standard desktops): libGL, libxkbcommon-x11 (X11) or libwayland-client (Wayland), plus ALSA
(libasound2) for sound. Building the GUI on Linux needs the ALSA headers (`libasound2-dev`). The file
picker uses the XDG desktop portal; if it is unavailable, type the sound file path instead.

## Terminal app (`weather`)

### Usage

```bash
weather "Austin, TX" --save     # save a default location
weather                         # current + 12 h + 7 day + alerts
weather -d 14 Tokyo             # 14-day forecast only
weather -H 48 -m Berlin         # 48 hours, metric
weather -a London               # air quality and pollen
weather -A                      # full NWS alert text for the default location
weather -f                      # everything
weather -c 94103                # one line
weather -s Springfield          # list matching places
weather 40.71,-74.01 --json     # raw JSON
```

Run `weather --help` for all options.

Config is stored at `~/.config/weather-cli/config` (Linux/macOS, respects `XDG_CONFIG_HOME`)
or `%APPDATA%\weather-cli\config` (Windows).

## Notes

- Open-Meteo is free for non-commercial use (up to 10,000 requests/day). Commercial use needs an
  Open-Meteo API subscription or a self-hosted Open-Meteo server.
- Forecasts are model output; for life-safety decisions, rely on your national weather service.
- On Windows, use Windows Terminal for the CLI (or pass `--no-color` in legacy consoles). The GUI
  runs without a console window.
- Theme names describe the era they are inspired by. All artwork and sounds are original and drawn
  or generated by the app; it is not affiliated with Microsoft or any broadcaster.
