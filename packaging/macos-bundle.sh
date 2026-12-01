#!/bin/sh
# Build Paint.app for macOS (run on a Mac with Rust and the Xcode command line tools).
# The result is target/Paint.app; packaging/macos-dmg.sh wraps it in a disk image.
set -e
cd "$(dirname "$0")/.."
# rustup installs cargo in ~/.cargo/bin, which isn't on PATH in every shell.
PATH="$HOME/.cargo/bin:$PATH"
command -v cargo >/dev/null || { echo "cargo not found: install Rust from https://rustup.rs" >&2; exit 1; }
cargo build --release

APP=target/Paint.app
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/release/unix-paint "$APP/Contents/MacOS/unix-paint"

# App icon: drawn at 1024 px (the icon is vector art), then scaled down for every size.
./target/release/unix-paint --export-icon target/icon.png 1024
ICONSET=target/Paint.iconset
rm -rf "$ICONSET"
mkdir -p "$ICONSET"
for s in 16 32 128 256 512; do
  sips -z $s $s target/icon.png --out "$ICONSET/icon_${s}x${s}.png" >/dev/null
  d=$((s * 2)); sips -z $d $d target/icon.png --out "$ICONSET/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/Paint.icns"

# The uninstaller travels with the app, so it's there even after the disk image is gone.
cp packaging/macos-uninstall.sh "$APP/Contents/Resources/uninstall.sh"
chmod 755 "$APP/Contents/Resources/uninstall.sh"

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
        <string>public.heic</string><string>public.heif</string><string>public.avif</string>
        <string>public.svg-image</string><string>public.pbm</string>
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
plutil -lint "$APP/Contents/Info.plist" >/dev/null

# Signing. By default the bundle is ad-hoc signed, which is enough on the Mac that built it.
# To give it to other Macs, set PAINT_SIGN_IDENTITY to your Developer ID certificate's name
# (as `security find-identity -v -p codesigning` lists it), e.g.
#   PAINT_SIGN_IDENTITY="Developer ID Application: Your Name (TEAMID)" sh packaging/macos-dmg.sh
# That signs with the hardened runtime and a secure timestamp, which notarisation requires.
# Paint needs no entitlements: it doesn't use JIT, plug-ins, the camera or Apple Events.
if [ -n "${PAINT_SIGN_IDENTITY:-}" ]; then
  codesign --force --options runtime --timestamp --sign "$PAINT_SIGN_IDENTITY" "$APP"
  codesign --verify --strict --verbose=2 "$APP"
elif command -v codesign >/dev/null; then
  codesign --force --deep --sign - "$APP" >/dev/null 2>&1 || echo "warning: codesign failed; macOS may refuse to open the app." >&2
fi
echo "Built $APP"
