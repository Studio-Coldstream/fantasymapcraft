# Share the replay-and-measure loop of the two GPU pen-up replay tests (#378)

- `ui-egui`: extracted the shared three-stroke replay-and-measure loop of
  `ui-egui/it::gpu_a_replayed_recording_composes_the_frames_the_harness_composes` and
  `ui-egui/it::gpu_pen_up_wet_frame_matches_the_dry_frame_without_paper` into `replay_owner_strokes` (with
  `FrameChecks`, `ReplayConfig` and `Replayed`) in `crates/ui-egui/tests/it/main.rs`.
- Both tests keep their names, their background setup (`paperless` vs hiding `world.paper`), the exact frames compared
  and every assertion and threshold they made before; each now also makes the other's per-stroke checks (the first
  gains visible dry land coverage; the second gains no wet strokes or split tiles, a complete picture and the CPU
  comparison), and both pass. No production code changed.
- Crates: `ui-egui` (integration tests only; no roadmap item changed).
