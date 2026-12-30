# `geom::grow` closes the notch back to a nearly straight concave corner (#481)

- `geom`: at a nearly straight concave corner the outline engine's rounded offset points can pass each other, leaving
  a notch in to the corner as long as the distance. `grow` now finds each such notch exactly, by repeating the
  engine's integer steps on the contours it gave it, and unions the closing triangle in; output changes only where a
  notch was. A relation test over the coast's corner and a sweep of near-straight corners (both ways, as holes too,
  five distances), a check that the found notches are the engine's own, and `grow` in the hostile-input sweep.
- `region`: the CO1b workaround in `treatment`'s `grown` (dropping vertices on the region and resolving again) is
  removed.
- Found, not fixed: at a nearly straight convex corner the same passing makes the engine's round a full circle, which
  `grow`'s vertex count and `grow_bound` do not count (the result is unchanged).
- Roadmap: no item moves (a fix under R5 CO1b and TE1).
