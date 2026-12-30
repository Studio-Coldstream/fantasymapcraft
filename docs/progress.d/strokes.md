# New fills and strokes of symbols keep off a river's bank as wide as the look draws it

- In Marker and Pencil, whose rivers leave the width of their banks to the look, a tree or a mountain could stand on the line. A stroke now keeps off it as
  it is drawn; a new fill too, and it keeps that width (`bank_mu` of a fill in the map file, written only where it is not the usual 0.15), so another look
  moves nothing. Fills on maps are as they were.
- A symbol brush holds the window for a fraction of the time it did on a crowded map: its previews and what it places are worked out without uniting the
  ground anew, symbols go on the map in one go, and only what changed of the ghosts is drawn again. The places are the same.

Crates: `doc`, `format`, `engine`, `scatter`, `tools`, `ui-egui`. No roadmap item moves.
