# geom: card claims corrected to the code, peak-allocation guard added (#542)

The `geom` card now qualifies canonical-form direction independence (once winding is fixed)
and boolean operand-order independence (symmetric operations), cites the code order behind
invariant 3 and the grow refusals, drops the unguarded per-vertex figures of invariant 9,
records that `restricted_boolean` refuses `Intersection` and has no production caller while
`restricted_edit` is used through `brush-model`'s `OutlineCells` by `region`, that a malformed
region to `CellIndex::build` is not refused, that the working-memory bound is reserved by
`engine` and taken as the cap by `region`, and the torture's real seed counts. The brush
corpus copy is recorded as frozen, its source in `brush` being gone.

`testkit`'s `geom_memory` gains `work_past_the_pair_budget_is_refused_before_the_engine_allocates`
(a refused call allocates only the counting, far below the same call run) and its
`CHANGE_SLACK` is halved to the measured need of its 500-vertex inserts. No production code
changed; no roadmap item moved.
