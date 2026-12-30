# R5 WG1 worldgen: the land generator and the coast synthesiser

Added `worldgen` at L4 (rank 40): `generate_land` (land share, roughness, landmasses, size spread, detail and extent
to canonical land, with a report of what was made) and `outline_to_land` (a sketched outline, a shore character and a
seed to land with beach arcs, jagged rocky runs and inlets at river mouths, within a band of the sketch, D64). Both
are recipes with versions and recorded output digests, on canonical arithmetic and our own integer-hash noise.

Advances R5.2 (E2.2, E2.3's `worldgen` tests) and R5.7 (E7.1's digests, E7.2). No roadmap checkbox changes.
The HP-08 solution note is in the private plan. `packtool` gains the dev-only
`worldgen-sheet` example that draws the review sheet. Commands, previews and generation records are WG2's.
