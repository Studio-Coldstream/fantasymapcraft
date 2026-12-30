# fantasymapcraft-engine: status history

The companion of [the agent card](README.md): earlier Status entries moved here verbatim so the card stays under its byte cap. `cargo xtask cards` checks every test and path named here as it checks the card's.

## Earlier status

- R5 CO1a: `examples/p1b_budgets.rs` also runs on generated land (`--land generated`: `testkit::land`'s large World, tile 0 the fixed footprint), with `--strokes window|torture` (§5's strokes or the 1,000-stroke torture subset), parts `flat` (§5's counters at 15k/60k/250k) and `h14` (stored vertices after `--h14-at` strokes); its idle wait ends early only on the scheduler's evidence that the work waits for room (`Session::waits_for_room`, new: jobs a call left waiting because their reservation did not fit; or a paused tail), else it fails as a stall; a flat comparison with strokes left out is reported partial, without a verdict. Timings are recorded by the program, never asserted.
- R4 K1: `rekey` re-keys `format`'s `ObjectStyle` and writes `Key::Object` for it; a `Look` patch writes the whole map (no narrower key yet). Undo and redo restore the map's look whole through `format::diff`'s `Look` patch. `look.apply` sets a look and `object.restyle` a style (crate `tools`, since); `map.describe` gives `look` only when all six groups name one look, and `look_groups` (each group, `overridden`). `engine/it::durability::payloads::a_partial_look_and_a_restyle_survive_undo_redo_saving_and_recovery`.
- Fix #419: `EntryEdited::peak_bytes` includes charged final sharing; large deep edits avoid whole-coast span/point copies. `engine/memory::a_large_deep_edit_finishes_within_its_reservation` keeps the hard allocator cap through the command return on 4,003/8,003 vertices with four/eight spans per edge, requiring correct results or honest refusals. Admission keeps main's `SHARE_PER_VERTEX` reservation; region drops its index and then skips final sharing if necessary, retaining the valid fold. `engine/memory::sharing_charges_follow_allocations_for_islands` and `engine/memory::sharing_charges_follow_allocations_for_a_coast` check deep edits under the command's reservation and measured sharing allocation ≤ charge ≤ five times allocation. Node-address holdings charge unshared checkpoint/result nodes separately; redraw uses conservative region comparison, and semantic identity follows content.

D181 #451: query `Tx::history()` borrows retained committed history for view ordering; edits/jobs have none. No stored state or history semantics change.

D181 #450: size patches declare core-layer writes; map queries report layer/group multipliers. Registry transactions retain one undo and durable replay (`tools/it::layer_scale::layer_size_and_fill_results_replay_from_the_journal`).

D181 (#425): `map.new` stores the extent-calibrated scale (a World map ×28 for its symbols and an anchor of 16 for its names, since by-hand-3; ×40 for both before) and reports caps; `map.describe` reports effective scale and legacy status. Settings and fill results use atomic history/journal patches. Guard: `tools/it::map_scale::scale_change_replays_from_the_journal`. D217 (#660): `map.new` also takes `map_scale` (default 1) and `symbol_scale` (default the extent's calibration), validated 0.25–64 and 0.25–256; outcome and `map.describe` report both and their product as `content_scale`. Guard: `tools/it::map_scale::new_map_scales_reach_the_map_at_defaults_and_when_chosen`. #872: `drawn_look` (`from` map/host): `tools/it::look::map_describe_names_the_look_that_draws_the_map`.

D179 (#428), fixture only: the route re-keying fixture explicitly leaves curve absent, retaining coverage of legacy content. Engine behavior is unchanged; curve edits use existing whole-object history and journal patches.

D179 (#427): the durability payload fixture explicitly starts its fill visible; no engine behavior changes. Fill visibility uses existing whole-object patches and history.

- Fix #418: whole-ring replay fallbacks stay inside their reservation across low caps on a staircase with four owner spans per edge: `engine/memory::a_whole_ring_step_stays_within_its_reservation`; a long diagonal source exercises bucket coverage under a hard allocator cap: `engine/memory::diagonal_resolver_buckets_stay_within_the_reservation`.
#415: impossible bundle admissions preserve history; fitting admissions free history beside mandatory stroke memory. First encodings use measured ownership with a tested JSON margin; with a recovery folder, late older save marks keep the newer size estimate.

#417: PNG preset ceiling and too-narrow refusals carry static English keys with preset, dpi and numeric arguments; guarded by `engine/it::export::a_preset_past_the_pixel_ceiling_is_refused_before_drawing` and `engine/it::export::a_narrow_crop_fits_inside_its_preset_or_is_refused`.
#401: parameter refusals carry static translation keys with literal arguments; `invalid!` keeps rules literal. Covered by `engine/it::invoke::name_parameter_refusals_keep_translatable_keys_and_literal_codes` and `engine/it::invoke::invalid_parameter_refusals_keep_translatable_keys_and_literal_fields`.

Bundle encoding buffers participate in session memory admission (#393); decode/replay remain bounded by format and journal caps. Reservations estimate peaks, not hard growth bounds.

Build hashes match styles: `engine/lib::fonts::tests::build_face_identities_match_the_label_styles`.

- #359: checkpoints and saves with a recovery folder use `DurableOptions::limits`; a save without one uses the format defaults (both 128 MiB by default).
  `engine/it::durability::outline::a_map_past_the_old_entry_limit_attaches_saves_and_recovers`
  covers detached/attached saves, reopen and crash recovery after a forced checkpoint
  rotation (watermark advances), past the old 32 MiB entry limit.
- Fix #347: a direct hard-allocator test covers outline copies over triangle fans, holes, small polygon counts and many chunks. Both index-input and whole-step copy estimates use brush-model's shared bound.
- R5 CO2a a4: `examples/p1b_budgets.rs` takes `--brush ID` (the strokes' brush at version 1; another than `land-rough` loads the `shores` pack too: each tip's land worker p95, CO2 plan §2.5) and `--parts tips` (the look job on `testkit::land`'s large World untipped and tipped, `testkit::land::Tipping`: the measurement behind `tools::land::MAX_TIPPED_VERTICES`). Timings are recorded by the program, never asserted.

- #408: World and City names scale their ems with the default new-map extent (7/256 of its width): currently 56 map units, with 0.1-em halos written cleanly as 5.6. This changes the development pack hash again without a version bump: old exact-hash paper references refuse as not loaded, and old unfinished dev-brush recovery strokes remain kept but refuse as changed brushes, as in J7b. Existing labels using the preset redraw larger.
- Dev pack: papers, 3 brushes and World/City `names.default` (one theme per mode, D166 J7b: World's halo in the look's `paper`, since a World look's `ground` is its land and World Parchment's showed as a land patch on the sea; City's in `ground`, City having no paper role; `tools/it::label::a_parchment_label_on_the_sea_exports_with_a_halo_that_is_not_the_land_colour`; the change also changed the dev pack's content hash, unversioned as J7a's did, so `paper.set` on a map that recorded the old hash refuses the pack as not loaded (`find_pack` in `src/tools/paper.rs` resolves the exact hash), and an unfinished dev-brush stroke in an older recovery folder is kept but refused as a changed brush (`mismatch` in `src/session/durable/strokes.rs`); nothing panics): Source Serif 4 and Noto Sans Hebrew/Arabic/Devanagari Regular (unmodified OFL). EH1a: hosts supply parsed faces via `Session::with_fonts`, shared by staging/jobs. Empty faces: NoFonts for labels. `src/fonts.rs`: content-addressed refs. `engine/it::fonts::host_faces_draw_labels_and_no_faces_report_only_labels` checks preview pixels and empty input without build options; `tools/it::label::a_label_changes_preview_and_export_pixels_inside_its_ink_box` checks PNGs and history.
- #485: a land look beside its previous look at the level of detail drawn, whose water line the call does not derive, is reserved by `hold::look_local` (`src/session/schedule/hold.rs`) when that is less than the whole reservation (`max(estimate + slack, 2 × previous)`): the samples its edge's derivation reads (`region::EdgeCache::local_reads`, estimated over the box of the changed entries' bodies as the derivation plans its stretches: rings the change rewrote, rings near it read whole, stretches of the others; a quarter more and `READS_SLACK`), `SAMPLE_BYTES` each, `RING_ENTRY` a ring (measured on archipelagos of 256 to 4096 islands), and what the new look holds that the old one does not (counted exactly, its count's table three times). The job derives its edge with `region::derive_local_in` within those samples, or makes nothing (`Fate::Unmade`, `WorkTrace::not_local`, not stale): the object goes into `State::whole_next` and its next look, whatever its revision, is admitted whole and derived with `region::derive_whole_in`, without the local attempt. `WorkTrace::local_looks` counts the jobs. A look whose water line the call derives takes the whole room: the water line is derived through the whole outline, and no reservation bounds its working memory yet (#508; 60k comb: about 167 MB against 148 MB reserved; 15k comb: about 40 MB against 38 MB). So with a water line in the look, #485 changes nothing. Limits: a ring the change touches is new by address and counted whole (a comb's one ring, a continent's coast); the estimate can fall short, and the look is then derived whole one call later. Guards: `engine/it::schedule::a_look_whose_change_fits_beside_its_stale_one_is_derived_incrementally` and `engine/it::schedule::edits_that_land_before_a_whole_retry_do_not_leave_the_look_stale` (fail before), `engine/memory::an_incremental_look_peaks_within_the_room_reserved_for_it` (large coast, small edit, many rings; a water line takes the whole room).

## #365: a clearing stopped after `HEAD` is incomplete, not kept

`Closed::recovery_kept: bool` said the folder holds the map and offers it again, including when `remove_map` had already removed `HEAD` and only a later sync, list or remove failed: files remained, but the offer needs `HEAD`, so nothing was offered. `Closed::recovery: Recovery` now tells the cases apart in one status (`Cleared`, `Kept`, `Incomplete`): `remove_map` stops at its first failure and reports `Kept` only when `HEAD` itself could not be removed (a failure restarting the writer or writing the kept ledger likewise never reaches it), `Incomplete` once `HEAD` is gone and a later step failed, and the notice says "could not be fully cleared" for the second. Callers that close with no file (`close(None)`: the editor's quit and candidate paths, MCP shutdown, the CLI's recovered-map run) never clear while a map is present, so their kept promise was and stays true; the saved close's hosts (the editor's discard message, the CLI's written/kept reports) now branch on the status. Left-behind checkpoint and segment files are not given a new cleaner: the next attach of the same map retires unnamed journal files after publishing its new `HEAD`, and until then the folder stays unlisted (no `HEAD`). Guard: `engine/it::durability::a_discarded_candidate_tells_a_kept_folder_from_one_cleared_in_part` (a crash and a failing sync swept over every step; kept exactly while `HEAD` is there, and after a reboot a kept folder recovers and a cleared one does not). With the classification undone (every post-`HEAD` failure reporting `Kept`) it fails at the list step: "a kept folder is offered again" over a folder holding no `HEAD`. No roadmap item changed.

## #609: a refused water line leaves the edge

**Cause**, measured on `testkit::land`'s large World by calling the two derivations on their own (release-checked): the rough edge is made every time, and `region::water_line` refuses the line, with a cap that depends on the coast.

| coast, style | edge | water line |
|---|---|---|
| 60,000, untipped | 63,696 points | made |
| 60,000, Rocky | 192,143 points | refused: `geom`'s crossings (`TooComplex`, 4,194,304) |
| 250,000, untipped | 250,081 points | refused: `geom`'s points (`TooManyVertices`, 4,194,304: it sweeps a disc polygon along every point) |
| 250,000, Rocky | 753,761 points | refused: the line's own land points (`WaterBudget::max_vertices`, 262,144) |

`DerivedJob::region` passed that refusal on, so the whole look became `Drawing::Refused`. At 60,000 points Rocky it is the same fault with another cap; finals are published there all the same because a whole run still fits the room, so none needs the look's edge.

**Now** the look is the land's edge with no water set: `Drawing::Region` with `water: None`, `ObjectLook::water_left_out` (`WaterLeftOut`: a `Message`, and the line refused) and `LookState::WithoutWaterLine`, while a style without a line, or a line only held back by the overload ladder, says nothing there. No limit is raised and the line is not made simpler (#506). What reads such a look:
- the next stroke's worker and final are handed its edge (`look_edge_of`), and the warm request ends (`warm_satisfied`);
- the line is tried again when the look is next derived, on another edge or in another line style (a change of the session's look alone derives nothing again, as for whole looks); on the same edge in the same style it keeps the refusal, and is reserved no room for a treatment (`keeps_water_set`); with nothing changed there is no job (`need_look`);
- held back by the ladder, a changed edge says only that it is `simplified`, not why the edge before had no line, and the line is tried on it once the ladder is down;
- its coast treatment, drawn beside the line, is left out too and says so (`COAST_BESIDE_A_REFUSED_LINE`, whatever left it out before).

A refused edge still refuses the look, and `look_state` still says `Ready` for that. The look now holds its edge where a refused one held only its object, charged as any look.

**What is drawn** does not change: no host draws a look. The canvas and the exports draw `derive`'s list, which works the line out itself, leaves it out when refused, keeps the land's fill, and says "its water line could not be drawn" with the reason in its notices.

Tests: `engine/it::schedule::a_refused_water_line_leaves_the_land_its_edge_and_is_tried_again_when_the_edge_changes`, `engine/it::schedule::a_refused_water_line_held_back_by_the_ladder_is_tried_once_it_is_back`, `engine/it::schedule::a_refused_water_line_takes_its_coast_treatment_with_it_and_is_not_tried_on_the_same_edge`, `engine/it::schedule::a_refused_edge_still_refuses_the_whole_look`, `engine/lib::session::schedule::pick::pins_tests::a_final_is_made_from_the_edge_of_a_look_whose_water_line_is_refused`.

## #647: an undo says when its record is not saved

An undo that withdraws a sealed stroke answers `"saved": false` with `UNDO_NOT_SAVED` while the tombstone it owes is refused by the disk; a named retry repeats that answer, and `save_state` tells the later truth. `engine/it::durability::strokes::an_undo_says_not_saved_when_the_disk_refuses_its_tombstone`, `engine/it::durability::strokes::an_undo_of_a_restored_stroke_says_not_saved_when_the_disk_refuses_its_tombstone`.

## #650: a job that needs more room

A job prepared to run off the session's thread (`Registry::prepare_job`) starts with at most `DEFERRED_JOB_ALLOWANCE` to draw with, however much of the budget is free, and what a PDF needs is known only once its display list is built. So the editor refused every PDF past that allowance, on a map just opened as after a long session, while the CLI, which runs the job inline with all that is free, wrote it. Now:

- The refusal is `ToolError::OverBudget` with the bytes the writer needs, before a destination is opened, and `PreparedJob::run` borrows the job, which can run again over the map it pinned; exclusively, as its reservation pays for one run at a time.
- `Session::widen_job` gives it those bytes in place of its allowance. The budget stays the limit: the job's old reservation goes first, so nothing is counted twice, then the host's caches give way (the host trims them to `Session::cache_allowance` before it runs the job), then the scheduler's looks, which are made again. History, the GPU's surfaces and what is pinned stay. What still does not fit is refused, and the job dropped with its reservation: `engine/it::export::a_job_that_needs_more_than_its_allowance_gets_it_from_the_budget_and_no_more`, `engine/it::export::a_job_takes_the_room_of_looks_that_can_be_made_again`. A job's admission takes the looks' room the same way. Only the session whose ledger counts the job's pin may widen it, or the map it pins would be left out of the budget: `engine/it::export::a_job_gets_more_memory_only_from_the_session_that_prepared_it`.
- Render's estimate of the writer is closer, and an upper bound for the cases measured: `engine/memory::pdf::the_pdf_writer_keeps_within_its_estimate_whatever_it_writes`. `engine/memory::instances_patterns_pdf` holds 10,000 stored scatter instances (patterned roles in the writer only until FL1).
- A cancel while the display list is built is `ToolError::Cancelled`, as one during the drawing was.

## #497: the history ledger

#497: `History` keeps an incremental `HistoryLedger` (`src/memory.rs`, `src/history.rs`) using lazy DAG reference counts over immutable `Map` `Arc` nodes (`0 -> 1` retains and descends; `>= 1` skips; `1 -> 0` releases and descends; `clear` empties; `undo`/`redo` is O(1)). `Session::measure` (`src/session/budget.rs`) walks only foreground maps (`committed`, pending, pinned) and scheduler shared allocations, subtracting foreground overlap from `HistoryLedger` and computing per-step drop bytes on `drop_first_beyond`; `memory::measure` remains for empty-history queries and test checks. `MemoryLimits::max_visits` now bounds the foreground and scheduler walk only (a long History no longer makes a measurement incomplete); the ledger's own table is not counted in `Accounts`. Guards: `engine/lib::session::budget::tests::incremental_ledger_equals_full_walk_across_random_history_lifecycles`, `engine/lib::session::budget::tests::incremental_measurement_does_not_walk_history`.

## R5 CO2a a3: shore tips

R5 CO2a a3: shore tips on fills and settled runs (`brush-model`'s `Tips`) travel unchanged: entries are immutable handles, so copy and re-keying (`with_id`), deep edits, settles, undo, redo and the journal carry the table as stored; a tipped land survives undo, redo, saving and crash recovery: `engine/it::durability::payloads::a_tipped_entry_survives_undo_redo_saving_and_recovery`; so do a deep edit of a table, a tipped settle and a replace of a settled run's table, with their undo and redo, tables and segment counts and all: `engine/it::durability::payloads::tip_tables_survive_a_deep_edit_a_settle_and_a_replace_with_their_undo_redo_and_recovery`. A tip whose edge is refused is said in `ObjectLook::brushes_refused`, the land still drawn: `engine/it::looks::a_tip_whose_edge_is_refused_is_said_and_the_land_still_drawn`. The scheduler's looks and tails draw each run by its tip (`EdgeStyles`), count a table in held bytes, report a tip's refused brush as a stroke's (`ObjectLook::brushes_refused`), and compare runs when finding changed areas; the coast query names the style at the segment it found. No command sets tips yet; new fills are untipped.

## R5 CO2a a2: the shores pack

R5 CO2a a2: the built-in `shores` pack 1 (`looks::shores_pack`, beside the development pack), frozen per version as it is: the land tips `land-beach`, `land-ragged` and `land-rocky` (Beach, Ragged and Rocky shores), `land-rough`'s hand and body with only the rough edge term changed (Rocky's is `land-rough`'s; the values and why: `src/looks.rs`). One gesture stores the same outline whatever its tip: `engine/it::looks::every_tip_stores_the_outline_land_rough_stores`. Each tip parses to `land-rough` but for its edge (Rocky's not even that), and its term is the one `region/it::character::a_rocky_tip_is_rougher_than_a_beach_tip_on_the_same_body` measures: `engine/it::looks::every_tip_is_land_rough_but_for_its_edge`. Cost guard (CO2 plan §7): a Beach or Ragged stroke's rough edge takes at most 1.25 times `land-rough`'s samples, Rocky's the same: `engine/it::looks::a_beach_or_ragged_tip_costs_at_most_a_quarter_more_than_land_rough`. The editor shows no tip yet (Shore choice: a5).

## A land look's water line on several threads (R8 B1)

A derived look's water line is worked out on up to twelve threads (`LINE_THREADS`, `src/session/schedule/derived.rs`) where the set has no coast treatment (the editor's looks: the canvas makes those); with one, whose room is one thread's, on the lane's own. The line and its refusal are the same on any number: `region/it::consequence::a_long_coasts_water_line_does_not_hang_on_how_many_threads_make_it`.

## Land over the page (D272)

`land.fill_polygon` without `rings` paints land over the whole page and a 32nd of its longer side past it:
`engine/it::invoke::land_over_the_page_reaches_past_every_edge`.

#992: `paper.set` and `paper.list` take a pack in the version the map lists while it is loaded, else the newest; the values are copied into
the map, so nothing it holds changes: `engine/it::looks::a_paper_is_set_on_a_map_from_an_earlier_version_of_its_pack`.

## map.save

`map.save` (`src/tools/save.rs`) is the window's Save for the CLI and agents; a host gives what it writes with by `Session::with_saving` (`Saving`: the app's name, a clock, the folders whose locks say which maps are open), and it is refused without. It replaces a file only when that is as this session last wrote it or `replace` says so: `engine/it::save::a_map_is_saved_and_only_a_map_file_is_written_over_and_only_when_asked`.

**The destination** (`src/destination.rs`) is one for it and the window's Save and Save as. `claim` looks at what is there: only a map file this build reads may be replaced, and only while nobody else has its map open. It takes that map's lock unless the caller holds that very one (`Session::holds`); that the file is a copy of the caller's own map is no reason: `engine/it::save::a_copy_of_the_same_map_is_not_written_over_while_another_session_has_it_open`. `Session::save_over` and `SaveSnapshot::write_over` then replace what `claim` found and nothing else (`base::io::write_durable_over`), so a file that comes there while the map is encoded stays; one that cannot be put back is told as in doubt, with the name it is kept by (`ToolError::FileInDoubt`, an answer's `status` `in_doubt`), not as a refusal; on Windows and on file systems that cannot swap two files one moment is left, between a last look and the rename (`platform`'s card). Nothing is made at a new name before the finished file, so a kill leaves the old file, none or the new one: `engine/it::save::kill_test_a_map_saved_by_command_is_there_whole_or_not_at_all`, `engine/it::save::a_save_the_disk_fails_leaves_the_old_file_or_none`.

Not through it: `Session::save_to` and `close` with a file replace what is there; no host does so with a file of a person's.

**Changed elsewhere** (#1001). A caller's own file is written over only as it last read or wrote it (`May::Unchanged` for the window, `May::Known` for `map.save`, whose way on is `replace`): `engine/it::save::a_file_of_this_sessions_changed_elsewhere_is_written_over_only_when_asked`. `Session::close_over` closes a map over what its caller found, for the CLI's edits of a `--map` file, `new --force` and `recover --out`: `engine/it::save::kill_test_a_close_over_a_file_changed_meanwhile_loses_neither`, `cli/it::a_map_file_changed_while_it_is_edited_keeps_what_was_put_there`.

### Later and older files

**A later program's file** (D303) is refused wherever it is read, and `claim` leaves it as it is (`Unclaimed::Newer`), whatever is agreed to: `engine/it::save::a_later_programs_map_is_not_opened_and_never_written_over`. An export goes over no map file, of any version, nor over what cannot be read (`destination::no_map`), and then only over what was there when it was asked for (`ReplaceTarget::write_durable_over_with`), so a map that comes while it is drawn stays, for every format: `engine/it::save::an_export_goes_over_no_map_file`, `engine/it::save::a_map_that_comes_while_an_export_is_drawn_stays`.

**An older program's file** (D304). `claim` is given the format of what is to be written (`Raise`), reads that of what is there and, where writing would raise it, gives `Unclaimed::Older` with the content's hash; the caller asks, and claims again with that hash agreed to, so a file changed meanwhile is asked about anew. It is told from the file and not from the session, so it holds for a map recovered after a crash, one opened from another file and one saved over another's. `map.save` says it by `replace_older`, and its refusal names both ways on: `engine/it::save::an_older_programs_file_is_replaced_only_when_that_is_said`, `engine/it::save::an_older_file_is_whole_whatever_the_disk_does_while_it_is_replaced`. `destination::replaceable` is the same look for a caller that replaces whatever is there (`new --force`, `recover --force`).

**A query that draws** (`Effects::DRAWS`) is measured for first, as a job is, and its lists kept within what is free (`Tx::drawing_budget`): `tools/it::object::bounds_past_the_sessions_memory_are_unknown_not_none`.

### A stroke through all land

`StrokeTarget::Through` (`brush.stroke`'s `through`, D329): a stroke that takes away from the land it names and from every other painted region of that core layer that it
crosses, as from each alone, in one transaction and one undo step; one it leaves as it was is not written. What is locked or hidden and meets the stroke's body, if
only its rim, stays, counted in `stays` and said; hidden land cannot be the land named: `engine/it::txn::a_stroke_through_land_takes_away_from_all_it_crosses`. It reads the whole map, so a rebase chooses again; its recovery envelope names it
(`RecoveryTarget::Through`): `engine/it::durability::strokes::a_restored_stroke_through_land_takes_away_from_the_same_land`. Weak: its wet tail and the prefix checkpoints
are the named land's alone, so the others' coast ripples come at pen-up and their first deep edit replays from the base.
`StrokeTarget::Within` (`within_layer`) is the same of the user layer the land named lies in alone; other layers' land is neither taken nor counted. Its envelope says so
(`RecoveryTarget::Within`, a target of its own after the three there were, which are written as before); the map file has nothing of it. Both tests cover it. An older program could not read such an envelope, would go on, and its next checkpoint would
leave out what that stroke needs of the new ids of others; so a record of a kind it does not know (`NEEDS`) goes before the stroke's seal in the same write, and a
checkpoint that takes such a stroke on is of version 3: both make it refuse the folder in words and change nothing. Without such a stroke the folder is written as before:
`engine/it::durability::strokes::a_folder_older_programs_must_not_go_on_from_says_so`.

### Packs that change while a map is open

**`Session::set_packs`** (`src/session/packs.rs`, D328) gives a session another set of packs. Which packs a program has is no part of the map: its content, history,
journal and file stay, and undo never brings a pack back: `tools/it::packs_live::a_maps_drawings_go_and_come_with_their_pack_and_the_map_stays`.
- **Between edits alone**: refused as "not now" (`ToolError::EditsPending`) while anything is pending, so a stroke has one set from pen-down to its record:
  `tools/it::packs_live::packs_do_not_change_from_pen_down_to_the_commit`. The host keeps the wish and asks again.
- **Two numbers**: `committed_view` is what is drawn and is renewed, so whatever goes by the view is drawn again; `committed_revision` is what the last commit made
  and stays, so a host knows by it what a file holds: `ui-egui/it::saving::packs_that_come_and_go_leave_a_saved_map_saved`.
- **What was derived** goes by the packs it was derived with (`BrushInputs`, `StyleInputs`, deep edits' keys) and is made again. A look evicted for want of room is due again: `engine/it::schedule::evicted_looks_are_due_again_with_other_packs`, where `look_state` tells one made with the packs before as stale. Work lost under other packs is not counted against it: `engine/it::schedule::lanes::looks_lost_under_other_packs_do_not_give_up_the_look_now_due`. Preview tokens are forgotten, and the
  dependents' binding holds the packs once something adapts, so a preview shown with others is refused:
  `tools/it::packs_live::a_preview_is_not_kept_with_other_packs_than_it_was_shown_with`.
- **A job** ends with the packs it began with: `tools/it::packs_live::an_export_ends_with_the_packs_it_began_with`.
- **Memory**: `Accounts::packs` counts the packs loaded and those loaded before while a job or the host holds them, never evicted; a set that does not fit is refused:
  `tools/it::packs_live::packs_past_the_sessions_memory_are_refused`.
- Weak: a gesture that becomes a command only when it ends (a spray, the eraser, a drag) is not pending meanwhile: the host waits for it. `Session::set_not_offered` names the packs whose looks, papers and symbols lists leave out (`NotOffered`: ours by id, others each by itself); nothing is drawn otherwise. `Session::loaded` and `Tx::loaded` (`Loaded`) choose the pack that something new comes from.

### What a step is called

History has a command's title for its step, or what the command said it did (`Tx::call_it`), such as "Paint land" and "Erase land" for `brush.stroke`. Not stored: the journal has patches.

A step names the things it was about (`Step.named`, at most 1,024, else none): those the command was given that the edit changed, or else those it says it made, so a duplicate is
about its copies: `ui-egui/it::undo::a_duplicate_is_about_its_copies_and_a_great_edit_about_all_of_it`. What an edit changed besides them, a wood that made way, is in `touched`
alone. History is told from it: `ui-egui/it::undo::history_names_what_was_changed_and_shows_it`. `History::version` is another number after each change of the steps: what is made of
them is made again only then.

### A group's layers stay together (#175)

Every edit's result is refused where a layer lies between those of a group it is not in (`grouped`, `src/session/staging.rs`; asked again when it is applied on
another base). `layer.add` puts a new layer on top of its group's own, `layer.move` moves a group with all that is in it and refuses a place that would tear one.
A recovery that ends with a group torn, by a draft's journal, puts it together and writes a new checkpoint before anything else is written, or is refused and
leaves the folder: `engine/it::durability::a_journal_that_left_a_groups_layers_apart_is_recovered_with_them_together`. Where that may change the picture
`Session::regrouped` tells it, of a file too; the window says it on opening, the CLI among a command's notices.

## Kept

`Session::close_keeping` (`src/session/durable/in_file.rs`) closes a map all of which is saved, but leaves it in its recovery folder with a note of the file (`InFile`: where it is and the hash of what was in it), for a host that cannot see the file
at that moment. The note (`Session::left_note`, `LeftNote`) holds for that `HEAD` and that end of the journal alone, so it never speaks for work the file does not have. The folder is cleared, its ledger of requests kept as by any clean close, only
for that very content: by `Session::clear_left` once the host sees the file again, or by `Session::attach` of a session opened from it. `Session::decline_left` notes that the map was offered and left. All of it:
`engine/it::durability::a_map_kept_because_its_file_was_out_of_sight_goes_once_the_file_is_seen_again`.

## Memory and stored looks

- Pending holdings cached until mutation; O(1) without a tail. Table deduplicated, shrunk, capacity charged. `engine/lib::session::schedule::evict::tests::a_waiting_edits_cached_table_is_charged_by_the_ledger`, `engine/lib::session::schedule::evict::tests::cached_holdings_equal_the_walk_across_random_pending_lifecycles`, `engine/lib::session::schedule::evict::tests::waiting_calls_reuse_the_mandatory_walk`, `engine/lib::session::schedule::evict::tests::a_waiting_edit_is_admitted_on_the_first_call_after_release`
- P1b-M1c: holdings counted once (`engine/it::schedule::the_frames_of_a_land_stroke_count_nothing_the_scheduler_holds`); tail room by what it touches, estimated (`engine/memory::under_the_default_limits_the_land_tail_runs_and_its_room_does_not_grow_with_the_coast`); commit in kept index (`engine/it::schedule::a_land_strokes_stored_result_is_applied_in_the_index_its_tail_kept`).
- Memory: `tests/memory/m0.rs` (model). Passing: `engine/memory::the_model_accounts_for_every_category_the_walk_reports`, `engine/memory::edits_and_deletions_of_labels_and_realms_are_explained_by_the_model`; E12 since P1b-M1a (shared entries, runs: `engine/it::settle::a_version_shares_every_unchanged_entry_and_run_with_the_one_before`): `engine/memory::retained_history_per_stroke_follows_the_cells_it_touched`, `engine/memory::a_thousand_strokes_undo_to_the_start_within_the_history_cap` (its steps' models computed at the end, on every core: `Run::model_later`, #494). Rivers: hash encoding 2.
- #473: a look whose room fits only once its stale look (the input of an incremental derivation, which its own eviction spared) is gone gives that look up and is derived afresh (`reserve_afresh` in `src/session/schedule/pick.rs`); only when the fresh room fits beside what cannot be evicted and the reservations admitted, and inside the `work` call that publishes the fresh look: `look_of` always has a look between calls.
- #484: when mandatory memory plus twice the previous look alone exceeds the room, `pick` (`src/session/schedule/pick.rs`) tries a fresh derivation's need (`hold::look(o, None)`) via `reserve_afresh` before evicting, and evicts only when neither fits. Guard: `engine/it::schedule::a_look_whose_incremental_need_exceeds_the_room_tries_afresh_before_evicting`.
- #485: a land look beside its previous look, reserved by `hold::look_local` ([above](#earlier-status)).
- R5 CO1b B2 step 3: opt-in, `Session::with_coast_treatments` (off: as before; step 5 turns it on in ui-egui as it draws them). A look whose style has a `coast` table (D187) gets its treatment in its water set, metered, spines dropped, only when the water line is derived (#505). Room and bounds: `hold::treatment` (`src/session/schedule/hold.rs`): kept steps and a `geom` byte cap; not a grow's outline, nor the water line (#508). Left out: `ObjectLook::coast_left_out` (a `Message`, read by no host before step 5). Per stroke, release: +59 ms (2k-vertex island); 60k comb with room +39 s, past the default room after its first try.

### What an agent is told of a field

`half_extent_mu` is half the longer side, which stands upright with `upright`: `engine/it::invoke::upright_extent_matches_the_description_of_the_longer_side`. Every field of every
command has a description: `tools/it::every_tool_field_has_a_description_including_previews_and_updates`.

A value that fits no form is refused with the forms there are, and one that names a form with what is wrong in it: `engine/it::schema::a_refusal_says_what_would_do`.
