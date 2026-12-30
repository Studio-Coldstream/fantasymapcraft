# The editor's tests wait for the work itself, not a count of frames

- The last helpers and tests of #577 that gave a worker thread a number of frames (the hit index, a canvas worker, a Start's setup, the recent maps' probe, a title edit) wait for its result, within the tests' one deadline. One `until_index` instead of four; the labels' one no longer passes when the index was not built.
- Crates: `ui-egui` (tests only).
- The PDF memory test exports the same map in both halves: a Start's fresh seeds made its size, and the memory asked for, differ by more than the margin (#798).
