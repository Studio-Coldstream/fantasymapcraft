# The §5.3 compositor: ordered runs, per-tile wet-to-dry swaps, the water line as a consequence set (P1-G3)

`crates/gpu`: a frame is architecture §5.3's ordered runs, static, target and consequence, at most 32 (past them the
host's combined run, `Frame::simplified`). A target run's surface is composed offscreen from its own tiles and its
pending strokes' wet contributions in admission order, per cell of the tile grid, so a stroke is never drawn both wet
and dry; a `Remove` erases earlier pending ink of the target only; a whole contribution (a land overlay) starts the
cells that take it. A consequence run mixes two sets by one weight, `Fade` the cross-fade over `T_form`. The surfaces'
bytes are counted for the memory ledger and a frame past their budget is refused.

`apps/fantasymapcraft-feelrig`: the canvas is built as ordered runs (water line, land, marks) with per-tile swaps; the
coast's water line is drawn, published as one set per land revision and faded in; the window shows the canvas through
an `egui_wgpu::CallbackTrait` paint callback. Roadmap R3.8 (P1-G3); the owner's drying-edge look (D58) follows.
