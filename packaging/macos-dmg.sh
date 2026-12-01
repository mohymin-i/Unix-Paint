#!/bin/sh
# Build target/Paint-<version>.dmg: a disk image with Paint.app, a shortcut to Applications
# (drag the app onto it to install), the uninstaller and a short read-me.
set -e
cd "$(dirname "$0")/.."
sh packaging/macos-bundle.sh

VERSION=$(grep '^version' Cargo.toml | head -1 | cut -d'"' -f2)
DMG="target/Paint-$VERSION.dmg"
STAGE=target/dmg-stage
rm -rf "$STAGE" "$DMG"
mkdir -p "$STAGE"

# ditto keeps the bundle's code signature and extended attributes intact.
ditto target/Paint.app "$STAGE/Paint.app"
ln -s /Applications "$STAGE/Applications"
cp packaging/macos-uninstall.sh "$STAGE/Uninstall Paint.command"
chmod 755 "$STAGE/Uninstall Paint.command"
cat > "$STAGE/Read Me.txt" <<README
Paint for Unix $VERSION

Install
  Drag Paint onto the Applications folder in this window, then open it from Applications.
  Paint runs on any Mac with Apple silicon (M1 or later) and macOS 11 or later. It doesn't
  run on Intel Macs.

Opening Paint on another Mac
  Paint isn't signed with an Apple Developer ID. If this disk image was downloaded, AirDropped
  or emailed to a Mac, macOS blocks Paint the first time it's opened. To allow it once:
    1. Open Paint and click Done on the message that appears.
    2. Open System Settings > Privacy & Security, scroll down, and click "Open Anyway" next
       to the message about Paint. Confirm with your password.
  (On macOS 14 or earlier you can instead right-click Paint and choose Open.) A copy made with
  a USB drive usually opens without any of this.

Uninstall
  Quit Paint, then double-click "Uninstall Paint.command" (it opens in Terminal, lists what it
  will remove and asks first). The same uninstaller is inside the app, so you can still run it
  after this disk image is gone:
    sh /Applications/Paint.app/Contents/Resources/uninstall.sh
  It removes the app, its settings and crash-recovery copies, and the files macOS keeps for it.
  Your pictures are not touched.

Settings live in ~/Library/Application Support/unix-paint.
README

hdiutil create -volname "Paint $VERSION" -srcfolder "$STAGE" -fs HFS+ -format UDZO -ov "$DMG" >/dev/null
hdiutil verify "$DMG" >/dev/null
rm -rf "$STAGE"
echo "Built $DMG"
