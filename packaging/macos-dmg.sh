#!/bin/sh
# Build target/Paint-<version>.dmg: a disk image with Paint.app, a shortcut to Applications
# (drag the app onto it to install), the uninstaller and a short read-me.
#
# By default the app is ad-hoc signed, so it opens without warnings only on this Mac. To make a
# disk image that opens cleanly on any Mac, sign it with a Developer ID and have Apple notarise it:
#   PAINT_SIGN_IDENTITY="Developer ID Application: Your Name (TEAMID)" \
#   PAINT_NOTARY_PROFILE=paint-notary sh packaging/macos-dmg.sh
# PAINT_NOTARY_PROFILE names credentials saved once with `xcrun notarytool store-credentials`.
set -e
cd "$(dirname "$0")/.."
if [ -n "${PAINT_NOTARY_PROFILE:-}" ] && [ -z "${PAINT_SIGN_IDENTITY:-}" ]; then
  echo "PAINT_NOTARY_PROFILE needs PAINT_SIGN_IDENTITY too: Apple only notarises Developer ID signed apps." >&2
  exit 1
fi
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

if [ -n "${PAINT_NOTARY_PROFILE:-}" ]; then
  OPENING=""
else
  OPENING="
Opening Paint on another Mac
  Paint isn't signed with an Apple Developer ID. If this disk image was downloaded, AirDropped
  or emailed to a Mac, macOS blocks Paint the first time it's opened. To allow it once:
    1. Open Paint and click Done on the message that appears.
    2. Open System Settings > Privacy & Security, scroll down, and click \"Open Anyway\" next
       to the message about Paint. Confirm with your password.
  (On macOS 14 or earlier you can instead right-click Paint and choose Open.) A copy made with
  a USB drive usually opens without any of this.
"
fi
cat > "$STAGE/Read Me.txt" <<README
Paint for Unix $VERSION

Install
  Drag Paint onto the Applications folder in this window, then open it from Applications.
  Paint runs on any Mac with Apple silicon (M1 or later) and macOS 11 or later. It doesn't
  run on Intel Macs.
$OPENING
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

if [ -n "${PAINT_SIGN_IDENTITY:-}" ]; then
  codesign --force --timestamp --sign "$PAINT_SIGN_IDENTITY" "$DMG"
fi

if [ -n "${PAINT_NOTARY_PROFILE:-}" ]; then
  # Apple scans the disk image and the app inside it, usually within a few minutes.
  echo "Sending $DMG to Apple for notarisation..."
  OUT=$(xcrun notarytool submit "$DMG" --keychain-profile "$PAINT_NOTARY_PROFILE" --wait 2>&1) || true
  printf '%s\n' "$OUT"
  if ! printf '%s\n' "$OUT" | grep -q 'status: Accepted'; then
    ID=$(printf '%s\n' "$OUT" | awk '$1 == "id:" { print $2; exit }')
    if [ -n "$ID" ]; then
      echo "Apple didn't accept $DMG. See why with:" >&2
      echo "  xcrun notarytool log $ID --keychain-profile $PAINT_NOTARY_PROFILE" >&2
    else
      echo "Couldn't send $DMG for notarisation (see the message above)." >&2
    fi
    exit 1
  fi
  # Attach Apple's ticket to the disk image, so it also opens cleanly on a Mac that's offline.
  xcrun stapler staple "$DMG"
  spctl --assess --type open --context context:primary-signature --verbose "$DMG"
fi
echo "Built $DMG"
