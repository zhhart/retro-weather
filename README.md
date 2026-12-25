# weather

A lightweight weather app written in Rust, in two forms that share one data layer:

- `weather`: terminal app (~2 MB)
- `weather-gui`: desktop app for Windows, macOS and Linux (~6-8 MB). It opens in the **System look**,
  built from the operating system's own controls, and offers retro skeuomorphic themes as an option

No API key or account needed.

There is also a separate, smaller version in C for [ArcaOS and OS/2](os2/README.md).

![System look on Windows 11](screenshots/system-windows-overview.png)

## Desktop app (`weather-gui`)

### System look (default)

The System look uses each platform's own toolkit instead of drawing its own widgets:

| Platform | Built with | Details |
|---|---|---|
| Windows 10 / 11 | Win32 and common controls | OS title bar, Mica sidebar (solid fallback on Windows 10 or when transparency is off), Segoe Fluent Icons, Windows 11 style buttons, fields, check boxes, combo boxes, sliders and list views |
| macOS 11+ | AppKit | Vibrant source-list sidebar with SF Symbols, unified toolbar (places menu, favorite, refresh, search), menu bar, a separate Settings window (⌘,) |
| Linux | GTK 4.14 / libadwaita 1.5 | Adaptive sidebar, header bar, Adwaita icons, toasts and banners |

On every platform it:

- follows the system light / dark mode (Settings > Appearance can force Light or Dark) and the
  system accent colour
- keeps a sidebar with Overview, Hourly, Daily, Air Quality, Alerts, Map and Natural Events
  (and Settings on Windows and Linux), with badges for active alerts and nearby events
- sends system notifications by default, with the system's default sound; in-window pop-ups are
  styled like the system's own and can be chosen instead (or as well) in Settings
- honours the system's reduce-motion setting (the holiday scene stops animating)

Keyboard: Ctrl+F / ⌘F search, Ctrl+R / F5 / ⌘R refresh, Ctrl+, / ⌘, settings; ⌘1-⌘7 switch pages
and ⌘L is My Location on macOS.

**Holiday scenes in the System look.** From November 1 to January 31, Settings > Appearance >
Holiday scene puts one of the animated holiday scenes (Front Yard, Living Room, Fireside, see
below) in a banner above every page and adds festive touches to the sidebar (a snowflake and a
greeting tinted to match the scene). Outside those dates the setting is greyed out and no scene shows.

![System look on macOS](screenshots/system-macos-overview.png)
![System look on Windows 11, dark mode with the Front Yard holiday scene](screenshots/system-windows-holiday-dark.png)
![System look on Linux (GTK 4 / libadwaita), dark mode with the Front Yard holiday scene](screenshots/system-linux-holiday-dark.png)
![Map with radar in the System look on macOS, dark mode](screenshots/system-macos-map-dark.png)
![Settings window on macOS](screenshots/system-macos-settings.png)

On Linux the System look is a separate program, `weather-gui-gtk`, shipped next to `weather-gui`.
`weather-gui` starts it when it is present; if GTK 4.14 / libadwaita 1.5 are missing it falls back
to a retro theme.

### Retro themes

Pick a theme in the Theme list in Settings > Appearance to see a preview of it, its weather icons
and a short description, then press **Use this theme**; the app restarts in that theme (`--theme`
works too). In the retro app, pick "System (native look)" in the same place to go back. `WEATHER_RETRO=1` starts the retro app
regardless of the saved theme.

![XP Blue theme](screenshots/xp-blue-overview.png)

Every widget is hand-painted (gradients, glossy buttons, 3D bevels, vector weather icons), so the
look is the same on Windows, macOS and Linux. The window draws its own title bar and frame: drag the
title bar to move it, double-click to maximise, and drag the edges to resize.

**Themes** are chosen on the Appearance page of the settings (the gear button, top right). The list
is grouped by style with a color sample for each theme. Below it are a description, a live preview of
the window with sample weather, and the theme's weather icons. The app itself changes when you press
Apply or OK, and your choice is remembered.

![Theme list with preview](screenshots/settings-appearance.png)

Windows and Linux:

| Group | Themes |
|---|---|
| Windows XP style | XP Blue, XP Olive Green, XP Silver |
| Windows Vista / 7 style | Aero Sky, Aero Twilight, Aero Leaf (translucent glass frame where the desktop supports transparency) |
| Windows 95 style | Classic 95 Standard, Teal, Desert, Eggplant, Brick, Rose, Spruce |
| TV weather broadcast style | Weather Desktop 2007 (its own layout, see below), Local Forecast 2000s, Local Forecast 90s (with a scrolling "Weather Update" ticker and station clock) |
| Holiday scenes | Holiday Front Yard, Holiday Living Room, Holiday Fireside (animated scenes, see below) |

macOS:

| Group | Themes |
|---|---|
| Classic Mac OS | Platinum (Mac OS 8-9): striped title bar, close/zoom/collapse boxes, outlined buttons with the heavy default ring, barber-pole progress, Mac-palette pixel icons |
| Mac OS X | Aqua Blue and Aqua Graphite (10.0-10.4): pinstripes, gel buttons, glossy traffic lights, blue barber pole; Leopard (10.5-10.9): unified grey title bar and toolbar, blue-grey source list |
| Modern macOS | Yosemite (10.10-10.15): flat controls, vibrant sidebar, segmented controls, flat icons (the Big Sur theme was replaced by the System look) |
| TV weather broadcast style | Weather Desktop 2007, Local Forecast 2000s, Local Forecast 90s |
| Holiday scenes | Holiday Front Yard, Holiday Living Room, Holiday Fireside |

On macOS every theme (including the broadcast ones) uses Mac window controls on the left and a
centred title; Settings is called Preferences (⌘,), ⌘R refreshes and ⌘W closes. Notifications
appear as Growl-style panels (Aqua/Leopard) or Notification Center banners (Yosemite and later).
Preview the Mac themes on another platform with `weather-gui --mac-themes`.

![macOS Aqua theme](screenshots/macos-aqua-overview.png)

**Weather Desktop 2007** recreates the look and arrangement of mid-2000s desktop weather
programs rather than a Windows window: a navy sidebar with the clock, connection status and glossy
navigation buttons (the selected one turns gold), a header with the location drop-down and text
links, large current conditions with a wind compass, a "Choose your forecast" strip that pages
through 3-day or 3-hour columns, a gold feature box (Right Now / Sun & Moon / Air Quality with
Back and Next) and a Weather Alerts box. It shows the same data and settings as the other themes
(including a Natural Events button in the sidebar), with no ads. Pick it in the settings ("Customize Desktop"
in its header opens them) or with `--theme cast-desktop`.

![Weather Desktop 2007 theme](screenshots/desktop-2007-overview.png)

**Holiday scenes.** Three festive themes put an animated scene above the forecast views (the same
scenes are available in the System look from November 1 to January 31):

- Holiday Front Yard: a ranch house with lights along the eaves, lit shrubs and a waving
  inflatable penguin, with a switch for the lights (see below)
- Holiday Living Room: the tree beside the big front window, which looks out on the street
- Holiday Fireside: a crackling fire with stockings, the tree, and a window onto the back yard

The scenes follow the selected location's real conditions and local time. The sky follows
sunrise and sunset (dawn and dusk colours, the sun's position, stars and the moon in its actual
phase), clouds follow cloud cover, and rain, drizzle, snow, sleet, fog and thunderstorm lightning
follow the current weather code, drifting with the wind. Snow settles on roofs and lawns while it
is snowing. Lights seen through the windows switch on around dusk; rooms are lit by daylight by day and by lamps,
the tree and the fire at night. Ambient motion includes twinkling lights, the swaying penguin,
flickering flames and rising embers, and swaying stockings and trees. The animation redraws at
about 20 frames per second while the window is focused, 10 in the background and not at all
while minimised; pick a non-holiday theme if you want the app completely idle between updates.

**Yard lights.** In the Front Yard scene the Christmas lights turn on one hour before sunset and off
one hour after sunrise, and stay on around the clock on December 24, 25 and 26 (all in the
location's own time). The **Lights** switch in the corner of the scene turns them on or off by hand;
that lasts until the next time they would have changed by themselves, also after a restart. The penguin
runs on the same switch: it slowly inflates when the lights come on, and sinks into a heap on the lawn when
they go off. Using the switch a second time goes back to the schedule.

![Holiday Front Yard at night](screenshots/holiday-front-yard-night.png)
![Holiday Living Room during snow](screenshots/holiday-living-room-snow.png)
![Holiday Fireside on a rainy night](screenshots/holiday-fireside-rain.png)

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
- Daily: daily table (up to 16 days) with temperature range bars, rain, wind, gusts, UV, and sunrise/sunset
- Air Quality: US EPA and European AQI gauges with 24-hour peaks, pollutant bars against WHO
  guideline levels, and pollen
- Alerts: full NWS alert text, instructions, and affected areas (US only)
- Map: an interactive map (drag to pan, scroll wheel/trackpad pinch or +/- to zoom, double-click to
  zoom in, "Fit places") with a weather marker for your home, every favorite and the current place;
  click a marker to switch to it. A radar overlay shows the latest precipitation from open
  government radar networks: NOAA NEXRAD (US), Environment and Climate Change Canada, and
  Deutscher Wetterdienst (Germany). Other regions have no open radar feed, so only markers show
  there. Base map tiles are cached on disk for a week; radar refreshes every 5 minutes.
- Radar time-lapse: **Play** runs through the last two hours in 10-minute steps and ends on the
  newest picture; drag the slider to look at any moment yourself. The label shows the picture's time
  on your computer's clock. All three radar networks provide past pictures (Canada's are the
  nearest earlier 6-minute step). Frames download when you first press Play or move the slider, so
  the first pass can take up to a minute, longer for Germany, whose service is the slowest. A
  picture with missing parts is labelled "incomplete".

![Map with the radar time-lapse](screenshots/map-xp-blue.png)

  The **radar opacity slider** next to the Radar checkbox fades the radar (10-100%, remembered
  between sessions) so city names, roads and borders stay readable underneath.

  ![Radar at 21% opacity](screenshots/map-radar-opacity.png)

- Natural Events: wildfires, tropical storms, volcanoes, floods, icebergs, dust storms and other
  events worldwide from [NASA EONET](https://eonet.gsfc.nasa.gov/) (ongoing events from the last
  90 days plus events that ended in the last 30). Filter by category, search, show only events
  within 100-1,000 mi (160-1,600 km) of the place you are viewing, and sort by newest, nearest or
  type. Selecting an event shows its start and latest dates, size (burned area, storm winds,
  earthquake magnitude, iceberg area, converted to your units), distance and direction, and
  links to the reporting agencies; "Show on map" jumps to it. The Overview shows a small card
  when ongoing events are within your "near" distance, and the broadcast ticker mentions them.
- Map events layer: category icons for every event, full storm tracks with the latest position
  highlighted, and flood outlines. Click an icon for a summary card; "Fit events" frames them all.

![Natural Events tab](screenshots/natural-events-xp-blue.png)
![Storm track on the map](screenshots/map-events-storm.png)

**Locations:** search by city, ZIP/postal code or coordinates. Click the star to save a place as a
favorite; the Places menu switches between your home location and favorites, and can set the
current place as home. Settings > Locations reorders, removes and re-homes favorites. "When the app
starts, open" in Settings picks what you see first: your home location (default), the last location
you had open, or no location.

**My location:** the crosshair button in the toolbar (also in the Places menu, on the start page, and
as a link in the Weather Desktop 2007 layout) finds where you are and shows the weather there. The
crosshair or **My location** button on the map moves the map to you and marks the spot with a blue
dot; a pale circle shows how exact the position is, and clicking the label opens the forecast there.

- Your computer's own location service is asked first: Core Location on macOS, Windows location
  services, and the desktop portal (GeoClue) on Linux. It may ask for permission. If you refuse, the
  app stops there and says how to change it.
- If the computer has no working location service, the position is estimated from your internet
  address by [GeoJS](https://www.geojs.io/) and marked as approximate. It can be off by many miles,
  and by much more on a VPN. When only the country is known, no forecast is shown.
- Nothing is looked up until you press the button. The exact position stays on your computer:
  OpenStreetMap (for the place name) and the weather services get it rounded to 0.01 degrees,
  about 1 km. Map pictures are loaded for the area you look at, as always. The place is stored only
  if you save it as a favorite or home, or if the app is set to reopen your last location.

![My location on the map](screenshots/map-my-location.png)

**Auto refresh:** off, or every 5, 10, 15 (default), 30 or 60 minutes. The status bar shows when the
next update is due. F5 or the refresh button updates immediately.

**Notifications** (checked after every refresh, for the location you are viewing):
- New NWS weather alerts (US), each announced once
- Rain or snow likely to start within 1-3 hours, at a chance you choose (40/60/80%)
- Freezing temperatures in the next 12 hours
- Very high UV index (8+) today (off by default)
- New natural events (NASA EONET) within 50, 100 or 250 mi of your home or a favorite (off by
  default; Settings > Natural Events)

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

**Units:** Settings has a quick select for Imperial, Metric or automatic by country, and separate
choices for temperature (°F, °C), wind speed (mph, km/h, m/s, knots), air pressure (inHg, hPa, mmHg),
rain and snow (inches, or mm and cm) and distance (miles, kilometers), so you can mix them. A choice
applies to every place, the map, natural events and the `weather` command, and changes at once without
a new download.

![Units in the settings](screenshots/settings-general.png)

**Settings** dialog (gear button): units, clock format, US forecast source, auto refresh, theme, tooltips,
start-up location, favorites, notification rules and delivery, sounds, and natural events (categories, "near"
distance, notifications, refresh interval: every 15, 30 (default), 60 or 120 minutes, separate
from the forecast refresh; the last feed is cached on disk so the tab opens instantly). Everything is saved to the config file
shared with the CLI.

```bash
weather-gui                      # opens the start-up location (your saved home by default)
weather-gui "Austin, TX"         # open a specific place
weather-gui --theme cast-2000s   # pick a theme (see weather-gui --help for IDs)
```

Fonts: the app uses Tahoma or Verdana if they are installed (Windows, macOS), otherwise DejaVu Sans
or Liberation Sans, otherwise egui's built-in font.

More screenshots are in [`screenshots/`](screenshots).

### Updates

From version 0.10.0 the desktop app keeps itself up to date from this repository's
[GitHub releases](https://github.com/zhhart/retro-weather/releases):

- About 20 seconds after it starts, and every 6 hours while it runs, it asks GitHub for the newest
  release. When there is a newer one it downloads this platform's archive, checks it against the
  SHA-256 checksum GitHub publishes for the file, and replaces the programs in place (the whole
  `Weather.app` on macOS; `weather`, `weather-gui` and `weather-gui-gtk` that are installed next to
  each other on Windows and Linux). If any step fails, nothing is changed.
- A notification says when the new version is installed. It takes effect the next time Weather
  starts; **Settings > Updates > Restart now** restarts it straight away.
- **Settings > Updates** (a tab in the retro Settings dialog) chooses *Install automatically*
  (default), *Notify me only* (install from Settings), or *Don't check*, and has *Check now* and
  *Release notes* buttons.
- The app must be able to write to its own folder. If it can't (for example a system-wide install
  under `/usr` or a standard user account and `/Applications`), Settings shows why and links to the
  release page to download it by hand. On macOS, move `Weather.app` to Applications first: macOS runs
  apps opened straight from a downloaded zip from a temporary read-only copy.
- Versions before 0.10.0 have no updater: install the newest version by hand once.

The terminal app updates the same way on request:

```bash
weather update           # download and install the newest release
weather update --check   # only report whether one is available
```

## Data sources

| Data | Source | Notes |
|---|---|---|
| Current conditions, hourly (up to 16 days) and daily forecasts | [Open-Meteo](https://open-meteo.com) forecast API | "best match" blend of national weather service models: NOAA GFS/HRRR, ECMWF IFS, DWD ICON, Meteo-France, JMA, Environment Canada GEM, and others. Open-source server, CC BY 4.0 data. |
| US forecasts and current conditions (optional) | [National Weather Service API](https://www.weather.gov/documentation/services-web-api) | Choose it in Settings ("US forecasts from") or with `--source nws`. See below. |
| Place / postal code search | Open-Meteo geocoding | GeoNames database |
| Place name for My location | [Nominatim](https://nominatim.org/) by OpenStreetMap | © OpenStreetMap contributors (ODbL). One lookup per press of the button, within the [usage policy](https://operations.osmfoundation.org/policies/nominatim/). In the US the National Weather Service names the place if Nominatim is unavailable. |
| Approximate position without a location service | [GeoJS](https://www.geojs.io/) | Open-source lookup by internet address. Not used if you refuse permission. |
| Air quality and pollen | Open-Meteo air quality API | Copernicus Atmosphere Monitoring Service (CAMS). Pollen is Europe only. |
| Severe weather alerts | [NOAA National Weather Service](https://www.weather.gov/documentation/services-web-api) | Official US alerts (watches, warnings, advisories). US locations only. |
| Map | [OpenStreetMap](https://www.openstreetmap.org/copyright) tiles | © OpenStreetMap contributors (ODbL). Used within the [tile usage policy](https://operations.osmfoundation.org/policies/tiles/): identifying User-Agent, at most 2 download threads, on-disk cache. |
| Radar (US) | NOAA NEXRAD composite via [Iowa Environmental Mesonet](https://mesonet.agron.iastate.edu/ogc/) | Public-domain NOAA data. |
| Radar (Canada) | [ECCC GeoMet](https://eccc-msc.github.io/open-data/msc-geomet/readme_en/) | Open Government Licence - Canada. |
| Radar (Germany) | [DWD GeoServer](https://maps.dwd.de) | Deutscher Wetterdienst open data. |
| Natural events | [NASA EONET](https://eonet.gsfc.nasa.gov/docs/v3) (Earth Observatory Natural Event Tracker) v3 API | Public NASA service aggregating reports from InciWeb/IRWIN, the Joint Typhoon Warning Center, the Smithsonian Global Volcanism Program, GDACS, the US National Ice Center and others. |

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
- Natural events worldwide from NASA EONET (`weather events`), optionally near a place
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

### macOS

On a Mac (Xcode command line tools and Rust installed):

```bash
packaging/macos/bundle.sh
```

This builds Apple Silicon and Intel binaries, combines them into a universal `Weather.app` (with
icon and `Info.plist`), signs it ad hoc, and writes `dist/Weather-<version>-macOS-universal.zip`
containing the app and the `weather` command-line tool. The app is not notarised, so the first
launch needs right-click > Open. The GitHub Actions workflow (`.github/workflows/build.yml`) runs
this on a macOS runner for every push, alongside Windows and Linux builds; pushing a `v*` tag
publishes all three to a GitHub release.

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

### Linux

The System look is built separately because it needs GTK 4.14 and libadwaita 1.5 (Ubuntu 24.04,
Fedora 40, Debian 13 or newer):

```bash
sudo apt install libgtk-4-dev libadwaita-1-dev libasound2-dev
cargo build --release --features gtk --bins     # adds target/release/weather-gui-gtk
```

Keep `weather-gui-gtk` in the same folder as `weather-gui`. The release tarball includes it.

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
weather events                  # newest natural events worldwide (NASA EONET)
weather events --near "Austin, TX" --radius 600   # events within 600 km/mi, nearest first
weather events --category wildfires --limit 10
```

Run `weather --help` for all options. `weather update` installs the newest release (see
[Updates](#updates)).

Config is stored at `~/.config/weather-cli/config` (Linux, respects `XDG_CONFIG_HOME`),
`~/Library/Application Support/weather-cli/config` (macOS) or `%APPDATA%\weather-cli\config`
(Windows).

### National Weather Service forecasts

For places in the US and its territories you can switch from Open-Meteo to the National Weather
Service API (api.weather.gov, free, no key). Set **US forecasts from** in Settings, or:

```bash
weather --source nws "Denver, CO"          # this time
weather --source nws --save "Denver, CO"   # and from now on
```

| | Open-Meteo (default) | National Weather Service |
|---|---|---|
| Forecast | Blend of several countries' models | Issued by the local US forecast office |
| Current conditions | Model analysis | Measured at a nearby station, which is named |
| Length | Up to 16 days | About 7 days |
| UV index | Yes | No (shown as `--`) |
| Precipitation amounts | Hourly | Totals for up to 6 hours, spread evenly over the hours |

Places outside the US always use Open-Meteo, as do place search and air quality. If the National
Weather Service does not answer, the app falls back to Open-Meteo and says so. Sunrise and sunset
are calculated by the app when this source is used.

## Memory

The desktop app keeps its own heap at roughly 6-8 MiB. Measures that keep it there:

- Themes are shared (`Rc`) instead of copied each frame; gradient and icon meshes are allocated at
  their final size; pixel-art icons are rasterised once and cached; the hourly table only lays out
  visible rows; the broadcast ticker text is rebuilt only when the forecast changes.
- Map tiles: at most 16 MiB of base map and 32 MiB of radar textures with least-recently-used
  eviction; the radar time-lapse may use up to 128 MiB more while it is in use (coarser tiles are
  used on large windows to stay within that) and gives it back a minute after you return to the
  newest picture; fully transparent radar tiles are never uploaded; all map textures are freed after the
  map has been hidden for a minute; base tiles are cached on disk rather than in memory.
- On Linux (glibc), the number of malloc arenas is capped and freed memory is returned to the OS
  after a forecast loads or map textures are released.

To measure, build with `cargo build --release --features alloc-stats`; `weather-gui` then prints
live/peak heap and allocations per frame every few seconds. Most of the process's resident memory
is the GPU driver and shared libraries rather than the app's own heap.

## Notes

- Open-Meteo is free for non-commercial use (up to 10,000 requests/day). Commercial use needs an
  Open-Meteo API subscription or a self-hosted Open-Meteo server. To use your own server, set
  `WEATHER_FORECAST_URL`, `WEATHER_AIR_URL` and/or `WEATHER_GEOCODE_URL` to its endpoints (for example
  `http://localhost:8080/v1/forecast`).
- Forecasts are model output; for life-safety decisions, rely on your national weather service.
- On Windows, use Windows Terminal for the CLI (or pass `--no-color` in legacy consoles). The GUI
  runs without a console window.
- `packaging/update-smoke.sh` (run by a manual CI job on macOS, Windows and Linux) installs the
  newest release over a throwaway copy that pretends to be an older version, using
  `WEATHER_UPDATE_PRETEND_VERSION` and `WEATHER_UPDATE_TARGET`.
- For testing My location, `WEATHER_FAKE_POSITION=<lat>,<lon>` (or `denied`) stands in for the
  location service, `WEATHER_LOCATE=weather` or `map` presses the button at start, and
  `WEATHER_DEBUG=1` prints the service's answer. `WEATHER_REVERSE_URL` and `WEATHER_ADDRESS_URL`
  replace the two lookup services.
- `packaging/screenshots.sh` (run by a manual CI job) starts the System look with
  `WEATHER_PAGE=<page>` and `WEATHER_WINDOW_INFO=1` and captures its window on macOS and Windows.
- Theme names describe the era they are inspired by. All artwork and sounds are original and drawn
  or generated by the app; it is not affiliated with Microsoft or any broadcaster.
