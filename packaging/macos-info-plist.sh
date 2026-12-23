#!/bin/sh
# Print Paint.app's Info.plist for version $1. Shared by macos-bundle.sh and macos-dmg.sh.
cat <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>Paint</string>
  <key>CFBundleDisplayName</key><string>Paint</string>
  <key>CFBundleIdentifier</key><string>org.unixpaint.Paint</string>
  <key>CFBundleExecutable</key><string>unix-paint</string>
  <key>CFBundleIconFile</key><string>Paint</string>
  <key>CFBundleVersion</key><string>$1</string>
  <key>CFBundleShortVersionString</key><string>$1</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>CFBundleDocumentTypes</key><array><dict>
    <key>CFBundleTypeRole</key><string>Editor</string>
    <key>LSItemContentTypes</key><array>
      <string>public.png</string><string>public.jpeg</string><string>com.microsoft.bmp</string>
      <string>com.compuserve.gif</string><string>public.tiff</string><string>org.webmproject.webp</string>
    </array>
  </dict></array>
</dict></plist>
PLIST
