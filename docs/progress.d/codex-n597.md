# scatter: a window that reaches the whole fill falls back at once (#597)

`scatter` now returns `Fallback::Cost` before a closing-loop round when the window's grids span at least the whole fill's cells. Both later cost checks also include equality. No new fallback variant or tools mapping is needed. No roadmap item changed.

The regression uses a settled, generated 16×16-cell fill (150 pinned instances): scans fall from 332 to 32, below the fill's cell count; it returns Cost instead of deriving all 256 cells locally. With only window.rs restored to its original contents, the test fails because the result is Local; restoring the fix passes. Existing whole-plan equality tests remain. Two older hostile fixtures now keep their dirty regions local so they continue testing local scanning, with every assertion retained. In `tools`, four adaptive-window equality/settlement fixtures have larger fill bounds so their edits still exercise local windows under the corrected cost rule; every assertion remains.

Scratch measurements (not retained in the test suite): optimized test profile, one worker, seed 1, spacing 1, zero footprints, default budgets, a point edit at the centre, empty mask. Times are one windowed re-derivation, excluding fixture construction and any caller-side whole-fill fallback; single samples, not timing assertions. Counters below are (cells, matched, growths, grids, merging, scanned).

| Fixture | Before counters | Before fallback; wall time | After counters | After fallback; wall time |
| --- | --- | --- | --- | --- |
| Synthetic 255×255 pinned lattice, 65,025 instances (as the hostile tests construct Existing records) | (65025, 65025, 1, 1, 70301, 2936681) | None; 727.106 ms | (0, 0, 1, 0, 64319, 2430313) | Cost; 348.605 ms |
| Generated 345×345-cell fill, 64,809 instances, all pinned | (119025, 64809, 1, 1, 228114, 3864088) | None; 999.419 ms | (0, 0, 1, 0, 223451, 3361010) | Cost; 646.786 ms |
| Same generated fill, no pins | (225, 5, 0, 1, 2, 10) | None; 13.425 ms | (225, 5, 0, 1, 2, 10) | None; 16.279 ms |
| Same generated fill, seven pins (every 10,000th instance) | (225, 5, 0, 1, 2, 10) | None; 11.063 ms | (225, 5, 0, 1, 2, 10) | None; 11.601 ms |

Large fills still pay for closing rounds before their grids reach whole-fill cost; this change stops work at that threshold rather than promising a small scan multiple for every fill size. The small regression deliberately catches equality and unnecessary further scanning without a large fixture. The synthetic and generated baselines both completed locally in these fixtures, rather than exhausting the scan budget reported in the issue.

Validation: `cargo xtask fmt`; `cargo clippy -j 4 -p fantasymapcraft-scatter -p fantasymapcraft-tools --all-targets -- -D warnings`; `cargo test -j 4 -p fantasymapcraft-scatter -p fantasymapcraft-tools`; `cargo xtask cards`; `cargo xtask wasm`; and `cargo xtask determinism --static` all passed on the final code. The initial combined test runs exposed the four tools fixtures described above; the final run passes all assertions. Reviewed by Ember.
