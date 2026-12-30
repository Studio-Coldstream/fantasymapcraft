# A capped deep edit's cell-step splice is charged before it allocates

- `brush-model`: `Outline::splice_within` charges a splice's owner spans, chunks, tree nodes and ring names against a byte cap and refuses past it (`TooMuchMemory`); `splice` is it uncapped.
- `region`: the cell step gives its splice what is left of its room beside the boolean's index growth, the change and the maps; a replay's step refused there takes the replay's whole-ring fallback (the index dropped), and a capped commit or preview goes through the whole ring.
- Fixes #402.
