# geom, region: a cut edge's kept piece that sweeps past a vertex outside the cells takes the whole ring (#243)

`geom` and `region` (R3.9, P1b-O1/O4b, E2): a cut long edge keeps its far end, and the cut's rounding turns the kept
piece by less than a quantum. Far beyond the body's cells it can then pass a vertex of its own ring, where the
whole-ring boolean changes the boundary; the cell path kept the old edge there and held another region.
`restricted_boolean` now reads the vertices in the cells along the sliver such a piece sweeps outside its window and
refuses (`RestrictedRefusal::Reach`) when one lies in it; `stack_apply_in` then takes the whole outline, so E2 holds.
The case is in H4's corner set, beside a seeded sweep that finds such edits
(`region/it::cells::a_kept_piece_turned_past_a_far_vertex_gives_the_whole_ring_edit`) and a `geom` test of the
refusal. No golden, format or `ALGORITHM_VERSION` change.
