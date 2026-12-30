# P1b-O1b: geom — one pairing rule at touching vertices for every boolean (R3.9)

- `geom`: where a region's boundary passes a point more than once, every boolean (and `MultiPolygon::from_loops`)
  now pairs the edges there by one rule of that point alone, the cell index's (moved to `src/pairing.rs`), instead of
  by the order `i_overlay` traced its contours in, which depended on the whole region. An edit far from a touching
  point no longer re-pairs it, and the cell-restricted boolean equals the whole-ring one bit for bit in every case of
  the K1 gate (D71's narrowed F1, decision D102). Closes issue #117.
- `region` tests: the ownership test compares the restricted candidate's region with the stack's bit for bit; #117's
  by-name exception is gone. `brush`: `ALGORITHM_VERSION` 1 → 2 (no golden hash changed).
- Unblocks P1b-O4a/O4b. Roadmap R3.9 stays `[~]`.
