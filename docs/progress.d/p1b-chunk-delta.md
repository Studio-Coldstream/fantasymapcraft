# A changed painted object is written by what changed: the chunk patch, on every path

- `brush-model`: `Outline::delta` (`src/outline/delta.rs`, new) finds the `OutlineEdit` that splices an older version
  of an outline into a newer one, through `Outline::compare` and the ring trees read down to what both hold: shared
  runs as places in the old rings, own chunks as vertices with their spans, holes homed by their polygon's outer ring,
  old outer rings replaced or removed and their unchanged holes moved. Each delta is checked by splicing it (tree keys
  and counts); where it cannot be found that way it is `None`. Flat on 15k, 60k and 250k coasts.
- `format`: `Patch::PaintedEdit` (`src/painted.rs`, a new tag; earlier patches keep their bytes): the stack above its
  common prefix, the outline as a `ChunkEdit`, the base kept, cleared or set; applied by `Outline::splice`, then
  `doc`'s checks. `painted_patch` is the one builder: `diff` (undo and redo) uses it, with an `ObjectMeta` after it for
  a name or lock; whole only when no delta is found. In the hostile sweep. `format` now depends on `geom`.
- `engine`: stroke staging (inline and drawn) and the worker's count build the same patch (`stroke::patch_of`);
  `src/rekey.rs` re-keys what a chunk patch carries and counts it as an object write. Tests: every edit of a coast,
  stroke, undo or redo, writes a chunk patch within plan §5's journal bound (chunk bytes + entries + 4 KiB + 64 B per
  reference and record), flat across 15k, 60k and 250k vertices; a kill test of chunk patches, whole and in parts.
- `tools`: generated land and outline-to-land into an existing object write it by what changed.
- Roadmap: R3.9 P1b-D3b (plan P1b §3.5; E11's chunk-patch and byte-bound tests). E11's deep-edit and settle variants
  stay with T3 and T4.
