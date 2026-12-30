# The journal's checkpoint says what a watermark inside a group means

#690. `Writer::checkpoint` and the journal card now say what the code and `journal/it::rotation::a_checkpoint_inside_a_group_never_replays_half_of_it` already do: a watermark inside a group is accepted, and that whole group is the checkpoint's. Recovery then replays only the groups after it, so the payload must hold that group whole, which the journal cannot check. Documentation only; no behaviour changed. Crates: `journal`.
