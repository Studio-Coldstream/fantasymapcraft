#!/usr/bin/env bash
# Builds FantasyMapCraft for a browser into $DIST:
#
#   fantasymapcraft-<version>-web.tar.gz   the files a web server gives out as they are: index.html, one .js, one .wasm
#
# usage: packaging/web/package.sh
#
# Needs cargo with the wasm32-unknown-unknown target, CRAFT_FONTS_DIR (a checkout of storytold/craft-fonts) and the wasm-bindgen
# tool of the version in Cargo.lock: on the PATH, or named by WASM_BINDGEN. The server must give the .wasm as application/wasm, and
# over https (or from this computer), as browsers give WebGPU to no other page.
set -euo pipefail
umask 022
[[ $# = 0 ]] || { sed -n '2,12p' "$0"; [[ "$1" = -h || "$1" = --help ]] && exit 0; exit 2; }
# shellcheck source=../env.sh
. "$(dirname "${BASH_SOURCE[0]}")/../env.sh"
HERE="$ROOT/packaging/web"
TARGET=wasm32-unknown-unknown

WANTED="$(awk '/^name = "wasm-bindgen"$/ { getline; gsub(/[^0-9.]/, "", $3); print $3; exit }' "$ROOT/Cargo.lock")"
BINDGEN="${WASM_BINDGEN:-wasm-bindgen}"
if [[ "$("$BINDGEN" --version 2>/dev/null)" != "wasm-bindgen $WANTED" ]]; then
  echo "error: wasm-bindgen $WANTED is needed: cargo install --locked wasm-bindgen-cli --version $WANTED" >&2
  exit 2
fi

# A page is built for size as well; one to try the app with keeps the checks a release drops (env.sh).
[[ "$PROFILE" = release ]] && CARGO_PROFILE=web-release || CARGO_PROFILE="$PROFILE"
NAME="fantasymapcraft-$VERSION$NAME_SUFFIX-web"
WORK="$TARGET_DIR/web-package"
echo "==> $NAME"
rm -rf "$WORK"
mkdir -p "$WORK/$NAME"

# Every browser with WebGPU or WebGL 2 that is kept up to date has these vector instructions; the canvas draws twice as fast with them.
build_flags "$TARGET" -C target-feature=+simd128
(cd "$ROOT" && cargo build --locked --profile "$CARGO_PROFILE" --target "$TARGET" -p fantasymapcraft-web)
"$BINDGEN" --target web --no-typescript --remove-name-section --remove-producers-section --out-dir "$WORK/$NAME" "$TARGET_DIR/$TARGET/$CARGO_PROFILE/fantasymapcraft-web.wasm"
cp "$HERE/index.html" "$WORK/$NAME/"
cp "$ROOT/crates/ui-egui/assets/logo/sextant-small.svg" "$WORK/$NAME/icon.svg"
copy_notices "$WORK/$NAME/licences"
copy_readme "$WORK/$NAME" web
# shellcheck source=assets.sh
. "$HERE/assets.sh"
fingerprint_web "$WORK/$NAME"

tar -C "$WORK" --owner=0 --group=0 --sort=name -czf "$WORK/$NAME.tar.gz.part" "$NAME"
finish "$WORK/$NAME.tar.gz.part" "$NAME.tar.gz"
write_sums "SHA256SUMS-web$NAME_SUFFIX.txt"
echo "==> $DIST/$NAME.tar.gz ($(stat -c %s "$WORK/$NAME"/fantasymapcraft-web_bg-*.wasm) bytes of .wasm, $(stat -c %s "$DIST/$NAME.tar.gz") packed)"
