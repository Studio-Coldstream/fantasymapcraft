#!/usr/bin/env bash
# Builds FantasyMapCraft's packages for Windows (x64) on Linux, into $DIST:
#
#   fantasymapcraft-<version>-windows-x64.msi           an installer for the person who runs it
#   fantasymapcraft-<version>-windows-x64-portable.zip  the programs and the licences in a folder
#
# usage: packaging/windows/package.sh [--skip-build] [--formats "zip msi"]
#
# Needs cargo with the x86_64-pc-windows-gnullvm target, zig, zip, CRAFT_FONTS_DIR (a checkout of storytold/craft-fonts) and, for the
# .msi, wixl (msitools): WIXL may name a command that runs it, such as one in a container that sees this repository's target folder.
set -euo pipefail
umask 022
# shellcheck source=../env.sh
. "$(dirname "${BASH_SOURCE[0]}")/../env.sh"
HERE="$ROOT/packaging/windows"

SKIP_BUILD=0
FORMATS="zip msi"
while [[ $# -gt 0 ]]; do
  case "$1" in
    --skip-build) SKIP_BUILD=1; shift ;;
    --formats) FORMATS="${2:?--formats needs a list}"; shift 2 ;;
    -h | --help) sed -n '2,10p' "$0"; exit 0 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done
for format in $FORMATS; do
  case "$format" in zip | msi) ;; *) echo "unknown format: $format" >&2; exit 2 ;; esac
done
has() { [[ " $FORMATS " == *" $1 "* ]]; }

NAME="fantasymapcraft-$VERSION$NAME_SUFFIX-windows-x64"
WORK="$TARGET_DIR/windows-package"
FILES="$WORK/files"
BIN="$TARGET_DIR/x86_64-pc-windows-gnullvm/$PROFILE"
# shellcheck source=version.sh
# Installer ordering also identifies a portable Windows package and its resources.
. "$HERE/version.sh"
check_msi_version
echo "==> $NAME ($FORMATS)"

rm -rf "$WORK"
mkdir -p "$FILES/licences"
(cd "$ROOT" && env -u CARGO_BUILD_TARGET cargo run --locked -p fantasymapcraft-ui-egui --example app-icons -- ico) >"$FILES/app.ico"

# One program, with its icon and details linked in.
build() {
  local bin="$1" description="$2" res
  shift 2
  sed -e "s/@NUMBERS@/${NUMBERS//./,},0/" -e "s/@VERSION@/$VERSION$NAME_SUFFIX/" -e "s/@BIN@/$bin/" -e "s/@DESCRIPTION@/$description/" \
    "$HERE/app.rc.in" >"$FILES/$bin.rc"
  (cd "$FILES" && zig rc /fo "$WORK/$bin.res" "$bin.rc")
  rm "$FILES/$bin.rc"
  # Cargo links again only when the arguments change, so a changed resource has another name.
  res="$WORK/$bin-$(sha256sum "$WORK/$bin.res" | cut -c1-16).res"
  mv "$WORK/$bin.res" "$res"
  (cd "$ROOT" && cargo xtask windows rustc --locked --profile "$PROFILE" -p "$bin" --bin "$bin" -- -C "link-arg=$res" "$@")
}
build_flags x86_64-pc-windows-gnullvm
if [[ "$SKIP_BUILD" = 0 ]]; then
  # The app is its window also in a trial build, which Rust would give a console.
  build fantasymapcraft "FantasyMapCraft" -C link-arg=-Wl,--subsystem,windows
  build fantasymapcraft-cli "FantasyMapCraft from the command line"
fi
cp "$BIN/fantasymapcraft.exe" "$BIN/fantasymapcraft-cli.exe" "$FILES/"
# Run the staged programs, including the GUI executable's early --version path, under Wine.
for bin in fantasymapcraft fantasymapcraft-cli; do
  check_version "$bin" "$(WINEDEBUG=-all "${WINE:-wine}" "$FILES/$bin.exe" --version)"
done
# Keep the real PE imports with the package evidence; do not infer runtime needs from the target name.
objdump -p "$FILES/fantasymapcraft.exe" "$FILES/fantasymapcraft-cli.exe" >"$WORK/imports.txt"
copy_readme "$FILES" windows
# The Notepad of the oldest Windows this runs on knows no other end of a line.
sed -i 's/$/\r/' "$FILES/README.txt"
copy_notices "$FILES/licences"
# Notepad wants an ending.
for file in LICENSE-MIT LICENSE-APACHE NOTICE; do mv "$FILES/licences/$file" "$FILES/licences/$file.txt"; done

if has zip; then
  mkdir "$WORK/zip"
  cp -R "$FILES" "$WORK/zip/$NAME"
  rm "$WORK/zip/$NAME/app.ico"
  (cd "$WORK/zip" && zip -qrX "$WORK/portable.zip" "$NAME")
  finish "$WORK/portable.zip" "$NAME-portable.zip"
fi

if has msi; then
  n=0
  for file in "$FILES"/licences/*; do
    n=$((n + 1))
    echo "<File Id=\"Licence$n\" Source=\"$file\" />"
  done >"$WORK/licences.wxi"
  installer_language="${FANTASYMAPCRAFT_INSTALLER_LANGUAGE:-en}"
  case "$installer_language" in en|de|es|fi|fr|sv|uk|zh-hans) ;; *) echo "Unsupported installer language: $installer_language" >&2; exit 1 ;; esac
  installer_source="$(localized windows/fantasymapcraft.wxs "windows/$installer_language/fantasymapcraft.wxs")"
  if [[ ! -f "$installer_source" || ( "$installer_language" != en && "$installer_source" != *"/$installer_language/"* ) ]]; then echo "No translated catalog for installer language: $installer_language" >&2; exit 1; fi
  sed -e "/@LICENCES@/r $WORK/licences.wxi" "$installer_source" >"$WORK/fantasymapcraft.wxs"
  # shellcheck disable=SC2086 # WIXL is a command with its arguments.
  ${WIXL:-wixl} --arch x64 -D "Version=$NUMBERS" -D "Shown=$VERSION$NAME_SUFFIX" -D "Files=$FILES" -D "Repository=$REPOSITORY" -o "$WORK/setup.msi" "$WORK/fantasymapcraft.wxs"
  if [[ "$installer_language" = en ]]; then finish "$WORK/setup.msi" "$NAME.msi"; else finish "$WORK/setup.msi" "$NAME-$installer_language.msi"; fi
fi

write_sums "SHA256SUMS-windows-x64$NAME_SUFFIX.txt"
ls -lh "$DIST"
