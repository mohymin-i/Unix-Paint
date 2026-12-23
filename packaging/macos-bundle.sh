#!/bin/sh
# Build Paint.app for macOS (run on a Mac with Rust and the Xcode command line tools).
set -e
cd "$(dirname "$0")/.."
cargo build --release
APP=target/Paint.app
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/release/unix-paint "$APP/Contents/MacOS/unix-paint"
./target/release/unix-paint --export-icon target/icon.png
ICONSET=target/Paint.iconset
mkdir -p "$ICONSET"
for s in 16 32 128 256; do
  sips -z $s $s target/icon.png --out "$ICONSET/icon_${s}x${s}.png" >/dev/null
  d=$((s * 2)); sips -z $d $d target/icon.png --out "$ICONSET/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/Paint.icns"
VERSION=$(grep '^version' Cargo.toml | head -1 | cut -d'"' -f2)
packaging/macos-info-plist.sh "$VERSION" > "$APP/Contents/Info.plist"
echo "Built $APP"
