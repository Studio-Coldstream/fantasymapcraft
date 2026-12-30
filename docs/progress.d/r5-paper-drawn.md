# R5 PA2 the weathered paper drawn: the trimmed sheet, the look's paper aged, the map clipped to its ragged edge

`derive` draws the map's paper from `paper::sheet` (`build/paper.rs`) instead of a flat rectangle: the sheet's trim
outline (edge displacement and wear) on the page the map's extent gives, filled in the look's paper fill aged by its
tint (`paper::aged_colour`, D105; a fresh sheet keeps the look's colour, a look with none gets `paper`'s own,
reported) at the bottom of the paper layer, made on the view's workers (`View::workers`, `derive::InOrder` for one; one worker and many give the same
list). With `clip_to_paper` every core layer is clipped to the trimmed outline, so content past the ragged edge is not
drawn on the canvas, in PNG or in SVG. The sheet's vertex budget is charged before `paper` runs; a sheet `paper`
refuses (an unknown recipe, a page too small) is drawn as the flat page in the look's paper fill and reported
(`FlatPaper`). Stains, foxing, folds, burn, grain and the roll are each reported (`PaperNotDrawn`, in `paper`'s words),
and so is a frame (`FrameNotDrawn`). The display list's cache key now hashes the paper's fields, not only whether there
is one. A paper golden pins a fresh and an aged, ragged sheet on every target; lists without paper are unchanged.

Advances R5.1 (PA2; E1.8's derive and tools half). No roadmap checkbox changes: the Paper tab waits for the editor
lane, the roll and warp are R5.8's. Crates: `derive` (now depends on `paper`), `render` (tests and golden), `tools`
(tests; one `InOrder`), `paper` (`aged_colour`; card), with `View`'s new field in `engine`, `testkit`, `ui-egui` and
the CLI's example.
