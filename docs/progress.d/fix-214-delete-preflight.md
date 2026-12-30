# tools: delete preflight follow-ups — the object-alone restore size, one replay, the combined limit test (#214)

- `tools`: `object.describe`, `object.list` and `object.at`'s `restore_bytes` and `deletable` are documented as what
  they are, the object alone: the figure the deletion's per-object check counts, while a deletion that also clears a
  fill's tombstones or cleans up roads and junctions costs more to undo and is checked whole (the code, the three
  commands' descriptions and the card). The fields keep their names.
- `object.delete` no longer applies every patch once more on a scratch copy: the deletion's own cost is checked before
  staging, and its undo and redo against the staged map, a refusal dropping the staging whole (one replay where there
  were two, two on the road and junction path where there were three).
- `tools/it::durability::a_combined_deletion_whose_undo_costs_exactly_the_limit_is_undone_and_a_byte_less_is_refused`
  asserts that the refusal at a byte less is for the objects together, and redoes the deletion at the limit.
- Crates: `tools`. No roadmap item moves.
