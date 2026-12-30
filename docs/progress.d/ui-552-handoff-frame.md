# A stored result a frame late: deterministic, and read with the live coast's ink allowance (#552, D202)

- `ui-egui`: a hidden test hook, `Editor::set_engine_bulk_pace`, hands each bulk batch's results
  to the frame 1 to 8 frames after the one that took it, fixed when the batch is taken (1: on time;
  2: a frame late, as on a loaded machine). Only that frame waits for it, all due batches within
  one deadline, then polls; save and close only poll and wait within their own deadline. With no
  pace set nothing changes.
- The late frame was a correct wet frame: the second replayed stroke, still wet on the pan's
  release over the live coast's ripple ink, reads about 0.515 px from the dry frame (0.493 with the
  live coast off). By the owner's decision D202,
  `ui-egui/it::gpu_a_replayed_recording_composes_the_frames_the_harness_composes` reads wet
  frames over that ink with the allowance and cap its sibling test uses (`live_boundary_px`,
  `LIVE_INK_MAX`). `ui-egui/it::gpu_a_stored_result_a_frame_late_dries_as_the_harness_composes`
  guards it: a frame late the stroke commits a frame later than on time, on that frame, drawn
  wet there and measured.
- Wet tails stay off in the editor: with them on, the replay test's short strokes fail on every
  run (the second no longer commits while the third is open). Roadmap: none flipped.
