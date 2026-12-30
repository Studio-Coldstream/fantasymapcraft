# The hand kit: a theme's drawing character and seven code-drawn primitives (R4.1, R4 P1)

- `pipelines/packtool` (`fantasymapcraft-packtool`), new `src/hand/`: `Hand` (pen weight, width variation, wobble and
  its wavelength, taper, hatch angle and spacing, stipple density, light from the upper left, view) and the primitives
  generators draw with: a pen line that thickens and thins, hatch clusters along a fall line, seeded Poisson-disc
  stipple, scalloped crowns (a union of discs through `geom::boolean`), ridgelines by midpoint displacement, hip roofs
  from a rectangular footprint (lit and shaded faces, pen ridge and hips), and rings with gaps. Only `+ − × ÷ √`,
  `base::canon` and `geom`'s flattening and booleans.
- The reference generator `reference.hill` is drawn with the kit (version 2): a pen outline that thins to its feet,
  a shaded crescent away from the hand's light, and hatching down that flank. A new built-in theme `kit` has one slot
  per primitive, each a seeded specimen (`gen kit`, `sheet kit`).
- E1 on every primitive and the hill: one expected digest per theme on every target; the same seed gives the same
  bytes and another seed other geometry; every candidate reads back canonical and inside its box. Each primitive's
  own relation is tested, and a scan fails on any platform `sin`, `cos`, `atan2`, `exp`, `powf` (and the like) in
  generator or hand sources.
- Review round 1: stipple is cut to its region and a budget of none places none; a ring caps its gaps and counts its
  work before drawing; the scan reads tokens; the kit's specimens are version 2.
- Not yet: `check` and per-slot sheets (P2), receipts and ledgers (P3), turned roof footprints (R6's lots).
- Roadmap R4.1 stays `[~]`.
