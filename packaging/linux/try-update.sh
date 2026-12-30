#!/usr/bin/env bash
# What root does with a .deb in Update Software (SCRIPT in apps/fantasymapcraft/src/updates/linux/package.rs, word for word), with a real apt and dpkg: gone
# through, refused, waiting for another dpkg, and broken off at each of its two halves, then mended by the line the program gives. Not tried here: the
# question for the password (pkexec), and the package this repository makes.
#
#   packaging/linux/try-update.sh [IMAGE…]
#
# Each image is a container of its own, thrown away afterwards, without a network; the default is the oldest and the newest system a package is for. They
# have to be there already, and need nothing but what a Debian or Ubuntu always has. Nothing is installed on this computer.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
if [ "${1:-}" != --inside ]; then
  [ $# -gt 0 ] || set -- docker.io/library/ubuntu:22.04 docker.io/library/debian:13-slim
  for image; do
    echo "== $image"
    podman run --rm --pull never --network none --env FMC_THROWN_AWAY=yes --volume "$ROOT:/fmc:ro" "$image" bash /fmc/packaging/linux/try-update.sh --inside
  done
  exit
fi
[ "${FMC_THROWN_AWAY:-}" = yes ] && [ "$(id -u)" = 0 ] || { echo "error: --inside is for a container that is thrown away" >&2; exit 2; }

export LC_ALL=C DEBIAN_FRONTEND=noninteractive
W="$(mktemp -d /var/tmp/fmc-try.XXXXXX)"
chmod 755 "$W"
KEPT=/var/cache/fantasymapcraft-update
SCRIPT="$(sed -n '/^pub const SCRIPT/,/"#;$/p' "$ROOT/apps/fantasymapcraft/src/updates/linux/package.rs" | sed '1s/^.*r#"//; $s/"#;$//')"
MENDS="$(sed -n 's/^pub const MENDS.*"sudo \(.*\)";$/\1/p' "$ROOT/crates/ui-egui/src/panels/update.rs")"
[ -n "$SCRIPT" ] && [ -n "$MENDS" ]

fail() { echo "FAILED: $*" >&2; exit 1; }
state() { dpkg-query -W -f '${Status} ${Version}' fantasymapcraft; }
is() { [ "$(state)" = "$1" ] || fail "it is '$(state)', not '$1'"; }

# deb NAME VERSION [CONTROL LINE] [SCRIPT IT STOPS IN]: a package of our own, with a program that says its version.
deb() {
  local tree="$W/$1"
  mkdir -p "$tree/DEBIAN" "$tree/usr/bin" "$tree/usr/share/fantasymapcraft"
  printf '#!/bin/sh\necho %s\n' "$2" >"$tree/usr/bin/fantasymapcraft"
  chmod 755 "$tree/usr/bin/fantasymapcraft"
  echo "$2" >"$tree/usr/share/fantasymapcraft/release.txt"
  printf 'Package: fantasymapcraft\nVersion: %s\nArchitecture: all\nMaintainer: Test <test@invalid>\n%bDescription: a test of the updater\n' "$2" "${3:+$3\n}" >"$tree/DEBIAN/control"
  if [ -n "${4:-}" ]; then
    # Once: as it is run again it goes through.
    printf '#!/bin/sh\n[ -e %s/reached ] || { touch %s/reached; sleep 600; }\n' "$W" "$W" >"$tree/DEBIAN/$4"
    chmod 755 "$tree/DEBIAN/$4"
  fi
  dpkg-deb --root-owner-group --build "$tree" "$W/$1.deb" >/dev/null
}

# root NAME VERSION WORD: what the program has root do with a package. WORD is what it says once root is ready. The number root ends with is in CAME.
root() {
  local sum length
  sum="$(sha256sum <"$W/$1.deb" | cut -d' ' -f1)"
  length="$(stat -c %s "$W/$1.deb")"
  rm -f "$W/said"
  mkfifo "$W/in" 2>/dev/null || true
  /bin/sh -c "${LESS_PATIENT:-$SCRIPT}" sh "${SUM:-$sum}" "$2" "$length" <"$W/in" >"$W/said" 2>"$W/errors" &
  ROOT_PID=$!
  exec 7>"$W/in"
  cat "$W/$1.deb" >&7 2>/dev/null || true
  while kill -0 "$ROOT_PID" 2>/dev/null && ! grep -qx ready "$W/said" 2>/dev/null; do sleep 0.05; done
  if [ "$3" != none ]; then echo "$3" >&7 2>/dev/null || true; fi
  exec 7>&-
}
came() {
  CAME=0
  wait "$ROOT_PID" || CAME=$?
  [ "$CAME" = "$1" ] || { cat "$W/said" "$W/errors" "$KEPT"/{plan,log} 2>/dev/null; fail "root ended with $CAME, not $1"; }
}
nothing_left() { [ ! -e "$KEPT" ] || fail "something is left in $KEPT"; }
kill_all_of_it() {
  # Root's script, and dpkg with what it runs, at once and without a word to any of them: as when the power goes.
  local pid name
  for pid in /proc/[0-9]*; do
    name="$(tr '\0' ' ' <"$pid/cmdline" 2>/dev/null || true)"
    case "$name" in *"dpkg "* | "sleep 600 "* | *"/DEBIAN/"* | */var/lib/dpkg/*) kill -9 "${pid#/proc/}" 2>/dev/null || true ;; esac
  done
  kill -9 "$ROOT_PID" 2>/dev/null || true
  wait "$ROOT_PID" 2>/dev/null || true
}
trap 'kill $(jobs -p) 2>/dev/null || true' EXIT
trap '' PIPE

deb one 1.0.0
deb two 2.0.0
deb needs 3.0.0 "Depends: a-library-nobody-has"
deb stops-unpacking 3.0.0 "" preinst
deb stops-setting-up 4.0.0 "" postinst

root one 1.0.0 go; came 92
dpkg -i "$W/one.deb" >/dev/null
dpkg-query -W -f '${Package} ${Version} ${Status}\n' | grep -v '^fantasymapcraft ' >"$W/others"

root two 2.0.0 none; came 98; is "install ok installed 1.0.0"; nothing_left
SUM="$(printf %064d 0)" root two 2.0.0 go; came 91; is "install ok installed 1.0.0"; nothing_left
root two 9.0.0 go; came 91; nothing_left
root needs 3.0.0 go; came 97; is "install ok installed 1.0.0"; nothing_left
echo "refused: without the word, by the sum, by the version, for what it needs"

# Another dpkg has the lock: a real one, that waits in a script of its own.
mkdir -p "$W/other/DEBIAN"
printf 'Package: fmc-other\nVersion: 1\nArchitecture: all\nMaintainer: Test <test@invalid>\nDescription: another\n' >"$W/other/DEBIAN/control"
printf '#!/bin/sh\ntouch %s/holds\nwhile [ -e %s/hold ]; do sleep 0.1; done\n' "$W" "$W" >"$W/other/DEBIAN/preinst"
chmod 755 "$W/other/DEBIAN/preinst"
dpkg-deb --root-owner-group --build "$W/other" "$W/other.deb" >/dev/null
# It begins between root's look and its word, as nothing keeps it from that.
SLOW="${SCRIPT/echo ready/touch $W/looked; while [ ! -e $W/holds ]; do sleep 0.05; done; echo ready}"
LESS_PATIENT="${SLOW/-lt 60/-lt 2}"; rm -f "$W/holds" "$W/looked"
( while [ ! -e "$W/looked" ]; do sleep 0.05; done; touch "$W/hold"; exec dpkg -i "$W/other.deb" >/dev/null 2>&1 ) &
OTHER=$!
root two 2.0.0 go; came 95; is "install ok installed 1.0.0"; nothing_left
LESS_PATIENT=""
rm "$W/hold"; wait "$OTHER"
dpkg -r fmc-other >/dev/null 2>&1
rm -f "$W/looked" "$W/holds"
LESS_PATIENT="$SLOW"
( while [ ! -e "$W/looked" ]; do sleep 0.05; done; touch "$W/hold"; dpkg -i "$W/other.deb" >/dev/null 2>&1 & while [ ! -e "$W/holds" ]; do sleep 0.05; done; sleep 3; rm "$W/hold"; wait ) &
OTHER=$!
root two 2.0.0 go; came 0; is "install ok installed 2.0.0"; nothing_left
LESS_PATIENT=""
wait "$OTHER"
dpkg -r fmc-other >/dev/null 2>&1
[ "$(fantasymapcraft)" = 2.0.0 ] || fail "another program is there"
echo "gone through, after it waited for another dpkg; and given up where that takes too long"

root one 1.0.0 go; came 93; root two 2.0.0 go; came 93; is "install ok installed 2.0.0"; nothing_left

for at in "stops-unpacking 3.0.0" "stops-setting-up 4.0.0"; do
  read -r name version <<<"$at"
  rm -f "$W/reached"
  root "$name" "$version" go
  while [ ! -e "$W/reached" ]; do kill -0 "$ROOT_PID" || fail "it did not get so far"; sleep 0.05; done
  kill_all_of_it
  case "$(state)" in "install ok installed "*) fail "it was not broken off" ;; esac
  echo "broken off: $(state)"
  # The next try sees it, and leaves what mends it.
  root "$name" "$version" go; came 96
  $MENDS >/dev/null
  is "install ok installed $version"
  [ "$(fantasymapcraft)" = "$version" ] || fail "another program is there"
done
echo "mended both times by: sudo $MENDS"
deb five 5.0.0
root five 5.0.0 go; came 0; is "install ok installed 5.0.0"; nothing_left
dpkg-query -W -f '${Package} ${Version} ${Status}\n' | grep -v '^fantasymapcraft ' | cmp - "$W/others" || fail "another package was changed"
[ -z "$(dpkg --audit)" ] || fail "dpkg is not content"
echo "all of it went as it should; no other package was changed"
