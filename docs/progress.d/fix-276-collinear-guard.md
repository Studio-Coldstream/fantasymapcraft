# geom: the capped bound charges near misses, where the engine's later rounds can cut again (#276)

Under a byte cap, `geom`'s mark sweep (#277) also counts near misses: an endpoint within a quantum
or two of a segment it is not on, or a rounded crossing that near a third segment. Each is charged
`BYTES_PER_SITE` (320 B) in the bound (`BooleanBound::sites`), and past the cap the operation is
refused with `TooMuchMemory` as before. Where an input has no near miss, the bound is proven (the
engine's second round makes no mark); where it has some, the allowance is measured, not proven, on
near-collinear stacks of slivers (owner decision D137). Stacks of 70 slivers or more saturate the
count, so any cap refuses them. Uncapped calls (stroke commits, loads, recovery) are unchanged and
count nothing. `tests/geom_memory` checks uncapped triangles, hostile seeds and slivers against the
bound, and refuses a sliver stack past a tight cap. Results are unchanged. Crates: geom, testkit
(tests).
