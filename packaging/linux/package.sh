#!/usr/bin/env bash
# Builds FantasyMapCraft's packages for Linux, of this computer's architecture, into $DIST:
#
#   fantasymapcraft-<version>-linux-<arch>.tar.gz   bin/ and share/, to unpack under a prefix
#   fantasymapcraft-<version>-linux-<arch>.deb      Debian, Ubuntu and what comes from them
#   fantasymapcraft-<version>-linux-<arch>.AppImage one file that runs (only when asked for, see README.md), and beside it
#   fantasymapcraft-<version>-linux-<arch>.AppImage.runtime-source.tar  the source of what starts it, to be given out with it
#
# usage: packaging/linux/package.sh [--skip-build] [--formats "tar deb appimage"]
#
# Needs cargo, CRAFT_FONTS_DIR (a checkout of storytold/craft-fonts) and, for a .deb, dpkg-deb; for an AppImage, mksquashfs and its
# runtime. With zig the programs run from glibc 2.35 on (Ubuntu 22.04, Debian 12); without it they need the glibc of the computer they
# are built on, or a newer one, so a release is then built on an old system.
set -euo pipefail
umask 022
# shellcheck source=../env.sh
. "$(dirname "${BASH_SOURCE[0]}")/../env.sh"
HERE="$ROOT/packaging/linux"

SKIP_BUILD=0
FORMATS="tar deb"
while [[ $# -gt 0 ]]; do
  case "$1" in
    --skip-build) SKIP_BUILD=1; shift ;;
    --formats) FORMATS="${2:?--formats needs a list}"; shift 2 ;;
    -h | --help) sed -n '2,14p' "$0"; exit 0 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done
for format in $FORMATS; do
  case "$format" in tar | deb | appimage) ;; *) echo "unknown format: $format" >&2; exit 2 ;; esac
done
has() { [[ " $FORMATS " == *" $1 "* ]]; }
if has appimage && [[ "$PROFILE" = release ]]; then
  echo "error: no AppImage is released yet: the suite's licence standard does not allow its runtime's LGPL-2.1 (packaging/README.md)" >&2
  exit 2
fi

ARCH="$(uname -m)"
case "$ARCH" in
  x86_64) DEB_ARCH=amd64 ;;
  aarch64) DEB_ARCH=arm64 ;;
  *) echo "no packages are made for $ARCH" >&2; exit 2 ;;
esac
NAME="fantasymapcraft-$VERSION$NAME_SUFFIX-linux-$ARCH"

if has appimage; then
  # The one runtime allowed (README.md, "AppImage"). Another has other parts, so it needs other texts: they are checked against it first.
  RUNTIME_VERSION=20251108
  case "$ARCH" in
    x86_64) RUNTIME_SHA256=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d ;;
    aarch64) RUNTIME_SHA256=00cbdfcf917cc6c0ff6d3347d59e0ca1f7f45a6df1a428a0d6d8a78664d87444 ;;
  esac
  RUNTIME_TEXTS="$ROOT/third_party/appimage-runtime"
  RUNTIME_TEXT_FILES=(COPYRIGHT-musl LGPL-2.1.txt LICENSE-{libfuse,mimalloc,squashfuse,type2-runtime,zlib,zstd} NOTICE.txt sources.txt)
  for text in "${RUNTIME_TEXT_FILES[@]}"; do
    # Its line in the list must be there too: `--check` alone passes over a file the list does not name.
    (cd "$RUNTIME_TEXTS" && grep -F "  $text" SHA256SUMS | sha256sum --check --quiet --strict) \
      || { echo "error: the AppImage runtime's $text is missing or another ($RUNTIME_TEXTS)" >&2; exit 1; }
  done
  grep -qF "runtime-$ARCH  " "$RUNTIME_TEXTS/NOTICE.txt" && grep -qF "SHA-256 $RUNTIME_SHA256" "$RUNTIME_TEXTS/NOTICE.txt" \
    || { echo "error: $RUNTIME_TEXTS/NOTICE.txt is not about the runtime chosen" >&2; exit 1; }
fi
WORK="$TARGET_DIR/linux-package"
STAGE="$WORK/root"
echo "==> $NAME ($FORMATS)"

RUST_TARGET="$ARCH-unknown-linux-gnu"
build_flags "$RUST_TARGET"
if command -v zig >/dev/null; then
  export FANTASYMAPCRAFT_ZIG_TARGET="$ARCH-linux-gnu.2.35"
  export "CARGO_TARGET_$(tr 'a-z-' 'A-Z_' <<<"$RUST_TARGET")_LINKER=$HERE/zig-linker.sh"
else
  echo "zig is not here: the programs will need this computer's glibc or a newer one"
fi
if [[ "$SKIP_BUILD" = 0 ]]; then
  (cd "$ROOT" && cargo build --locked --profile "$PROFILE" --target "$RUST_TARGET" -p fantasymapcraft -p fantasymapcraft-cli)
  (cd "$ROOT" && cargo build --locked --profile "$PROFILE" --target "$RUST_TARGET" -p fantasymapcraft-ui-egui --example app-icons)
fi
BIN="$TARGET_DIR/$RUST_TARGET/$PROFILE"

MENU_ENTRY="$(localized "linux/$APP_ID.desktop" "$APP_ID.desktop")"

# What every format holds.
rm -rf "$WORK"
for bin in fantasymapcraft fantasymapcraft-cli; do
  install -Dm755 "$BIN/$bin" "$STAGE/usr/bin/$bin"
  strip "$STAGE/usr/bin/$bin"
done
SHARE="$STAGE/usr/share"
install -Dm644 "$MENU_ENTRY" "$SHARE/applications/$APP_ID.desktop"
install -Dm644 "$HERE/$APP_ID.mime.xml" "$SHARE/mime/packages/$APP_ID.xml"
mkdir -p "$SHARE/metainfo"
sed -e "s/@VERSION@/$VERSION$NAME_SUFFIX/" -e "s/@DATE@/$(date -u +%Y-%m-%d)/" -e "s|@REPOSITORY@|$REPOSITORY|" "$HERE/$APP_ID.metainfo.xml.in" >"$SHARE/metainfo/$APP_ID.metainfo.xml"
for size in 16 24 32 48 64 128 256 512; do
  mkdir -p "$SHARE/icons/hicolor/${size}x$size/apps"
  "$BIN/examples/app-icons" png "$size" >"$SHARE/icons/hicolor/${size}x$size/apps/$APP_ID.png"
done
mkdir -p "$SHARE/icons/hicolor/scalable/apps"
"$BIN/examples/app-icons" svg >"$SHARE/icons/hicolor/scalable/apps/$APP_ID.svg"
copy_notices "$SHARE/doc/fantasymapcraft"
# The newest glibc either program asks for, as dpkg-shlibdeps would find it.
GLIBC="$(objdump -T "$STAGE"/usr/bin/* | grep -oE 'GLIBC_[0-9.]+' | cut -d_ -f2 | sort -uV | tail -1)"
# The window, graphics and dialog libraries are opened when the app runs, so no tool finds them.
LIBRARIES="libgcc-s1, libxkbcommon0, libgl1, libegl1, libwayland-client0, libwayland-egl1, libx11-6, libx11-xcb1, libxcursor1, libxi6, libxkbcommon-x11-0, libdbus-1-3, ca-certificates"
copy_readme "$SHARE/doc/fantasymapcraft" linux
# An unpacked copy that updates itself knows by this file which version is in its folder now (apps/fantasymapcraft/src/updates/linux/unpacked.rs).
mkdir -p "$SHARE/fantasymapcraft"
echo "FantasyMapCraft $VERSION$NAME_SUFFIX, $REPOSITORY" >"$SHARE/fantasymapcraft/release.txt"

if command -v desktop-file-validate >/dev/null; then desktop-file-validate "$SHARE/applications/$APP_ID.desktop"; fi
if command -v appstreamcli >/dev/null; then
  appstreamcli validate --no-net "$SHARE/metainfo/$APP_ID.metainfo.xml"
fi
for bin in fantasymapcraft fantasymapcraft-cli; do
  check_version "$bin" "$("$STAGE/usr/bin/$bin" --version)"
done

if has tar; then
  mkdir -p "$WORK/tar"
  cp -R "$STAGE/usr" "$WORK/tar/$NAME"
  # Where who unpacks it sees it.
  mv "$WORK/tar/$NAME/share/doc/fantasymapcraft/README.txt" "$WORK/tar/$NAME/README.txt"
  # Every file there is: a folder with anything else in it, or anything else than this says, is not replaced by an update.
  (cd "$WORK/tar/$NAME" && find . -type f -printf '%P\0' | LC_ALL=C sort -z | xargs -0 sha256sum >"$WORK/files.txt")
  install -m644 "$WORK/files.txt" "$WORK/tar/$NAME/share/fantasymapcraft/files.txt"
  tar -C "$WORK/tar" --owner=0 --group=0 -czf "$WORK/files.tar.gz" "$NAME"
  finish "$WORK/files.tar.gz" "$NAME.tar.gz"
fi

if has deb; then
  # Who answers for the package: anybody who has it can read this, so it is given by who releases it and stands in no file here.
  if [ -z "$NAME_SUFFIX" ] && [ -z "${FANTASYMAPCRAFT_MAINTAINER:-}" ]; then
    echo "error: FANTASYMAPCRAFT_MAINTAINER is not set: the address a released .deb names (docs/releasing.md)" >&2
    exit 2
  fi
  DEB="$WORK/deb"
  cp -R "$STAGE" "$DEB"
  mv "$DEB/usr/share/doc/fantasymapcraft/LICENSE-MIT" "$DEB/usr/share/doc/fantasymapcraft/copyright"
  mkdir "$DEB/DEBIAN"
  cat >"$DEB/DEBIAN/control" <<CONTROL
Package: fantasymapcraft
Version: $(deb_version)
Architecture: $DEB_ARCH
Maintainer: The FantasyMapCraft contributors <${FANTASYMAPCRAFT_MAINTAINER:-fantasymapcraft@invalid}>
Installed-Size: $(du -sk "$STAGE/usr" | cut -f1)
Depends: libc6 (>= $GLIBC), $LIBRARIES
Recommends: libvulkan1, mesa-vulkan-drivers, xdg-desktop-portal, xdg-desktop-portal-gtk | xdg-desktop-portal-kde | zenity, pkexec | policykit-1
Section: graphics
Priority: optional
Homepage: $REPOSITORY
Description: paint maps of worlds, cities and battles
 FantasyMapCraft makes hand-painted fantasy maps: a world or a region, a city,
 or a battle map on a grid, by hand or from a start made for you.
CONTROL
  # The desktop's lists of apps, file types and icons are brought up to date by triggers of their own packages.
  dpkg-deb --root-owner-group --build "$DEB" "$WORK/package.deb"
  finish "$WORK/package.deb" "$NAME.deb"
fi

if has appimage; then
  # Fetches $2 to $1, once, and refuses it when its SHA-256 is not $3.
  fetch() {
    if [[ ! -f "$1" ]]; then
      curl --proto '=https' --connect-timeout 20 --retry 3 --retry-all-errors -fsSL -o "$1.download" "$2"
      mv "$1.download" "$1"
    fi
    echo "$3  $1" | sha256sum --check --quiet || { rm -f "$1"; echo "error: $2 is not the file chosen" >&2; exit 1; }
  }
  RUNTIME="$TARGET_DIR/appimage-runtime-$RUNTIME_VERSION-$ARCH"
  fetch "$RUNTIME" "https://github.com/AppImage/type2-runtime/releases/download/$RUNTIME_VERSION/runtime-$ARCH" "$RUNTIME_SHA256"

  # The runtime's source, to be given out at the same place as the AppImage (LGPL-2.1, section 6d).
  SOURCES="$TARGET_DIR/appimage-runtime-$RUNTIME_VERSION-sources"
  SOURCE_DIR="$WORK/$NAME.AppImage.runtime-source"
  mkdir -p "$SOURCES" "$SOURCE_DIR"
  while read -r sum file url; do
    [[ "$sum" = "#" ]] && continue
    fetch "$SOURCES/$file" "$url" "$sum"
    cp "$SOURCES/$file" "$SOURCE_DIR/"
  done <"$RUNTIME_TEXTS/sources.txt"
  copy_runtime_texts() { (cd "$RUNTIME_TEXTS" && install -Dm644 -t "$1" "${RUNTIME_TEXT_FILES[@]}"); }
  copy_runtime_texts "$SOURCE_DIR"
  tar -C "$WORK" --sort=name --owner=0 --group=0 -cf "$WORK/source.tar" "$(basename "$SOURCE_DIR")"

  APPDIR="$WORK/AppDir"
  cp -R "$STAGE" "$APPDIR"
  copy_runtime_texts "$APPDIR/usr/share/doc/fantasymapcraft/appimage-runtime"
  copy_readme "$APPDIR/usr/share/doc/fantasymapcraft" linux appimage
  install -m755 "$HERE/AppRun" "$APPDIR/AppRun"
  cp "$SHARE/applications/$APP_ID.desktop" "$APPDIR/"
  cp "$SHARE/icons/hicolor/256x256/apps/$APP_ID.png" "$APPDIR/"
  ln -s "$APP_ID.png" "$APPDIR/.DirIcon"
  # An AppImage is its runtime with the files behind it.
  mksquashfs "$APPDIR" "$WORK/files.squashfs" -root-owned -noappend -comp zstd -quiet -no-progress
  cat "$RUNTIME" "$WORK/files.squashfs" >"$WORK/app.AppImage"
  chmod 755 "$WORK/app.AppImage"
  finish "$WORK/source.tar" "$NAME.AppImage.runtime-source.tar"
  finish "$WORK/app.AppImage" "$NAME.AppImage"
fi

write_sums "SHA256SUMS-linux-$ARCH$NAME_SUFFIX.txt"
ls -lh "$DIST"
