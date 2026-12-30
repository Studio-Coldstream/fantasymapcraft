# Selecting with a shape: a box, polygon or lasso holds what is drawn wholly inside it (R5 V2b2)

- `tools::interact::shape`: a box, polygon or lasso in map units, closed and filled by the non-zero rule, grown by a
  tolerance; a box is the polygon of its corners. `tools::interact::overlay`: the overlay types (outlines, shapes,
  handles, tags, ghosts) as plain data for the canvas to draw (V2c, V5, V6, V8).
- `HitIndex::within` (C4): the index finds the candidates, and each is checked exactly against its whole drawing, each
  item within its own clips; the paper's trim does not shrink it. Lines and realms, of which a list of an area may
  hold only part, are checked against one more list built over their whole reach (a river's meanders, mouth and bank),
  so a realm on two distant islands is inside only when both are. Locked objects inside, and candidates whose whole
  drawing could not be built within the budget, are left out and named; a cancelled query stops. `Selection` holds
  what a click or shape selects (Shift adds or toggles, Escape clears, pruning keeps what is still there).
- `object.within` gives agents the same, with a tolerance of 0 to 1,024 map units and its drawing inputs named.
- Measurements (the PR, example `v2b1_hits --within 1`): a lasso round 20k symbols takes about 10 ms at every coast
  size; a lasso holding a line or realm that reaches across the map takes what a whole-map build takes (0.5 s at 15k
  coast vertices, 5 s at 250k: #337), past the interaction budget, so V2c's pending path covers it.
- Crates: `tools` (card updated; Status prose moved into the module docs of `src/scatter.rs`, `src/river.rs` and
  `src/object.rs`), `fantasymapcraft-cli` (the measurement example). Roadmap: R5.1's selection (V2b2 of V2a–V2g).
