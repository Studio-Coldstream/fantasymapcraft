# Arrow presses close together are one step

R5.2 (CO2b, D193): Alt with an arrow, pressed again within half a second on the same selection, goes on with the same
step: one line in History, one Undo, one Redo. `engine` lets a host say which edits are one run
(`Authority::for_run`, `Origin::run`); `ui-egui` gives its nudges one. For every object a nudge moves, not only land.
Another selection, another edit or an undo between ends the run; Undo takes it whole also while its last press is being saved.
