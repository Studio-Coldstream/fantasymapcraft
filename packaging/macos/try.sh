#!/usr/bin/env bash
# Tries, on the Mac that package.sh ran on, what can be tried of its packages without a screen (over ssh too); docs/releasing.md says what is
# left for a person. Every check says `ok` or `FAIL` and the rest goes on; it ends with 1 if one failed.
#
# usage: [DIST=folder] packaging/macos/try.sh
#
# It writes to a folder of its own, removed at the end, with the program's data folder in it, and leaves the Mac's settings alone.
set -uo pipefail
[[ $# = 0 && "$(uname -s)" = Darwin ]] || { sed -n '2,8p' "$0"; exit 2; }
DIST="$(cd "${DIST:-$(dirname "${BASH_SOURCE[0]}")/../../dist/release}" && pwd)" || exit 2
dmgs=("$DIST"/fantasymapcraft-*-macos-aarch64.dmg)
[[ ${#dmgs[@]} = 1 && -f "${dmgs[0]}" ]] || { echo "error: one .dmg is wanted in $DIST" >&2; exit 2; }
DMG="${dmgs[0]}"
WORK="$(mktemp -d "${TMPDIR:-/tmp}/fmc-try.XXXXXX")"
IMAGE="$WORK/image"
mkdir "$IMAGE" "$WORK/zip"
trap 'hdiutil detach -quiet -force "$IMAGE" 2>/dev/null; rm -rf "$WORK"' EXIT
export FANTASYMAPCRAFT_DATA_DIR="$WORK/data"

failed=0
check() {
  local what="$1"
  shift
  if "$@" >"$WORK/said" 2>&1; then echo "ok    $what"; else echo "FAIL  $what"; sed 's/^/      /' "$WORK/said" | head -20; failed=$((failed + 1)); fi
}
says() { grep -q "$1" <<<"$("${@:2}" 2>&1)"; }

echo "macOS $(sw_vers -productVersion), $(uname -m); $(basename "$DMG"), $(stat -f %z "$DMG") bytes"
sums() { cd "$DIST" && shasum -a 256 -c SHA256SUMS-macos-aarch64*.txt; }
check "the files have the sums of their list" sums
check "the disk image is whole" hdiutil verify "$DMG"
check "it opens" hdiutil attach -nobrowse -readonly -mountpoint "$IMAGE" "$DMG"
beside() { [[ "$(readlink "$IMAGE/Applications")" = /Applications && -s "$IMAGE/README.txt" ]]; }
check "Applications and README.txt lie beside the app" beside

# As a person installs it, from each of the two files.
check "the app is copied out of the image" ditto "$IMAGE/FantasyMapCraft.app" "$WORK/FantasyMapCraft.app"
check "the .zip is unpacked" ditto -x -k "${DMG%.dmg}.zip" "$WORK/zip"
check "both have the same app" diff -r "$WORK/FantasyMapCraft.app" "$WORK/zip/FantasyMapCraft.app"
for app in "$WORK/FantasyMapCraft.app" "$WORK/zip/FantasyMapCraft.app"; do
  check "its signature holds after that" codesign --verify --deep --strict --verbose=2 "$app"
done
APP="$WORK/FantasyMapCraft.app"
check "it is signed ad hoc, for nobody" says 'Signature=adhoc' codesign --display --verbose=2 "$APP"
check "Info.plist can be read" plutil -lint "$APP/Contents/Info.plist"
check "the icon has its pictures" iconutil -c iconset "$APP/Contents/Resources/FantasyMapCraft.icns" -o "$WORK/icon.iconset"

CLI="$APP/Contents/MacOS/fantasymapcraft-cli"
version="$("$CLI" --version 2>&1 | cut -d' ' -f2-)"
echo "      version: $version"
check "the window's program says the same version" says "$version" "$APP/Contents/MacOS/fantasymapcraft" --version
check "the licences are in it" says 'Apache' "$CLI" licences
for kind in world city battle; do
  check "a $kind map is made" "$CLI" new --kind "$kind" --out "$WORK/$kind.fmap" --seed 4
  check "and drawn" "$CLI" render --map "$WORK/$kind.fmap" --out "$WORK/$kind.png" --px 600
  check "as a PNG that the Mac reads" sips -g pixelWidth "$WORK/$kind.png"
done

# As a browser marks what it fetched. What Gatekeeper says of it is what sends a person to Open Anyway: it must refuse, and call nothing damaged.
xattr -r -w com.apple.quarantine "0083;$(printf %x "$(date +%s)");Safari;" "$APP"
gatekeeper="$(spctl --assess --type execute --verbose=4 "$APP" 2>&1)"
echo "      Gatekeeper on a copy marked as downloaded: ${gatekeeper//$'\n'/; }"
refused() { grep -q rejected <<<"$gatekeeper" && ! grep -qiE 'damaged|invalid|sealed resource' <<<"$gatekeeper"; }
check "it refuses the app for want of a certificate only" refused

echo
if [[ "$failed" = 0 ]]; then echo "All of it holds. Not tried: the window, Finder, Open Anyway, quitting (docs/releasing.md)."; else echo "$failed failed"; exit 1; fi
