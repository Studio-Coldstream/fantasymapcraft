# Selection's ground: the hit index, point hits with a tolerance, and keyboard anchors (R5 V2b1)

- `tools::interact::select`: the hit index of an area, built from the display list the canvas draws (the session's
  look and packs, no fonts, painted regions flat, full detail) over the area grown by the widest tolerance, 1,024 map
  units, so a pick at the area's edge reaches what lies past it; a grid of cells and, for long regions, their edges in
  strips; point hits by area, stroke, a symbol's drawn box and glyph ink, a clip tested at the point; every object hit,
  topmost first, locked ones flagged. Its memory is counted for the caches. Anchors for keyboard access come from each
  object's payload, never from drawing, so labels, junctions and marks have one too.
- `object.at` runs on it: any drawn kind, not only painted regions; a `tolerance_mu` of 0 to 1,024 map units; its
  drawing inputs named in the result; painted marks skipped and counted with a notice instead of refusing the query.
- Measurements (the PR, example `v2b1_hits`): a cold build costs what a canvas tile's list costs, about 0.5 s at 15k
  coast vertices and 4.5 s at 250k, past one frame, so V2c builds on a worker. Nearly all of it is `derive`'s
  whole-map work per build (#159): realms' land boolean and the coast's water line. A pick on a built index takes
  microseconds.
- Crates: `tools` (card updated), `fantasymapcraft-cli` (the measurement example `v2b1_hits`). Roadmap: R5.1's
  selection (V2b1 of V2a–V2g).
