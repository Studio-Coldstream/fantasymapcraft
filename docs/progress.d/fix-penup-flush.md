# Flush the Hand into the wet chain at pen-up (#309, #376)

- `StrokeSession::seal` now finishes its `Conditioner` (flushing the Hand into the wet chain and finishing the chain, as
  `StrokeEvent::Continued` already does) and returns the finished `chain` and `tolerance` on `SealedStroke`. What is
  staged and journalled is unchanged.
- `ui-egui`'s `Editor::seal` seals the stroke first and feeds `SealedStroke` to `WetStrokes::seal` (cancelling the wet
  overlay on a seal refusal), so the last wet frame before commit shows the flushed stroke end rather than stopping short
  at the pre-flush tail.
- Added `ui-egui/it::gpu_pen_up_wet_frame_matches_the_dry_frame_without_paper` (replaying the owner mouse recording with
  `world.paper` hidden so land contrasts with the background above `picture_of`'s 16-per-channel cut) and asserted
  `SealedStroke::chain` against the committed ribbon's chain in
  `engine/it::stroke::a_mouse_stroke_stores_its_in_taper_and_draws_its_out_taper`.
- Crates: `engine`, `ui-egui` (cards updated).
