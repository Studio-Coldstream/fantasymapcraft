#!/usr/bin/env bash
# The whole way of a pack made by others, for a person to run and look at: the test pack is added, taken from on a World, a City and a Battle map, and
# taken away and put back, each map drawn at every step. The tests do the same (`crates/tools/tests/it/chain.rs`); this leaves pictures.
#
#   crates/testkit/pack-chain.sh [FOLDER]
#
# Everything goes into FOLDER (target/pack-chain when left out), the program's own folder too, so the packs and maps of whoever runs it are not touched.
# FMC_CLI is the command-line program to try; it is built when not given.
set -euo pipefail
here=$(cd "$(dirname "$0")/../.." && pwd)
out=${1:-$here/target/pack-chain}
rm -rf "$out/data" && mkdir -p "$out/data"
out=$(cd "$out" && pwd)
export FANTASYMAPCRAFT_DATA_DIR=$out/data
if [ -z "${FMC_CLI:-}" ]; then
  cargo build --quiet --manifest-path "$here/Cargo.toml" -p fantasymapcraft-cli
  FMC_CLI=${CARGO_TARGET_DIR:-$here/target}/debug/fantasymapcraft-cli
fi
cargo run --quiet --manifest-path "$here/Cargo.toml" -p fantasymapcraft-testkit --example test_pack -- "$out"
cd "$out"
id=community.test-pack

say() { printf '\n== %s\n' "$*"; }
cli() { "$FMC_CLI" "$@" >>steps.log 2>&1 || { tail -5 steps.log; echo "failed: $*"; exit 1; }; }
# (The name of a pack is new in the draft of the map file, which programs of the draft before it do not read.)
run() { cli run "$2" --map "$1.fmap" --replace-older --params "$3"; }
# draw STEP: each map as a picture named after the step, and what is said of the pack.
draw() {
  for map in world city battle; do
    # The part of each map that has things on it.
    case $map in world) region=-150,-110,300,220 ;; city) region=-45,-33,90,66 ;; battle) region=-150,-110,300,220 ;; esac
    "$FMC_CLI" render --map $map.fmap --out "$map-$1.png" --region=$region --px 900 2>&1 | grep "^note: .*$id" | sed "s/^/   $map: /" || true
  done
}
# same A B yes|no: whether the pictures of two steps are the same for every map.
same() {
  for map in world city battle; do
    if cmp -s "$map-$1.png" "$map-$2.png"; then is=yes; else is=no; fi
    [ "$is" = "$3" ] || { echo "WRONG: $map after '$1' and after '$2': the same picture is $is, and should be $3"; exit 1; }
  done
  echo "   the pictures are $([ "$3" = yes ] && echo the same, byte for byte || echo others)"
}
: >steps.log

say "The pack is added, and three maps take from it"
cli pack add test-pack-1.fmpack
for map in world city battle; do cli new --kind $map --seed 5 --out $map.fmap --force; done
run world land.fill_polygon '{"rings":[[[-140,-100],[140,-100],[140,100],[-140,100]]]}'
run world symbol.place "{\"slot\":\"terrain.dune\",\"pack\":\"$id\",\"x\":-80,\"y\":-40,\"seed\":1}"
run world symbol.place "{\"slot\":\"terrain.hill\",\"pack\":\"$id\",\"x\":0,\"y\":-40,\"seed\":1}"
run world symbol.place "{\"item\":\"terrain.dune.2\",\"pack\":\"$id\",\"x\":80,\"y\":-40}"
run world scatter.fill "{\"polygon\":[[[-130,0],[130,0],[130,95],[-130,95]]],\"mix\":[{\"slot\":\"terrain.dune\",\"pack\":\"$id\"}],\"seed\":3}"
run world paper.set "{\"pack\":\"$id\",\"preset\":\"slate\",\"seed\":4}"
run world look.apply "{\"pack\":\"$id\",\"look\":\"chalk\"}"
run city symbol.place "{\"slot\":\"town.kiosk\",\"pack\":\"$id\",\"x\":0,\"y\":0,\"seed\":1}"
run battle symbol.place "{\"slot\":\"prop.crystal\",\"pack\":\"$id\",\"x\":-64,\"y\":0,\"seed\":1}"
run battle symbol.place "{\"slot\":\"prop.barrel\",\"pack\":\"$id\",\"x\":64,\"y\":0,\"seed\":1}"
draw 1-with
sha256sum world.fmap city.fmap battle.fmap >maps.sha256

say "The pack is taken away: boxes, and a word on what is missing"
cli pack remove $id
draw 2-without
same 1-with 2-without no

say "Version 2 alone, without a yes: as if nothing were there"
cli pack add test-pack-2.fmpack
draw 3-version-2-no
same 2-without 3-version-2-no yes

say "Version 2, which may stand in for version 1"
cli pack add test-pack-2.fmpack --same-pack
draw 4-version-2-yes
same 2-without 4-version-2-yes no

say "Version 1 is back"
cli pack add test-pack-1.fmpack
draw 5-again
same 1-with 5-again yes

say "The three maps are the files they were"
sha256sum --check --quiet maps.sha256
echo "   the same, byte for byte"
printf '\nAll as it should be. The pictures are in %s\n' "$out"
