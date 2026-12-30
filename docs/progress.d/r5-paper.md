# R5 PA1 paper: weathered paper, edge displacement, wear and age tint

Added `paper` at L4 (rank 40): `sheet` turns the map's paper sheet (`doc::PaperSheet`) and its page into the trim
outline (the edge displaced by jaggedness and worn by rounder corners, clustered nicks, broad torn bites and lost corners, inward
along fixed rays within a margin of the page's edge) and the age tint, ported from the R3.3a vector-paper spike onto
canonical arithmetic and our own noise, as recipe `paper` v1 with a recorded digest. Age raises each drawn parameter.
Stains, foxing, folds, burn, grain and the roll are reported as not drawn yet (rule 15).

Advances R5.1 (E1.8's `paper` tests; the `tools` half and drawing the sheet are PA2's). No roadmap checkbox changes.
`packtool` gains the dev-only `paper-sheet` example that draws the preset sheet.
