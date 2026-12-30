#!/usr/bin/env bash
# Behaviour checks without building or publishing packages. Uses only synthetic program/asset fixtures.
set -euo pipefail
# Required even when a command is used in a conditional that would hide its absence.
for tool in bash sh python3 awk basename cat chmod cmp cp cut date dirname dpkg find git grep ln mkdir mktemp mv readlink rm sed sha256sum shasum sort touch tr wc xargs; do
  command -v "$tool" >/dev/null || { echo "error: missing $tool" >&2; exit 1; }
done
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TEST_ROOT="$(mktemp -d)"
trap 'rm -rf "$TEST_ROOT"' EXIT
mkdir -p "$TEST_ROOT/fonts/fonts"
export CRAFT_FONTS_DIR="$TEST_ROOT/fonts"
export DIST="$TEST_ROOT/dist" CARGO_TARGET_DIR="$TEST_ROOT/target"
export FANTASYMAPCRAFT_COMMIT=nobodys-word FANTASYMAPCRAFT_PROFILE=release-checked
unset FANTASYMAPCRAFT_VERSION
. "$ROOT/packaging/env.sh"
if (export FANTASYMAPCRAFT_VERSION=999.0.0; . "$ROOT/packaging/env.sh") 2>"$TEST_ROOT/error"; then
  echo 'FAIL: outside version accepted' >&2; exit 1
fi
grep -q 'must equal workspace' "$TEST_ROOT/error"
COMMIT="${FANTASYMAPCRAFT_COMMIT:?this is no checkout}"
[[ "$COMMIT" != nobodys-word ]]
check_version fantasymapcraft "fantasymapcraft $VERSION-trial ($COMMIT)"
for actual in "fantasymapcraft $VERSION" "fantasymapcraft $VERSION ($COMMIT)" "fantasymapcraft $VERSION-trial (stale)"; do
  if check_version fantasymapcraft "$actual" 2>/dev/null; then echo "FAIL: stale binary accepted: $actual"; exit 1; fi
done
. "$ROOT/packaging/windows/version.sh"
export FANTASYMAPCRAFT_PREVIOUS_MSI_VERSION=1.2.65535 FANTASYMAPCRAFT_MSI_VERSION=1.3.0
check_msi_version
for value in 1.2.65535 1.2.0 256.0.0 0.256.0 1.0.65536 1.0.0.1 01.0.0; do
  if FANTASYMAPCRAFT_MSI_VERSION="$value" check_msi_version 2>/dev/null; then echo "FAIL: MSI version accepted: $value"; exit 1; fi
done
[[ $(msi_number 255.255.65535) -gt $(msi_number 255.255.65534) ]]
copy_readme "$TEST_ROOT" linux
grep -q "FantasyMapCraft $VERSION-trial" "$TEST_ROOT/README.txt"
for kinds in linux 'linux appimage' windows macos web; do
  # shellcheck disable=SC2086 # Kinds are words of their own.
  GLIBC=2.35 LIBRARIES=libx copy_readme "$TEST_ROOT" $kinds
  if grep -E '@[A-Z]+@|\[\[' "$TEST_ROOT/README.txt"; then echo "FAIL: README for $kinds has a mark left"; exit 1; fi
  grep -q 'THIS IS A TRIAL' "$TEST_ROOT/README.txt" && grep -q 'We claim nothing' "$TEST_ROOT/README.txt"
done
copy_readme "$TEST_ROOT" windows
if grep -E 'Open Anyway|\.deb|Once a day' "$TEST_ROOT/README.txt"; then echo 'FAIL: the Windows README tells of others'; exit 1; fi
copy_readme "$TEST_ROOT" web
if grep -E 'newer version|To remove|TO REMOVE' "$TEST_ROOT/README.txt"; then echo 'FAIL: the README of the web tells of an installed program'; exit 1; fi

# Without translations a package takes its sources as they are and runs no cargo; with one, what xtask makes of them, for this computer.
mkdir -p "$TEST_ROOT/tree/i18n" "$TEST_ROOT/bin"
printf '#!/bin/sh\necho "for ${CARGO_BUILD_TARGET:-here}: $*" >>"%s/cargo"\n' "$TEST_ROOT" >"$TEST_ROOT/bin/cargo"
chmod +x "$TEST_ROOT/bin/cargo"
touch "$TEST_ROOT/tree/i18n/"{catalog.schema,notes,reviewed}.json
localized_there() { ROOT="$TEST_ROOT/tree" CARGO_BUILD_TARGET=elsewhere PATH="$TEST_ROOT/bin:$PATH" localized "$@"; }
[[ "$(localized_there linux/a.desktop a.desktop)" = "$TEST_ROOT/tree/packaging/linux/a.desktop" && ! -e "$TEST_ROOT/cargo" ]]
touch "$TEST_ROOT/tree/i18n/sv.json"
[[ "$(localized_there linux/a.desktop a.desktop)" = "$TEST_ROOT/tree/target/i18n/packaging/a.desktop" ]]
grep -q '^for here: run --locked -p xtask -- i18n$' "$TEST_ROOT/cargo"

# What Debian's tools take for newer: a trial, a candidate, the version, the next one.
debs=()
for pair in '1.2.0-rc.1 -trial' '1.2.0-rc.1' '1.2.0-rc.2' '1.2.0 -trial' '1.2.0' '1.2.1 -trial'; do
  read -r v suffix <<<"$pair"
  debs+=("$(VERSION="$v" NAME_SUFFIX="$suffix" deb_version)")
done
# What the first trials were called; every later one is newer.
debs=("1.2.0~rc.1~trial" "${debs[@]}")
for ((i = 1; i < ${#debs[@]}; i++)); do
  dpkg --compare-versions "${debs[i - 1]}" lt "${debs[i]}" || { echo "FAIL: ${debs[i - 1]} is not older than ${debs[i]}"; exit 1; }
done

# A change in WASM changes both its own name and the glue's; an old page still resolves.
. "$ROOT/packaging/web/assets.sh"
mkdir -p "$TEST_ROOT/site" "$TEST_ROOT/old" "$TEST_ROOT/new"
for version in old new; do
  dir="$TEST_ROOT/$version"
  printf '%s' "$version" >"$dir/fantasymapcraft-web_bg.wasm"
  printf '%s\n' 'import { f } from "./snippets/lib-1/inline0.js";' '"./snippets/lib-1/inline0.js": f,' \
    'new URL("fantasymapcraft-web_bg.wasm", import.meta.url)' >"$dir/fantasymapcraft-web.js"
  mkdir -p "$dir/snippets/lib-1"
  printf '%s' "$version" >"$dir/snippets/lib-1/inline0.js"
  cp "$ROOT/packaging/web/index.html" "$dir/index.html"
  printf '%s' '<svg/>' >"$dir/icon.svg"
  fingerprint_web "$dir"
  cp -r "$dir"/* "$TEST_ROOT/site/"
done
[[ $(find "$TEST_ROOT/site" -name '*.wasm' | wc -l) = 2 ]]
[[ $(find "$TEST_ROOT/site" -maxdepth 1 -name '*.js' | wc -l) = 2 ]]
for version in old new; do
  js="$(sed -n 's/.*import("\.\/\([^"]*\)").*/\1/p' "$TEST_ROOT/$version/index.html")"
  wasm="$(sed -n 's/.*new URL("\([^"]*\)".*/\1/p' "$TEST_ROOT/site/$js")"
  cmp "$TEST_ROOT/site/$wasm" <(printf '%s' "$version")
  piece="$(sed -n 's/.*from "\.\/\([^"]*\)".*/\1/p' "$TEST_ROOT/site/$js")"
  cmp "$TEST_ROOT/site/$piece" <(printf '%s' "$version")
  # What the program asks the glue for keeps the name it was built with.
  grep -qF '"./snippets/lib-1/inline0.js": f' "$TEST_ROOT/site/$js"
  [[ "$js" = "fantasymapcraft-web-$(sha256sum "$TEST_ROOT/site/$js" | cut -d' ' -f1).js" ]]
done

# Registration is explicit, never replaces the Debian ID or another AppImage's entry,
# and removal cannot remove a different AppImage's registration.
mkdir -p "$TEST_ROOT/app/usr/bin" "$TEST_ROOT/data/applications"
cp "$ROOT/packaging/linux/AppRun" "$TEST_ROOT/app/AppRun"
printf '#!/bin/sh\nexit 0\n' >"$TEST_ROOT/app/usr/bin/fantasymapcraft"
cp "$TEST_ROOT/app/usr/bin/fantasymapcraft" "$TEST_ROOT/app/usr/bin/fantasymapcraft-cli"
chmod +x "$TEST_ROOT/app/usr/bin/"*
export XDG_DATA_HOME="$TEST_ROOT/data" APPIMAGE="$TEST_ROOT/first image.AppImage"
touch "$APPIMAGE" "$TEST_ROOT/other.AppImage"
entry="$XDG_DATA_HOME/applications/studio.coldstream.fantasymapcraft.AppImage.desktop"
deb="$XDG_DATA_HOME/applications/studio.coldstream.fantasymapcraft.desktop"
printf '%s' 'Debian entry' >"$deb"
"$TEST_ROOT/app/AppRun"
[[ ! -e "$entry" ]]
"$TEST_ROOT/app/AppRun" --integrate
if APPIMAGE="$TEST_ROOT/other.AppImage" "$TEST_ROOT/app/AppRun" --integrate 2>/dev/null; then exit 1; fi
if APPIMAGE="$TEST_ROOT/other.AppImage" "$TEST_ROOT/app/AppRun" --unintegrate 2>/dev/null; then exit 1; fi
[[ -f "$entry" ]]
"$TEST_ROOT/app/AppRun" --unintegrate
# An AppImage that was deleted without it holds up no other.
"$TEST_ROOT/app/AppRun" --integrate
rm "$APPIMAGE"
APPIMAGE="$TEST_ROOT/other.AppImage" "$TEST_ROOT/app/AppRun" --integrate
grep -qx "X-FantasyMapCraft-AppImage=$TEST_ROOT/other.AppImage" "$entry"
APPIMAGE="$TEST_ROOT/other.AppImage" "$TEST_ROOT/app/AppRun" --unintegrate
[[ ! -e "$entry" && $(cat "$deb") = 'Debian entry' ]]
printf '%s\n' 'packaging: version, MSI ordering, README, cached web upgrade and AppImage ownership checks passed'
