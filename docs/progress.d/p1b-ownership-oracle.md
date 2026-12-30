# P1b-O2: region — the source-segment oracle and the corner-case set (R3.9)

- `region` tests: an exact source-segment oracle (CONCEPT B.4 step 2, H4) in `tests/it/ownership/oracle.rs`: point and
  edge owners on the unsnapped bodies with integer predicates and rational points, each entry evaluated by kind, base
  empty. `region/it::ownership` checks every span of the stored outline against it on H4's corner cases (shared
  vertices and edges, identical bodies, collinear overlaps, tangencies, crossings off the grid,
  intersection-to-intersection edges, re-entry, a stroke ending on another's edge, holes, bodies with holes, nesting,
  near-coincident edges, identical strokes) and on seeded random stacks after appends and deep edits (the stack
  rebuilt with the edited entry), the outline checked after every append, no piece left unjudged, with point sampling only as a cross-check farther than two quanta from every source
  edge, and runs P1b-O1's restricted boolean beside the stack (the gate's brush-layer half). No production code
  changed; today's stack has no owner mismatch.
- Finding for P1b-O3: where the boundary touches itself in the middle of a straight edge, `geom`'s cell index (a fresh
  build too) drops the vertex the whole-ring boolean keeps there (#117); the edges agree once cut at it, and the test
  accepts that only at the run, appends and vertex it names, checking the owners carried onto the longer edge.
- Plan E1 names these tests `brush/it::ownership::…`; after the split (#108) they are `region/it::ownership::…`.
  Roadmap R3.9 stays `[~]` (E1 also needs O4 and O5).
