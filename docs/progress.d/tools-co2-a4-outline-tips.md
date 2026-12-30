# Outline to land gives its land shore tips, with a size guard (R5 CO2a PR a4)

- `tools`: `land.outline` stores the polygon entry with a `Tips` table: segments of WG2's beach stretches take
  `land-beach`, rocky ones `land-rocky` (the `shores` pack, version 1), and the segments between (blends, inlets) the
  nearer run along the ring; runs in a row with one tip merge; the draw scale is the band over 10 (1.2 map units a
  pixel at the default band). `Coast::runs`' stretch points are vertices of the land: each step between two is
  walked on its ring through the vertices on its line, and its edges are its segments (`src/land/tips.rs`).
- An optional `shores` parameter (CLI and MCP through the ToolSpec) chooses other tips for beach and rocky
  stretches; a chosen tip no loaded pack resolves is refused before anything is stored, and so are tips from two
  builds of one pack. Default tips not loaded leave the land smooth, said (naming a chosen tip dropped with them).
- The guard: past `MAX_TIPPED_VERTICES` (16,384, measured: an all-Rocky look is about a second there, 4× the
  untipped look) the land is stored smooth with "Coast too long for shore tips; drawn smooth." in every caller's
  result. It is per command: many tipped islands under it add up in the look; the edge's own budget stays the
  fallback.
- The generation record gains `tips` (the table's runs, 0 when smooth) and the tips' packs; a preview's stamp
  reads those packs. An outline preview's stamp now includes the `shores` pack's hashes even when the land comes
  out smooth, so outline previews held across this change no longer match and are made again. `world.generate` shares the staging path and stays smooth (its land has no stretches).
  Worldgen's geometry and digests are unchanged.
- Each tip's land worker p95 on the 60k fixture (§2.5's guard for a5, one run of 200 strokes): `land-rough` 16.23 ms,
  `land-beach` 5.38 (0.33×), `land-ragged` 17.40 (1.07×), `land-rocky` 16.19 (1.00×); none past 1.25×.
- `testkit`: `land::Tipping` and `World::painted_tipped`, tipped variants of the large World. `engine`'s
  `p1b_budgets` example: `--brush` (each tip's worker p95) and `--parts tips` (the look job, tipped and untipped).
- Roadmap: R5.2 shore character (CO2) moves on: outline-to-land land is drawn with Beach and Rocky; the Shore
  choice in the editor (a5) waits for #328.
