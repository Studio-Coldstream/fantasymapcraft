# Land and water move whole

R5.2 (CO2b, E2.7) stays `[~]`: `object.move` moves land and water with their coast's detail, and so do a drag and Alt
with an arrow in the editor once the land is selected; before that a drag on land draws a box as it did. What stands on
the land stays unless it is selected too. One undo step, written to the journal as the step alone. The land is the same
for every later edit as if it had been drawn there.

Crates: `base`, `geom`, `marks`, `brush-model`, `brush`, `region`, `doc`, `format`, `gpu`, `engine`, `tools`, `ui-egui`.

Not yet: mark groups, and one island out of a landmass of several. Arrow presses one after another are a step each (a
held key is one).
