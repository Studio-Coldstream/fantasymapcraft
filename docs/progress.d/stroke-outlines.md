# The outline of a stroke in `geom`: any path, SVG's caps and joins (D328)

- `geom`: `stroke_outline` gives the region a path with a width covers, open or closed, with butt, square and round caps and bevel, miter and round
  joins, in canonical form and within a `BooleanBudget`. A bounded approximation: the tolerance of its rounds and two quanta. It is a union of
  pieces, a rectangle for each segment and a piece for each corner and end. The boolean engine's own stroke was tried first: it leaves cuts to the
  middle at some nearly straight corners, clips a miter where SVG cuts it straight, and draws nothing two steps wide.
- It is what reading strokes from SVG will rest on; nothing uses it yet.

No roadmap item moves.
