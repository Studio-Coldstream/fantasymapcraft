# fantasymapcraft-feelrig

Agent card. `cargo xtask cards` checks its headings, its dependency line and that the tests and paths it names exist, not that what it says is true; a PR that changes an invariant or contract updates this card.

## Purpose

The brush feel rig at first touch (P1-R1): an unshipped tool for tuning how strokes feel, not part of FantasyMapCraft
(English only, keyboard basics; nothing outside this package depends on it). It drives `stroke`'s Hand, `brush`, `gpu`
and `render` the way the engine will; the engine, sessions, documents and the shipped app live elsewhere.

## Using the rig

A mouse stroke on the **vector** side goes through the Hand (de-jitter, pulled string, speed → pressure, tapers,
prediction), `brush`'s chain and `gpu`'s wet overlay under the pointer, and dries into real vectors at pen-up (the dry
body, drawn by `render` on a background thread; each canvas tile swaps from wet to dry in one frame as its dry tile comes back). The canvas is architecture §5.3's ordered runs: the coast's water line, the land, the marks; a layer with a stroke pending is drawn from its tiles plus each pending stroke wet, in order, each tile leaving out what it shows dry.
The **raster** side is a plain round dab brush on the same Hand and the same chain, for comparison. Each side has its own canvas and its own undo. The status line always says which side and which recipe are active.

At most four strokes wait to dry; a stroke started while four are drying waits (its input is kept, with the side, recipe and knobs of its press) and is drawn as soon as one has dried.
Its release ends it; one stroke waits at most, and a press while one waits is not drawn. If the window loses focus mid-stroke, the stroke ends at the last sample kept.

**Launch** from the repository root: `cargo run --release -p fantasymapcraft-feelrig`; for a latency comparison, add
`-- --present-mode fifo --trace`. `-- --help` explains every flag of the window, `replay` and `report` and its default. Headless:

```sh
cargo run --release -p fantasymapcraft-feelrig -- replay target/feelrig/recording-<ms>.json [--batch frames|N|random:SEED] [--png OUT] [--check-batching SEED] [--recipe ID] [--paced] [--land-wet joined|worker|displaced|A|B]
cargo run --release -p fantasymapcraft-feelrig -- report target/feelrig/trace-<ms>.jsonl
```

Beyond `--help`: `--batch` splits at the recorded frames, every N samples or seeded random points; `--png` writes the canvas of the last uncancelled stroke's side; `--paced` prints the worker tail's lag (frames, ms) and compute time as live.

**Keys**: left mouse button, draw; `V` / `R` / `Tab`, vector side / raster side / switch; `1` / `2` / `3`, Solid-rough / Dry (body only) / Land-rough (land, with its rough edge);
`L`, the land's wet edge, A or B, from the next stroke; `Ctrl+Z` / `Ctrl+Shift+Z`, undo / redo on the active side; `Esc`, cancel the stroke under way; wheel / middle drag,
zoom / pan, between strokes; `F1`, the key list; `F2`, the tuning panel; `F5`, start or stop recording (on at start); `F6`, start or stop the per-frame trace; `Ctrl+S`, save a PNG of the active canvas.

**Land (P1-C2, land edge v2)**: Land-rough paints land: each stroke is applied to the land and dries into its rough
edge, under the marks, at a set width to both ends (D60; the mouse tapers do not size it, D74). While the pen moves, the wet edge is one of two, named A and B only, in an
order drawn at random at start (the recording's `land_ab` and the trace say which was which): land edge v2 (`joined`,
D63), rough right up to the pen (the edge displaced on the GPU near it) with the worker thread's validated edge behind it,
replacing the displaced one as each result arrives; or the edge displaced on the GPU alone (P1-G2b). The smooth-tip
worker variant (`worker`) is out of the A/B; replay still draws it. A land stroke waits for the one before it to dry.
Land and marks are separate tile layers: a land stroke's overlay (both arms) holds the whole land and takes each land tile's place, under the marks, until the frame that tile comes back dried (D65).
The coast's water line (the development look's) is drawn under the land, published whole once all its tiles are drawn and fit (else the last line stays, said), and fades in over 120 ms (`T_form`; the window keeps drawing until it has), restarting from what is shown when a new one comes mid-fade, through pans; after a zoom it fades in again.

**The tuning panel (`F2`)**, in the order first touch tunes them: the mouse's speed → pressure curve and the speed that
reads as full (land keeps its set width); the mouse tapers; the active recipe's body size, `min_size_ratio` and end taper; the pulled
string; de-jitter (strength with the light and medium presets, the minimum cutoff and beta); prediction; the raster
brush's spacing, hardness and opacity from pressure. It also shows what a mouse tap draws and the Hand's lag while
drawing. Changes apply from the next stroke; **Save** writes them to settings.toml, which the rig loads at start.

**Files** (in target/feelrig, or `--out-dir`): settings.toml, the saved knobs; `recording-<ms>.json`, every stroke
(side, recipe, view, samples, frame boundaries) with its knobs and the land A/B, a new file whenever a knob changes;
`trace-<ms>.jsonl`, one line per frame (samples, sample → submit, the Hand's lag, the stages' times, the drying queue,
present mode and frame latency; for land, the wet variant and how far the worker's rough edge was behind the frame, in
frames and ms); `canvas-<side>-<ms>.png`, from `Ctrl+S`.

## Layer and dependencies

Tool. Depends on: base, brush, brush-model, derive, doc, engine, geom, gpu, pack, platform, region, render, stroke, ui-egui. Used by: none.

## Public API

The window is the binary (`src/main.rs`, `src/app.rs`); the library `feelrig` is the rig, which it, `replay` and `tests/it` drive alike.

- `Rig`, `RigConfig`, `FrameReport` — both sides behind one frame loop: `pen_down`, `feed`, `pen_up`, `cut`, `cancel`, `undo`, `redo`, `poll`, `settle`,
  `composite` / `composite_at`, `picture`, `set_knobs`, `take_retired`, `toggle_land_wet`, `set_form_ms`, `surface_bytes`, `shows_wet_over_dry`, `animating`; `repaint` / `Repaint`, the window's next frame.
- `Water`, `development_water` — the water line. The window's paint callback is `ui-egui`'s `canvas::present` (`Presenter`, `CanvasCallback`; moved there, C4).
- `live::Live` — a frame's pointer events into the rig (the waiting stroke, focus loss, overflow and their messages).
- `input::Stamper`, `input::SampleQueue` (`RING`, `SPILL`, `Overflow`) — input stage A and the raw sample queue.
- `knobs::Knobs` (`KNOBS_VERSION`), `settings::load` — the tuning knobs and the saved file.
- `record::Recording`, `record::RecordedStroke`, `record::StrokeEnd` — recordings (`FORMAT`, `VERSION`, `MAX_*`).
- `replay::replay`, `replay::replay_with`, `replay::ReplayOptions`, `replay::Batch`, `replay::Replay` — headless replay;
  `replay::check_batching` — the recorded frames against seeded splits, the differences in words.
- `trace::report`, `trace::Report`, `trace::Spread`, `trace::Line` — the per-frame trace and its percentiles.
- `land::LandWet` — the land's wet edge, `Joined`, `Worker` or `Displaced`; `vector::MAX_DRYING` (4).
- `present::PresentChoice`, `present::check`, `present::offered_from_error` — the present-mode flag and its refusal.
- `development_recipes`, `RECIPES`, `Side`, `Colours`, `knots_hash`, `body_hash`, `bytes_hash`.

## Invariants

1. Replay is batching-independent: any split of a recording's samples into frames gives the same knots, dry bodies and
   raster canvas. `feelrig/it::rig::gpu_replay_is_batching_independent`
2. Live equals replay, through the file: a recording read back replays to the live knots, bodies and canvas; a knob change
   retires a recording and both replay; a committed stroke that replays to nothing, or a vector stroke that does not dry, fails.
   `feelrig/it::rig::gpu_live_equals_replay`, `feelrig/it::failures::gpu_a_knob_change_between_strokes_retires_a_recording_and_both_replay`, `feelrig/it::failures::gpu_replay_fails_when_a_committed_stroke_gives_nothing`, `feelrig/it::failures::gpu_replay_fails_when_a_vector_stroke_does_not_dry`
3. Recordings read back equal and are read strictly and bounded: another format or version, an unknown field, frames that
   do not add up, an unknown recipe or a limit passed is refused; no bytes panic the reader.
   `feelrig/it::record::a_written_recording_reads_back_equal`, `feelrig/it::record::recordings_of_another_version_with_unknown_fields_or_over_their_limits_are_refused`, `feelrig/it::record::hostile_bytes_never_panic_the_recording_reader`, `feelrig/it::record::a_recording_names_the_land_wet_edges_and_one_made_before_still_reads`
4. Stamps never go back and never pass their drain; on a moving clock they never repeat; a stalled clock saturates and recovers.
   `feelrig/it::input::stamps_never_repeat_or_go_back`, `feelrig/it::input::stamps_never_pass_their_drain`, `feelrig/it::input::stamps_saturate_on_a_stalled_clock_and_recover_when_it_moves`
5. Nothing kept is dropped: the queue keeps every sample up to its spill, then refuses; the stroke ends at the last kept sample.
   `feelrig/it::input::the_queue_keeps_every_sample_up_to_its_spill_then_refuses`, `feelrig/it::rig::gpu_a_frame_past_the_spill_ends_the_stroke_at_the_last_kept_sample`, `feelrig/it::failures::gpu_focus_loss_ends_the_stroke_at_the_last_kept_sample`
6. The wet-to-dry handoff is per tile: a stroke is drawn once in every tile (never wet over its own dry tile, never missing) while drawn, through drying and a pan or zoom; it leaves no gap, completes under atlas pressure; a frame over the overlay's budget still dries.
   `feelrig/it::failures::gpu_the_wet_to_dry_handoff_never_shows_a_stroke_wet_over_its_own_dry_tile`, `feelrig/it::rig::gpu_a_stroke_is_drawn_once_in_every_tile_through_press_drying_and_a_view_change`, `feelrig/it::rig::gpu_the_dry_swap_leaves_no_gap`,
   `feelrig/it::failures::gpu_the_handoff_completes_under_atlas_pressure`, `feelrig/it::failures::gpu_the_handoff_moves_an_atlas_slot_from_a_later_tile_to_an_earlier_one`, `feelrig/it::failures::gpu_a_vector_frame_over_the_overlay_budget_still_dries`
7. At most four strokes dry; one begun meanwhile waits with its press's side, recipe and knobs, takes no input after its
   release or focus loss, and is drawn. `feelrig/it::failures::gpu_a_stroke_begun_while_four_dry_waits_and_is_drawn`,
   `feelrig/it::failures::gpu_a_waiting_stroke_keeps_the_side_recipe_and_knobs_of_its_press`, `feelrig/it::failures::gpu_a_waiting_stroke_takes_no_input_after_its_release_or_focus_loss`
8. Undo and redo restore the canvas, a stroke still drying included. `feelrig/it::rig::gpu_undo_and_redo_restore_the_canvas`,
   `feelrig/it::rig::gpu_undo_withdraws_a_stroke_still_drying`
9. The water line swaps as one set (both sides of a tile border at one weight in every frame, never in part under atlas pressure) and fades in, the first from transparent, a retarget and a pan without a jump: `feelrig/it::rig::gpu_the_coasts_water_line_swaps_as_one_set_and_fades_in`,
   `feelrig/it::rig::gpu_the_first_water_line_fades_in_from_transparent`, `feelrig/it::rig::gpu_a_water_set_the_atlas_cannot_take_whole_leaves_the_last_one_whole`, `feelrig/it::rig::gpu_a_water_line_retargeted_mid_fade_does_not_jump`, `feelrig/it::rig::gpu_a_pan_halfway_through_a_water_lines_fade_keeps_it_forming`,
   `feelrig/it::rig::gpu_zooming_a_settled_coast_fades_the_new_zooms_line_in`, `feelrig/it::rig::gpu_the_idle_window_keeps_drawing_until_a_water_lines_fade_has_finished` (`repaint`), `feelrig/it::rig::gpu_settle_publishes_a_water_set_held_at_the_fades_most_sets`, `feelrig/it::rig::gpu_a_water_set_held_on_the_hidden_vector_side_lets_the_window_rest_and_shows_when_it_returns` (only the side shown animates).
   The canvas callback shows the target texel for texel at egui's rounded corner, within the clip: `feelrig/it::canvas::gpu_the_canvas_callback_shows_the_target_texel_for_texel_within_its_clip`

## Contracts

- Recording: `record::FORMAT` with `record::VERSION` 1; it embeds `brush-model`'s `StrokeInput` (within its limits) and
  the knobs (`knobs::KNOBS_VERSION` 1), floats exact, and `land_ab` (older files without it still read); another version is refused.
- Trace: `trace::TRACE_VERSION` 1, JSON lines (a header, then frames); `report` refuses another version or unknown
  fields; a land frame drawn without the result's factors is `land_unfactored` (and said once in the status line). `feelrig/it::trace::report_gives_the_percentiles_of_its_trace`. Settings: the same knobs; a file that cannot
  be used is reported on the status line and the defaults kept. `feelrig/it::failures::settings_that_cannot_be_read_are_reported`
- Uses `stroke`'s `Hand`, `HandParams`, `HAND_VERSION`, `Lag` and its tuning types (the knobs map onto them);
  `brush`'s `brush::hand` adapter, `IncrementalChain`, `ribbon_body`, `region` and `region::tail` (land);
  `gpu`'s `Gpu`, `WetOverlay` (its per-frame segment budget), `Compositor` (target and consequence runs, `Wet`, `Cells`, `Fade`), `TileAtlas` and the region pass;
  `brush::water_line`; `render`'s `Raster` drawing `derive` display lists on the drying thread; `platform`'s `SystemClock`; and only
  `engine::looks::development_pack` and `development` (no `Session`). Invariants 1 and 2 are the vectors if any of these changes.

## Status

- P1-R1 (feel rig, first touch), unshipped: a mouse stroke through the Hand, `brush`'s chain and `gpu`'s wet overlay,
  drying into bodies drawn by `render` on a thread, beside a raster dab brush on the same Hand, each with its own undo. JSON inherits workspace serde_json `float_roundtrip` (no local override).
- Input stage A stamped by `platform`'s `SystemClock`; the raw sample queue; the tuning knobs; versioned recordings
  with headless `replay` and its batching check; the per-frame trace and `report`.
- P1-C2: land strokes with the worker tail, lag in the trace and a paced `replay`; the dry land does not depend on the
  wet variant; R3.8 (D60): land at a set width with a mouse, the A/B in each recording, `replay --land-wet A|B`; land edge
  v2 (D63): the A/B is `joined` against `displaced` (`feelrig/it::rig::gpu_land_strokes_paint_land_with_the_worker_tail`, `feelrig/it::rig::gpu_a_land_stroke_held_still_catches_up_with_its_worker`, `feelrig/it::stroke::a_mouse_land_stroke_keeps_its_width_at_any_speed`, `feelrig/it::stroke::a_mouse_land_stroke_ends_without_a_stub`); Dry ends without a narrower stub (D80, `feelrig/it::stroke::a_mouse_dry_stroke_ends_without_a_narrower_stub`); a frame drawn without its factors is said (`Rig::set_land_factor_cap`, `feelrig/it::rig::gpu_a_land_frame_drawn_without_its_factors_is_said`); a land overlay replaces the land tiles, the next land stroke waits for its handoff, a refused one drops out (said once), one whose tiles cannot all be shown stays (said) (`feelrig/it::rig::gpu_a_land_stroke_never_draws_the_untouched_coast_twice_or_not_at_all`, `feelrig/it::rig::gpu_the_next_land_stroke_waits_for_the_last_ones_tiles`, `feelrig/it::rig::gpu_a_land_overlay_refused_after_a_good_preview_drops_out_and_the_stroke_dries`, `feelrig/it::rig::gpu_a_land_overlay_stays_while_its_land_tiles_cannot_be_shown`).
- Refuses: a present mode the window does not offer, naming those it does; recordings, traces, knobs of another version (`feelrig/it::record::an_unsupported_present_mode_is_refused_with_the_offered_list`).
- P1-G3: the canvas as §5.3's ordered runs (per-tile wet-to-dry swaps, the land overlay per tile, the coast's water line as a consequence set with its fade), shown by a paint callback in egui's pass (to `ui-egui` with the brush tool, R5.2).
  The water line follows the dried land, not the live stroke. At most three runs a frame, so never the combined run (`gpu` tests it); the surfaces' bytes are counted (`Rig::surface_bytes`), not charged to an engine account (#86).
- Provisional: sample times are synthetic (egui gives one time per frame, so a frame's events are spread evenly over
  the time since the previous frame); `WetOverlay::update` reads the whole chain each frame, so the vector side's
  `draw_ms` grows with the stroke (criterion 8 is P1-R2's).
- Not yet: no engine and its sessions (P1-R2), no lattice looks (rough edges, deposits, bristles; `gpu` draws them
  since P1-G2b, the rig does not use them yet), no land erasers, no pen reader (stage B over X11,
  P1-R4), no zoom or pan during a stroke (P1-R2). The display's refresh rate (60 Hz, 165 Hz available) is set in niri.

## Read first, by task

- To change how a stroke feels: read `src/knobs.rs`, then `src/stroke.rs` (p1-plan §3.1); input timing or the queue: `src/input.rs`, then `src/live.rs` (§3.4).
- To change wet, dry, the handoff or the frame's runs: read `src/vector.rs`, then `src/drier.rs` and `src/rig.rs`; the window's canvas: `crates/ui-egui/src/canvas/present.rs` (the editor's own).
- Land strokes or the A/B: `src/land.rs` (review: CONCEPT §9 item 2); the raster brush: `src/raster.rs`, `src/dabs.rs`, `src/dab.wgsl`.
- To change recordings, replay or the trace: read `src/record.rs`, `src/replay.rs`, `src/trace.rs`, `tests/it/rig.rs`.
- To change the window, keys or flags: read `src/main.rs` (its `HELP`), then `src/app.rs` and `src/present.rs`.

## Checks

- `cargo test -p fantasymapcraft-feelrig`, `cargo clippy -p fantasymapcraft-feelrig --all-targets -- -D warnings`.
- The `gpu_` tests need an adapter (llvmpipe; `FMC_GPU_ADAPTER=any` for the hardware one); `FMC_GPU_TESTS_MAY_SKIP=1`
  skips them, reported, never in the merge gate; under Wine the gate skips them by name (`xtask/src/gate.rs`).
- Not tested: the window, its present modes on this machine, the latency and the feel; the owner runs the rig.
