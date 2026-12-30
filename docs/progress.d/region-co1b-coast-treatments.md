# Coast treatments derived: ripples, shallows and a hatched shore (HP-02, CO1b part A)

- `region::treatment`: `treat` derives a land's coast treatment from a copy smoothed per anchored piece: ripples at
  their distances (merging between close islands and vanishing in narrow bays, as offsets do; faded outwards; left out
  zoomed out under 3 px apart), shallow bands as nested areas painted outermost first (so they tile with no seam),
  and a hatched shore (marks along the outward normal, clipped by the band and by each other). Lines are drawn with a
  pen of width, swell, wander and dry breaks, from noise seeded at map position, so a far stroke leaves them the same
  bits; anchors at grid crossings (rounded exactly from the line) and stations on a lattice computed from the edge's
  line in lowest terms keep a long edge's far end the same bits when it is lengthened (the copy is cut at the grid
  even unsmoothed, and marks meet the band's edges by their lines), and a cell tipped over its budget changes the
  ripples and the hatching only within stated neighbourhoods. A budget per 32 mu grid cell of 4× the coast's points there (at least 32) per
  level, coarsened there to fit, else refused; points and edge tests counted before allocation; parameter ranges
  refused.
- `region::ConsequenceSet` carries a treatment beside the water line (`derive_styled`, `next_styled`): one set per
  outline revision, its change areas found by diffing the two; a restyle is one whole new set. Whole per revision:
  on the 250k-vertex World fixture (release) a next set takes about 8 s (shallows) to 25 s (ripples at full detail),
  beside the water line's 6 s, so requirement 5's per-commit cost is not met yet (part B). Output there: ripples
  10.3M vertices, hatching 3.66M, shallows 0.62M at full detail; the per-cell floor lets a long or sparsely stored
  coast exceed 4× its vertices per level (13.7× for the ripples, 14.6× for the hatching there).
- `region` closes `geom::grow`'s cracks at slight convex corners (a grown ring reaching back to a corner), found on
  generated coasts under the torture strokes.
- `derive::coast_items`: a treatment as plain filled areas, meant as the one drawing for the canvas, CPU and SVG; no
  caller yet.
- Not yet: settings and presets in packs (a `Style` field, an owner decision), the engine and canvas, conformance
  cases `coast-ripples` and `coast-shallows`, glow and shadow; a treatment reaching past the map's edge refuses the
  whole derivation instead of being clipped.
- Crates: `region`, `derive`, `testkit` (tests). Roadmap: R5.2 and E2.4 move (coast treatments in part); no
  `[~]`/`[x]` flip.
