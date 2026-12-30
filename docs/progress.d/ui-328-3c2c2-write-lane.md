# The editor no longer waits for the disk while you draw

`ui-egui`: each write to the recovery folder runs on a thread (#328 step 3c-2c, part 2; the engine's part came before). An edit counts as kept when its write comes back, usually by the next frame. While the disk is slow everything goes on and the title says that the last edits are not saved yet; closing waits, bounded, and is refused rather than losing anything; a second quit asks whether to leave anyway.

An undo right after an edit undoes that edit, and Ctrl S right after one holds it. CLI and MCP are as they were.

Still on the frame: the journal's rotation (3d).

Measured on a real disk (60,000-vertex World, drawing zoom, 200 strokes each, rotation frames apart): frames over 12 ms went from 114 to 13, over 4 ms from 502 to 352, and in steady drawing the worst frame from 18.6 to 6.6 ms. No slow frame spends its time writing an edit or a stroke any more. `canvas_budgets` counts commits by their memory measure, as the append leaves the frame.
