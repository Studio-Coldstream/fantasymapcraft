# P1b O4c-a: the detailed rings of a region's rough edge held in shared chunks (part 1 of 3)

R3.9 (P1b-O4c, part 1 of 3: O4c-a; O4c-b makes the edge derivation local, O4c-c hands the committed edge to the
tail worker and measures §5's budget, #75). `region`: a `Detailed`'s rings are `DetailedRing`s whose points are
`Arc` chunks (`DetailedChunk`, each with its `PointSum`: count, first, last, least point, bounds and the area inside
it), cut by the stored outline's content-defined rule (`brush-model`'s `chunk_starts`), so a cut depends only on the
points near it; the rings are read through `Detailed::rings` and the ring's methods (`points`, `edges`, `bounds`,
`twice_area`, `to_ring`, `chunks`), the area and winding folded from the chunks' sums. The derivation is still built
whole and gives the same points: no change to goldens, format bytes, the semantic hash or `ALGORITHM_VERSION`.
`engine`'s scheduler counts a look's or tail result's own lists with it and each chunk once, by address, however many
hold it. Consumers moved to the read API: `region` (consequences, tail tip, tests), `engine` (holdings, tests),
`testkit` (determinism's hash), the feel rig (`Detailed::default`); `derive` and `gpu` read the edge through
`Detailed::region_in` and `Detailed::factors`, unchanged. Crates: `region`, `engine`, `testkit`, `fantasymapcraft-feelrig`.
