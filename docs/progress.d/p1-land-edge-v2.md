# Land edge v2: rough to the pen, validated behind it, and a local edge derivation (R3.8, D63)

- `brush`: the rough edge's incremental derivation is local (displacements kept outside the change's reach, cell
  factors and the checks indexing only what can be blamed, the last check comparing only what may have changed), still
  equal to a fresh one bit for bit; the worker's compute on the corpus went from p50 18 / p95 68 ms to p50 9 / p95 14 ms.
  `region::tail::Join` (the zone near the pen a result has not validated), `rim_jumps` (the join's measure) and
  `Detailed::factors` / `EdgeFactors` (a derivation's validation as factors on a displacement).
- `gpu`: `WetOverlay::encode_land` / `LandFrame`: the frame's outline displaced on the GPU inside the zone, its
  displacement multiplied by the shown result's factors, and the result's validated rings by exact area outside it (an
  area fill whose domain is the canvas less the zone); `AreaFill::outside_zone`, `area::texel`, `wet::land_reference`.
- `testkit`: `--land-wet joined` (the default) measures land edge v2: the zone's cost, the UI's outline cost, the rim's
  jumps and topology.
- `fantasymapcraft-feelrig`: land edge v2 (`joined`) in the land A/B against the displaced edge alone; the smooth-tip
  worker variant is out of the A/B (replay still draws it).
- Roadmap R3.8 stays `[~]`: CONCEPT §9 item 2 waits for the owner's A/B of land edge v2.
