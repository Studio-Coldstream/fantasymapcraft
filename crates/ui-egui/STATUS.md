# fantasymapcraft-ui-egui: status and regression guards

Point-tool drags (#658): spatial clicks, bounded samples, clean refusal recovery, Space release.

Paper sheet (D239, D240), a step a release or click: Wear `ui-egui/it::paper::a_wear_slider_sends_one_step`, `ui-egui/it::paper::a_fold_count_and_a_stains_percent_are_sent_as_the_paper_takes_them`; Whole map beside the rolls or running into them (D330) `ui-egui/it::roll::beside_a_whole_map_the_roll_stands_past_the_page_and_hides_nothing`; Marks `ui-egui/it::paper::the_marks_row_hides_and_places_the_papers_marks`; Roll `ui-egui/it::paper::the_roll_rows_roll_an_edge_shape_the_roll_and_lay_it_flat`.
Look sheet (R4 K3, `look.apply`): `ui-egui/it::look::a_look_is_chosen_by_keyboard_and_taken_back_by_undo`, on a map from an earlier version of its pack too: `ui-egui/it::look::a_map_from_an_earlier_pack_version_changes_look`. Symbols in the map's look: `ui-egui/lib::panels::library::tests::the_sheet_shows_the_drawings_of_the_look_the_map_is_in`.

## Status, issue by issue

#660 (D217): Map scale and Symbol scale sit at the head of Symbols, under [Sizes](STATUS-frame.md#small-windows-and-the-way-through-the-map), and on the start screen's Sizes step. While changed, tiles and navigator draw a `draft::Candidate` on the tile lane (newest only, old tiles kept till ready; fills keep places; picking, outlines, nodes use the stored map). Release commits one `map.set_scale`; Escape, Undo, focus loss, open/close or an outside edit drops it; out of range or bad text is refused. Symbol scale is told as a share of a new map's: `ui-egui/it::map_scale::a_new_map_of_every_kind_has_its_scales_at_a_hundred_percent`, `ui-egui/it::map_scale::what_an_older_maps_symbol_scale_says_stays_as_the_map_scale_changes`. With nothing selected, Properties points to Symbols. Guards: `ui-egui/it::map_scale::map_scale_keyboard_changes_the_drawing_and_undoes_once`, `ui-egui/it::map_scale::map_scale_announces_fills_held_by_a_locked_layer`, `ui-egui/it::map_scale::a_scale_drag_redraws_the_symbol_without_the_old_one_and_escape_puts_the_picture_back`, `ui-egui/it::map_scale::a_name_changes_while_map_scale_is_dragged_and_not_while_symbol_scale_is`, `ui-egui/it::map_scale::a_typed_scale_out_of_range_is_refused_and_the_old_number_stays`, `ui-egui/it::map_scale::the_start_screen_refuses_a_typed_scale_out_of_range`.

D272: Properties' Letters makes one name or every selected one bold or heavy, or its outline none, thin, wide or the look's, in one step (`label.restyle`), and gives that outline to the whole text style (`look.outline`, D292): `ui-egui/it::labels::the_letters_of_several_names_are_made_bold_in_one_step`. The Name tool has the outline of the next name on its bar, before the hint and on the second row of a narrow window, and in its settings in Properties: `ui-egui/it::labels::the_label_tool_adds_a_typed_name_in_one_undo_step_and_escape_adds_nothing`. A name selected or hovered is marked by a box clear of its letters and their outline: `ui-egui/it::transform::a_selected_name_is_marked_by_its_box_not_over_its_letters`.

D291: the frame sheet's "Outside the frame: Paper only, The map goes on", and the canvas cuts a stroke being painted where the map ends: `ui-egui/it::finish::a_frame_is_chosen_moved_in_and_taken_away` (the choice), `ui-egui/it::gpu_a_wet_stroke_past_a_frame_that_ends_the_map_is_hidden_there`. What the frame cuts away whole has no object node and is not selected from Search, which says it lies outside the frame; Layers lists it, to be taken back or deleted: `ui-egui/it::search::what_the_frame_cuts_away_is_not_selected_by_search_or_keyboard`.

D272: how wide roads and rivers are (`src/panels/line_width.rs`): a number in percent of the usual on the Road and River tools' bar, kept for the next ones, `ui-egui/it::line_width::a_road_and_a_river_are_drawn_as_wide_as_the_bar_says`, and a slider in Properties for the one selected, one step a drag, with "One width all along" for a river: `ui-egui/it::line_width::a_selected_road_and_river_change_width_in_one_step`. A width being dragged is one of the drafts of `src/app/draft.rs`: `ui-egui/it::line_width::a_width_being_dragged_is_put_back_by_undo_and_escape_and_never_goes_to_another_road`.

D272: Properties' Colours is for roads and rivers too, their roles named by what they paint (`src/panels/colours.rs`; no preview while held): `ui-egui/it::colours::a_road_is_recoloured_in_properties_alone_and_with_a_symbol`.

#651, #676: a held size or colour shows before sending (`src/app/draft.rs`). While one symbol is changed, the canvas leaves it out of its tile lists (its tiles redrawn at start and drop, each tile once kept; navigator, exports, picking, previews omit nothing). Each symbol has its own overlay, once its change is over drawn only over tiles lacking it (failed ones too), until the picture shown has it, then gone at once (`ui-egui/it::map_scale::a_changed_symbol_stays_over_tiles_that_failed_until_they_have_it`, `ui-egui/it::map_scale::a_second_symbols_change_leaves_the_first_on_screen`, `ui-egui/it::map_scale::a_changed_symbol_across_two_tiles_is_drawn_over_the_one_that_lacks_it_alone`); gone with its object, layer or map; at its layers' opacity: `ui-egui/it::map_scale::a_symbol_being_resized_is_drawn_at_its_layers_opacity`; stacking: #676. A Select move of ≤7 symbols and names draws each so, moved (#783, #782): `ui-egui/it::map_scale::a_dragged_symbol_stays_where_it_is_let_go`, `ui-egui/it::labels::a_dragged_name_is_never_left_behind`. Several symbols' or names' sizes: outlined (#659). A colour is given to several symbols in one step, shown on each while ≤7 (#786): `ui-egui/it::colours::several_symbols_are_recoloured_together_in_one_step`, of two layers too `ui-egui/it::colours::symbols_of_two_layers_are_recoloured_together`, `ui-egui/it::colours::many_symbols_are_recoloured_once_kept_and_a_name_among_them_is_said`. One command on release; Escape/Undo/outside edit/lock/delete drop it, said: `ui-egui/it::map_scale::a_dragged_size_shows_on_the_map_before_it_is_kept_and_escape_puts_it_back`, `ui-egui/it::map_scale::ctrl_s_saves_the_size_still_being_typed`, `ui-egui/it::map_scale::a_size_is_dropped_and_said_when_its_symbol_is_changed_meanwhile`, `ui-egui/it::colours::a_colour_is_dropped_and_said_when_its_symbol_is_changed_meanwhile`, `ui-egui/it::colours::a_colour_still_being_typed_is_taken_back_by_undo_and_kept_by_ctrl_s`, `ui-egui/it::colours::a_picked_colour_shows_on_the_map_at_once_is_kept_on_closing_and_put_back_by_escape`, `ui-egui/it::colours::the_picker_stays_open_while_its_numbers_are_typed_and_closes_by_enter_or_a_press_outside`, `ui-egui/it::map_scale::while_a_symbol_is_held_smaller_the_map_leaves_the_old_one_out`, `ui-egui/it::map_scale::gpu_while_a_symbol_is_held_smaller_the_map_leaves_the_old_one_out`, `ui-egui/it::map_scale::changing_a_symbol_redraws_only_its_tiles_once_at_start_and_end`, `ui-egui/it::map_scale::the_symbol_stays_on_screen_at_every_frame_after_letting_go_and_escape`.

R5 EX3: Finish's "Scale bar and frame" (`src/panels/finish.rs`) sets map width, edits scale bar and frame, one command each; typed text stays with its map; only typed fields send (`ui-egui/it::finish::what_is_typed_is_kept_and_only_it_is_sent`, `ui-egui/it::finish::what_is_typed_goes_with_its_map`, `ui-egui/it::finish::a_scale_bar_is_added_changed_and_removed_once_the_map_says_what_it_measures`, `ui-egui/it::finish::a_frame_is_chosen_moved_in_and_taken_away`). A frame's corners (D290, D332; `src/panels/corners.rs`) are chosen under its style from one row of pictures: None, the leaves by one, each stepped corner that goes with the frame's lines by its own, named as in Symbols; what the map names and no pack has is marked as such: `ui-egui/lib::panels::corners::tests::one_row_offers_each_corner_ornament_once_and_marks_the_maps`, `ui-egui/it::finish::a_frames_corners_are_chosen_and_taken_away`.

N-W-22: Finish's "Title box" (`src/panels/title.rs`) adds the map's title on a panel, then changes its words, size, border and text style or takes it away; its fields follow the map as the sheet above's do: `ui-egui/it::finish::a_title_box_is_added_changed_and_removed`.

N-W-16: a World map's Finish has "Travel grid" (`src/panels/travel_grid.rs`): none, squares or hexes, a cell's size in the map's unit, how dark its lines are, how far it is moved (or started at the frame) and whether its cells are numbered: `ui-egui/it::finish::a_travel_grid_is_laid_sized_numbered_and_taken_away`.

#789: Start's Shape, drawn unstretched: `ui-egui/it::start::a_shape_chosen_by_keyboard_is_the_pictures_and_the_maps`; Upright stands it on its shorter side (D272): `ui-egui/it::start::an_upright_page_is_the_pictures_and_the_maps`.

#704: text on a selected control has the accent's own colour: `ui-egui/it::context_bar::text_on_a_selected_control_has_the_colour_made_for_it`.

#652: the side panel's edge (a splitter; drag, arrows, Home, End) widens it, up to half the window, until the editor closes: `ui-egui/it::sheet_width::the_sheet_is_made_wider_by_its_edge_and_by_arrow_keys_and_stays_inside_its_limits`, `ui-egui/it::sheet_width::at_its_least_width_no_sheet_cuts_its_controls`.

#490, #454: every edit said at admission uses `Editor::say_edit` (a stroke's seal warning `warn_edit`), so its commit's notices follow it, not replace it. `Editor::outcomes` says all one settlement brings in one message (a warning if any part is): a notice about the session that several commits bring ("not saved to disk", by its key) once, last; equal notices about objects or edits each. An edit that changed nothing is said by its commit's notices alone, or keeps its admission text if none. Not covered: a message said later that frame still replaces a commit's. Guards: `ui-egui/it::map_scale::layer_size_announces_the_change_and_a_locked_fill_held`, `ui-egui/it::layers::layer_moves_and_deletes_kept_in_memory_are_said_before_the_not_saved_notice`, `ui-egui/it::labels::an_added_label_is_said_before_the_warning_its_commit_brings`, `ui-egui/it::labels::a_rename_is_said_with_its_commits_notice_and_one_that_changes_nothing_by_the_notice_alone`, `ui-egui/it::map_scale::two_size_changes_settled_together_each_say_their_held_fill`.

D179 #428: Properties' Curve radios run route.edit; point previews curve through stored handles (tests/it/points.rs).

D179 (#429): a selection drag previews outlines, then one `object.move`; Alt+arrows nudge 1 screen point (Alt+Shift 8), one undo on release or focus loss, presses ≤0.5 s apart joined; Escape cancels until release; land once selected (CO2b, `ui-egui/it::points::land_moves_by_drag_and_by_key_once_it_is_selected`): `ui-egui/it::points::dragging_a_selected_route_moves_every_point_once_and_announces_it`, `ui-egui/it::points::a_drag_selects_an_unselected_route_and_escape_cancels_the_move`, `ui-egui/it::points::canvas_arrows_nudge_the_selection_and_shift_moves_farther`, `ui-egui/it::points::a_whole_route_move_refused_at_a_junction_returns_and_announces_the_reason`.

Review guards: `ui-egui/it::points::plain_arrows_keep_the_cursor_and_held_alt_arrows_commit_once_or_cancel`, `ui-egui/it::points::area_interiors_box_select_until_selected`, `ui-egui/it::points::a_polygon_press_over_a_route_keeps_selection_and_adds_points`.

D179 (#427, #445): ≤20 tail rows; keyboard blocks scrolling; lost rows restore focus, announce lost renames; maps recount. Eyes: `ui-egui/it::layers::two_symbol_fills_have_independent_rows`. Symbol counts: `ui-egui/it::layers::a_fill_row_counts_one_symbol_and_many_symbols`.

D179 (#430): unnamed labels go by their text; leaving Name untouched stores none: `ui-egui/it::labels::label_text_names_the_layer_row_properties_and_selection`; Enter keeps it (#442): `ui-egui/it::labels::enter_keeps_an_untouched_name`.

- D179: Fill with symbols offers only area slots, saying when there are none; Place symbol keeps all. `ui-egui/it::fill::fill_choices_offer_area_symbols_while_place_keeps_every_slot`.

#380: replay coverage refuses mostly low-contrast pixels: `ui-egui/it::picture_of_refuses_mostly_indistinguishable_land`; contrasting coverage remains measurable: `ui-egui/it::picture_of_measures_contrasting_land`.

Group takes its default name for an invalid stored legacy name, renaming nothing: `ui-egui/it::layers::grouping_legacy_names_uses_a_valid_default_without_renaming_the_object`.

R5 V5b2: the transform box on placed symbols (invariant 29), the last V5 piece. Several symbols turn and resize about the box's centre through `object.transform`'s new `about`, so positions move with them in the same undo step; a placed symbol has one scale, so no side handles. Handles act on drags only: a click on one is a click on the map. A turn is whole degrees, or 15° steps with Shift; a resize is hundredths, kept within what every selected symbol's scale allows. Keyboard: R and Shift R turn 15°, + and − resize by 1.25 (`canvas.turn_…`, `canvas.size_…` in `keys`, rebindable); held keys add up in the preview and are sent once let go, as Alt arrows nudge. Handles are AccessKit graphics objects (not focusable, no action) in a group named for the selection. The box comes from the hit index's drawn boxes, so it waits for the index after each edit. Properties gains Mirror (`flip: toggle`). Not yet: a box for labels (size only, through Properties' Size), snapping a resize to steps, a typed rotation in Properties (the `object.transform ›` sheet takes it).

PR #479's review round (V5b2): "no box" names a locked layer or no layer apart from a locked symbol; "Select placed symbols…" is said once a press, not each repeat. `tools`' card says that anchors carried `about` a point by other than a quarter turn are not an exact inverse (a quantum per axis per round trip, `tools/it::symbol::turning_about_a_point_and_back_moves_an_anchor_at_most_one_quantum`).

#475 (Library review leftovers): "layer is locked" reads the newest view, as the ghost and a click's `symbol.place` do; its cached search text is remade when the language changes (thumbnails kept); a `symbol.used` stopping short answers with what it read (`read` of `objects`); the sheet says "In this map" and the use counts cover only part of it (naming the 1024-slot cap if both apply), a tile's count as "at least".

R5 CO1b B2 step 5a-ii (invariant 30): the canvas draws coast treatments, following the plan's recommendations until the owner answers (N132), each a name in `src/canvas/coasts.rs`: `COAST_WAIT_MS` (250), `COVER_UNDER_THE_PEN` (true), `ENGINE_COAST_TREATMENTS` (false), `COAST_STEPS` (16M; only what is made counts, not what each operation might have made, so a land of 64,500 vertices fits with 9.3M) and `MAX_SHARE` (half the caches' allowance). Limits: under a translucent land layer, or where the split would mix another layer's items into the land part, the consequences stay below, showing through a Sea stroke's bay until the pen lifts (said); a running worker's snapshot is not counted; what it makes is, as its byte allowance until it ends (#673: `ui-egui/it::coasts::a_running_treatments_allowance_is_in_the_sessions_ledger_until_it_ends`); a kept list pins its treatments until the next build; land within a treatment's reach of the map's limits is drawn without it, said by the tiles' notices only. Review: a refusal is said again when the edited land is refused again; one refused for room, kept or to work in, is retried when there is room (`ui-egui/lib::canvas::coasts::tests::a_treatment_that_lacked_memory_is_made_once_there_is_more`), one whose worker could not start after the land changes; `fit` may evict a treatment just paid for; the queue, wait and redraw walk the lands each frame. On screen first: `ui-egui/it::coasts::the_land_on_screen_is_worked_out_first`; coalesced redraws: `ui-egui/it::coasts::arrivals_are_redrawn_once_the_wait_passes_or_the_last_arrives`. The refusal's announcement can replace another said that frame. Land wet to dry or under a small budget is drawn without a coast table (`without_coast_table`, tests/it/main.rs): `ui-egui/it::gpu_splits_past_the_atlas_simplify_the_frame_and_keep_every_tile_on_screen`, `ui-egui/it::gpu_past_the_memory_left_the_wet_strokes_are_drawn_simplified_and_said`, `ui-egui/it::gpu_a_tile_the_atlas_cannot_take_is_left_empty_and_said`; and `ui-egui/it::layers::grouping_a_selection_with_land_leaves_the_land_out_and_says_so` waits for the index before Escape.

R5 CO2a: the Land and Sea brushes' Shore and Roughness (a5, D235, `ui-egui/it::edges::the_shore_choice_names_the_strokes_recipe`) are each stroke's own; the cursor and size readout find the recipe as a stroke does (a1), or say why not.

### B2 step 5b: the live coast

R5 CO1b B2 step 5b (invariant 31; owner's answers N132: 5a first, engine treatments off until #328, 5b for normal maps behind a size guard with the whole re-treat (#513) later, the 250 ms wait kept). `LIVE_MAX_VERTICES` (4,000, the stored outline's vertices; `live_admits`) is the guard. Measured in a release build on a 12-core desktop, the stroke's update after the first (stroke applied, set updated, a cell or two drawn): about 0.3 s on a default generated World (1,488 vertices; 2,279 at detail 6), 0.5 s at 3,326 (roughness 1, detail 6); the first also derives the stored outline's set (about 0.25 s more). Admitted: those; refused: 4,100 (6 landmasses, roughness 1, 60 % land, detail 6) and the 250k-vertex fixture. The update is nearly all `next_styled_metered`'s whole re-treat, so its time follows the coast's length more than its vertices; the guard is an estimate from the vertex count, as asked.

The guard is honest only with 5a-ii's: a coast the canvas's coast treatments refuse (past `COAST_STEPS`, which also meters each live update) gets no live coast and says so as past the guard, so the bound is the smaller of the two (review finding 5: before, a coast `COAST_STEPS` refused ended the live coast unsaid). Figures above: 12 cores (Ryzen 9 5900X); a slower machine sees 1 to 2 s updates within the guard.

Drawing (fix round, review finding 1, N132 Q2): the live sets are drawn inside the land's target run, beneath its own tiles (`gpu::TargetRun::with_beneath`, mirrored by `gpu::reference`), not as a run of their own above the land's surface; the cells drawn out keep their tiles of the view beneath the stroke, with the wet stroke on them, until the hand-off (`Canvas::live_holds`). A Sea stroke therefore erases the sets as it erases the land's ink, and nothing floats in its coverage at any frame: before the fix, a set a step behind showed its ripples round the bay's earlier tip inside the newer coverage (21 of 1,168 pixels, worst 13).

Limits:
- The ripples follow the pen a few tenths of a second behind. A newer batch cancels the update running; after `PATIENCE` (3) cancels in a row the running one finishes, so under steady input about one update in four is shown. The sealed batch cancels the running one regardless.
- While a Sea stroke is wet it erases every coast ripple under its coverage, not only the bay's: the stroke's coverage erases the sets as it erases the land's ink, so unchanged coast it crosses in open water loses its ripples too, though the dry result keeps them. The bay's own ripples and those come back when the dry tiles take over, a pop at the hand-off, as in 5a-ii at pen-up. A Land stroke's new shore lies outside its coverage, and its ripples form live.
- At pen-up the frame shows the last update's set until the sealed chain's comes and fades in; the hand-off waits for the sealed set to be drawn on a frame of its own, faded in, the stroke committed and its treatment held. Until then the wet stroke stays on in the cells drawn out.
- An undo before the hand-off ends the live coast: the editor's `history.undo`, admitted, tells the canvas (`Canvas::live_undone`), and a growth of the session's redo list, read once a frame, catches an undo by any other path; the cells are drawn whole from the map restored. Escape withdraws the sets at once.
- Another map (New map, Open, Close) replaces the canvas, its live coast with it; a stroke whose stored land is gone, whose map's identity changed or whose frame has no land layer ends too, so a hand-off never waits for a treatment that cannot come and the canvas stops asking for frames (`ui-egui/it::live::gpu_another_map_during_the_hand_off_ends_the_live_coast`).
- A cell that comes on screen during the hand-off (a pan then) is drawn from the committed view, without the wet stroke, so the set shown there may be a step behind until the sealed set comes.
- No live coast, 5a-ii's drawing kept: past the guard or `COAST_STEPS`, a stroke that makes new land, a stroke continued at the per-stroke limit, the CPU path, a translucent land layer or land in another layer (`shows_through`: 5b does not fix that floating case; the old ripples may still show through a Sea stroke's bay until pen-up, said).
- A stroke begun while the canvas's coast treatment of the stroke before is still being worked out works the stored coast's treatment out in its first update (from the base set's, `derive::GivenCoast::of_treated`).
- A zoom mid-stroke drops the sets and draws them again for the new grid; no cell shows the old grid's sets meanwhile.
- The live sets follow the flat outline, as the canvas's treatments do; exports follow the rough edge (D189) until #328.
- Memory: before an update starts, a set's and the stored coast's tile in every cell on screen, with the base set, are checked against `MAX_SHARE` of the allowance less the treatments kept; past it, the update is not started (counted, `LiveCounts::memory_refused`), said once and kept in the status line until the next stroke begins (`ui-egui/it::live::gpu_past_the_memory_left_no_live_update_starts_and_it_is_said_once`, which asserts its fixture's premise from the canvas's own allowance, `MAX_SHARE` and treatments, and that this check refused). A coast the canvas's coast treatments refused for want of room is not taken as too large: the stroke's first update works its treatment out itself, under this check. The base set's bytes are measured (its edge cache, its set's areas, its treatment's index), no longer estimated. An update's tiles go into the atlas `UPLOADS_PER_FRAME` (as many as the dry tiles drawn in a frame) a frame before its set is shown, after a check that the atlas has the slots for all of them. The worker's own map snapshot and the set it is making are not counted. A set whose fade cannot be published frees its tiles.
- The look is read once per stroke and shared with its updates.
- The live map's body entry (`FILL_BRUSH`, `Seed(0)`, a polygon entry) is not a copy of the commit's: the commit stores a ribbon entry, and the live map needs only a valid stack holding the new outline, which is set directly; the coast drawn depends on the outline alone. The body itself is made by `brush::body`, the function the commit's `brush::ribbon_body` calls. Guarded by `ui-egui/it::live::gpu_the_settled_run_equals_the_dry_tiles_at_hand_off`.

`ui-egui/it::gpu_pen_up_wet_frame_matches_the_dry_frame_without_paper` runs the replay twice. With the live coast off (5a-ii's drawing, which 5b keeps past the guard) at P1-G4's half pixel. With it on, at the half pixel and an allowance δ / (½ − δ) for the ripple ink's coverage δ in open water (the test's `live_boundary_px`, about 0.55 px here; δ reads 6 or 7 of 255 at the frames judged): the new shore's ripples, drawn beneath the wet stroke before the commit, lie beneath the wet capsules' anti-aliased edge, and the test reads coverage over what lies beneath the land layer, so the ink reads as a little more land there. Why that bound holds is at `live_boundary_px`. The ink is asserted at most 12 of 255 (`LIVE_INK_MAX`, round-3 verify), so a darker ink or new open-water ink cannot loosen the bound past about 0.604 px unnoticed. `ui-egui/it::live::gpu_live_pen_up_frames_with_the_sealed_set_equal_the_dry_frame` adds colour equality of every frame from pen-up that shows the sealed set, outside a wet outline's pixel and the pixel beside it.

`ui-egui/it::live::gpu_the_settled_run_equals_the_dry_tiles_at_hand_off` leaves out the wet outline's pixels and those beside them, which differ: about 226 of 301,056 pixels, by up to 16 per channel (50, up to 15, leaving out only the outline's own). The frame before the hand-off still draws the stroke wet; the wet capsules' edge lies about half a pixel from the dry body's (measured by the replay test above).

`ui-egui/it::coasts::gpu_a_wet_sea_stroke_across_the_coast_leaves_no_water_line_ink_inside_its_coverage` runs with the live coast on again.

The live tests hold the worker (`Editor::live_coast_hold`, development builds) and move the editor's clock by hand.

The hit index leaves the navigator and a tile room (#804): `ui-egui/it::a_hit_index_near_the_whole_allowance_gives_way_and_the_map_is_drawn`.

## Regression guards, by invariant

The card states each invariant with its main guards; these are the others, under the card's numbers.

### 16. Selecting

- a box worker keeps what it holds counted until exit, never overwriting a newer gesture: `ui-egui/it::a_newer_click_while_a_box_is_checked_is_not_overwritten_by_it`, `ui-egui/it::a_box_over_a_pending_edit_waits_for_the_committed_view`, `ui-egui/it::replacing_the_map_while_a_box_is_checked_keeps_what_it_holds_counted`, `ui-egui/it::a_first_box_holding_a_realm_and_a_river_counts_its_extents_while_it_runs`, `ui-egui/it::while_stopped_boxes_still_run_a_new_box_waits_and_says_so`.
- dashes cut to view, phase kept, capped: `ui-egui/lib::canvas::overlay::tests::clipped_dashes_keep_the_whole_lines_phase_and_stop_at_the_cap`.

### 20. Explicit saving, recovery and File › Close

- a failed save shows its reason, Retry and Save elsewhere… through commits until a write succeeds: `ui-egui/it::saving::after_a_failed_save_the_title_shows_the_reason_with_retry_and_save_elsewhere`, `ui-egui/it::a_failed_write_of_the_file_shows_until_a_write_succeeds`, `ui-egui/it::saving::a_failed_write_at_close_keeps_the_title_on_the_failure_until_a_write_succeeds`, `ui-egui/it::saving::save_as_onto_the_maps_own_file_that_fails_keeps_the_title_on_the_failure`.
- Ownership/failures (V3d, C8–C9), after the card's first guard: another file with the open map's `MapId` closes it first (lock released), saying on failure it closed, its file unchanged: `ui-egui/it::saving::same_map_id_open_attach_failure_says_the_previous_map_was_closed`; adopts only what lock covers: `ui-egui/it::saving::an_open_paused_after_its_read_never_adopts_another_map_saved_over_the_file`, `ui-egui/it::saving::an_open_paused_after_its_read_adopts_the_newer_edits_of_its_map`; failed open of another `MapId` keeps current open: `ui-egui/it::saving::a_failed_open_leaves_the_current_map_open_and_writes_nothing`; reopening own file does nothing: `ui-egui/it::saving::opening_the_open_map_again_changes_nothing_and_says_so`; Save as locks its destination from check to publication, refuses another window's map, knows its file (#360): `ui-egui/it::saving::a_window_opening_the_save_as_destination_between_check_and_write_is_refused_or_refuses`, `ui-egui/it::saving::save_as_onto_another_windows_open_map_is_refused`, `ui-egui/it::saving::save_as_onto_the_maps_own_file_by_another_path_keeps_the_title_on_its_failure`; recovery skips maps open elsewhere: `ui-egui/it::saving::the_recovery_prompt_leaves_out_maps_open_in_another_window`; journal Retry (`Session::resolve`) and Save elsewhere… while paused: `ui-egui/it::saving::retry_commits_an_edit_in_doubt_found_whole_and_the_file_follows`, `ui-egui/it::saving::retry_fails_an_edit_in_doubt_not_found_and_says_so`, `ui-egui/it::saving::a_file_written_while_the_journal_still_fails_keeps_editing_paused`.
- Start (V8a), after the card's first guard: uneditable until settled (`ui-egui/it::start::setup_ends_only_when_every_step_has_settled`), no file claimed and Ctrl S waits (`ui-egui/it::start::start_claims_no_file_and_ctrl_s_waits_until_setup_ends`, `ui-egui/it::start::a_generated_map_saved_closed_and_reopened_is_unchanged`), failed/in-doubt step keeps committed (`ui-egui/it::start::a_failed_step_keeps_what_committed_and_says_so`, `ui-egui/it::start::a_journal_failure_during_setup_ends_it_and_shows_retry`), Battle has no paper (`ui-egui/it::start::city_and_battle_start_empty`), crash recovers acked steps (`ui-egui/it::start::a_crash_between_setup_steps_recovers_every_acknowledged_step`), no recovery folder warns first (`ui-egui/it::start::a_start_without_a_recovery_folder_warns_first_and_promises_no_recovery`).

### 21. The start screen

- Saved pictures (D179), after the card's first guard: focus and arrow selection, said, named image and Open Map, Escape returns: `ui-egui/it::start::saved_preview_keyboard_selection_and_return_to_choices`; refusals and memory leave Open working: `ui-egui/it::start::saved_preview_failures_and_memory_leave_open_working`, `ui-egui/it::start::a_file_removed_after_listing_shows_opens_read_refusal`; double-click: `ui-egui/it::start::a_double_click_on_a_saved_map_opens_it`.
- The picture (V8c), after the card's first guard: Try another changes the land's seed alone: `ui-egui/it::start::a_slider_keeps_the_seed_and_try_another_changes_it`; Start waits for its picture: `ui-egui/it::start::start_during_a_held_preview_waits_for_that_picture`, never under a prompt or past Open: `ui-egui/it::start::a_waiting_start_never_takes_over_an_open_prompt`; Escape only stops the wait: `ui-egui/it::start::escape_while_start_waits_stops_the_wait_and_a_second_goes_back`; a failed one is said assertively, with "Start with empty land": `ui-egui/it::start::start_after_a_failed_preview_says_so_and_starts_with_empty_land`; one worker at a time, counted till it exits: `ui-egui/it::start::previews_run_one_at_a_time_and_are_released`; previewing writes nothing to disk: `ui-egui/it::start::previewing_writes_nothing_to_disk`; without room for its bound, "Preview unavailable", never while drawn: `ui-egui/it::start::without_the_memory_for_a_picture_the_screen_says_so_and_start_still_works`; a blank map's card names the Land brush (B): `ui-egui/it::start::an_empty_sea_map_shows_the_card_naming_its_first_tool`.

### 23. Library

- Library (D166 J3, V5a, E3.4): `ui-egui/it::symbols::choosing_a_mountain_and_clicking_twice_adds_two_in_terrain_and_undo_removes_one`, `ui-egui/it::symbols::keyboard_only_chooses_a_settlement_places_it_in_places_and_escape_disarms`, `ui-egui/it::symbols::finish_tab_places_compass_in_finish_and_layer_routing_matches_the_rule`, `ui-egui/it::symbols::search_box_narrows_the_symbol_list_to_matching_slots`, `ui-egui/it::symbols::thumbnails_are_built_off_the_ui_thread_and_cached_across_frames`, `ui-egui/it::symbols::accessibility_tree_names_each_symbol_item_and_shows_armed_state`, `ui-egui/it::symbols::accessible_symbol_positions_count_within_each_group`, `ui-egui/it::symbols::escape_on_an_armed_tile_disarms_and_keeps_focus`, `ui-egui/it::symbols::hidden_placement_is_said_and_switching_layers_disarms`, `ui-egui/it::symbols::commands_keeps_the_typed_symbol_form`, `ui-egui/it::symbols::a_symbol_armed_for_a_locked_layer_draws_no_ghost_and_says_why`, `ui-egui/lib::canvas::overlay::tests::the_placement_ghost_is_drawn_again_only_at_a_new_size_step_and_never_after_a_failure`, `ui-egui/lib::panels::library::tests::a_change_of_language_changes_what_the_search_matches`, `ui-egui/lib::panels::library::tests::a_slot_left_out_of_a_partial_answer_is_unknown_not_absent`, `ui-egui/it::symbols::while_a_lock_is_pending_the_ghost_and_the_locked_message_agree`, `ui-egui/it::symbols::the_tag_chips_are_reached_and_switched_by_keyboard`, `ui-egui/it::symbols::clear_search_and_filters_brings_every_symbol_back`, `ui-egui/it::symbols::after_an_undo_the_ghost_is_still_what_a_click_places`.

Sea monsters, Animals and Fantasy creatures are groups after Ornaments (D305, D306). A symbol is found by other words for it too (`object::slot_words`: a sea serpent by Nessie); placed while a layer that takes none is in hand it goes to its own: sea monsters to Finish, animals and creatures to Terrain, landmarks to Places: `ui-egui/it::symbols::sea_monsters_animals_and_creatures_are_found_by_other_words_and_go_to_their_layers`. A spray's kinds, the usual one first, are one choice (radio buttons named Kind) on the bar's first row at 1280 and in small windows too: `ui-egui/it::spray::every_kind_of_a_brush_is_on_the_bars_first_row_in_the_apps_own_window`, `ui-egui/it::spray::the_kinds_are_in_sight_on_two_rows_of_a_small_window_and_one_of_a_wide_one`, and a list under some 850 points: `ui-egui/it::spray::the_kinds_are_a_list_in_the_smallest_window_and_all_in_properties`; a kind no pack has: `ui-egui/it::spray::a_kind_no_pack_has_is_greyed_on_the_bar_with_its_reason`. Symbols shown by the drawings that took the place of theirs are one notice with their number on the whole map, whatever is in sight, with a button that has it name those (`symbol.renew`): `ui-egui/it::symbols::castles_drawn_anew_are_shown_and_told_once_and_kept_by_the_notices_button`.

### 26. Point editing

- Point editing (D166 J6, V6b): `ui-egui/lib::canvas::overlay::tests::nearest_handle_wins_when_hit_boxes_overlap`, `ui-egui/lib::canvas::points::tests::locked_line_point_handles_expose_not_editable_and_no_toggle_state`, `ui-egui/lib::canvas::points::tests::locked_junctions_detects_junction_object_and_joined_road_layer_locks`, `ui-egui/lib::canvas::points::tests::sliding_window_reaches_every_point_past_the_cap_within_bound`, `ui-egui/lib::canvas::points::tests::junction_drag_overlay_previews_every_connected_road`, `ui-egui/it::points::moving_a_junction_moves_every_road_meeting_there_and_undo_restores_all`, `ui-egui/it::points::insert_on_segment_and_delete_point_with_minimum_refusal`, `ui-egui/it::points::handles_keep_constant_screen_size_across_zoom`, `ui-egui/it::points::tab_tool_or_map_switch_mid_drag_commits_nothing_and_drops_handles`, `ui-egui/it::points::changing_road_class_in_properties_and_reshaping_network_undo_step_by_step`, `ui-egui/it::points::enter_on_node_enters_points_only_with_select_and_keeps_drawn_road`, `ui-egui/it::points::undo_removing_focused_point_or_road_keeps_keyboard_focus`, `ui-egui/it::points::deleting_a_junction_point_disconnects_road_and_announces_it`, `ui-egui/it::points::long_line_past_200_points_reaches_every_point_by_keyboard_and_leaves_after_last`, `ui-egui/it::points::keyboard_home_end_backspace_insert_after_last_and_nudge_commit_on_tab`, `ui-egui/it::points::escape_cancels_pointer_drag_and_properties_edit_points_button_enters_editing`.

## #577, #537 (part of #576): tests wait on real state, not fixed frames

#576: the recorded stroke replay controls stored-result handoffs with the lane hold and bulk pace, and waits for a checked wet overlap while the third stroke is open; both drying loops use wall deadlines; pixel bounds and scenario assertions stay strict.

Waits: `until_committed` before committed hashes, counts, undo depths and dropping an editor, `written` before a saved file is read back, `until_drawn` in `ui-egui/it::the_canvas_lists_a_placeholder_whatever_tile_was_drawn_last`. Assertions of a pending edit before its commit are unchanged (`ui-egui/it::history_shows_an_edit_pending_until_it_commits`). The saving fault sweep's `in_doubt` helper polls (step, engine wait, 1 ms sleep, wall deadline, as `until_probed` does) until the commit is decided or left in doubt (an edit in doubt stays pending, so `until_committed` cannot wait for it; a try under way is never dropped for timing alone); guards: `ui-egui/it::saving::retry_commits_an_edit_in_doubt_found_whole_and_the_file_follows`, `ui-egui/it::saving::retry_fails_an_edit_in_doubt_not_found_and_says_so` and `ui-egui/it::saving::a_file_written_while_the_journal_still_fails_keeps_editing_paused`.

## Export sheet (EX2b)

Export choices dispatch registered jobs, the editor drawing and writing nothing; vector exports omit DPI, a Battle map's take pixels a cell (R7 B7), crop coordinates are map units, repeat is offered only after success. Guards: `ui-egui/it::export::export_pdf_sends_a4_and_names_off_and_remembers_choices`, `ui-egui/it::export::export_current_view_is_an_inside_crop_smaller_than_the_map`, `ui-egui/it::export::export_again_is_disabled_until_success_then_repeats_the_last_file`, `ui-egui/it::export::export_refusal_shows_the_engine_reason_and_writes_nothing`, `ui-egui/it::export::export_tab_order_and_checked_states_are_accessible`. Late results name the previous map, neither enabling repeat nor filling the new sheet; an off-map view refuses, keeping the crop. Guards: `ui-egui/it::export::export_finishing_after_adoption_names_the_previous_map_and_cannot_repeat`, `ui-egui/it::export::export_current_view_wholly_off_map_refuses_and_keeps_the_crop`. Test hook: `Editor::export_request`, the latest attempted job.

#629: choosing Crop the first time on a map fills the fields from the current view, as Use the current view does; a view not ready or off the map fills the whole map's area silently. Filled fields survive Whole map and back; adoption empties them, so another map fills from its view. The sheet says exports draw the map as it is now, also before it is saved, and leave out a stroke still being drawn: a job pins the committed map (`engine/it::export::an_export_draws_the_committed_map_not_pending_edits`). Guards: `ui-egui/it::export::choosing_crop_takes_the_current_view_by_keyboard`, `ui-egui/it::export::a_typed_crop_survives_whole_map_and_back_but_not_another_map`, `ui-egui/it::export::an_unsaved_change_is_exported_before_the_map_is_saved`; the off-map fallback in the off-map test above.

#650: a job that needs more memory gets it once (`Session::widen_job`), the canvas's tiles given up, drawn again after; its map going cancels it (`ui-egui/it::export::a_pdf_that_needs_more_room_after_its_map_was_replaced_or_closed_ends_as_the_previous_maps`). A failure stays in the sheet, or behind a status-line button, until the next export or Close. Guards: `ui-egui/it::export::a_pdf_of_many_symbols_is_written_after_painting_and_takes_only_what_the_canvas_can_draw_again`, `ui-egui/it::export::an_export_that_fails_behind_a_closed_sheet_is_still_there_to_see`.

#619: a wet stroke on land too near the map's limits for a coast treatment starts no live coast (`Verdict::LeftOut`, `GivenCoast::near_limits`); its notice says so.

## #533: held selection input

Moves and boxes keep endpoints and release-time Shift/Alt; lassos are refused while the index builds because endpoints cannot preserve their path. Replay says release failures. Cancelling comes before index completion and queued moves: Tab away or Escape in that frame moves nothing. A changed selection, view, shape mode or tool cancels once; waiting is said once, politely. Clicks are kept too, in order, whatever edit lands meanwhile, until a newer gesture: `ui-egui/it::clicks_made_while_the_index_rebuilds_select_once_it_is_ready`. Escape in the drag-start frame removes the queued waiting notice; grabbing a transform handle cancels held keys or an index-held key press once with the changed-context reason, ignoring repeats until release (#616).

Guards added (#616): `ui-egui/it::transform::escape_in_the_frame_that_starts_a_held_drag_clears_the_waiting_notice`, `ui-egui/it::transform::grabbing_a_transform_handle_cancels_held_keys_once`, `ui-egui/it::transform::grabbing_a_turn_handle_when_the_index_is_ready_cancels_a_key_held_for_it`.

Guards: `ui-egui/it::transform::a_held_drag_is_cancelled_when_tab_leaves_the_canvas`, `ui-egui/it::transform::escape_on_the_index_completion_frame_cancels_the_held_drag`, `ui-egui/it::transform::a_held_drag_dropped_for_a_changed_context_says_so_once`, `ui-egui/it::transform::a_held_drag_dropped_after_an_unsuccessful_build_says_so_once`, `ui-egui/it::transform::a_lasso_while_the_index_builds_is_refused_and_never_replayed`, `ui-egui/it::transform::waiting_for_selection_is_announced_politely_once_for_keys_and_pointer`.

Existing transform guards: `ui-egui/it::transform::escape_cancels_held_keys_until_they_are_let_go`, `ui-egui/it::transform::held_keys_are_dropped_when_the_map_loses_focus_and_do_not_come_back_with_it`, `ui-egui/it::transform::r_pressed_while_the_index_rebuilds_is_held_and_then_turns_the_selection`, `ui-egui/it::transform::a_selection_drag_started_while_the_index_rebuilds_moves_it_once_ready`.

## #613: keyboard edits out of view are refused

#332 refuses off-screen keyboard painting/placement; nudges, transform keys and point Insert use one gate (`canvas::overlay::OnScreen::shows`/`shows_bounds`) and `Events::said`, sending no command, undo step or preview, said once a press (or Insert hold) until let go. Selection bounds (`Select::selected_bounds`) union drawn index outlines and payload extents (`Extents::extent`); unknown bounds admit nudges and hold transforms (#533). Nudges gate their start only, transforms fresh and held presses. Point arrows/Backspace/Delete rely on `point_nodes` recentring; only Insert gates, on `insert_after_pos`.

Guards: `ui-egui/it::points::off_view_nudge_refused_and_said`, `ui-egui/it::transform::off_view_turn_refused_and_said`, `ui-egui/it::points::off_view_insert_refused_and_said`, `ui-egui/it::points::off_view_insert_held_says_once`, `ui-egui/it::transform::a_scaled_symbol_whose_anchor_is_out_of_view_is_nudged_and_turned_once_the_index_is_ready`.

## Editor scope (from the card, #331)

Sessions load `tools::packs::host_packs()` and `tools::packs::host_look(kind)`: `ui-egui/it::world_maps_use_world_parchment_and_match_cli_png_export`, `ui-egui/it::every_editor_session_places_the_development_world_symbols`; the canvas lists what its on-screen tiles do not draw: `ui-egui/it::the_canvas_lists_a_placeholder_whatever_tile_was_drawn_last`. A City tab's tools put each piece in its own layer: `ui-egui/it::city::a_town_is_drawn_with_the_tabs_tools_each_into_its_own_layer`. A release build (D164) says it can't save, claims no file, offers no Save: `ui-egui/it::start::release_builds_say_they_cannot_save`. Not yet: Recover's attach-before-close order; curved canvas labels, label style and alignment in Properties, land edge v2 wet (#328), ungroup, §7.7's object actions beyond Focus and Click, `--connect`, translations.

R5.6 EX2b: Export offers PDF, size presets, PNG DPI, crops from a valid current view, names/decorations and `export.again`. Width and DPI retain focus; choices stay in session.

## #331 review: Fit defaults and the open-stroke cursor

Land, Sea and spray start afresh for each opened or created map, with defaults from its Fit at the first canvas with both dimensions; River keeps its setting. Fit and its pixel snap are taken before wheel input, also when a supplied opening view skips Fit; brackets before then refuse, said; a density change cannot turn a bracket step round. With the pen down the footprint is the open stroke's width; the readout and bracket announcement describe the next stroke, whose footprint returns at pen-up. Guards in `tests/it/brush_size.rs`: window-dependent Fit defaults, opening wheel input and supplied views, density-limit direction, map replacement, Land/Sea/spray footprints, spray Hand scale at density two.

## #365: an unused candidate is promised recovery only while `HEAD` is there

`discard_candidate` follows the engine's `Closed::recovery` (engine STATUS #365): only `Kept` says what was read is offered at the next start; `Incomplete` says its folder could not be fully cleared and it is not offered. Other closes without a file never clear a folder holding a map, so their promises stand. Guard: `ui-egui/lib::app::files::tests::a_discarded_candidate_is_said_to_be_offered_only_while_its_head_is_there`.

## #632: announcements counted by sequence

`Editor::said_seq` rises with each announcement (only `Editor::set_said` sets the text); the tests' `Announcements` count by it, not the text's reusable address.

## #447: an interrupted nudge is said
A held Alt+arrow nudge dropped, said once, when selection, tool, polygon or map changes; Escape and unchanged release/focus loss still commit. Guard: `ui-egui/it::points::a_nudge_interrupted_by_an_empty_selection_or_another_tool_is_dropped_and_said`.

## R6 C8: piers (bridges have no control)

Water tab, Pier (`surface.pier`), width by keyboard: `ui-egui/it::city::the_pier_tool_builds_a_pier_from_the_shore_with_the_width_set_from_the_keyboard`.

## #655: selection keys from the layers list

Read by the canvas on one path (`Canvas::layers_focused`); a text field, the arrows and Delete keep their keys. `ui-egui/it::layers::the_selection_keys_turn_resize_and_nudge_from_a_layers_row`, `ui-egui/it::layers::r_in_a_layers_rename_field_types_and_turns_nothing`.

## #674 context bar

It wraps; held strokes, drags and placed points keep the canvas still. Guards: `ui-egui/it::context_bar::every_tool_fits_at_800_and_enlarged_text`, `ui-egui/it::context_bar::placed_points_keep_the_canvas_still`, `ui-egui/it::context_bar::enlarged_text_leaves_no_empty_row`, `ui-egui/it::context_bar::a_held_stroke_keeps_the_canvas_rectangle_until_release`.

## Large text and small windows (R8 A1)

The bars together keep to `theme::BARS` of the window's height past their first rows: then a bar shows one row and scrolls to the rest. The layers' tabs scroll sideways, the navigator takes at most half the canvas, the title gives way to the save state, and the start screen's steps scroll with Start below them. egui's own zoom keys are off: Ctrl + and − are the map's.

## Looks, motion and menus (R8 A1)

The theme (Same as the system unless one is chosen: the host's `SystemTheme`, else what the window library knows; `ui-egui/it::reading::the_look_follows_the_system_until_one_is_chosen`), text size and Less motion are the engine's `AppSettings`; `follow_settings` (`src/app/settings.rs`) draws them every frame by `theme::show`, says a change and writes what changed in this window into the file as it is then (`write_settings`; a write that fails is said, and tried again later and at the close). Two of the four themes have high contrast (text 7:1, edges 4.5:1). Menus are egui's with `theme::menus` (the entry with the keyboard is ringed); a check box or radio button in one is drawn by `theme::menu_choice`, since egui's menus take its outline away. Nothing is laid out from the right: Tab and a screen reader follow the order of the code. Not done: following the system's own contrast and motion settings.

## #659: names in the transform box

A name's box is round its letters, turned with it, about its anchor or a curve's `curve_pivot` (sent as `about`). Payloads previewed are those stored; letters drawn as `derive` lays them out (size held; raised: grown about the letters, box too), else the box (style spacing, turned curve); past 20,000 letter and curve points, boxes, once a change. Guards: `ui-egui/it::transform::a_name_at_its_size_limit_previews_its_drawn_letters`, `ui-egui/it::transform::a_raised_name_previews_letters_and_box_as_drawn` (boxes: README 29), `ui-egui/it::transform::a_point_name_turns_and_resizes_by_its_handles_as_previewed`, `ui-egui/it::transform::a_curve_name_turns_about_its_points_mean_and_grows_with_its_curve_as_previewed`, `ui-egui/it::transform::the_keys_turn_and_resize_a_name_from_the_map_and_the_layers_list`, `ui-egui/it::transform::a_name_and_a_symbol_turn_together_keeping_their_places_relative_to_each_other`, `ui-egui/it::transform::a_name_turns_with_a_road_beside_it_and_a_locked_one_says_why_not`.

## Command search (V2g)

`src/panels/search.rs`: Ctrl K and the title bar Search button open the popup its module docs describe; with many tools All commands, its last result, is below the list's fold. Map names index once per `(ViewId, Lang)` while open. Unselected object results preview via `Select::set_preview`. Guards: `ui-egui/lib::panels::search::tests::word_prefix_matching_ignores_case_order_and_splits_id_parts`, `ui-egui/lib::panels::search::tests::top_matches_puts_whole_prefix_first_and_caps_count`, `ui-egui/lib::panels::search::tests::focus_scale_zooms_only_below_40pt_or_over_canvas`, `ui-egui/it::search::ctrl_k_finds_a_label_selects_and_centres_it_and_closes_the_popup`, `ui-egui/it::search::escape_returns_focus_and_changes_nothing`, `ui-egui/it::search::a_tool_and_a_library_item_are_taken_by_name`, `ui-egui/it::search::a_command_by_name_opens_its_form_and_all_commands_is_last`, `ui-egui/it::search::a_second_word_narrows_and_an_unknown_name_says_so`, `ui-egui/it::search::after_a_rename_the_new_name_is_found_and_the_old_is_not`, `ui-egui/it::search::a_locked_or_hidden_layers_object_is_still_found_and_says_its_state`, `ui-egui/it::search::tab_moves_between_groups_and_hover_does_not_move_keyboard_choice`.

R5 V3g: each tab shows its layer alone, from the navigator's list (`layer_pictures`): `ui-egui/it::layers::each_layer_tab_shows_its_layer_alone_and_follows_its_changes`; only with room: `ui-egui/lib::canvas::navigator::tests::the_layers_pictures_come_only_when_they_fit_and_go_when_the_allowance_shrinks`.

R5 V3h: Dim other layers (Ctrl Shift D; off, D21) fades the tiles' other layers (`Dim`, derive's `fade_layers`); never the navigator, tabs or export: `ui-egui/it::layers::dimming_steps_back_the_other_layers_on_the_canvas_alone`.

#675: a map-unit recipe's size is fixed, said: `ui-egui/lib::panels::tests::a_land_brush_sized_in_map_units_says_its_size_cannot_change`.

## N-W-24: Dress

Towns, names and roads show before Enter, set by keys: `ui-egui/it::dress::towns_names_and_roads_are_shown_and_set_by_keyboard`.

## R6 C8: key of places, pointer lines (#866)

City Finish (`src/panels/finish.rs`): add, retitle, renumber (reading order) or remove the key (`finish.place_key`, `object.delete`), listing 30 places and a count. A name's Properties: "Point to the nearest place" (`label.edit`'s `leader`). `panels::finish::PlacesCache` recomputes places on an object, layer or page change. Keys: `ui-egui/it::city::a_towns_key_of_places_and_a_names_pointer_line_are_set_from_the_keyboard`.

## R7 exit: a small dungeon by hand

Three rooms, two passages, four doors, a table, furniture, scattered rubble, numbers and the export sheet take 56 clicks and keys: `ui-egui/it::battle::a_small_dungeon_is_made_by_pointer_and_exported_on_its_cells`. It holds too what doing it once showed: a Battle map's tabs count the rooms, walls and openings their one wall plan holds (`panels::layers::on_layer`), the Symbols sheet leaves doors and the pieces of a table set to their own tools (`panels::library::has_its_own_tool`), and an export starts in pixels per cell. A thumbnail is framed by what its symbol draws, not by its box: `ui-egui/lib::panels::library::tests::a_small_drawing_fills_its_tile`.

## N-W-12, N-B-10: Measure

Last in every tab's tray, after the layer's own tools (`src/app/measure.rs`): a steps tool that draws nothing (`StepsKind::draws`). Each point says the length so far; Enter says all of it and keeps the points shown until the next one starts anew; a drag measures its way. It stands on a Battle map's lattice. It is worked out when the points or the map change, not each frame. The bar shows it where the hint was, so its buttons hold still: `ui-egui/it::measure::a_way_and_an_area_are_measured_by_keyboard_and_by_a_drag`, `ui-egui/it::measure::a_battle_map_is_measured_in_its_cells`. A realm's Properties measures it when asked, for a large coast takes a moment, and drops the answer when the map changes: `ui-egui/it::measure::a_realm_says_its_area_in_properties`.

## The menu bar

`src/panels/menu_bar.rs` draws File, Edit, View and Help as words with no edge (`theme::bar`) and opens their menus: by a click, by a pointer that moves from an open one, and by the arrow keys, which egui's own bar does not know: `ui-egui/it::reading::an_open_menu_leads_to_the_one_beside_it`.

## N-B-18: a mix's numbers

`src/panels/mix.rs`: from two symbols on, each chosen one has a number (1 to 100) and its part of all, sent as `weight` by Fill with symbols and the Scatter brush; Properties shows a stored fill's, also with one of its symbols selected, and Apply sends them as `scatter.update`'s `weights`, which leaves the symbols themselves alone: `ui-egui/it::fill::a_mixes_numbers_decide_how_often_each_symbol_is_picked`.

Colours in a mix: each row begins with a swatch of the symbol's main colour, which opens a panel below the rows: Done and Cancel first, so that
they are in sight at 900 by 700 with the rows, the map's colours, yours and the balanced colours as radio buttons with a tick on the one it has
(focus is a ring outside it, shown once a key is used), the look's again, sliders under "Any other colour" and the symbol's other parts. "+ Colour"
puts the same symbol in the mix once more, in the next balanced colour that is not near one it has (`Steps::mix` holds rows, not slots), so a wood
is mostly green with one tree in eight pale. The first symbol clicked brings its row into sight. A mix being chosen takes a change at once;
Properties heads "The whole wood" (or fill) before "This tree" (or symbol) and sends what changed with "Apply to the wood" (`symbols`, `weights` and
`colours` of `scatter.update`), one undo step, and says how many symbols keep colours given by hand:
`ui-egui/it::fill::a_wood_of_one_tree_in_three_colours_is_made_and_changed`. The panel stays with its row while the mix changes:
`ui-egui/it::fill::the_open_colours_stay_with_their_row_as_the_mix_changes`. The shaded side goes with the main part's colour, here and in Properties (`derive::shaded_sides`). A swatch clicked is stored, also of the look's own colour:
`ui-egui/it::fill::a_swatch_of_the_colour_the_look_gives_is_chosen_all_the_same`,
`ui-egui/it::colours::a_swatch_of_the_looks_colour_makes_it_the_symbols_own`.

What a part of a symbol is called where it is painted (`src/panels/parts.rs`): by the kind of symbol, the role and how the part is drawn, so a tree
has leaves and an outline and no settlement; one table for Properties, mixes and messages, guarded over every symbol of the packs:
`ui-egui/lib::panels::parts::tests::each_part_of_a_symbol_has_a_word_of_its_own_that_is_true_of_it`, the part a colour goes to by what it is:
`ui-egui/lib::panels::parts::tests::the_part_a_colour_goes_to_is_named_as_a_body` (#1017). The Palette names the map's roles as before. A symbol's own Properties say when its colour is its fill's
mix's. The ghosts of a Scatter stroke are drawn in the look's colours, as they are with the bar's Colour.

## N-W-17: land in an area

Generate's sheet says where: the whole map, an area drawn (`StepsKind::LandArea`, a steps tool that runs no command and ends back in Generate, Escape too), or the realm, colour or land selected when the tool was taken. In an area the land is added at first, not put in the generated land's place: `ui-egui/it::generate::land_is_generated_inside_an_area_drawn_from_the_tool`, `ui-egui/it::generate::land_is_generated_inside_the_selected_realm`. The areas are the open map's: `Editor::adopt` forgets them. What a control of a sheet gives the keyboard to as it closes the sheet gets it in the next frame, when the canvas is laid out without the sheet (it is another widget to egui then).

## N-S-35: paste between maps

Ctrl C keeps the objects as they are (`object.copy`), beside their ids. In the map they were copied from a paste still duplicates them; after the map is replaced it places them, in the middle of the view or, in the same map opened again, beside where they were: `ui-egui/it::a_paste_into_another_map_places_what_was_copied`, `ui-egui/it::saving::a_copy_is_pasted_after_its_map_was_opened_again`. What cannot be copied is left out of the copy, and named.

## N-B-08: arrangements kept

Edit, Arrangements (Ctrl Shift A; also from Properties of a selection): the selection is kept under a name (`object.copy`) in the app's `arrangements` folder, one JSON file each, and listed in every map of its kind, to place in the middle of the view (`object.paste`, one undo step, selected; the same again lands beside the last) or remove after a question: `ui-egui/it::arrangements::an_arrangement_is_kept_placed_in_another_map_and_removed_by_keyboard`. At most 200, each at most 1 MiB. A file that cannot be read is left alone and counted, as those for other kinds of map are; a name taken is refused: `ui-egui/it::arrangements::a_name_taken_and_a_file_damaged_are_said`. Keeping and removing hold the folder's lock and read it again, so two windows take neither each other's names nor files: `ui-egui/it::arrangements::two_windows_keep_arrangements_beside_each_other`. What is removed is the file that was asked about, by its content: `ui-egui/it::arrangements::an_arrangement_that_changed_while_its_removal_was_asked_about_stays`. A removal cut short is undone when the sheet is opened next: `ui-egui/it::arrangements::an_arrangement_whose_removal_was_cut_short_is_listed_again`, or told of in the sheet where that cannot be: `ui-egui/it::arrangements::an_arrangement_that_cannot_be_listed_again_is_told_of`. What a disk did not confirm, or a browser no longer stores, is said: `ui-egui/it::arrangements::what_the_disk_does_not_confirm_is_said_and_the_list_is_as_the_folder`, `ui-egui/it::arrangements::a_page_whose_storage_stopped_keeps_no_arrangement`. In a browser the folder is one of the page's own (`PageFolders`), which no recovery list shows. The folder is the editor's: an agent keeps what `object.copy` gave it itself.

## Lakes

The Ground colour brush's bar has a Roughness beside its Soft edge (`biome.paint`'s `roughness`, 0 % until moved): `ui-egui/it::biome::the_keyboard_alone_chooses_a_biome_paints_it_and_erases_it`. The stroke under the pen has the edge it is kept with (`tools::biome::stroke_core`): `ui-egui/it::biome::a_rough_edge_shows_while_the_pen_is_down_as_it_is_kept`; it is made on a worker, the last one finished drawn meanwhile with what the pen added since round, so a long stroke is painted, lifted and kept without waiting for it: `ui-egui/it::biome::a_long_rough_stroke_goes_on_while_its_edge_is_made`. One too wide to show stays round, said: `ui-egui/lib::canvas::biome::tests::a_rough_edge_too_wide_to_show_leaves_the_stroke_as_it_is_drawn`. The bar's groups are divided; where they do not fit it is drawn closer, then the size loses its unit, then the two numbers their sliders, so it is one row in the app's own 1280-point window: `ui-egui/it::words::a_bar_is_cut_only_where_it_has_not_the_room`.

The Lake tool is on hold (D378): switched off by `LAKE_TOOL` in `src/panels/outline.rs`, no way leads to it, `ui-egui/it::words::there_is_no_way_to_the_lake_tool`, and
lakes are made with the Land Eraser. Its own tests switch it on (`offer_lake_tool`), here and below: `ui-egui/it::outline::an_outline_makes_a_lake_that_can_be_coloured`.

## Drawing a map by hand (D272)

What drawing a whole map by hand in the window asked for. The start screen's **Land all over** starts a World map
as land over the whole page and a little past it, on which the Lake tool, when on, makes one:
`ui-egui/it::start::a_map_can_start_as_land_all_over_and_take_a_lake`. The Symbols sheet shows first what goes into the
layer it was opened in, such as the compasses in Finish: `ui-egui/it::symbols::the_symbols_of_the_layer_in_hand_come_first`.

## What the window says of the tool in hand

From a usability review of that map drawn by hand (D272):

- A tool's hint is short, says what to do and then how to end it, and is seen whole at 1600 points (`StepsKind::short_hint`,
  `Brush::short_hint`, `Editor::say_hint`): once, in the status line, and in the same words on the context bar while that line says
  something else (`Editor::bar_hint`); the long one is on hover, and is what a screen reader is told:
  `ui-egui/it::words::how_to_finish_a_tool_is_never_cut_short`.
- The outline tool speaks of a lake where it makes one: `ui-egui/it::words::the_lake_tool_speaks_of_a_lake_and_never_of_land`. Its
  seed is in Properties, and no seed is said in the status line but one just typed.
- **Put away** lays any tool down; **Finish** or **Keep** ends what is drawn. While a shape is proposed the outline tool has
  Discard in its place, as Escape does: `ui-egui/it::words::a_proposed_shape_is_kept_or_discarded_before_the_tool_is_put_away`.
- The keyboard cursor's cross is drawn only while keys are used: `ui-egui/it::words::the_keyboard_cursors_cross_is_away_while_the_pointer_is_used`.
- A sheet's scroll bar has room of its own: `ui-egui/it::words::a_sheets_scroll_bar_lies_beside_its_controls`.
- A missing font is named without the digits of its version, which are on hover and in commands' results:
  `ui-egui/lib::i18n::tests::a_font_is_named_without_the_digits_of_its_version`.
- The status line (`src/panels/status.rs`) gives its room to what was said last. The standing notices are beside it while all fit
  whole; else a button counts them ("1 warning · 2 notices") and lists them, each a Tab stop:
  `ui-egui/it::words::notices_give_way_to_the_tools_hint_and_are_listed_whole`. A file's exact version is in that list only, on
  a line of its own: `ui-egui/it::words::a_missing_fonts_exact_version_is_reached_without_a_pointer`. The list stays open until it is
  dismissed, and the keyboard in it as notices go: `ui-egui/lib::panels::status::tests::the_keyboard_stays_in_the_list_as_notices_go`,
  `ui-egui/it::words::the_notices_list_and_the_layer_tabs_keep_the_keyboard_as_the_window_changes`.
- The canvas keeps its place from tool to tool: a window too narrow for the whole bar of the map kind's widest tool has two rows for
  every tool, a wider one one (`bar_widths` in `src/panels/mod.rs`), so nothing is left out of a bar; what ends a shape stays on one row:
  `ui-egui/it::words::the_canvas_keeps_its_place_from_tool_to_tool`. A new tool with more on its bar moves that width. Every value
  keeps its name, layer tabs drop their pictures where they do not fit, and Layers is on the context bar:
  `ui-egui/it::words::a_narrow_window_keeps_the_names_of_values_and_the_layers_in_reach`.
- A button that opened a panel is ringed; only the tool in hand is filled:
  `ui-egui/it::context_bar::text_on_a_selected_control_has_the_colour_made_for_it`. In the Symbols sheet only a chosen tile
  has its name filled and a tick; the one with the keyboard has a dark ring outside it once a key is used. A sheet's title and Close do
  not scroll, and it opens at its top: `ui-egui/it::words::a_sheet_opened_by_pointer_shows_its_top_and_no_ring_until_a_key_is_used`.
  Its pictures lie on the map's ground colour in every theme.
- A tray tool is named by its label and described by what it does (`src/panels/tool_words.rs`); the command it runs is its node's
  author id, which is not read out: `ui-egui/it::every_tray_entry_maps_to_a_registered_command`.
- The text beside a brush's pointer keeps off the navigator and goes with the first stroke:
  `ui-egui/it::words::the_text_beside_the_pointer_keeps_off_the_navigator_and_goes_with_the_first_stroke`. It covers no part of a map
  wholly in view: `ui-egui/it::words::the_navigator_steps_aside_for_a_map_wholly_in_view`.
- What an empty field shows is fainter than text (`Tokens::hint`, `theme::add_field`) and an example says "e.g.".
- Names a newcomer could not tell apart were replaced in the window only (D284): Paint river (`Brush::River`), River by points
  (`river.draw`), Decorate (`world.dress`), Tidy names (`label.arrange`). The Lake tool has no shore to choose, only
  how ragged its bank is (`ui-egui/it::outline::an_outline_makes_a_lake_that_can_be_coloured`) and how far it wanders, which
  follows the lake's size until one is chosen: `ui-egui/it::outline::a_lakes_bank_wanders_as_its_size_asks_until_a_wander_is_chosen`. The
  shape's sides are thin dashes once the map shows what is made of it, left out along the coast;
  when lakes are on, Outline to land makes one too: Make, then its shores or banks (`ui-egui/it::outline::what_an_outline_makes_is_chosen_before_its_shore`). Search finds a tool
  by the name it had: `ui-egui/it::search::a_renamed_tool_is_found_by_its_old_name`.
