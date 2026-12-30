# Canvas tiles drawn off the frame, a few uploads a frame, one-frame swaps and an exact drawn state (#328 PR 2)

- `ui-egui`: a tile lane (`src/canvas/lane.rs`) builds the tiles' display lists and draws the tiles and the
  navigator's picture on a thread of its own, one batch at a time. The frame builds no tiles' list and draws no
  canvas tile (the ghosts still render on it). It takes what the lane handed back, uploads at most 6 tile parts a
  frame (`canvas::UPLOAD_PARTS`) and carries the rest to the next frames. The pixels are the same as before.
- A batch's tiles are reserved within the canvas's allowance until they arrive; an allowance that falls under
  them cancels the batch, its cancel token reaching every render, and drops the tiles waiting for upload. A batch
  whose thread stops hands back its undrawn tiles (and the navigator's picture) as failed, said, not asked again
  each frame.
- Generations: a new view or new coast treatments move the canvas's generation on. A batch of an older generation
  is cancelled, and a tile it still hands back is dropped before upload. A new tile waits beside the one shown (on
  the GPU path, in the atlas's second bank), in room made before any is uploaded, and the tiles a change touches
  are swapped in one frame. Where memory cannot hold both pictures, the change is drawn without the old one and
  the canvas says it reached its memory limit: no frame mixes generations.
- `Editor::canvas_drawn` says exactly when the canvas is drawn: a frame drew the newest view, every tile on screen
  is current and uploaded (none failed or without room), no batch or coast or live work is under way, no upload
  waits and no stroke is wet. Otherwise it says what is outstanding. The tests' `until_drawn` helpers step until
  it holds, within 120 s (#531); `Editor::canvas_settled` serves tests that leave tiles out on purpose.
- The budgets program, `crates/ui-egui/examples/canvas_budgets.rs` (plan §3), drives the real editor on the
  hardware adapter, delivering a gesture's samples by wall time, and prints frame times, seal-to-drawn times, `Session::work` and `commit_ready` times, uploads
  per frame and the ledger's high-water.
- Not yet: the render-scratch reservations (PR 4) and the wet-vertex cap (PR 5).
- Roadmap: R5.2 coast treatments in the editor (CO1b part B) and shore character (CO2) move on through #328, the
  rough coast on the canvas: its second of six PRs.
