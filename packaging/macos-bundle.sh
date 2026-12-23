#!/bin/sh
# Build Paint.app for macOS (run on a Mac with Rust and the Xcode command line tools).
set -e
cd "$(dirname "$0")/.."
cargo build --release
APP=target/Paint.app
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/release/unix-paint "$APP/Contents/MacOS/unix-paint"
ICONSET=target/Paint.iconset
rm -rf "$ICONSET"
mkdir -p "$ICONSET"
# Render every size directly rather than scaling one image, so none comes out blurry.
for s in 16 32 128 256 512; do
  ./target/release/unix-paint --export-icon "$ICONSET/icon_${s}x${s}.png" $s
  ./target/release/unix-paint --export-icon "$ICONSET/icon_${s}x${s}@2x.png" $((s * 2))
done
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/Paint.icns"
VERSION=$(grep '^version' Cargo.toml | head -1 | cut -d'"' -f2)
packaging/macos-info-plist.sh "$VERSION" > "$APP/Contents/Info.plist"
echo "Built $APP"
