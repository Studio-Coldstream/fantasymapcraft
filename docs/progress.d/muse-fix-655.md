# ui-egui: the selection's keys work from the layers list (#655)

With a row of the All layers list holding the keyboard, R and Shift R turn the selected placed
symbols, + and − resize them, and Alt+arrows nudge the selection, as on the canvas. The canvas
reads them on its one path, so the off-view refusal, "Getting the selection ready…" and held
presses behave and are said the same way, and the focus stays in the list. Not while a text field
has the keyboard (the list's rename field, say); the plain arrows and Delete stay the list's.
Crate: `ui-egui`. No roadmap item changed.
