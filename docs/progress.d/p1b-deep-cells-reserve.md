# Deep edits are reserved by what their replay touches (D146, PR 2 of 4)

- `engine`: `hold::deep` (and `hold::settle`'s fold) reserves a deep edit by what its replay through the cells touches, each phase the larger of what it may hold, not the sum: a first step through the whole ring, the steps beside the outline nodes they make (the start's cell index, 512 bytes a vertex measured, and one step's boolean, or one step through the whole ring with the index dropped), the final sharing, a body's union; every body and the result's entries besides. The whole outline per step and per checkpoint is gone.
- `engine`: on a 250k comb, a delete ten deep is reserved 177 MB from a checkpoint (310 MB before) and 219 MB from the empty base, a loaded coast's first deep edit (594 MB before): both run on the scheduler under the default limits (F12, #302). Done again after an undo, it is reserved as the first time: a checkpoint is trusted by the handles of the stack's entries it was made for (`region::Checkpoints::set_stack`).
- `region`: a deep edit's replay holds its cell index and a step through the whole ring at once only where both fit (`WHOLE_STEP_PER_VERTEX`); else it drops the index for the step and builds it again after. A first step whose body outnumbers the outline beneath goes through the whole ring before the index is built of its result.
- `engine`: the bounded overshoot is stated in `hold::deep`'s contract and the card: one step's output past its window's estimate, at most 2.94 MB (60k and 250k).
- `brush-model`: `Outline::vertices_meeting`, the vertices of the chunks whose boxes meet a rectangle.
- `xtask`: the two 250k tests are release-only (`RELEASE_TESTS`).
- Roadmap: R3.9 stays `[~]`.
