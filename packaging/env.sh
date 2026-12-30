# shellcheck shell=bash
# Adapted from storytold/craft-anything, packaging/env.sh at 44c89badd69c76eca7fd79315263a9ae80b5770f
# (MIT OR Apache-2.0): the version reader and the names the suite's release workflow sets.
#
# Shared by the packaging scripts, which source it. It sets:
#   ROOT, APP_ID, VERSION, REPOSITORY, DIST, PROFILE, NAME_SUFFIX, TARGET_DIR
# gives the build its commit (FANTASYMAPCRAFT_COMMIT) and what it is packaged as (FANTASYMAPCRAFT_PACKAGE)
# and checks that the label faces are built in (CRAFT_FONTS_DIR).
#
# From the environment: FANTASYMAPCRAFT_VERSION, DIST (default dist/release), and
# FANTASYMAPCRAFT_PROFILE, `release` or `release-checked`. A `release-checked` package is for trying the app before the map format is
# final: only a build with debug assertions saves maps until then. Its files are named `-trial`.

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# The one place the id is set for the scripts; `main.rs` gives it to the window (`APP_ID`).
APP_ID=studio.coldstream.fantasymapcraft

# What [workspace.package] says of $1.
workspace_package() {
  awk -v key="$1" '
    /^\[/ { in_pkg = ($0 == "[workspace.package]") ; next }
    in_pkg && $1 == key { gsub(/[" ]/, "", $3); print $3; exit }
  ' "$ROOT/Cargo.toml"
}
VERSION="$(workspace_package version)"
if [[ ${FANTASYMAPCRAFT_VERSION+x} && "$FANTASYMAPCRAFT_VERSION" != "$VERSION" ]]; then
  echo "error: FANTASYMAPCRAFT_VERSION must equal workspace version $VERSION" >&2
  exit 2
fi
[ -n "$VERSION" ] || { echo "error: no [workspace.package] version in $ROOT/Cargo.toml" >&2; exit 1; }
# Where the project lives, as the packages tell it: the one line that says so.
REPOSITORY="$(workspace_package repository)"
[ -n "$REPOSITORY" ] || { echo "error: no [workspace.package] repository in $ROOT/Cargo.toml" >&2; exit 1; }

# The program tells the commit it was built from (Help, About), which is this checkout's and nobody else's word; with "changed" where not all of it is
# committed. Where this is no checkout of its own, also inside another one, it tells none.
FANTASYMAPCRAFT_COMMIT=""
if [ "$(git -C "$ROOT" rev-parse --show-toplevel 2>/dev/null || true)" = "$(cd "$ROOT" && pwd -P)" ]; then
  FANTASYMAPCRAFT_COMMIT="$(git -C "$ROOT" rev-parse --short=10 --verify --quiet 'HEAD^{commit}' || true)"
fi
if [ -n "$FANTASYMAPCRAFT_COMMIT" ]; then
  if [ -n "$(git -C "$ROOT" status --porcelain 2>/dev/null || echo unknown)" ]; then FANTASYMAPCRAFT_COMMIT="$FANTASYMAPCRAFT_COMMIT, changed"; fi
  export FANTASYMAPCRAFT_COMMIT
else
  unset FANTASYMAPCRAFT_COMMIT
fi

PROFILE="${FANTASYMAPCRAFT_PROFILE:-release}"
case "$PROFILE" in
  release) NAME_SUFFIX="" ;;
  release-checked) NAME_SUFFIX="-trial" ;;
  *) echo "error: FANTASYMAPCRAFT_PROFILE is release or release-checked, not $PROFILE" >&2; exit 2 ;;
esac
# The program knows what it was packaged as: only one given out as a version looks for a newer one by itself (apps/fantasymapcraft/src/updates.rs).
if [ -z "$NAME_SUFFIX" ]; then FANTASYMAPCRAFT_PACKAGE=release; else FANTASYMAPCRAFT_PACKAGE=trial; fi
export FANTASYMAPCRAFT_PACKAGE
case "${FANTASYMAPCRAFT_COMMIT:-}" in
  "" | *", changed")
    if [ "$PROFILE" = release ]; then echo "error: a release is built from a commit, and there are changes here that are in none (git status)" >&2; exit 1; fi
    echo "not all of this is in a commit: the programs say so, or name none" >&2 ;;
esac

# Programs name the source file of a panic, and so the home folder of whoever built them: they get these in its place. $1 is the target cargo
# builds for, what follows are further flags for rustc.
build_flags() {
  local upper home="${CARGO_HOME:-$HOME/.cargo}"
  upper="$(tr 'a-z-' 'A-Z_' <<<"$1")"
  shift
  # Cargo splits the flags at spaces.
  [[ "$ROOT$home" = *" "* ]] || set -- "$@" "--remap-path-prefix=$home=cargo" "--remap-path-prefix=$ROOT=fantasymapcraft"
  export "CARGO_TARGET_${upper}_RUSTFLAGS=$*"
}

DIST="${DIST:-$ROOT/dist/release}"
mkdir -p "$DIST"
DIST="$(cd "$DIST" && pwd)"
# Cargo runs in $ROOT, the script may not: one folder for both.
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
mkdir -p "$TARGET_DIR"
TARGET_DIR="$(cd "$TARGET_DIR" && pwd)"
export CARGO_TARGET_DIR="$TARGET_DIR"

# Maps draw their labels in craft-fonts' faces: a package without them would draw other ones.
export CRAFT_FONTS_REQUIRED=1
[ -d "${CRAFT_FONTS_DIR:-}/fonts" ] || { echo "error: CRAFT_FONTS_DIR names no checkout of storytold/craft-fonts" >&2; exit 2; }

# Puts a finished package ($1, in $WORK) into $DIST under its name ($2), and its sum into the list: half a file never has a final name.
MADE=()
finish() {
  mv -f "$1" "$DIST/$2"
  MADE+=("$2")
}
# The sums of what this run made, in $DIST/$1.
write_sums() {
  (cd "$DIST" && sha256sum "${MADE[@]}" >"$1.part" && mv -f "$1.part" "$1")
}

# The licences and notices of the app, of what it is built from and of the fonts in it.
copy_notices() {
  local lic
  mkdir -p "$1"
  cp "$ROOT"/{LICENSE-MIT,LICENSE-APACHE,NOTICE,ATTRIBUTION.md} "$1/"
  for lic in "$CRAFT_FONTS_DIR"/fonts/*/OFL.txt; do
    cp "$lic" "$1/OFL-$(basename "$(dirname "$lic")").txt"
  done
}

# Complete output, not merely the program name or numeric prefix. A stale --skip-build is refused too.
check_version() {
  local bin="$1" actual="$2" expected="$1 $VERSION$NAME_SUFFIX"
  if [[ -n "${FANTASYMAPCRAFT_COMMIT:-}" ]]; then expected+=" ($FANTASYMAPCRAFT_COMMIT)"; fi
  if [[ "$actual" != "$expected" ]]; then
    echo "error: staged $bin says '$actual'; expected '$expected'" >&2
    return 1
  fi
}

# The path of what names the program to the system: $1, the menu entry or the installer's source below packaging/, or, where i18n/ has
# translations, what xtask makes of it with them, $2 below target/i18n/packaging. Without any a package needs no xtask, and so no further build.
localized() {
  local file
  for file in "$ROOT"/i18n/*.json; do
    case "${file##*/}" in
      catalog.schema.json | notes.json | reviewed.json | '*.json') ;;
      *)
        # For this computer, whatever the package is for.
        (cd "$ROOT" && env -u CARGO_BUILD_TARGET cargo run --locked -p xtask -- i18n) >&2 || return
        echo "$ROOT/target/i18n/packaging/$2"
        return ;;
    esac
  done
  echo "$ROOT/packaging/$1"
}

# What a person reads first: README.txt, in the folder $1, of README.txt.in's parts for the kinds of package that follow (`linux`, `windows`,
# `macos`, `web`; `appimage` as well as `linux`). `[[a b]]` begins a part for the kinds a and b, `[[all]]` one for all, `[[trial]]` one for
# trials, `[[desktop]]` one for all but the web, `[[desktop-trial]]` and `[[desktop-release]]` for the two kinds of those.
copy_readme() {
  local to="$1" kinds
  shift
  kinds="$* $FANTASYMAPCRAFT_PACKAGE"
  [[ "$1" = web ]] || kinds+=" desktop desktop-$FANTASYMAPCRAFT_PACKAGE"
  awk -v kinds=" $kinds " '
    /^\[\[.*\]\]$/ {
      n = split(substr($0, 3, length($0) - 4), named, " ")
      wanted = 0
      for (i = 1; i <= n; i++) if (named[i] == "all" || index(kinds, " " named[i] " ")) wanted = 1
      next
    }
    NR == 1 { wanted = 1 }
    wanted { print }
  ' "$ROOT/packaging/README.txt.in" |
    sed -e "s|@REPOSITORY@|$REPOSITORY|g" -e "s|@VERSION@|$VERSION$NAME_SUFFIX|g" \
      -e "s|@GLIBC@|${GLIBC:-}|g" -e "s|@LIBRARIES@|${LIBRARIES:-}|g" >"$to/README.txt"
}

# The version as Debian's tools order it: they take what follows a `-` for a later revision, and what follows a `~` for something earlier. So a
# trial and a release candidate are older than the version itself, which then goes over them. Trials of one version go by when their commit was
# made (UTC), or by now where it is not known, so an older one does not go over a newer without a question.
deb_version() {
  local version="${VERSION/-/\~}" when=""
  if [[ -n "$NAME_SUFFIX" ]]; then
    if [[ -n "${FANTASYMAPCRAFT_COMMIT:-}" ]]; then
      when="$(TZ=UTC git -C "$ROOT" show -s --format=%cd --date=format-local:%Y%m%d%H%M "$FANTASYMAPCRAFT_COMMIT" 2>/dev/null || true)"
    fi
    version+="~trial.${when:-$(date -u +%Y%m%d%H%M)}"
  fi
  echo "$version"
}
