# P1b O4c-b2: a region's edge derivation made local to the change (part 2b of O4c)

R3.9 (P1b-O4c, part 2b of O4c: O4c-b2; O4c-c hands the committed edge to the tail worker and measures §5's budget,
#75 stays open). `region`: with a cache that applies, a derivation reads and makes only the stretches of the rings
near the change (the chunks whose output may differ, a reach along the ring, what the checks read near them); the
halving levels, the blend and the last emission run over those stretches; the cell factors live in a persistent
quadtree made again only inside the factor cells; detailed points are cleaned between anchors that the cleaning
before kept; the last check and the nesting check read only what may differ and what meets it (a ray counted down
the stored trees); the edge state keeps every entry, node and chunk below which nothing was made. The result equals a
fresh derivation bit for bit (strokes, undos, redos, grid offsets, lakes, a pinched ring), and what cannot be shown
local goes through the whole outline and says why (`EdgeWork::whole`). Work per edit is flat on coasts of 15k, 60k
and 250k vertices (`EdgeWork`, D106's allowance for tree reads), also with a large untouched kept ring and for the
nesting check on a turned comb (rays the nearest way out, capped), with two qualifications: a long edge near a change
costs its samples, and the ring-entry list is copied per derivation (per ring). Kept rings are shared, and the engine's
holding counts the owners' counts and kept rings once by address. `EdgeStats::uncanonical_rings` became the
test-only `Detailed::uncanonical_rings`. No change to format bytes, the semantic hash, goldens or
`ALGORITHM_VERSION`. Crates: `region`.
