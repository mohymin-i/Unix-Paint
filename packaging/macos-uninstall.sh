#!/bin/sh
# Uninstall Paint for Unix from this Mac: the app, its settings, crash-recovery copies, and the
# files macOS keeps for it. Your own pictures are never touched.
#
#   sh uninstall.sh            list what will be removed, ask, then remove it
#   sh uninstall.sh --dry-run  only list what would be removed
#   sh uninstall.sh --yes      remove without asking
#
# The same script ships inside the app (Paint.app/Contents/Resources/uninstall.sh) and on the
# disk image ("Uninstall Paint.command", which opens in Terminal when double-clicked).
set -u

BUNDLE_ID="org.unixpaint.Paint"
DRY_RUN=0
ASSUME_YES=0
for arg in "$@"; do
  case "$arg" in
    --dry-run|-n) DRY_RUN=1 ;;
    --yes|-y) ASSUME_YES=1 ;;
    -h|--help) sed -n '2,11p' "$0"; exit 0 ;;
    *) echo "Unknown option: $arg (try --help)" >&2; exit 2 ;;
  esac
done

LSREGISTER=/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister

# Paint must be closed, or it would write its settings back (and lose unsaved work if killed).
if pgrep -x unix-paint >/dev/null 2>&1 && [ "$DRY_RUN" -eq 0 ]; then
  echo "Paint is still open. Save your work, quit Paint (⌘Q), then run this again." >&2
  exit 1
fi

bundle_id_of() {
  /usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$1/Contents/Info.plist" 2>/dev/null
}

# Everything to remove, one path per line.
TARGETS=""
add() { [ -e "$1" ] && TARGETS="$TARGETS
$1"; }

# The app: only copies that really are this Paint (other apps may also be called Paint.app).
APPS=""
for app in "/Applications/Paint.app" "$HOME/Applications/Paint.app"; do
  if [ -d "$app" ] && [ "$(bundle_id_of "$app")" = "$BUNDLE_ID" ]; then
    APPS="$APPS
$app"
    add "$app"
  fi
done

# Settings, crash-recovery copies, the desktop-picture copy and the print spool file.
DATA="$HOME/Library/Application Support/unix-paint"
add "$DATA"
# Files macOS keeps per app: preferences (e.g. the last folder in Open/Save panels), saved
# window state, caches.
add "$HOME/Library/Preferences/$BUNDLE_ID.plist"
add "$HOME/Library/Saved Application State/$BUNDLE_ID.savedState"
add "$HOME/Library/Caches/$BUNDLE_ID"
add "$HOME/Library/HTTPStorages/$BUNDLE_ID"
add "$HOME/Library/WebKit/$BUNDLE_ID"

TARGETS=$(printf '%s\n' "$TARGETS" | sed '/^$/d')

# Other copies of the app (a build folder, a second download) are only reported.
OTHERS=""
if command -v mdfind >/dev/null 2>&1; then
  OTHERS=$(mdfind "kMDItemCFBundleIdentifier == '$BUNDLE_ID'" 2>/dev/null | while IFS= read -r p; do
    # (Leading parentheses: bash 3.2, macOS's /bin/sh, can't parse bare patterns inside $(...).)
    case "$p" in
      (/Volumes/*) ;;                                  # the disk image itself
      ("/Applications/Paint.app"|"$HOME/Applications/Paint.app") ;;
      (*) echo "$p" ;;
    esac
  done)
fi

if [ -z "$TARGETS" ]; then
  echo "Paint doesn't appear to be installed: nothing to remove."
  [ -n "$OTHERS" ] && printf '\nOther copies of Paint.app found (not removed):\n%s\n' "$OTHERS"
  exit 0
fi

echo "This will remove:"
printf '%s\n' "$TARGETS" | sed 's/^/  /'

RECOVERED=$(ls "$DATA/recovery/"*.paint 2>/dev/null | wc -l | tr -d ' ')
if [ "${RECOVERED:-0}" -gt 0 ]; then
  echo
  echo "Warning: $RECOVERED unsaved picture(s) from a crash are waiting in $DATA/recovery."
  echo "Open Paint and restore them first if you want to keep them."
fi
if [ -n "$OTHERS" ]; then
  printf '\nOther copies of Paint.app were found and will be left alone:\n%s\n' "$(printf '%s\n' "$OTHERS" | sed 's/^/  /')"
fi
echo
echo "Your pictures are not affected. If you set a desktop picture with Paint, choose a new one"
echo "in System Settings > Wallpaper afterwards. If Paint is kept in the Dock, drag it out."

if [ "$DRY_RUN" -eq 1 ]; then
  echo
  echo "(Dry run: nothing was removed.)"
  exit 0
fi

if [ "$ASSUME_YES" -eq 0 ]; then
  printf '\nRemove these now? [y/N] '
  read -r answer
  case "$answer" in
    y|Y|yes|YES) ;;
    *) echo "Nothing was removed."; exit 0 ;;
  esac
fi

# Unregister the app from Launch Services first, so Finder forgets its file types.
printf '%s\n' "$APPS" | sed '/^$/d' | while IFS= read -r app; do
  [ -x "$LSREGISTER" ] && "$LSREGISTER" -u "$app" >/dev/null 2>&1
done
# Drop the cached preferences domain before deleting its file (cfprefsd would rewrite it).
defaults delete "$BUNDLE_ID" >/dev/null 2>&1

FAILED=0
printf '%s\n' "$TARGETS" | {
  while IFS= read -r path; do
    if rm -rf "$path" 2>/dev/null && [ ! -e "$path" ]; then
      echo "Removed $path"
    else
      echo "Couldn't remove $path (try: sudo rm -rf \"$path\")" >&2
      FAILED=1
    fi
  done
  exit $FAILED
}
STATUS=$?

if [ "$STATUS" -eq 0 ]; then
  echo
  echo "Paint has been uninstalled."
fi
exit $STATUS
