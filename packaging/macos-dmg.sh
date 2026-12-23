#!/bin/sh
# Build a universal (Apple silicon + Intel) Paint.app and wrap it in target/Paint-VERSION.dmg.
#
# On a Mac this needs Rust with both Apple targets and the Xcode command line tools.
# On Linux it cross-builds and needs, on PATH:
#   zcc-macos-aarch64, zcc-macos-x86_64  linker wrappers running `zig cc -target <arch>-macos.11.0`
#                                        -Wl,-headerpad_max_install_names (room for the signature)
#                                        and -F/-L pointing into a macOS SDK
#   rcodesign                            `cargo install apple-codesign` (ad-hoc signing)
#   mkfs.hfsplus                         from hfsprogs
#   hfsplus, dmg                         from https://github.com/mozilla/libdmg-hfsplus
#
# The app is ad-hoc signed, not notarized: the first launch needs right-click > Open (see README).
set -e
cd "$(dirname "$0")/.."
VERSION=$(grep '^version' Cargo.toml | head -1 | cut -d'"' -f2)
ARCHS="aarch64-apple-darwin x86_64-apple-darwin"
OUT=target/macos
APP=$OUT/Paint.app
DMG=target/Paint-$VERSION.dmg

if [ "$(uname)" = Darwin ]; then
  for t in $ARCHS; do cargo build --release --target "$t"; done
else
  export CARGO_TARGET_AARCH64_APPLE_DARWIN_LINKER=zcc-macos-aarch64 CC_aarch64_apple_darwin=zcc-macos-aarch64
  export CARGO_TARGET_X86_64_APPLE_DARWIN_LINKER=zcc-macos-x86_64 CC_x86_64_apple_darwin=zcc-macos-x86_64
  export MACOSX_DEPLOYMENT_TARGET=11.0
  for t in $ARCHS; do CC='' CXX='' AR='' cargo build --release --target "$t"; done
  cargo build --release # the host build renders the icon
fi

rm -rf "$OUT"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources" "$OUT/icon"
BINS=$(for t in $ARCHS; do printf 'target/%s/release/unix-paint ' "$t"; done)
if [ "$(uname)" = Darwin ]; then
  # shellcheck disable=SC2086
  lipo -create -output "$APP/Contents/MacOS/unix-paint" $BINS
  HOST_BIN=target/aarch64-apple-darwin/release/unix-paint
  [ "$(uname -m)" = arm64 ] || HOST_BIN=target/x86_64-apple-darwin/release/unix-paint
else
  # shellcheck disable=SC2086
  python3 packaging/macos_pack.py lipo "$APP/Contents/MacOS/unix-paint" $BINS
  HOST_BIN=target/release/unix-paint
fi

ICONS=""
for s in 16 32 64 128 256 512 1024; do
  "$HOST_BIN" --export-icon "$OUT/icon/$s.png" "$s"
  ICONS="$ICONS $s=$OUT/icon/$s.png"
done
# shellcheck disable=SC2086
python3 packaging/macos_pack.py icns "$APP/Contents/Resources/Paint.icns" $ICONS
packaging/macos-info-plist.sh "$VERSION" > "$APP/Contents/Info.plist"
printf 'APPL????' > "$APP/Contents/PkgInfo"

# Apple silicon refuses to run unsigned code, so sign ad-hoc (no certificate).
if [ "$(uname)" = Darwin ]; then
  codesign --force --deep --sign - "$APP"
else
  rcodesign sign "$APP" >/dev/null
fi

# The disk image: the app plus an Applications link to drag it onto.
STAGE=$OUT/dmg
mkdir -p "$STAGE"
cp -R "$APP" "$STAGE/"
ln -s /Applications "$STAGE/Applications" # dangling on Linux; copied into the image as a link
rm -f "$DMG"
if [ "$(uname)" = Darwin ]; then
  hdiutil create -volname Paint -srcfolder "$STAGE" -fs HFS+ -format UDZO -ov "$DMG"
else
  IMG=$OUT/Paint.hfs
  KB=$(du -sk "$STAGE" | cut -f1)
  # Room for the files plus HFS+ catalog/journal overhead.
  dd if=/dev/zero of="$IMG" bs=1024 count=$((KB + KB / 5 + 4096)) status=none
  mkfs.hfsplus -v Paint "$IMG" >/dev/null
  hfsplus "$IMG" addall "$STAGE" --symlinks clone_link >/dev/null
  dmg -c zlib build "$IMG" "$DMG" >/dev/null # zlib = UDZO, the usual compressed format
  rm -f "$IMG"
fi
echo "Built $DMG"
