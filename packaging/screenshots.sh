#!/usr/bin/env bash
# Start the System look in a few configurations and capture its window.
# Used by the manual "screenshots" CI job on macOS and Windows runners:
#   packaging/screenshots.sh path/to/weather-gui OUTDIR
# Each shot writes a fresh config (home place, appearance, holiday scene),
# opens one page (WEATHER_PAGE) and captures the rectangle the app reports
# (WEATHER_WINDOW_INFO).
set -uo pipefail

EXE=$1
OUT=$2
mkdir -p "$OUT"

case "$(uname -s)" in
  Darwin) OS=mac; CFG_DIR="$HOME/Library/Application Support/weather-cli" ;;
  MINGW* | MSYS* | CYGWIN*) OS=win; CFG_DIR="$(cygpath -u "$APPDATA")/weather-cli" ;;
  *) echo "unsupported OS"; exit 1 ;;
esac
mkdir -p "$CFG_DIR"

capture() { # name x y w h
  local f="$OUT/$1.png"
  if [ "$OS" = mac ]; then
    screencapture -x -R"$2,$3,$4,$5" "$f"
  else
    powershell -NoProfile -Command "
      Add-Type -AssemblyName System.Drawing
      \$b = New-Object System.Drawing.Bitmap $4, $5
      \$g = [System.Drawing.Graphics]::FromImage(\$b)
      \$g.CopyFromScreen($2, $3, 0, 0, \$b.Size)
      \$b.Save('$(cygpath -w "$f")', [System.Drawing.Imaging.ImageFormat]::Png)"
  fi
}

full_screen() { # name
  local f="$OUT/$1.png"
  if [ "$OS" = mac ]; then
    screencapture -x "$f"
  else
    powershell -NoProfile -Command "
      Add-Type -AssemblyName System.Windows.Forms, System.Drawing
      \$r = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
      \$b = New-Object System.Drawing.Bitmap \$r.Width, \$r.Height
      \$g = [System.Drawing.Graphics]::FromImage(\$b)
      \$g.CopyFromScreen(\$r.Location, [System.Drawing.Point]::Empty, \$r.Size)
      \$b.Save('$(cygpath -w "$f")', [System.Drawing.Imaging.ImageFormat]::Png)"
  fi
}

park_mouse() { # keep the pointer out of the window (no hover tooltips)
  if [ "$OS" = mac ]; then
    osascript -l JavaScript -e 'ObjC.import("CoreGraphics"); $.CGWarpMouseCursorPosition({x: 2, y: 2})' > /dev/null 2>&1
  else
    powershell -NoProfile -Command "Add-Type -AssemblyName System.Windows.Forms; [System.Windows.Forms.Cursor]::Position = New-Object System.Drawing.Point(2, 2)" > /dev/null 2>&1
  fi
}

shot() { # name appearance scene page [window]
  local name=$1 appearance=$2 scene=$3 page=$4 win=${5:-main}
  cat > "$CFG_DIR/config" <<EOF
name=Denver, Colorado
lat=39.7392
lon=-104.9903
country_code=US
favorite=39.7392;-104.9903;US;Denver, Colorado
favorite=47.6062;-122.3321;US;Seattle, Washington
favorite=40.7128;-74.0060;US;New York, New York
gui.appearance=$appearance
gui.holiday_scene=$scene
gui.startup=home
gui.delivery=builtin
gui.notify_rain=false
gui.notify_alerts=false
gui.events_notify=false
EOF
  local log="$OUT/$name.log"
  park_mouse
  WEATHER_PAGE=$page WEATHER_WINDOW_INFO=1 "$EXE" > "$log" 2>&1 &
  local pid=$!
  sleep 16
  local rect
  rect=$(grep "^WINDOW $win " "$log" | tail -1 | cut -d' ' -f3-)
  if [ -n "$rect" ]; then
    # shellcheck disable=SC2086
    capture "$name" $rect
  else
    echo "no window rectangle reported for $name; capturing the screen"
  fi
  full_screen "$name-screen"
  kill "$pid" 2>/dev/null
  [ "$OS" = win ] && taskkill //F //IM "$(basename "$EXE" .exe).exe" > /dev/null 2>&1
  sleep 2
  echo "== $name"
  cat "$log"
}

shot overview-light light off Overview
shot overview-dark-holiday dark front-yard Overview
shot hourly-light light off Hourly
shot map-dark dark off Map
shot events-light light off "Natural Events"
shot daily-dark dark off Daily
shot air-light light living-room "Air Quality"
if [ "$OS" = mac ]; then
  shot settings-light light off Settings settings
else
  shot settings-light light off Settings
fi
# The machine's own location service. macOS only asks for permission on behalf
# of an app bundle, so one is made around the program. On Windows the
# permission prompt is answered with Yes. Both need a throwaway machine.
locate_real() {
  local log="$OUT/locate-real.log" app="$OUT/Weather.app"
  : > "$log"
  if [ "$OS" = mac ]; then
    mkdir -p "$app/Contents/MacOS"
    cp "$EXE" "$app/Contents/MacOS/weather-gui"
    sed "s/__VERSION__/0.0.0/g" "$(dirname "$0")/macos/Info.plist" > "$app/Contents/Info.plist"
    codesign --force --sign - "$app"
    # Hosted runners have location services switched off.
    sudo -n defaults write /var/db/locationd/Library/Preferences/ByHost/com.apple.locationd \
      LocationServicesEnabled -int 1
    sudo -n chown -R _locationd:_locationd /var/db/locationd/Library/Preferences/ByHost
    sudo -n launchctl kickstart -k system/com.apple.locationd
    sleep 5
    open -n "$app" --stderr "$PWD/$log" --env WEATHER_DEBUG=1 --env WEATHER_LOCATE=weather
    sleep 14
    full_screen locate-real-asked-screen
    osascript -e 'tell application "System Events"
      repeat with p in (every process whose name contains "Location" or name contains "UserNotification")
        repeat with w in windows of p
          log (name of p) & ": " & (name of buttons of w as string)
          repeat with b in buttons of w
            if name of b is in {"Allow", "OK", "Allow While Using App", "Allow Once"} then
              click b
              exit repeat
            end if
          end repeat
        end repeat
      end repeat
    end tell' 2>&1 | sed 's/^/prompt: /'
    sleep 45
  else
    WEATHER_DEBUG=1 WEATHER_LOCATE=weather "$EXE" > "$log" 2>&1 &
    sleep 14
    cat > "$OUT/click.ps1" <<'EOF'
Add-Type -Namespace W -Name M -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
[DllImport("user32.dll")] public static extern void mouse_event(uint f, uint x, uint y, uint d, IntPtr e);
'@
[W.M]::SetCursorPos(360, 462) | Out-Null
[W.M]::mouse_event(2, 0, 0, 0, [IntPtr]::Zero)
[W.M]::mouse_event(4, 0, 0, 0, [IntPtr]::Zero)
EOF
    powershell -NoProfile -ExecutionPolicy Bypass -File "$(cygpath -w "$OUT/click.ps1")"
    rm -f "$OUT/click.ps1"
    sleep 35
  fi
  full_screen locate-real-screen
  if [ "$OS" = mac ]; then
    pkill -f "$app/Contents/MacOS/weather-gui"
    rm -rf "$app"
  else
    taskkill //F //IM "$(basename "$EXE" .exe).exe" > /dev/null 2>&1
  fi
  echo "== locate-real"
  cat "$log"
}

# "My location": first with a made-up position on the map, then whatever the
# machine's own location service answers (the log says what that was).
WEATHER_FAKE_POSITION=47.6205,-122.3493 WEATHER_LOCATE=map shot map-here light off Map
locate_real
ls -l "$OUT"
# SHOTS_BASE64=1 also prints every PNG into the log (for machines that can
# read job logs but not download artifacts).
if [ -n "${SHOTS_BASE64:-}" ]; then
  for f in "$OUT"/*.png; do
    case "$f" in */locate-real*) ;; *-screen.png) continue ;; esac
    echo "BEGIN64 $(basename "$f")"
    base64 < "$f" | tr -d '\r\n' | fold -w 160
    echo
    echo "END64"
  done
fi
