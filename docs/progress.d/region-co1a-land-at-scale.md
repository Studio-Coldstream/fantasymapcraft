# Land at scale (R5.2, CO1a): the large World fixture, the 1,000-stroke torture subset and H14 on generated land

- `testkit::land`: a deterministic land-only large World, built in code from WG2's generator (recipe `worldgen.land`
  v2, fixed seed) in tiles: 15k, 60k and 250k coast vertices (250,081 at 33 tiles), tile 0 the same at every size so
  §5's fixed footprint holds. The 1,000-stroke torture subset (the corpus's land gestures plus seeded adds and removes
  across the coast, cuts, fills, islands, lakes, bridges, dots, repeats and contained strokes, zooms 1/32× to 16×) and
  §5's window strokes, the same at every size. No fixture file is committed.
- `engine`'s `p1b_budgets` example runs on it: `--land generated`, `--strokes window|torture`, parts `flat` (§5's
  counters at 15k/60k/250k) and `h14`; a job paused for room ends the idle wait and is counted.
- H14 verdict (recorded; HP-01 sets no ceiling): **holds on this workload.** After 200 and 1,000 torture strokes on
  the 250k World the stored outline has fewer vertices than at the start (250,081 → 243,475 → 245,331), and vertices
  per map unit of coast fall (0.1996 → 0.1893). A contained stroke adds nothing; the same stroke again moves the coast
  by at most a quantum and adds no more vertices than it moved (`testkit/it::land`). Over the whole World, §5's
  strokes add 16 % vertices over 1,000 strokes while the coast grows 20 % longer, so density still falls.
- Crates: `testkit` (new dependency on `worldgen`, internal), `engine` (example and its memory test's workload
  helper), cards of `testkit`, `engine`, `region` and `worldgen`. Roadmap: R5.2 CO1a (the budget tables and findings
  go to the coordinator; R5.2 stays `[~]`).
