#!/usr/bin/env bash
# On an Apple silicon Mac: CRAFT_FONTS_DIR=<checkout> packaging/macos/package.sh
# Needs Xcode command line tools, Rust (aarch64-apple-darwin), and cached Cargo dependencies. Works over ssh; nobody has to be logged in at the screen.
# Makes an ad-hoc signed .app, .dmg and ditto .zip; no Apple certificate or notarisation (D354).
set -euo pipefail
umask 022
if [[ $# != 0 ]]; then echo "usage: CRAFT_FONTS_DIR=<checkout> packaging/macos/package.sh" >&2; exit 2; fi
[[ "$(uname -s)" = Darwin && "$(uname -m)" = arm64 ]] || {
  echo "error: run on an Apple silicon Mac, outside Rosetta" >&2; exit 2;
}
for tool in cargo rustc codesign hdiutil ditto iconutil plutil xcrun shasum; do
  command -v "$tool" >/dev/null || { echo "error: missing $tool" >&2; exit 2; }
done
# shellcheck source=../env.sh
. "$(dirname "${BASH_SOURCE[0]}")/../env.sh"
# shellcheck source=metadata.sh
. "$ROOT/packaging/macos/metadata.sh"
mac_metadata
# Rust's minimum for aarch64-apple-darwin, also the first Apple silicon macOS.
# Set explicitly for Rust and native dependencies; verify the linked outputs below.
export MACOSX_DEPLOYMENT_TARGET="$MIN_MACOS"
WORK="$(mktemp -d "$TARGET_DIR/macos-package.XXXXXX")"
APP="$WORK/image/FantasyMapCraft.app"
CONTENTS="$APP/Contents"
BIN="$TARGET_DIR/aarch64-apple-darwin/$PROFILE"
mkdir -p "$CONTENTS/MacOS" "$CONTENTS/Resources" "$WORK/FantasyMapCraft.iconset"
cd "$ROOT"
build_flags aarch64-apple-darwin
JOBS="${CARGO_BUILD_JOBS:-4}"
cargo build --offline --locked -j "$JOBS" --profile "$PROFILE" --target aarch64-apple-darwin -p fantasymapcraft -p fantasymapcraft-cli
# Of the same profile, so that the libraries are not built a second time.
cargo build --offline --locked -j "$JOBS" --profile "$PROFILE" --target aarch64-apple-darwin -p fantasymapcraft-ui-egui --example app-icons
for program in fantasymapcraft fantasymapcraft-cli; do
  cp "$BIN/$program" "$CONTENTS/MacOS/$program"
  chmod 755 "$CONTENTS/MacOS/$program"
  [[ "$(xcrun lipo -archs "$CONTENTS/MacOS/$program")" = arm64 ]] || {
    echo "error: $program is not arm64 only" >&2; exit 1;
  }
  # Refuse a lying minimum, including a dependency linked for a newer macOS.
  xcrun otool -l "$CONTENTS/MacOS/$program" >"$WORK/$program.load-commands"
  awk -v floor="$MIN_MACOS" '
    $1 == "cmd" { build = ($2 == "LC_BUILD_VERSION"); old = ($2 == "LC_VERSION_MIN_MACOSX") }
    (build && $1 == "minos") || (old && $1 == "version") {
      seen++; if ($2 != floor && $2 != floor ".0") bad = 1
    }
    END { exit (!seen || bad) }
  ' "$WORK/$program.load-commands" || { echo "error: $program requires a macOS other than $MIN_MACOS" >&2; exit 1; }
  check_version "$program" "$("$CONTENTS/MacOS/$program" --version)"
done
for size in 16 32 128 256 512; do
  "$BIN/examples/app-icons" png "$size" >"$WORK/FantasyMapCraft.iconset/icon_${size}x${size}.png"
  "$BIN/examples/app-icons" png "$((size * 2))" >"$WORK/FantasyMapCraft.iconset/icon_${size}x${size}@2x.png"
done
iconutil -c icns "$WORK/FantasyMapCraft.iconset" -o "$CONTENTS/Resources/FantasyMapCraft.icns"
mac_plist >"$CONTENTS/Info.plist"
plutil -lint "$CONTENTS/Info.plist"
copy_notices "$CONTENTS/Resources/licences"
copy_readme "$CONTENTS/Resources" macos
ln -s /Applications "$WORK/image/Applications"
# Beside the app in the image, where who is stopped by the Mac's warning still sees it.
cp "$CONTENTS/Resources/README.txt" "$WORK/image/README.txt"
# Sign nested code first; the bundle seal is the LAST change to the app. No --deep signing.
codesign --force --sign - "$CONTENTS/MacOS/fantasymapcraft-cli"
codesign --force --sign - "$APP"
codesign --verify --strict --verbose=2 "$CONTENTS/MacOS/fantasymapcraft-cli"
codesign --verify --deep --strict --verbose=2 "$APP"
codesign --display --verbose=2 "$APP"
# It mounts a disk of its own while it works, which the system's scanner sometimes holds ("Resource busy"): it is tried again.
for try in 1 2 3; do
  if hdiutil create -volname FantasyMapCraft -srcfolder "$WORK/image" -format UDZO -ov "$WORK/$NAME.dmg"; then break; fi
  [[ "$try" != 3 ]] || { echo "error: hdiutil made no disk image" >&2; exit 1; }
  sleep 10
done
hdiutil verify "$WORK/$NAME.dmg"
ditto -c -k --sequesterRsrc --keepParent "$APP" "$WORK/$NAME.zip"
finish "$WORK/$NAME.dmg" "$NAME.dmg"
finish "$WORK/$NAME.zip" "$NAME.zip"
# macOS has shasum, not GNU sha256sum. Leave the shared environment untouched.
(cd "$DIST" && shasum -a 256 "${MADE[@]}" >"SHA256SUMS-macos-aarch64$NAME_SUFFIX.txt.part" &&
  mv -f "SHA256SUMS-macos-aarch64$NAME_SUFFIX.txt.part" "SHA256SUMS-macos-aarch64$NAME_SUFFIX.txt")
echo "Made $DIST/$NAME.{dmg,zip}; signed bundle and load-command reports kept in $WORK"
echo "Next: packaging/macos/try.sh, then what docs/releasing.md says a person must look at."
