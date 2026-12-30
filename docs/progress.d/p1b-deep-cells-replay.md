# Deep edits replay through the cells (D146, PR 1 of 4)

- `region`: a deep edit's and a settle's replay builds its start's cell index once and applies every entry in the cells its body touches (`stack_apply_in`), bit for bit the whole-ring fold; only a step the cells cannot take goes through the whole outline. Its work no longer grows with the coast: on combs of 15k, 60k and 250k vertices a delete 10 deep reads about 427k cell counters at every size, no step whole. `ReplayWork` gains `whole`, `indexed` and `cells`.
- `region`: under a byte cap the cells yield to the whole ring: the index is held by its own cap, and anything the cells cannot do within the room drops the index, so the step and the rest go whole with the room they had before. The cells never refuse an edit the whole ring takes.
- `geom`: the cell index takes a byte cap (`CellIndex::set_cap`, `build_capped`): every arena growth is checked before it allocates, and the first past the cap refuses the operation and leaves the index spoiled. Without a cap the index is unchanged.
- `brush-model`: `OutlineCells` passes the cap on and builds again only within it.
- The engine's reservation is unchanged; reserving by what the replay touches is PR 2 (F12, #302). Roadmap: R3.9 stays `[~]`.
