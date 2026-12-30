# Pencil draws a walled town, a port, a temple and a tower

The Pencil theme gains four slots, `settlement.walled`, `landmark.port`, `landmark.temple` and
`landmark.tower`, four seeds each, so a map drawn in Pencil need not borrow Parchment's art for them.
They are drawn by `pencil.settlement` (rank `walled`) and `pencil.landmark` (kinds `port`, `temple`,
`tower`). The approved symbols rebuild byte for byte, so both generators stay at version 1. The theme's
sheet now stands its candidates beside the approved town, city and castle.

The owner approved all sixteen on their sheet (2026-12-17); they are in `packs/world-pencil`.

Crates: `packtool`, `tools`. Roadmap: none moved.
