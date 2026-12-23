#!/usr/bin/env bash
# Self-update smoke test against the real newest GitHub release.
#
#   packaging/update-smoke.sh path/to/weather   (the freshly built CLI)
#
# Sets up a throwaway install folder that pretends to hold Weather 0.8.0,
# runs `weather update` from it and checks that the files were replaced by
# the release's programs (on macOS also the app bundle, which must still
# pass its signature check and start).
set -euo pipefail

EXE=$1
D=$(mktemp -d)
trap 'rm -rf "$D"' EXIT
export WEATHER_UPDATE_PRETEND_VERSION=0.8.0
say() { printf '\n== %s\n' "$*"; }

case "$(uname -s)" in
Darwin)
  mkdir -p "$D/Weather.app/Contents/MacOS"
  echo old > "$D/Weather.app/Contents/MacOS/weather-gui"
  cp "$EXE" "$D/weather"
  say "update from the CLI (replaces the CLI and the app next to it)"
  "$D/weather" update
  "$D/weather" --version
  lipo -info "$D/Weather.app/Contents/MacOS/weather-gui"
  codesign --verify --deep --strict "$D/Weather.app"
  if xattr "$D/Weather.app" | grep -q quarantine; then
    echo "unexpected quarantine attribute"; exit 1
  fi

  say "update as the app would (the bundle is the running program)"
  echo marker > "$D/Weather.app/marker"
  WEATHER_UPDATE_TARGET="$D/Weather.app/Contents/MacOS/weather-gui" "$EXE" update
  test ! -e "$D/Weather.app/marker"
  codesign --verify --deep --strict "$D/Weather.app"

  say "the updated app starts"
  open -n "$D/Weather.app"
  sleep 10
  pgrep -f "$D/Weather.app/Contents/MacOS/weather-gui"
  pkill -f "$D/Weather.app/Contents/MacOS/weather-gui" || true
  ;;
MINGW* | MSYS* | CYGWIN*)
  cp "$EXE" "$D/weather.exe"
  echo old > "$D/weather-gui.exe"
  say "update from the CLI (renames the running weather.exe aside)"
  "$D/weather.exe" update
  "$D/weather.exe" --version
  test "$(head -c 2 "$D/weather-gui.exe")" = MZ
  ls "$D/.weather-update"/old-*/
  ;;
*)
  cp "$EXE" "$D/weather"
  echo old > "$D/weather-gui"
  say "update from the CLI"
  "$D/weather" update
  "$D/weather" --version
  file "$D/weather-gui" | grep -q ELF
  ;;
esac

say "leftovers are removed on the next run"
unset WEATHER_UPDATE_PRETEND_VERSION
target="$D/weather"
[ -e "$D/weather.exe" ] && target=$(cygpath -w "$D/weather.exe")
WEATHER_UPDATE_TARGET="$target" "$EXE" update --check
test ! -e "$D/.weather-update"
echo "update smoke test passed"
