# fantasymapcraft-ui-egui: work off the frame

A companion of [the agent card](README.md), beside [STATUS.md](STATUS.md): the lanes that keep tiles, the engine, finals and coasts off the frame, and their guards.

## #328 PR 2: tiles off the frame

The frame takes what the tile lane (`src/canvas/lane.rs`) handed back, uploads at most `UPLOAD_PARTS` parts, swaps and asks; it builds no tile list and draws no canvas tile (`canvas::frame_work` counts any, on the frames' thread). Still drawn on the frame, uncounted: the overlay's ghosts and the spray brush's (`overlay::compose`) and the placement ghost (`overlay::PlaceGhostTexture::draw`), both in `src/canvas/overlay.rs`. (The Library's thumbnails are drawn on its own worker: `ui-egui/it::symbols::thumbnails_are_built_off_the_ui_thread_and_cached_across_frames`.) One batch runs at a time, its cancel token in every build and render: a batch a change left behind, or whose tiles all left the screen, is cancelled before the next starts; what it still hands back is dropped and counted (`Uploads::dropped`). A batch's tiles are reserved within the allowance as it starts (their bytes at most, `lane::Lane::reserved`), their charge moving to what the canvas holds as they arrive (on the GPU path a list handed back is kept where it fits beside all but the tiles in hand, which give way to it and are drawn again from it: never past the allowance, never built again batch after batch); an allowance that falls under what is in hand cancels the batch and drops the tiles drawn, not uploaded, keeping only a lone tile in hand (asked past the room left, so the canvas draws when room is short). A batch whose thread stops early (a drawing's panic) hands back each undrawn tile as failed, "The tile lane stopped.": said, not asked again until something changes.

A tile is uploaded beside the one shown (on the GPU path in the atlas's other bank, `canvas::gpu::atlas_key`'s `bank`) and swapped in when every tile on screen is ready, so no frame shows two generations. The room for the new tiles beside the old is made before any replacement is uploaded, from tiles off screen; where the memory or the atlas cannot hold both pictures, the tiles of older generations go and the change is drawn without the old picture: the GPU canvas shows its last complete picture until the new one is complete, the CPU canvas the new tiles as they come, and the canvas says it reached its memory limit until every tile on screen is drawn. A tile without room is left empty and said, and not asked again until the tiles on screen, the generation or the allowance change; a GPU picture is marked complete (the one held and shown while a later change is drawn) only when every other tile on screen is there. The navigator's picture is drawn in a batch too, from the tiles' list when they cover the map, and asked with the map entirely off screen as well; one the lane could not draw is said ("The navigator's picture could not be drawn: …"), final, and never drawn, the old picture kept.

R7 exit: a batch's tiles are drawn several at once (`lane::THREADS`, one thread fewer than the computer runs at once), and the navigator's picture comes after every tile on screen: it is not asked while more tiles are to be drawn than a batch takes, and one drawn alone is cancelled when a tile is wanted. In the large dungeon of `canvas_budgets --scenarios battle` the view shows an edit after about 0.25 s; it was about 1.1 s, 0.6 of them the navigator's, drawn between two batches of tiles. Guard: `ui-egui/it::tiles::the_navigator_waits_for_every_tile_on_screen`.

`Editor::canvas_drawn` holds only when a frame has drawn the tiles of the session's newest view (no grid and a failed device count as not drawn), every tile on screen is current and uploaded, none failed or had no room, no batch, coast or live work is under way, no upload waits and no stroke is wet; otherwise it says what is outstanding (in English, a test hook). A tile that failed or had no room is final until something changes: `Editor::canvas_settled` tells the two apart (the tests' `until_settled`).

Guards: `ui-egui/it::tiles::gpu_the_frame_renders_no_tile_under_a_wet_stroke`; PR 2 review: no frame mixes generations short of memory, said, `ui-egui/it::tiles::short_of_memory_a_change_never_shows_two_generations_and_says_so`; a stopped lane's tiles are said, never drawn or asked again, `ui-egui/it::tiles::tiles_the_lane_stopped_on_are_said_never_drawn_and_not_asked_again`; off screen, a change is drawn, `ui-egui/it::tiles::with_the_map_off_screen_a_change_is_drawn`; tiles without room: not drawn, `ui-egui/it::gpu_a_tile_the_atlas_cannot_take_is_left_empty_and_said`; a picture with tiles still to draw is never complete, `ui-egui/it::tiles::gpu_a_picture_with_tiles_still_to_draw_is_never_complete`; tiles in hand go when the allowance falls, `ui-egui/lib::canvas::tiles::tests::an_allowance_that_falls_under_the_tiles_in_hand_lets_them_go`; a list handed back keeps within the allowance, `ui-egui/lib::canvas::tiles::tests::a_list_handed_back_beside_the_tiles_never_takes_the_caches_past_the_allowance`; a failed navigator picture off screen is said, not drawn, `ui-egui/it::tiles::with_the_map_off_screen_a_navigator_picture_the_lane_stopped_on_is_said_and_not_drawn`; the navigator's picture and the tiles after it share one list, `ui-egui/lib::canvas::navigator::tests::replacing_the_overview_keeps_the_shared_list_and_counts_the_new_image`. Test hooks and `examples/canvas_budgets.rs` (plan §3): `Editor::{hold_canvas_tiles, wait_for_canvas_tiles, wait_until_canvas_tile_held, break_canvas_tile_lane, slow_canvas_tile_lane, canvas_settled, canvas_tiles_settled, canvas_picture_complete, canvas_generations, canvas_uploads, canvas_tiles_on_screen, take_settle_times, canvas_look_at}`.

Not yet: the render-scratch reservations of plan §2.8 (PR 4) and the 65,536 wet-vertex cap (PR 5, wet land); the ghosts off the frame. Under rapid commits the swap can wait for several batches. Tests that counted frames for tiles to be drawn now wait for `Editor::canvas_drawn` (`ui-egui/it::panning_at_one_zoom_keeps_the_canvas_tiles_bounded_and_counted` also pans from the canvas's centre each time), or for `Editor::canvas_settled` where they leave tiles without room (`canvas_tiles_settled` where a stroke or a treatment is held), and those that pressed keys or dragged right after an edit wait for the hit index first (frames no longer wait for tiles).

## #328 PR 3a: the engine off the frame

The scheduler's work runs on the engine's lanes (`src/app/engine.rs`): each batch the frame takes (`Session::take_work`) runs on a thread of its own (`WorkBatch::run` on `InOrder`) and sends its results back; a later frame finishes it (`Session::finish_work`), then runs `commit_ready`. The tail lane runs while the pen is down (nothing taken when the tail has nothing due: a pen-down frame without a land stroke pays nothing); the bulk lane runs under the gate `Session::work` ran under before (something waits, the pen is up, every pending edit shown). A batch whose thread panicked is let go and recovered by the session's next take; one from a session the editor replaced is refused by the new one and dropped silently (nothing the user asked failed). A lane's thread that fails to start is said. The canvas's allowance followed the engine's reservations (fix round 1). A settle reads the clock only past its gate, as before (a test's clock steps a frame each reading). `settle_times` hold the frame's finish-and-take time and `commit_ready`'s, as the budgets program's column says.

Still on the frame: `take_work` (the pick: room, reservations, lending), `finish_work` (publishing, eviction, the ladder) and the preparing of a commit; its disk wait is [off it](#328-3c-2c-the-disk-wait-off-the-frame). The canvas still draws strokes as capsules: the tails the tail lane computes are not drawn yet (PR 4, 5). While a stroke's stored result is computed the canvas keeps the picture it drew (`Session::drawn_view`), so a stroke's view is built once (`ui-egui/it::gpu_the_whole_map_on_screen_builds_a_view_once`).

### Fix round 1 (review of PR 3a)

- Save and close wait for the engine's batches (Codex 1, Ember 1) and, with a recovery folder, for the disk (`Editor::drain`, below). The frame blocks there alone; past the wait the close is refused, the edits kept. Guard: `ui-egui/it::saving::a_save_at_close_while_a_stored_result_is_out_waits_for_it_and_computes_nothing_inline`. `ui-egui/it::tiles::the_frame_runs_no_engine_job` also checks `work_trace().inline`.
- Work lost again and again (Sonnet P2-1): the editor says once, translated, each time the session gives work up (`LaneCounts::given_up`). A thread that cannot be started is said once until one starts again (Sonnet P3-4, Ember 8). Guard: `ui-egui/it::tiles::engine_work_lost_again_and_again_is_given_up_said_and_the_editor_goes_on`.
- The canvas's allowances follow the engine's reservations both ways (Codex 3). Measured when the view changes, they are kept with that reservation added back (`Canvas::allowance_base`); each frame whose reservation differs sets them to that base less the reservation now. Guard, asserting it each frame (`Editor::canvas_allowance_base`): `ui-egui/it::tiles::the_canvas_allowance_follows_the_engines_reservations_both_ways`.
- Fix round 2:
  - A thread that cannot be started loses nothing (Codex 1, Sonnet P2-A). `EngineLanes::start` sends the batch only once its thread runs, so a failed start hands it back. The editor returns it with `WorkBatch::unstarted`, then waits 1, 2, 4… frames (at most 64) before taking it again. It says once the work could not start and is tried again. Guard: `ui-egui/it::tiles::engine_threads_that_cannot_start_lose_nothing_and_the_stroke_commits_once_they_do`, through a hook that fails the next starts (`Editor::engine_lane_spawn_fails`), more times than work lost is given up after.
  - The save and close wait (Codex 4, Sonnet P2-B).
    - One deadline for all batches out, 30 s (`ENGINE_DRAIN_WITHIN`), counted by `EngineLanes::wait` in 5 ms slices: no clock.
    - It waits only when an edit waits for a batch out (`Session::awaits_work_out`).
    - Save in the close prompt, and Save with a label draft, first say "Finishing the map's work before saving or closing…". They go on two frames later (`Editor::engine_wait_said`, `Editor::go_on_after_wait`), so the message is drawn before the frame blocks; Cancel and Don't save drop the wait.
    - Other closes say it on the frame that waits, so it is not drawn first (a stated limit).
    - On timeout the refusal stands, the edits kept.

    Guard: `ui-egui/it::tiles::a_save_at_close_waits_for_every_batch_within_one_deadline`, with a stored result and a tail held, at a deadline of 20 slices (`Editor::set_engine_wait`). It counts slices waited, not wall time. It and `ui-egui/it::saving::a_save_at_close_while_a_stored_result_is_out_waits_for_it_and_computes_nothing_inline` fail when the wait is not said first; the latter lets its batch go on seeing the frame wait, not after a sleep.
- Pen down (Sonnet P2-2): main ran no scheduler work with the pen down (`work` only with it up). Here the tail lane runs then, so with the pen down:
  - the tail's reservation shrinks the canvas's allowance;
  - a tail without room can set the overload ladder to Bodies (`tail_squeezed`), as `work` does;
  - the ladder does not move by backlog on a tail finish (lane-local report).
- Fix round 3:
  - A save or close said to wait keeps the map it was asked on (Ember 4): `Deferred` holds the adoption number, dropped when another map is adopted; `adopt` and `close_map_inner` clear it, `go_on_after_wait` only the wait it dispatched. A save asked with a label draft gone when it goes on is dropped, not made a plain save. Guard: `ui-egui/it::labels::a_save_said_to_wait_is_dropped_when_its_typed_name_is_cancelled` (Escape on the frame between); without the drop the file is saved.
  - A thread that ends before receiving its batch hands it back unstarted (Ember 6): the failed send returns it, as a failed start does. Guard: `ui-egui/it::tiles::engine_threads_that_end_before_their_batch_lose_nothing`, through `Editor::engine_lane_ends_early` (the start waits for the thread to end, so the send fails).

## #328 PR 3b1: finals

Wet tails are off in the editor on every route: with them on, a local final holds back its stroke's stored result by a frame, and `ui-egui/it::gpu_a_replayed_recording_composes_the_frames_the_harness_composes` fails in its short-strokes part on every run (20 of 20, #552): the second short stroke no longer commits while the third is open. (#552's B.3 frame left drawn wet is a correct wet frame, read since D202 with the live coast's ripple-ink allowance, and passes.) `settle` sets the session's wet tails (`Session::set_wet_tails`) every frame from `Editor::set_wet_tails_override` (`None`: off), so an adopted session follows too; only tests and the budgets program turn them on. The tail lane is taken while the pen is down, as before, and also while a final is due or retried (`Session::finals_due`), so a sealed stroke's final runs after pen-up with no more input: `ui-egui/it::live::gpu_pen_up_leads_to_a_tail_take` (it turns wet tails on through the hook; with the gate on `painting.is_open()` alone it fails: the stroke stays pending).

The canvas still draws flat (D196): nothing reads a final yet. Hooks (`examples/canvas_budgets.rs`, `--scenarios finals`, whose measurements were taken with the override: off for 3a's baseline, on for finals; and tests): `Editor::set_wet_tails_override`, `Editor::time_engine_lanes` and `Editor::take_lane_times` (each batch's run on its lane's thread, on the host's clock; never in tests, whose clock steps at each reading), `Editor::evict_look` (cold looks). #328 3c-1: `Editor::record_frame_parts` and `Editor::take_frame_parts` (what each part of a frame took, `src/app/parts.rs`; off in the app) and `Editor::set_rotate_records`, for `--scenarios cost` and `--recovery`: `ui-egui/it::parts::a_frames_parts_are_recorded_only_while_asked_for`. #328 PR 3b2a adds `Editor::take_unmade_records` (each final unmade for room, with why and the room it met), and the program's finals scenario reports, with wet tails on, unmade for room by why, waits, skips, finals dropped due and pinned bytes (`Session::pins_now`). #592 adds, in the finals scenarios with wet tails on, the unmade finals by their target's look at the take (`UnmadeRecord::look`), the open land's pauses per stroke (`Session::work_trace`), the target's look at pen-down (`Session::look_state`) and the pins after each pen-down frame (`--pen-down-pins off` leaves them unread); looks refused, or without their water line (#609), are listed apart with why.

#592 step 2: `settle` also calls `Session::take_warm_look` each frame, before its gate and again right after `commit_ready`: the look of the land the last stroke painted starts on the bulk lane as that stroke commits, with nothing else pending, and under the next pen (wet tails on only; no other bulk work moves under the pen). It evicts no look asked for with `Session::request_looks`, and only those are protected: the editor asks for none yet, so warming one land may evict another land's look: `ui-egui/it::live::gpu_the_painted_lands_look_is_derived_under_the_next_pen`. The budgets program's finals scenarios report the looks warmed, those that did not fit beside a final, and the strokes' frame times.

## #552: a stored result a frame late

The late frame was a correct wet frame: with a stored result a frame late the second replayed stroke commits on the frame of the pan's release and is still drawn wet there, over the live coast's ripple ink, where it reads about 0.515 px from the dry frame (0.514–0.516 between runs; 0.493 with the live coast off). The owner's D202: the replay test reads its wet frames over that ink with `live_boundary_px` and the `LIVE_INK_MAX` cap on the ink, as `ui-egui/it::gpu_pen_up_wet_frame_matches_the_dry_frame_without_paper` does; the half pixel is unchanged for a frame drawn as the dry one.

- `Editor::set_engine_bulk_pace` (hidden, tests; `src/app/engine.rs`): each bulk batch taken from then on reaches the frame exactly 1 to 8 frames after the one that took it, fixed when taken. Only that frame's `settle` waits for it (`EngineLanes::arrived`), every batch due within one deadline (the save's, `ENGINE_DRAIN_WITHIN` or the host's), then polls it on later frames. Save and close only poll (`EngineLanes::polled`) and wait within their own deadline (`EngineLanes::wait`), never for the pace, so the wait is said first. A batch taken with no pace is handled as before; one taken under a pace keeps its due frame if the pace is cleared.
- Guard: `ui-egui/it::gpu_a_stored_result_a_frame_late_dries_as_the_harness_composes` replays the first three strokes on time (pace 1) and a frame late (pace 2). A frame late, the second stroke commits and is drawn wet as above, within the allowance; on time it commits no later. It fails with the plain half pixel (0.518 px), with the hook handing results over on time, and with the late frame moved a pixel (1.32 px).

## #331 live coast publication under steady input

A set being put in the atlas is shown before the next finished update is taken; only the sealed update, the stroke's last, replaces it, so pen-up waits for no older set. Before, each finished update replaced the one uploading, so frequent ones could keep the live coast hidden even past `PATIENCE` (main at 7ba5741f too; #331's wider brush exposed the upload window). `ui-egui/it::live::gpu_under_steady_batches_an_update_still_lands_and_the_sealed_one_cancels_regardless` holds uploads until the protected update and its successor finish, requires the protected one to publish, and checks sealed cancellation still happens.

## #327: stored results beside the GPU atlas

The canvas leaves `Session::stored_result_room` beside its surface allowance, so the atlas shrinks (or the canvas draws on the CPU) when a waiting result needs the room; at the default budget it reaches the same slot cap. `commit_ready_with_fallback` runs after the canvas painted with that allowance, reported its surfaces and fed the pen. It computes the oldest result on the frame only when the scheduler's last pick failed to reserve it after eviction and the pin and preview yields, no pen open, no batch on either lane, no final out; a blocked pick starts no looks, so they cannot starve it. The failure names its transaction and revision and is forgotten when the queue, the limits or the surfaces change or a batch returns: room given back sends the result to the lane. While the start screen covers an open map the result waits until the map is back. Results over the derived cap (256 MiB by default) used to wait for a save and are now computed on a frame.

Guards beside the engine card's: `engine/lib::session::schedule::evict::tests::blocked_fallback_waits_for_a_look_batch_and_requires_a_new_pick_after_surfaces_shrink`, `ui-egui/lib::app::files::tests::a_frame_gives_surfaces_back_before_fallback_and_then_commits_on_the_lane`.

## #328 3c-2c: the disk wait off the frame

`src/app/disk.rs` (its module docs carry the rules): the editor turns writes apart on for every session with a recovery folder and runs each journal write on a thread, one at a time. A settle takes back what came back, which commits the edit; the next write leaves in the settle or at the frame's end. CLI and MCP keep writing inline.

- A silent disk stops no edit; after 2 s (the window's frame time) the title and one message say so: `ui-egui/it::slow_disk::every_edit_goes_on_while_the_disk_is_silent_and_is_stored_once_it_answers`. The engine's caps (64 MB of seals, 256 edits) refuse the next one; a stroke past the room ends (`StrokeEvent::Ended`; no test here).
- A close or save waits within two totals, 30 s for results and 10 s for the disk, then is refused: `ui-egui/it::slow_disk::a_close_is_refused_while_the_disk_is_silent_and_works_after`, `ui-egui/it::slow_disk::a_close_is_bounded_when_the_second_write_hangs`. A second quit asks "Quit anyway?": `ui-egui/it::slow_disk::a_second_quit_leaves_and_the_next_start_offers_what_was_kept`, `ui-egui/it::slow_disk::a_quit_after_the_disk_answered_asks_nothing_new`.
- An undo (or redo) of the edit being written, and Ctrl S, wait 250 ms (bounded in slices over quick writes: `ui-egui/it::slow_disk::a_saves_short_wait_is_bounded_over_many_quick_writes`): `ui-egui/it::slow_disk::an_undo_during_a_held_commit_undoes_that_edit`, `ui-egui/it::slow_disk::a_save_right_after_an_edit_holds_it`. An undo whose record waits is no warning: `ui-egui/it::undo::an_undo_is_recorded_after_the_disk_refused_it_once`.
- A lost thread is decided by the file, and one that cannot start leaves the write to the frame: `ui-egui/it::slow_disk::a_write_whose_thread_ends_is_decided_by_the_file`, `ui-egui/it::slow_disk::a_write_whose_thread_cannot_start_runs_on_the_frame`. A save's mark waits its turn: `ui-egui/it::slow_disk::a_file_written_while_the_journal_is_busy_is_saved`.
- Edits made together commit a frame apart; one message still holds what each said (`Editor::outcomes`): `ui-egui/it::map_scale::two_size_changes_settled_together_each_say_their_held_fill`.
- Tests: `Editor::pace_disk_lane` (on in the harness: each write is back by the next frame), `Editor::disk_lane_hooks`, `Editor::wait_for_disk`. Still on the frame: rotation, rollover, the restart after an error, a close's own folder work.

## Coast treatments on the canvas (invariant 30)

A town and a dungeon are on the canvas what one drawing of the whole is, byte for byte: `ui-egui/it::tiles::gpu_a_town_and_a_dungeon_are_on_the_canvas_what_the_whole_map_is`.

Coast treatments on the canvas (R5 CO1b B2 step 5a-ii; `src/canvas/coasts.rs`): each visible land's treatment is worked out on a `jobs::Worker` once per stored outline, an edited land's from its last (#513: `ui-egui/lib::canvas::coasts::tests::an_edited_coasts_treatment_is_worked_out_again_from_the_one_before`; one at a time, on screen first, under `COAST_STEPS`, cancelled when its land changes; remade when made otherwise), kept with the caches (at most half; the largest refused, retried when there is room: `ui-egui/it::coasts::gpu_under_a_tight_budget_the_treatment_keeps_to_half_the_allowance_and_leaves_the_tiles_their_room`; what an export's memory held up, after it: `ui-egui/it::export::a_coast_painted_beside_a_pdf_has_its_ripples_when_the_memory_is_back`, `ui-egui/lib::canvas::edges::tests::what_went_for_want_of_room_is_made_again_when_there_is_room`), given to every canvas list (`derive::GivenCoasts::only_given`): no frame waits. New tiles wait at most `COAST_WAIT_MS` for the lands on screen (the old picture kept), then draw without, said, redrawn once they arrive (none left, or `COAST_WAIT_MS` after the first; on-screen lands only: untested): `ui-egui/it::coasts::the_frame_does_not_wait_for_a_coast_treatment`, `ui-egui/it::coasts::arrivals_are_redrawn_once_the_wait_passes_or_the_last_arrives`, `ui-egui/it::coasts::the_land_on_screen_is_worked_out_first`. Edits, undo, redo end with its own: `ui-egui/it::coasts::gpu_edits_undo_and_redo_while_a_treatment_is_kept_or_worked_out_end_with_the_lands_own`. A river's cut keeps them (#649): `ui-egui/it::coasts::a_detailed_coasts_ripples_survive_a_river_an_edit_zoom_and_reopen`. At rest the GPU canvas is `render` of the whole list: `ui-egui/it::coasts::gpu_the_canvas_at_rest_equals_render_of_the_whole_list_ripples_included`. Where no live coast is made (invariant 31), a wet Land or Sea stroke covers or erases them with the land (`COVER_UNDER_THE_PEN`, while its layer is opaque with nothing between, else below): `ui-egui/it::coasts::gpu_a_wet_sea_stroke_across_the_coast_leaves_no_water_line_ink_inside_its_coverage`. One refused is drawn without, said once (status line, canvas name): `ui-egui/it::coasts::a_refused_coast_treatment_is_said_and_announced_once`; a coast-table brush says they are redrawn at pen-up where no live coast is made: `ui-egui/it::coasts::painting_land_says_the_ripples_are_redrawn_when_the_pen_lifts`. The engine's own stay off (`ENGINE_COAST_TREATMENTS`). Edges (#328, `src/canvas/edges.rs`, `ROUGH_CANVAS`) and their ripples, via `derive::build_host_list`, an edited land's from those before (`ui-egui/lib::canvas::edges::tests::an_edited_coasts_ripples_are_worked_out_again_from_those_before`), which are counted and first to go (`ui-egui/lib::canvas::edges::tests::earlier_ripples_are_counted_and_are_the_first_to_go`); new tiles wait `EDGE_WAIT_MS` (`ui-egui/it::edges::a_strokes_tiles_wait_for_its_rough_edge_but_not_for_long`, `ui-egui/it::edges::gpu_a_strokes_shore_turns_rough_once_after_pen_up`): `ui-egui/it::edges::a_settled_rough_land_equals_the_export_and_no_canvas_list_derives_an_edge`, `ui-egui/it::edges::an_edit_while_the_edge_is_worked_out_never_shows_the_old_edge`, `ui-egui/it::edges::an_edge_arriving_redraws_only_the_tiles_that_meet_it`, `ui-egui/it::edges::a_land_past_the_edge_budget_stays_flat_and_says_why`.

## The live coast under the pen (invariant 31)

The live coast under the pen (R5 CO1b B2 step 5b; `src/canvas/live.rs`): while a Land or Sea stroke is wet, one `jobs::Worker` at a time applies the dry body (`brush::body`) to the stored outline (`region::stack_apply`), updates its consequence set and draws the changed cells' coast groups; a newer batch cancels the running one: `ui-egui/it::live::gpu_ripples_form_around_a_wet_land_strokes_new_shore_before_pen_up`, `ui-egui/it::live::gpu_a_newer_batch_cancels_the_older_update_and_only_the_newest_is_drawn`, `ui-egui/it::live::gpu_under_steady_batches_an_update_still_lands_and_the_sealed_one_cancels_regardless`. Those cells are split, the sets drawn beneath the land's tiles (`gpu::TargetRun::with_beneath`): nothing stale shows under the wet stroke: `ui-egui/it::live::gpu_under_a_wet_sea_stroke_no_stale_coast_shows_mid_stroke_at_pen_up_or_in_the_fade`, `ui-egui/it::coasts::gpu_a_wet_sea_stroke_across_the_coast_leaves_no_water_line_ink_inside_its_coverage`. Each set fades in (`gpu::Fade`); the cells hand off to the dry tiles once the sealed set is drawn: `ui-egui/it::live::gpu_the_settled_run_equals_the_dry_tiles_at_hand_off`, `ui-egui/it::live::gpu_live_pen_up_frames_with_the_sealed_set_equal_the_dry_frame`. An undo before the hand-off, another map, Escape and a zoom end or redraw it: `ui-egui/it::live::gpu_an_undo_during_the_hand_off_ends_the_live_coast_and_draws_the_map_restored`, `ui-egui/it::live::gpu_another_map_during_the_hand_off_ends_the_live_coast`, `ui-egui/it::live::gpu_escape_withdrawing_a_wet_stroke_leaves_no_live_cells`, `ui-egui/it::live::gpu_a_zoom_mid_stroke_redraws_the_live_coast_without_stale_cells`; a stroke begun while the last one's treatment is worked out gets its own: `ui-egui/it::live::gpu_a_stroke_begun_while_the_last_ones_treatment_is_pending_gets_its_live_coast`. A set the atlas cannot hold simplifies the frame, said, never blank: `ui-egui/it::live::gpu_past_the_atlas_the_live_coast_simplifies_the_frame_and_says_so_never_blank`. A coast past `LIVE_MAX_VERTICES` or refused past `COAST_STEPS` gets none, and says ripples follow at pen-up, once: `ui-egui/it::live::gpu_past_the_guard_no_live_coast_is_made_it_is_said_and_the_frame_does_not_wait`. Its memory counts with the treatments; past it, an update is refused, said once: `ui-egui/it::live::gpu_past_the_memory_left_no_live_update_starts_and_it_is_said_once`.

## Small windows, and the way through the map

- The Symbols sheet starts with one line, Sizes, that says how large things are drawn beside a usual map of this size and opens to the two
  scales; in a sheet under 520 points the tags fold under Kinds, but for the one chosen. Both stay as they were left while the program runs:
  `ui-egui/it::symbols::a_small_windows_sheet_shows_two_rows_of_symbols_and_folds_sizes_and_kinds`. A plain shape of the development pack is
  offered beside the look's own drawings only on a map that uses it: `ui-egui/it::symbols::a_stand_in_drawing_is_offered_only_on_a_map_that_has_it`.
  The Paper sheet closes with its layer, one that serves several stays: `ui-egui/it::context_bar::the_paper_sheet_goes_with_its_layer_and_symbols_stay`.
  A sheet closed so is drawn once more without the keyboard (`Editor::sheet_left`), so a value typed and not yet entered is taken, as leaving
  its field takes it, and said before the layer: `ui-egui/it::paper::a_typed_percent_is_kept_when_another_layer_is_entered`,
  `ui-egui/it::reference::what_was_typed_for_the_picture_is_kept_when_another_layer_is_entered`. A slider still held is not sent.
- The tray: Symbols last before Measure, later rows under the first tool, the zoom controls on the first row's line:
  `ui-egui/it::context_bar::the_tray_keeps_its_places_from_layer_to_layer`. Every layer's tray is as high as the one that needs the most rows
  (`Editor::tray_rows`), so the canvas and the tabs stay put, but for text so large that the zoom controls have a row of their own:
  `ui-egui/it::context_bar::the_canvas_keeps_its_place_from_layer_to_layer`. A layer's tab says "empty" at every width, and Paper its sheet
  (in a narrow window to a screen reader alone, for the room): `ui-egui/it::context_bar::an_empty_layer_reads_alike_at_every_width_and_paper_names_its_sheet`.
- Object nodes (`src/canvas/nodes.rs`): the layer's objects all over the map, in one order; those called alike are numbered over the whole map
  and told where on the page they stand, so an object has one name whatever the view: `ui-egui/it::an_object_keeps_its_name_whatever_the_view`. A
  fill is one node with its count, which Enter opens to its symbols and Escape closes: `ui-egui/it::a_fill_is_one_item_that_opens_to_its_symbols`;
  they have a limit of their own beside the others': `ui-egui/it::a_fill_among_many_objects_opens_to_its_symbols`.
  Alike is what is announced alike: `ui-egui/it::a_symbol_named_by_hand_is_counted_with_those_that_read_the_same`. What is kept of the objects
  (`src/canvas/census.rs`) follows the map from edit to edit, reading what each changed:
  `ui-egui/lib::canvas::census::tests::an_edit_reads_only_what_it_changed_and_everything_is_numbered_as_if_read_afresh`;
  over a long random mix of edits, undos and redos too (`FMC_CENSUS_SEED` runs one seed):
  `ui-egui/lib::canvas::census::tests::a_long_mix_of_edits_undos_and_redos_leaves_it_as_read_afresh`. The room it has taken is what the caches
  count, and goes when most of a name's objects do: `ui-egui/lib::canvas::census::tests::what_is_held_is_counted_and_given_back`.
  What a frame that ends the map cuts away is neither numbered nor listed, whether or not the view's index knows it: each object is judged by
  itself (`tools`' `cut_away`) when it changes, and all again when the frame, the look or the sizes do:
  `ui-egui/it::what_the_frame_cuts_away_is_neither_numbered_nor_listed`. While it is selected it stays, "outside the frame".
  A name is where its letters are drawn (`tools`' `letters_of`), not at the point it is placed by: in the order, the place told, the view the
  keyboard and Search bring: `ui-egui/it::a_name_is_listed_and_brought_into_view_where_its_letters_are`. A few names a frame are worked out,
  so a map of many symbols and names is listed at once and its names take their places in the frames after. Letters alone say what the frame
  cuts; a pointer line that reaches in is picked and tells so: `ui-egui/it::a_pointer_line_leads_to_a_name_told_as_outside_the_frame`.
- What the canvas says of a name (`derive`'s `NamedLabel::for_a_person`) starts with what is wrong, in round numbers and without the number it
  goes by, once in the accessibility tree, and leads to it with Show it: `ui-egui/it::labels::a_notice_about_a_name_leads_to_it`,
  or says that the name is gone: `ui-egui/it::labels::a_notice_about_a_name_deleted_since_says_so`. A program is told
  the measures (`Explain::message`).

- The title bar scrolls sideways only where what is in it does not fit, whatever it says of saving and of automation, at every size of the text
  and of the screen's pixels: with the room there is no scroll area at all, so nothing drawn a hair wider than reckoned makes one move. The strip
  of layers stands still likewise: `ui-egui/it::agents::the_title_bar_does_not_scroll_with_room_to_spare`,
  `ui-egui/it::agents::the_layers_strip_does_not_scroll_with_room_to_spare`.

## Memory of the hit index's build and the Ground colour brush's rough edge (#344, #1002)

Both are worked out beside the frames and reserve what they may take on the open map's session before they start, with the map they read (`src/app/beside.rs`, `engine`'s `Session::reserve_for_host`); the worker holds that until it has ended, so one cancelled by an edit or by putting the tool away is counted as long as it runs, and one of a map closed since is counted with the caches. Two of a kind run at most, the next waits: `ui-egui/it::beside::a_build_of_the_hit_index_reserves_its_memory_until_its_worker_ends`, `ui-egui/it::beside::a_rough_edge_reserves_its_memory_until_its_worker_ends`. What the preview keeps of a finished edge is on the canvas's account (`Canvas::sweeps_bytes`) before its reservation ends: `ui-egui/it::beside::what_is_kept_of_a_rough_edge_is_counted_once_its_reservation_ends`. The index's build keeps to what it reserved (`derive`'s `Work::in_room`): what it keeps is counted as it is added, and what a river, road, realm, biome or room takes in the making is asked for just before it is made, so one that is hidden or far away asks for nothing (`tools/it::select::only_what_is_drawn_near_the_area_asks_for_room`, `tools/it::select::a_road_asks_for_no_room_for_a_river_that_is_not_shown`, `tools/it::select::a_biome_asks_for_its_room_beside_what_is_held`); without room it stops, and is begun again with more where there is more, else selecting pauses until the caches keep less or are left more: `ui-egui/it::beside::a_hit_index_keeps_to_its_reservation_as_the_map_grows`, `tools/it::select::an_index_built_in_a_room_never_holds_more`. What an object or a rough edge takes in the making is an estimate above measured peaks (`plumbing::ask_room`, `Rough::bytes`), not a bound the allocator holds it to. It must fit beside what is on screen; what the canvas keeps past that gives way. Without room selecting by pointer pauses and the brush draws its edge round, each said: `ui-egui/it::beside::without_memory_for_the_hit_index_selecting_pauses_and_says_so`, `ui-egui/it::beside::without_memory_for_its_rough_edge_a_stroke_says_so_and_is_painted`.

## Memory of the tiles' lists while they are made (#1013)

A display list of the tile lane is built in a room (`src/canvas/list_room.rs`, `derive`'s `Work::in_room`, the estimates of the hit index), as a long river or a rough biome takes far more in the making than is kept of it. A batch makes one list at a time, in what the last one needed or again in more, up to what the caches' allowance leaves beside what is on screen, and never in less than `LEAST` (8 MiB), so that a plain map is drawn. The batch's tiles are set aside first, and what a list takes counts with the caches (`Editor::cached_bytes`; below `LEAST` only what is left), a cancelled batch's, with the drawings in hand (#536), until it has ended: `ui-egui/lib::canvas::tiles::tests::a_list_being_made_is_counted_until_it_is_kept_or_its_batch_ends`, `ui-egui/lib::canvas::list_room::tests::a_list_is_made_in_more_room_until_there_is_no_more`. In the most there is, a list leaves out the objects that do not fit, said in the status bar by layer and kind: `ui-egui/it::tiles::an_object_too_large_to_make_in_the_budget_is_left_out_and_said`; one that does not fit even so is made a tile at a time, and a tile whose own does not fit is not drawn, said. Each is tried again once more is free than for its last try, by all it lacked then (`Room::again`): `ui-egui/lib::canvas::tiles::tests::what_does_not_fit_is_tried_again_only_and_always_when_there_is_more_room`, `ui-egui/lib::canvas::tiles::tests::what_was_left_out_is_drawn_once_any_memory_comes_back`. A tile without room never shows the map before a change: `ui-egui/lib::canvas::tiles::tests::a_tile_without_room_does_not_show_the_map_before_a_change`. The navigator's picture says so when it is not whole: `ui-egui/lib::canvas::tiles::tests::a_navigators_picture_that_leaves_something_out_is_said_not_to_be_whole`. A closed map's batch counts, its map too, until it has ended, and holds up the next map's only where a plain list does not fit beside it, said: `ui-egui/lib::canvas::tiles::tests::a_closed_maps_batch_holds_up_the_next_only_for_want_of_room`, `ui-egui/lib::canvas::tiles::tests::a_closed_maps_batch_is_counted_until_it_ends`.

What a list is to be made in is counted from its batch's start, and between two of its lists (`Room::expect`, `Batch::makes_lists`): else the hit index's build, started in that moment, has the same memory: `ui-egui/lib::canvas::list_room::tests::a_lists_room_is_set_aside_before_it_is_made_and_between_two`. A list that needs more takes it between two frames only, from what the last one left (`Room::pin`, `Room::leave`, #1053): `ui-egui/lib::canvas::list_room::tests::a_list_grows_only_into_what_the_last_frame_left`, `ui-egui/it::beside::a_list_of_tiles_does_not_grow_into_what_the_hit_index_was_given`.

Not counted: the aged sheet of paper while it is made (about 17 MiB, once a paper), the flat picture under rolled paper, and what the renderer takes (plan §2.8's render scratch).

## A stray pixel in one map of many

Every run of one of the editor's integration tests makes maps of its own. What it makes them of is told when it fails (`its maps again: FMC_TEST_SEED=…`), and with that variable set it makes the same maps again (`MachineSeed` in `tests/it/main.rs`, given to the editor as `Host::nonce`). So the first question about a pixel that is wrong now and then, whether it follows the map or the moment, is answered by running that seed a few times, alone and under load.

- #1003 (`ui-egui/it::live::gpu_live_pen_up_frames_with_the_sealed_set_equal_the_dry_frame`) followed the map: 2 seeds of 40 failed, each every time, alone and under load. The pixel was in the picture's top row, where a wet outline that crosses just above the picture is not known, so the test, which leaves out the pixels an outline crosses and those beside them, did not leave it out; whether it was then 2 or 3 off followed the paper's colour. The outline is known one pixel past the picture now (`FrameCheck::crossed`), and a pixel planted at the border is seen.
- `ui-egui/it::gpu_a_foot_melting_into_the_ground_is_on_the_canvas_what_an_export_draws` failed on about one map in fifteen, in two ways, neither of
  them the mountains'. *1,472 pixels:* one square's drawing had lost the ripples of its straight coast, the count of the memory its cut needs
  giving up (`geom`'s `budget::Open`; `region/it::treatment::a_straight_coast_keeps_its_ripples_in_every_square_with_its_memory_counted`). *One
  pixel, 3 levels off,* where the paper's fold meets its worn edge: a picture drawn at once is not on the tiles' columns, and `render` sums along a
  row from the left, so each of the many layers that share an edge there rounds apart by one
  (`render/it::raster::layers_that_share_an_edge_add_up_their_rounding`). The tiles are held to the whole map's one list drawn on their own pixels
  (`canvas::draw_part`), to the byte, and to the picture drawn at once: within two levels on the land, where few layers lie on each other; in
  the sea and on the paper at most five pixels may be further off, by no more than a level for each layer the list (`canvas::list_of`) has an
  edge of there. One pixel off by a level more, planted in each of the three, is told. Seeds 1 to 200 pass.
- Drawing is not the cause there (#1003): a finished map's tiles, drawn five times over in each of some hundred runs, and what the canvas showed of them, were the same bytes.

## The frame that ends the map, and names' outlines, as reviewed

- What a name or a title has not of its own it has from its text style, in one word: "As the style", "From the style", "Back to the style's"; where the map
  gives that style another outline than its look, "As the style on this map (Thin)", and "Back to the look's outline" takes that away. What rivers and
  roads have not of their own is the look's. In every row of choices one is marked, also in the tree: a value no choice gives is one of its own, "Own (8 %)",
  and names that differ "Mixed", with "Outline: mixed" in the heading; a choice goes for all of them:
  `ui-egui/it::labels::the_letters_of_several_names_are_made_bold_in_one_step`. "Use this width and colour for every name in the style …" says which of the two is
  given, and the other stays: `ui-egui/it::labels::a_style_is_given_only_what_is_a_names_own`. What goes for a whole layer (its size multiplier) comes last in
  Properties, after the selection.
- An outline's colour, and those of a title's letters, their outline and its panel, are rows of one kind (`src/panels/own_colour.rs`): a swatch that opens
  the picker below it, the value as text, whose it is in words, on screen too, and the way back; kept by Enter or Done, put back by Escape:
  `ui-egui/it::finish::a_title_box_is_added_changed_and_removed`, `ui-egui/it::labels::the_letters_of_several_names_are_made_bold_in_one_step`.
  The Name tool's settings in Properties have the next name's too: `ui-egui/it::labels::the_label_tool_adds_a_typed_name_in_one_undo_step_and_escape_adds_nothing`.
- Properties has the width of a river's banks and the size of a road's bridges, each one choice of a few (`src/panels/line_more.rs`; one river's bridge by
  command only, then "Own (not all alike)"; the banks beside the river's width): `ui-egui/it::line_width::a_rivers_banks_and_a_roads_bridges_are_chosen_in_properties`; and "Symbols beside roads" for a
  fill that keeps off roads (`src/panels/mix.rs`): `ui-egui/it::fill::a_mixes_numbers_decide_how_often_each_symbol_is_picked`.
- "Outside the frame" is one choice of two at every width, each with what is seen; names the frame cuts are told without ids, with what to
  do (`panels::finish::told`): `ui-egui/it::finish::what_is_seen_outside_the_frame_is_one_choice_and_cut_names_are_told`.
- The tag of what is selected never covers it, and keeps off other names while a place is free (`canvas::overlay`'s `tag_place`):
  `ui-egui/lib::canvas::overlay::tests::a_tag_keeps_off_other_names_and_never_covers_its_own`. The transform box has the room the names'
  outlines need at the size the change makes: `ui-egui/it::transform::a_names_box_has_room_for_the_outline_its_new_size_has`. A title, a scale bar and a key have a box so, too:
  `ui-egui/it::finish::what_is_read_is_marked_by_a_box_round_it`.
- A field that is typed in has a ring in the text's colour (`theme::ring_field`): egui's edge is the colour of selected text, white on a light field.

## By hand

- **Eraser** (`src/canvas/erase.rs`): in the tray of each layer symbols go in, and on `X`, which goes back to the tool before:
  `ui-egui/it::by_hand::x_takes_the_eraser_and_goes_back_to_the_tool_before`. It marks what will go while the pen is down, one undo step
  (`object.erase`): `ui-egui/it::by_hand::the_eraser_rubs_out_what_it_passes_over`; its own layer alone, no road, by keyboard:
  `ui-egui/it::by_hand::the_eraser_works_by_keyboard_in_its_own_layer_alone`.
- **Clicks**: a key for the selection waits for a click still being answered: `ui-egui/it::by_hand::a_key_waits_for_the_click_before_it`. A
  click takes the symbol drawn there, then the one behind:
  `ui-egui/it::by_hand::a_click_takes_the_symbol_drawn_there_and_then_the_one_behind`. The index before is kept, and counted, until the next
  is made of it: `ui-egui/it::an_edit_while_a_box_is_checked_keeps_what_it_holds_counted_until_it_exits`.
- **Menu** (`src/canvas/menu.rs`): a right-click or the context-menu key acts on what is there with any tool in hand, the likeliest first,
  and opens nothing where there is nothing to offer: `ui-egui/it::by_hand::a_right_click_acts_on_what_is_under_the_pointer`,
  `ui-egui/it::by_hand::the_menu_begins_with_what_is_most_often_done_with_such_a_thing`,
  `ui-egui/it::by_hand::a_right_click_with_nothing_to_offer_opens_nothing`. By keyboard it is of the object that has it, by Shift F10 too
  but with a brush in hand: `ui-egui/it::by_hand::the_menu_opens_by_keyboard_on_an_object`. It opens beside a small thing and takes its tag
  away: `ui-egui/it::by_hand::the_menu_leaves_what_it_is_about_in_sight`. It stays on the canvas, off the status line that explains its keys,
  and nothing under the pointer is marked meanwhile: `ui-egui/it::by_hand::the_menu_stays_on_the_canvas_and_nothing_is_marked_under_it`.
- **Panels** do not fade what is in sight where they scroll, which looks switched off:
  `ui-egui/it::finish::a_choice_at_a_panels_edge_has_its_full_colour`.
- **What is under the pointer** has two lines round it, a ring where it is small:
  `ui-egui/lib::canvas::overlay::tests::a_small_thing_under_the_pointer_has_a_ring_round_it`; the status line names it whole, and a narrow one
  says what the eraser takes: `ui-egui/it::by_hand::a_narrow_status_line_says_what_goes_and_what_is_under_the_pointer`. The eraser's crosses
  look the same in every theme and are thinned out where they would run together:
  `ui-egui/lib::theme::tests::crosses_on_the_map_are_alike_in_every_theme_and_seen_on_any_ground`.
- **The start screen in a small window**: its steps are cut in a row of choices by Start's footer, and the picture is under Your maps:
  `ui-egui/it::start::in_a_small_window_the_steps_plainly_go_on_and_the_picture_is_in_sight`.
- **What is shown is what is acted on** (`src/app/shown.rs`): what is decided at one moment and done at a later one carries the objects it
  was shown for, as they were, or the map it was asked on, and does nothing, said, where that no longer holds. The eraser takes what it
  marked: `ui-egui/it::by_hand::the_eraser_takes_only_what_it_marked`; a key that waits is for what its click takes:
  `ui-egui/it::by_hand::a_key_after_a_click_that_is_refused_does_nothing`, and both are called off by an undo or another program:
  `ui-egui/it::by_hand::a_click_that_waits_is_called_off_by_an_undo_and_by_another_program`; the menu acts on what it names, and the map's
  keys stop at it: `ui-egui/it::by_hand::the_menu_acts_on_what_it_names_and_closes_when_that_changes`. Its layer, its groups and its fill count: hidden
  or locked with one of them it is no longer as shown:
  `ui-egui/it::by_hand::what_is_hidden_or_locked_with_its_layer_or_group_is_no_longer_as_shown`.
- **First sizes**: a new World map's symbols and names fit it, and the start screen's picture shows a mountain, a village and a name at them
  (`src/app/size_samples.rs`): `ui-egui/it::by_hand::first_sizes_fit_a_new_map_and_leave_an_older_one_alone`.
- **Kinds** of mountains, hills and trees and classes of road have small pictures from the pack in use (`src/panels/kind_pictures.rs`), of
  drawings that tell them apart: `ui-egui/lib::panels::kind_pictures::tests::the_small_pictures_of_mountains_tell_their_kinds_apart`.
  The eraser knows every kind a brush sprays: `ui-egui/lib::canvas::erase::tests::each_kind_a_brush_sprays_is_of_the_kind_the_eraser_takes_from_it`. A
  colour stays with the tool it was chosen for: `ui-egui/it::by_hand::a_brushs_colour_stays_with_the_brush`; lakes and land are two kinds:
  `ui-egui/it::by_hand::all_like_a_lake_are_the_lakes_and_not_the_land`.
- **What is seen is what is taken** (`tools`' `Picked::first_unlocked_in`): the active layer's object is preferred (D159: a town under a
  realm's wash) unless another layer's drawing covers it where the pointer is, which the owner allowed as an exception (D343); a name counts between its letters too. So the title box is taken,
  not the tree under it, and a drag moves it at once; a right-click on a frame's line has a menu that leads to its settings:
  `ui-egui/it::by_hand::what_is_seen_is_taken_whatever_layer_is_active`. Selected land or water of the active layer is still dragged by any part
  of it: `ui-egui/it::by_hand::selected_land_is_dragged_by_what_stands_on_it`.
- **The map stands still** (`Canvas::stand_still`) when a side panel or a row of a bar comes or goes; only another size of the window keeps the
  middle of the view. One rule for every tool (`Editor::leave_sheet_tool`): the panel a person opened stays when a tool is taken; one that is the
  old tool's own goes with it (Generate, Decorate, Reference picture, and Symbols where Fill or Scatter opened it):
  `ui-egui/it::by_hand::the_map_stands_still_and_a_panel_stays_whatever_tool_is_taken`. The navigator does not cover what an open panel leaves
  of a map that is otherwise in view whole: it is on empty ground beside it, or away until the panel closes:
  `ui-egui/it::by_hand::the_overview_covers_no_map_beside_an_open_panel`.
- **Layers and Properties are one side panel** (`Editor::side_buttons`, `Editor::side_header`): their two buttons stand at the right end of the
  context bar's first row, over the place where the panel opens. They are laid out apart from what the bar holds, which wraps beside them and
  changes with every tool; the title bar was no place for them, since automation and the save state change its width and a small window scrolls it:
  `ui-egui/it::by_hand::the_side_panels_buttons_stand_still_whatever_tool_is_in_hand`. The switch at the panel's top goes from one to the other
  with the panel open, the map still and the selection kept: `ui-egui/it::by_hand::the_side_panels_switch_keeps_the_panel_the_map_and_the_selection`.
  Any other sheet (History, Export, Symbols, a tool's) takes the panel's place with its own title, no switch, and neither button pressed.
- **A tool that draws sets the selection aside** (`Editor::sets_selection_aside`): it stays selected, but nothing of it is marked on the map,
  Properties and its button on the bar are the tool's, and Delete, Duplicate and Group first bring Select and the marks back, said. What is chosen with the
  tool in hand, from a menu or Layers, is shown until the tool draws. Delete stays the row's of Layers, or the
  point's, that has the keyboard (`ui-egui/it::by_hand::delete_goes_for_the_row_that_has_the_keyboard`); a door alone is shown first too
  (`ui-egui/it::battle::a_door_selected_before_a_tool_is_shown_before_it_is_deleted`): `ui-egui/it::by_hand::an_old_selection_is_not_marked_while_a_tool_draws`.
- **The Name tool** keeps the style and the outline chosen for the next name while it is put away:
  `ui-egui/it::by_hand::the_label_tool_keeps_its_style`.
- **The brushes' list** (`src/canvas/picker.rs`) has a row for each brush of the tray with its kinds and their pictures beside it, the eraser apart,
  on the canvas; Left and Right go round them, Up and Down from row to row and to the size. Nothing is marked under it. Where the canvas is
  narrow the pictures go first, then the kinds stand under their brush: `ui-egui/it::by_hand::the_brushes_stand_in_rows_with_their_kinds_beside_them`.
- **Words** (`src/i18n.rs`, `known`): a style, a kind of symbol or a colour that a message names by its id has its own name in the window:
  `ui-egui/lib::i18n::tests::a_message_names_no_id_of_a_pack`. The start screen's line follows the paper too:
  `ui-egui/it::start::the_line_under_the_choices_follows_the_paper`.

## The land tab's Eraser

The Sea brush (`Brush::Sea`; agents' `brush.stroke` keeps its names) is the Eraser of the land layer (D336, D337): in the tray after the brushes, on `X`, with
the shore, its roughness and a size of its own: `ui-egui/it::sea::the_eraser_of_the_land_tab_takes_land_away`. Which Eraser a layer has is `Brush::eraser_of`, and its bar
shows what that one needs. It rubs out the ground's colours instead where that is chosen, or when it is taken from the Ground colour brush, with that brush's Erase:
`ui-egui/it::sea::the_eraser_rubs_out_ground_colour_and_leaves_the_land`. There it is no wider than the
Ground colour brush can be, and says so: `ui-egui/it::sea::the_eraser_on_ground_colour_is_as_wide_as_it_says`. Taken with another layer's Eraser in hand it is set up as its
own, and `X` goes back to the tool before both: `ui-egui/it::sea::an_eraser_taken_in_another_layer_is_that_layers`. Search finds it by sea, lake, water, bay and the name it had:
`ui-egui/it::sea::search_finds_the_eraser_by_what_it_makes`.

### Over several pieces of land

It takes away from every piece of land it crosses that is shown and not locked (`StrokeTarget::Through`), generated or filled, one undo step, of the layer worked in alone where Land has several (`Within`); what is
locked or hidden is said: `ui-egui/it::sea::the_sea_brush_takes_away_from_every_piece_of_land_it_crosses`. While the pen is down the cut is seen in that
layer (`tiles::LandLayer`): `ui-egui/it::sea::gpu_the_sea_brush_is_wet_over_every_land_layer_as_it_dries`.
Locked pieces stay in sight under the pen, drawn below the stroke as well (`tiles::kept_apart`; of many,
`ui-egui/lib::canvas::tiles::tests::of_many_pieces_those_apart_are_found_without_comparing_each_pair`): `ui-egui/it::sea::gpu_locked_land_stays_in_sight_under_the_wet_sea_brush`;
where such a piece lies near another, its ripples under the pen come back when it lifts. The Land brush goes on into the newest land that is shown and not locked (`brush::land_target`); with none
no stroke begins, and that is said: `ui-egui/it::sea::hidden_land_is_not_painted_on`.

## The box round every selection

Land, lakes, lines, areas and walls have the transform box too, alone or with symbols and names, by its handles, the keys and, in Properties, by number
(`src/panels/whole.rs`: the size of all and a turn, both none again once done): one `object.transform` about the box's middle, previewed by the drawn outlines carried with it:
`ui-egui/it::transform::land_is_resized_and_turned_by_its_box_with_what_stands_on_it`. Lines keep their widths unless **Line widths too** is ticked, which is kept while the
program runs. What is locked, hidden or of a kind that cannot be carried is left out and told: `ui-egui/it::transform::what_has_no_place_in_the_box_stays_and_is_told`,
`ui-egui/it::transform::a_name_turns_with_a_road_beside_it_and_a_locked_one_says_why_not`. A symbol's box and its mark go round what it draws, not round its square, and
the box stands off a small thing so that no handle lies over it: `ui-egui/it::transform::the_box_of_a_small_thing_leaves_it_free_to_be_dragged`. Rivers and roads are previewed as wide as
they will be: `ui-egui/it::transform::a_roads_preview_is_as_wide_as_the_road_will_be`; what goes with a selection though hidden is told, and what of it is locked keeps it:
`ui-egui/it::transform::a_hidden_house_set_by_hand_goes_with_its_street_as_is_told`.
An edit has the index built again; the rows in Properties stay meanwhile, so the next click finds its row, and a size or turn entered then is done once the box is back:
`ui-egui/it::transform::the_whole_selections_rows_stay_while_an_edit_is_taken_in`,
`ui-egui/it::line_width::a_rivers_banks_and_a_roads_bridges_are_chosen_in_properties`.

## Rooms by a rectangle, and Snap to grid

Room draws from corner to corner (D334; `src/canvas/rectangle.rs`), and Area on a Battle map too: a drag, its size in cells beside the pointer, square with Shift,
`ui-egui/it::battle::a_room_is_dragged_from_corner_to_corner`; two clicks, or Space at two corners with the size said between them, do the same:
`ui-egui/it::battle::a_rectangle_is_drawn_by_keyboard`. Escape drops a drag and keeps the tool: `ui-egui/it::battle::escape_drops_a_rectangle_and_keeps_the_tool`.
Corners, beside Rectangle on the bar, goes corner by corner as before; each of the two tools keeps its own choice.

Snap to grid (D339; `Editor::snap_switch`) is one switch at the end of the tabs, on `Shift G` and in View, with what it goes by beside it, no longer on each tool's bar:
a step chosen turns it on. It holds for rooms, areas, walls, a door's place along its wall, and props placed, dragged and nudged; names go free. Off, that stands in the status
line, and Ctrl (Cmd on a Mac) turns it round for as long as it is held: `ui-egui/it::battle::snap_to_grid_is_one_switch_for_rooms_and_props`. It is a state of the window, not
of the map: an agent gives places, and each command that puts something down has a `snap` of its own or takes the nearest sixteenth.

## Rooms are things of their own

On a Battle map a click with Select takes a room, not all rooms and walls at once (D334; `src/canvas/rooms.rs`, `tools::interact::select::PlanPart`), and a click on a wall
of the room taken takes that wall; Escape goes back. Shift adds, a box takes the rooms wholly inside it, Select all takes them all:
`ui-egui/it::battle_rooms::a_click_takes_a_room_and_then_a_wall_of_it`. A room taken is dragged or moved by Alt and the arrows, on the grid, with what stands in it. As it goes it is
seen whole at its new place, floor, doors, number and rugs, over a faint trace of where it was (`src/canvas/lift.rs`: two pictures drawn once as the drag begins, kept until the tiles
have the room there), and where it cannot go so too, with the reason as a warning: `ui-egui/it::battle_rooms::a_room_is_dragged_with_what_stands_in_it`. Each room taken has its own outline, a wall alone the strongest one, and a room
that does not fill the box its handles are on that box as a thin line. Marks over a map are light-edged in the dark theme too (`Tokens::over_map`). A drag from one not taken draws a box, as from an
area; what the pointer is over says to click first. Handles on the box round it move the walls on their side: `ui-egui/it::battle_rooms::a_handle_moves_the_walls_on_its_side`.
Each room is a node: `ui-egui/it::battle_rooms::rooms_are_reached_copied_and_deleted_by_keyboard`, which also copies and pastes one: the copy is the room as it was when copied, for any Battle
map with cells of the same size: `ui-egui/it::battle_rooms::a_room_and_what_was_chosen_with_it_are_pasted_into_another_map`. A menu open on a room closes when the room changes under it: `ui-egui/it::battle_rooms::a_rooms_menu_closes_when_the_room_changes`.

Its Properties (`src/panels/rooms.rs`) has its width and height in cells, which is how it is resized by keyboard, its floor, its walls, whether what stands in it goes along (kept
while the program runs: `ui-egui/it::battle_rooms::what_stands_in_a_room_stays_where_it_is_told_to`), Join, Cut and Split; so has the menu:
`ui-egui/it::battle_rooms::a_rooms_properties_and_menu_change_it`. Those tools, Restyle and Delete are no longer in the tray; Search finds them.

On a Battle map (`app::tab_of`) doors and windows are worked on from Walls, though their layer has its own row in All layers, and the grid is a switch beside Snap to grid
(`layer.set_visible`): `ui-egui/it::battle_rooms::the_grid_is_a_switch`. The tabs and All layers count by one function (`panels::layers::on_layer`): rooms on Floors and Walls, there with
the walls that stand alone, and doors and windows on Openings; the words, for help and screen readers, say on Walls how many doors there are as well. Rooms are rows there, their doors under them, and a prop goes to Props from every tab:
`ui-egui/it::battle_rooms::the_tabs_and_all_layers_count_the_same_rooms_and_doors`.

## The graphics device lost (#323)

egui-wgpu draws with one device and cannot take another, so the program that runs the window opens a new one with the same `Editor` and the same `egui::Context` (the desktop app's `apps/fantasymapcraft/src/again.rs`); `src/lost.rs` is the editor's part:

- `hold_frames`: a frame that ends after the device was lost is handed on empty, as egui-wgpu panics on one. The editor's frames go on until the window has closed, so what is typed or drawn meanwhile is kept.
- `Editor::graphics_gone`, with `hold_frames` for no device: the device, the canvas's atlas, wet strokes and tiles are let go before the next device is asked for, so that there are never two: `fantasymapcraft/fantasymapcraft::again::tests::gpu_the_lost_device_is_gone_when_the_next_window_is_asked_for`.
- `Editor::graphics_changed`: every texture is let go too, egui's icons and letters with them, and all is made again as it is needed. A picture that a new place in the program keeps as a texture has to be let go there as well; the test below names what was forgotten.
- `let_go`: the buttons and keys held are released before the new window's first frame, so a stroke ends where the pen was and is kept. The rest of that drag paints nothing.
- One line says it, and says when the map is drawn without the graphics card from then on: `ui-egui/it::lost::gpu_the_map_drawn_without_the_card_from_now_on_is_said`.
- `Editor::leave_without_window`: no window can be opened any more. The map is closed as a quit that cannot write its file is: the file untouched, every edit in the recovery folder.
- `NoWindow`: what becomes of the map should none come (`Editor::if_no_window_comes`), what is said of it as the program ends, and at the next start (`Editor::last_ended_without_window`): `ui-egui/it::lost::the_next_start_says_why_the_last_session_ended`.
- On a device that is lost, or reported an error nobody captured, the canvas takes the CPU path until then (`CpuWhy::Failed`).

Guards: `ui-egui/it::lost::gpu_a_device_lost_under_the_pen_or_while_typing_loses_nothing`, `ui-egui/it::lost::no_picture_of_the_window_before_is_held_and_each_is_made_again`, `ui-egui/it::lost::every_edit_acknowledged_before_a_panic_in_the_drawing_comes_back_with_recover`, `ui-egui/it::lost::without_a_window_the_file_stays_as_it_was_and_the_edits_wait_for_the_next_start`.

**A window larger than the device's textures** is drawn smaller than it is by egui-wgpu (`surface_fit`) and enlarged. The GPU canvas is laid pixel for pixel, so it would lie beside its frame and the pointer; the map is drawn on the CPU path there, and that is said (`CpuWhy::WindowTooLarge`). Guard: `ui-egui/it::gpu_a_map_in_a_window_too_large_for_the_device_lies_where_its_frame_does`.

In a browser nothing of this is done: a page whose device is lost has to be loaded again.

## What cutting everything to the paper costs (#166)

Measured with `--scenarios sheet` of `examples/canvas_budgets.rs` (`release-checked`) on the reference World and City map, on paper with a smooth edge (4 points), a rough one
and a rough and burnt one (some 2,860 points), at 100 % and 35 %, with and without `clip_to_paper`; Battle maps have no paper. **A frame** costs the same cut or
not, on either canvas: 0.6 to 1.5 ms in the middle, whole, for a view that moves as under a wet stroke, the pairs apart by no more than the noise (other programs ran beside it), for the cut is in
the tiles' pictures. **A tile** (256 pixels, made on a worker) costs at most 2 ms more over the paper's edge, and none for its points: smooth and burnt are alike. In the middle of the map, where the cut takes nothing away, it costs 12 to 15 ms more
on World and 4 to 5 ms on City, as each core layer is then composed apart: about an eighth of a World tile with its list at 100 % and less further out. Leaving the cut out of a tile that lies wholly on the sheet is not done, though it would
save some two fifths of what drawing such a tile takes at 100 %: it changes the picture. A cut layer is composed apart in 8 bits a channel and then laid down, and without that its translucent parts round otherwise:
tried at 100 %, each of the nine tiles inside came out different on both maps, by up to 13 of 255 in some 30 % of the bytes on World and by up to 7 in some 44 % on City, so it could
show a seam beside the tiles at the edge. Keeping the layer and leaving out its outline alone also differs, by 1, and saves nothing.

## The symbol and edit workloads

`examples/canvas_budgets.rs` has a `--scenarios symbols` workload: 1,000 and 10,000 hand-placed World symbols, idle frames and pans with two paused frames each, reported separately. It measures the existing canvas, without changing census or focus behaviour. Its `--scenarios edits --fixtures` workload reads the exact R5 fixture maps and measures wood deletion/undo/redo, road moves and real pointer drags of 1/100 symbols through release, with frame parts and byte-exact undo checks.

## Translations

`platform` builds in each `i18n/<locale>.json` there is ([translating.md](../../docs/translating.md)), and what has no translation is English: `ui-egui/lib::i18n::tests::every_offered_catalog_is_valid_and_missing_words_stay_english`, `ui-egui/lib::i18n::tests::plural_rows_follow_ukrainian_and_chinese_categories`. The marked test language is a third longer than English; with it at 200 % the bars, sheets and menus keep every control in reach: `ui-egui/it::large_text::longer_translated_controls_stay_in_reach_at_twice_the_text_size`. A text a name is set into gets no direction marks, as files are named by some: `ui-egui/lib::i18n::tests::a_name_set_into_a_text_gets_no_marks_that_nobody_sees`. Letters: [translation-fonts.md](../../docs/translation-fonts.md). The keyboard's control is scrolled to only where it is cut off, so a press on one in sight keeps its place: `ui-egui/it::fill::a_mixes_numbers_decide_how_often_each_symbol_is_picked`.
