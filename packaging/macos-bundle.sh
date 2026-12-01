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
rm -rf "$ICONSET"
mkdir -p "$ICONSET"
for s in 16 32 128 256; do
  sips -z $s $s target/icon.png --out "$ICONSET/icon_${s}x${s}.png" >/dev/null
  d=$((s * 2)); sips -z $d $d target/icon.png --out "$ICONSET/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/Paint.icns"
VERSION=$(grep '^version' Cargo.toml | head -1 | cut -d'"' -f2)
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>Paint</string>
  <key>CFBundleDisplayName</key><string>Paint</string>
  <key>CFBundleIdentifier</key><string>org.unixpaint.Paint</string>
  <key>CFBundleExecutable</key><string>unix-paint</string>
  <key>CFBundleIconFile</key><string>Paint</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.graphics-design</string>
  <key>NSHumanReadableCopyright</key><string>Not affiliated with Microsoft.</string>
  <key>CFBundleDocumentTypes</key><array>
    <dict>
      <key>CFBundleTypeName</key><string>Picture</string>
      <key>CFBundleTypeRole</key><string>Editor</string>
      <key>LSHandlerRank</key><string>Alternate</string>
      <key>LSItemContentTypes</key><array>
        <string>public.png</string><string>public.jpeg</string><string>com.microsoft.bmp</string>
        <string>com.compuserve.gif</string><string>public.tiff</string><string>org.webmproject.webp</string>
        <string>com.microsoft.ico</string><string>com.truevision.tga-image</string>
      </array>
    </dict>
    <dict>
      <key>CFBundleTypeName</key><string>Paint project</string>
      <key>CFBundleTypeRole</key><string>Editor</string>
      <key>LSHandlerRank</key><string>Owner</string>
      <key>LSItemContentTypes</key><array><string>org.unixpaint.project</string></array>
    </dict>
  </array>
  <key>UTExportedTypeDeclarations</key><array><dict>
    <key>UTTypeIdentifier</key><string>org.unixpaint.project</string>
    <key>UTTypeDescription</key><string>Paint project</string>
    <key>UTTypeConformsTo</key><array><string>public.data</string></array>
    <key>UTTypeTagSpecification</key><dict>
      <key>public.filename-extension</key><array><string>paint</string></array>
    </dict>
  </dict></array>
</dict></plist>
PLIST
# Ad-hoc sign the whole bundle so Gatekeeper and Launch Services accept it on this Mac.
# (Distributing to other Macs needs a Developer ID signature and notarisation instead.)
if command -v codesign >/dev/null; then
  codesign --force --deep --sign - "$APP" >/dev/null 2>&1 || echo "warning: codesign failed; the app may need right-click > Open the first time." >&2
fi
echo "Built $APP"
echo "Copy it to /Applications (or ~/Applications) to install."
