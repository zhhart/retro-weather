#!/usr/bin/env bash
# Build a universal (Apple Silicon + Intel) Weather.app and zip it.
# Run on macOS from the repository root:  packaging/macos/bundle.sh
set -euo pipefail

VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
OUT=dist/macos
APP="$OUT/Weather.app"

rustup target add aarch64-apple-darwin x86_64-apple-darwin
for t in aarch64-apple-darwin x86_64-apple-darwin; do
  cargo build --release --target "$t" --bins
done

rm -rf "$OUT"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
lipo -create -output "$APP/Contents/MacOS/weather-gui" \
  target/aarch64-apple-darwin/release/weather-gui target/x86_64-apple-darwin/release/weather-gui
lipo -create -output "$OUT/weather" \
  target/aarch64-apple-darwin/release/weather target/x86_64-apple-darwin/release/weather
cp assets/Weather.icns "$APP/Contents/Resources/Weather.icns"
sed "s/__VERSION__/$VERSION/g" packaging/macos/Info.plist > "$APP/Contents/Info.plist"
printf 'APPL????' > "$APP/Contents/PkgInfo"

# Ad-hoc signature (required for Apple Silicon); not a Developer ID signature.
codesign --force --deep --sign - "$APP"
codesign --force --sign - "$OUT/weather"
codesign --verify --deep --strict "$APP"

cp packaging/macos/README.txt "$OUT/README.txt"
(cd "$OUT" && ditto -c -k --sequesterRsrc --keepParent Weather.app "../Weather-macOS.zip.tmp")
(cd "$OUT" && zip -q -r -y ../Weather-macOS.zip.tmp weather README.txt)
mv dist/Weather-macOS.zip.tmp "dist/Weather-$VERSION-macOS-universal.zip"
lipo -info "$APP/Contents/MacOS/weather-gui"
echo "Built dist/Weather-$VERSION-macOS-universal.zip"
