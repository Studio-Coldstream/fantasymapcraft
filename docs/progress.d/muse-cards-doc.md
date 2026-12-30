# Doc card corrections and the remap and wear tests (#545)

- `doc`: the card's Status now splits what draws (lines, labels, realms and an object's
  style colours on placed symbols, in `derive`) from what does not (decorations, reported
  as not drawn; a junction, which draws nothing of its own while its routes are joined;
  per-group `MapLook` and `LookOverrides`, which `derive` does not resolve or draw), and
  the DM1 bullet no longer claims hash encoding version 1 (it is 2). The `look` module
  doc says the same split.
- Invariant 6 now names a settled base's run ids and outline owners and a route's
  junction tags, guarded by the remap test over a junction-tagged route and a settled
  base. Invariant 11 scopes a named line id to the reading and `format` floors, noting
  the quick allocation check ignores reserved ids and rests on a monotone allocator.
- New invariants 17 (the paper's wear: a mark group on the paper layer, by
  `Map::check_wear`) and 18 (the layer tree), each with its tests; the wear test and a
  duplicate-placement reading case are new. No production code changed (doc comments
  only in `look.rs`). No roadmap item changed.
