# geom: a boolean's working memory is bounded before it runs, and refused past a byte cap (#271a)

`geom` counts, before `i_overlay` runs, the input edges, the crossing marks of its first split round
on the segments it builds, their repeats and the fragments of its column layout above 32,000 segments, and bounds the engine's working memory
from them: `boolean_bound` and `loops_bound` give the bound, and `BooleanBudget::max_bytes` (no cap by
default) refuses past it with `GeomError::TooMuchMemory` (`grow` its outline by a looser bound of its own, against a cap of its own, `max_outline_bytes`); uncapped calls count nothing. `i_overlay` 9.2.0, `i_tree` 0.20.0 and
`i_key_sort` 0.12.0 are pinned, whose internals the bound mirrors. Results are unchanged; the edge bounds are freed before the engine runs.
A memory test in `testkit` (`tests/geom_memory`) runs coasts, brush bodies, long edges and crossing
edges under a hard limit of their bound. Crates: geom, testkit (tests, `run_test_alone_with`), tools (`over_budget`); test literals in brush,
marks, paper, region and tools. Next: #271b, the engine and region reserve the bound (after T3).
