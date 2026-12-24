Weather for macOS (Apple Silicon and Intel)
===========================================

Files
  Weather.app   Desktop app. Drag it to your Applications folder.
  weather       Command-line version. Run from Terminal, e.g.:
                    ./weather "Austin, TX"

Requires macOS 11 (Big Sur) or later and an internet connection.

First run
  The app is not notarised by Apple, so macOS will say it "cannot be
  opened because the developer cannot be verified". Right-click (or
  Control-click) Weather.app, choose Open, then click Open in the
  dialog. You only need to do this once. If macOS says the app is
  damaged, run this in Terminal and try again:
      xattr -dr com.apple.quarantine /Applications/Weather.app

Look
  The app opens in the System look: real macOS controls, a sidebar,
  the toolbar and menu bar, light/dark mode and your accent colour.
  Settings (Weather menu > Settings..., or Command-comma) can switch to
  a retro theme instead: Platinum (Mac OS 8-9), Aqua Blue and Aqua
  Graphite (Mac OS X 10.0-10.4), Leopard (10.5-10.9), Yosemite
  (10.10-10.15), plus the 1990s and 2000s TV weather broadcast looks.
  From November 1 to January 31 a holiday scene can be shown above
  every page (Settings > Appearance > Holiday scene).

My location
  The location button in the toolbar (Command-L) and "My location" on the
  map ask macOS where you are. Allow it when macOS asks. To change your
  mind later: System Settings > Privacy & Security > Location Services.
  Because the app is not notarised, macOS may ask again after an update.

Updates
  Weather installs new versions from GitHub by itself and tells you
  when one is ready (it takes effect the next time the app starts, or
  use Settings > Updates > Restart now). Keep Weather.app in your
  Applications folder: an app opened straight from the downloaded zip
  runs from a temporary read-only copy and cannot update itself.
  Settings > Updates can switch to "Notify me only" or turn checks off.

Notifications appear in Notification Center (shown as coming from
Script Editor). Settings are stored in
~/Library/Application Support/weather-cli/config and map tiles are cached
in ~/Library/Caches/weather-cli.

Natural Events tab: wildfires, storms, volcanoes, floods, icebergs and
more worldwide from NASA's Earth Observatory Natural Event Tracker
(EONET), with a "near me" filter, map layer and optional notifications.

Data: Open-Meteo.com (CC BY 4.0), Copernicus CAMS, NOAA/NWS, map tiles
(c) OpenStreetMap contributors, radar from NOAA (via Iowa Environmental
Mesonet), Environment and Climate Change Canada, and Deutscher Wetterdienst,
natural events from NASA EONET.
