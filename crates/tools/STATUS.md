# fantasymapcraft-tools: Status history

Moved verbatim from the card ([README.md](README.md)) to keep it within its length (R5 CO2a a4).

D181 #451: `object::ListOrder`, `object::important_first` and `object::layer_list_order` order live fill children and grouped objects by descending specialisation count, then the last retained undo step that touched the object (any change, including renames, locks and re-derives), stably on ties. Generic objects ignore recency. Fill specialisations are moved/scaled/variant/pinned flags and own colours (SC5, `tools/it::scatter::a_recoloured_fill_child_is_listed_first_until_its_colours_are_reset`; one each); tombstones follow live objects in their prior order with `include_children`; editor rows hide them. Placed symbols are generic at own scale ×1, no turn, mirror or own colours. Labels are generic at size ×1, no turn, flip, letter-spacing override, offset or non-centred alignment (each counts separately); their chosen preset and anchor are intrinsic; since #659 a stored point turn also counts as a hand change. Recency uses query `Tx::history`, never generations rebuilt on load: it is session-local, rolls back with undo, and falls back to stacking order after reopening or eviction. Ordering changes no document, drawing or undo step. One lazy recency map serves a listing; generic-only groups skip it. Guard: `tools/it::scatter::important_fill_children_follow_overrides_recency_and_reset`. D181 #450: Grouping preserves equal size chains and refuses differing ones atomically; depth-limit and reorder guards cover scale preservation. `layer.set_size_multiplier` changes layers/groups with checked effective sizes and transactional subtree fill re-spacing (locks held and reported). Queries and preview/adaptation stamps include sizes; guards in tests/it/layer_scale.rs. D181 (#425): `map_scale::SPECS` registers `map.set_content_scale`, transactionally re-spacing unlocked fills with one shared bounded/cancellable pre-check/fill work allowance and held/orphan notices; locked fills/layers are held, named in `held` and announced, without blocking the map setting; explicit spacing stays relative, hand sizes set the existing scaled override. `object.transform` also sizes labels and mixed batches (turns and moves since #659), sharing factor checks and label drawing notices. Default ×40 click/box/lasso and adaptive fill size coverage: `tools/it::map_scale::default_scale_clicks_hit_placed_and_filled_symbols_away_from_their_anchors`, `tools/it::map_scale::default_scale_box_and_lasso_use_the_whole_scaled_symbol`, `tools/it::map_scale::default_scale_adapting_fill_respaces_both_ways_and_keeps_a_hand_size`. Guards: `tools/it::map_scale::scale_respaces_both_ways_keeps_hand_sizes_and_undoes_exactly`, `tools/it::map_scale::locked_fills_are_held_and_scale_undo_and_cancellation_are_exact`.
D346: a slot a pack keeps for the maps that have it (`kept_slots`) is drawn there as ever; its copies, and a fill of it arranged again or given its own mix back, stay of it. Nothing newly made is of it, on any map: `symbol.place`, `symbol.swap` to a drawing of it, `scatter.fill`, `scatter.spray` and `symbol.list` refuse it and name the slot to take (`symbol::refuse_kept`), `symbol.list` leaves it out, and `symbol.swap` with a seed gives a drawing of the slot taken instead: `tools/it::kept::a_map_keeps_a_kind_the_packs_no_longer_offer`, `tools/it::kept::a_kept_kind_is_not_given_to_a_map_without_it`. Asked is the pack that gives the slot its drawings on that map, or a picked drawing's own (`symbol::instead_of`, `symbol::instead_of_choice`), never another one loaded: `tools/it::kept::a_pack_retires_only_what_it_draws_itself`, `tools/it::kept::a_retired_drawing_is_known_by_its_pack`. So far the hatched low mountains of before Parchment 13 and Pencil 14.
D217 (#660): `map.set_scale` sets the map scale (symbols and names together) and/or the symbol scale (symbols only) in one undo step, re-spacing unlocked fills as `map.set_content_scale` does and refusing sizes past the drawing limits before anything is staged; `map.set_content_scale` keeps its meaning (symbols ×S, names ×S/24) by clearing both numbers onto the anchor, so the two commands differ: `map.set_scale` never changes the name calibration (on a map anchored at 40, symbol scale 10 leaves names at 40/24), and its summary says so rather than promising the older command's drawing. `map.new` takes either number and `map.describe` reports both. The symbol scale goes to 256, four times what a Battle map has: `tools/it::map_scale::symbols_grow_by_themselves_to_the_symbol_scales_most_on_every_kind_of_map`. Guards: `tools/it::map_scale::symbol_scale_leaves_names_alone_and_map_scale_moves_both`, `tools/it::map_scale::new_map_scales_reach_the_map_at_defaults_and_when_chosen`, `tools/it::map_scale::scales_past_the_drawing_limits_are_refused_with_nothing_changed`, `tools/it::map_scale::a_two_number_scale_change_replays_from_the_journal`, `tools/it::map_scale::an_old_settings_journal_replays`.
D179 (#428): route.draw explicitly defaults curve to smooth; route.edit changes it in one undo step; schemas and object.describe expose it. Snap/join uses drawn spans; selection and adapting-fill bounds include curve departure; object.move preserves it. Guards: `tools/it::line::new_routes_are_smooth_and_curve_edits_change_drawing_and_undo_to_the_same_hash`, `tools/it::line::selection_hits_the_drawn_curve_and_not_the_control_polygon`, `tools/it::junction::a_smooth_route_joins_the_drawn_curve_and_ends_exactly_at_its_junction`, `tools/it::junction::durability::a_curve_edit_survives_journal_replay`.
#449: a junction query (`junction.find`, `junction.join`, a road end that snaps) works out a road's curve only for the segments whose controls come within reach, each charged before it is built: `tools/lib::junction::tests::a_query_pays_only_for_the_curve_near_it_and_before_it_is_built`. A `junction.join` whose roads have more points in reach than one command may pair is refused and says to give a smaller reach: `tools/it::junction::a_join_too_crowded_to_search_is_refused_with_what_helps`. A junction put on a smooth road adds a step on its curve. The curve passes through it but shifts a little beside it, under a sixteenth of the joined segment and never past the steps next to that segment (`lines/it::route::a_step_put_on_a_smooth_route_shifts_it_little_and_only_beside_it`): a road stores only its steps, so the curve cannot be kept exactly without a change of format. A straight road does not move.
D179 (#429): `object.move` translates a selection atomically, carrying fill children (pins, tombstones and hand edits) and complete junctions and joined ends. Partial line-to-line joins or junction selections, mark groups, the frame, locks and map-limit violations refuse without changes. Joins to painted regions or missing objects stay stored and do not block moving: derive draws translated steps and checks shoreline crossings from geometry; away from the lake the river simply ends (an unbroken mouth may be reported), with no extension to the old lake. Guard: `tools/it::move_objects::a_lake_join_or_missing_target_does_not_block_a_river_move`. No format change. Guards: `tools/it::move_objects::a_selection_move_carries_fill_symbols_and_undo_restores_the_exact_hash`, `tools/it::move_objects::refused_moves_change_nothing`, `tools/it::move_objects::durability::a_move_survives_journal_replay`, `tools/it::junction::moving_all_joined_roads_carries_the_junction_and_a_partial_move_is_refused`. Adapting fills recognize a rigid translation and carry placements without scattering again in that transaction; later source edits can adapt them. Move review guards: `tools/it::move_objects::joined_ends_move_together_and_refuse_either_line_alone`, `tools/it::move_objects::realms_rivers_decorations_and_curve_labels_translate_without_reshaping`, `tools/it::move_objects::a_sub_grid_move_commits_nothing_and_has_no_notice`, `tools/lib::scatter::adapt::tests::translation_discovery_refuses_when_its_meter_is_exhausted`. `object.transform` and `object.move` share symbol translation; translation discovery meter errors refuse with the reason instead of re-scattering.
D179 (#427): `object::resolved_name` derives generic fill names with shared `object::slot_label`; `object.list` groups fills and exposes child ids (`include_children` lists live individual symbols). `scatter.update` visibility preserves placements; deleting a fill removes its symbols atomically. Guarded by `tools/it::scatter::two_fills_are_named_and_hiding_or_deleting_one_keeps_the_other`. Generic fill names use the label cut; hand names stay whole (`tools/it::scatter::a_fill_with_many_slots_has_a_short_derived_name_until_renamed`). A locked child refuses deletion naming its fill (`tools/it::scatter::a_locked_child_refuses_deleting_its_fill_by_name_without_changes`). The full 16,384-instance cap deletes, undoes, redoes and recovers with identical stored content (`tools/it::scatter::a_fill_at_the_instance_cap_deletes_undoes_and_redoes`); exact object restores retain ids, names, order and hand edits that the recipe alone cannot reproduce. Lower history limits refuse atomically with a fill-specific reason (`tools/it::scatter::a_fill_refused_by_a_lower_history_limit_names_the_cause_and_changes_nothing`).
D179 (#430): `object::resolved_name` derives label names from text for empty or legacy `Label` names, collapsing whitespace and cutting near 32 characters. A hand-given name of exactly "Label" is read as the default and follows the text. Prefix work stops after the cut; combining diacritics stay with their base (full emoji grapheme segmentation is not promised). Other stored names stay fixed; empty renames remain refused. Queries and editors share it: `tools/it::label::described_label_names_follow_text_until_renamed`.
- D179: new `scatter.fill` and its preview require declared area slots (including pinned symbols); updates and re-derivations keep accepting legacy fills. `tools/it::scatter::new_fills_require_area_slots_but_stored_fills_can_be_derived_again`.

D200 (#571): card corrections checked against current code. Frame decorations are also refused by grouping (`tools/it::group::groupable_takes_symbols_lines_labels_realms_the_compass_and_the_scale_bar_only`). Size changes invalidate preview Keep (`tools/it::layer_scale::a_keep_after_a_size_changed_is_refused`); reset-all clears own colours even without the symbol loaded (`tools/it::symbol::reset_all_needs_no_loaded_symbol`). The whole-drawing check uses `NoProgress`: callback cancellation during that build is not supported or covered by the injected-error unit test.

## 659 name transforms

#659 slice 1: `object.transform` moves, turns and sizes names with symbols; point turns retain their
anchor, curve turns change points about the mean of the stored points (`transform::curve_pivot`), so half
turns come back exactly and other turns to within the grid's rounding.
Curves refuse `rotate_to`/`move_to`; names refuse mirroring. Edits and point moves preserve turns.
Guards: `tools/it::label::point_names_turn_resize_move_and_edit_with_exact_undo_and_reopen`,
`tools/it::label::curve_turns_change_the_curve_about_the_mean_of_its_points_and_undo_exactly`,
`tools/it::label::curve_names_turned_there_and_back_do_not_drift`,
`tools/it::label::names_and_symbols_transform_together_and_a_locked_name_refuses_the_whole_change`.

## R5 EX3: map distance scale

`map_distance::SPECS` registers `map.set_distance`, storing optional `MapSettings::distance` from `unit` and either `per_mu` (`1e-6..=1e6`) or `across` (divided by the map extent's width), or removing it with `clear: true` alone. Writes only `Key::Settings` via `Patch::Settings` with one undo step (no step on a no-op) and changes nothing drawn yet.
Guards: `tools/it::map_distance::set_distance_by_per_mu_and_by_across_agree_and_undo_and_noop_are_exact`,
`tools/it::map_distance::clearing_distance_removes_it_in_one_undo_step_and_absent_clear_adds_no_step`,
`tools/it::map_distance::wrong_distance_parameter_mixes_and_bad_values_are_refused_without_changing_the_map`,
`tools/it::map_distance::distance_change_replays_from_the_journal`.

## #789: a new map's shape

D272: `land.outline`'s `lake` makes a region of the Water layer (no tips or inlets; its stamp and record say so), in `colours` of its own if given: `tools/it::look::an_outline_makes_a_lake_in_a_colour_of_its_own`. Its bank is smooth, or as ragged as `rockiness` says, by a shore of its own (`worldgen::ragged_lake`) that rounds and moves the outline's corners too: `tools/it::land::a_lakes_bank_is_as_ragged_as_asked`.

`finish.frame`'s `corner_kind` (`finish::CornerKind`) is `leaves` (`ornament.corner`) or `stepped`: straight lines, `ornament.corner.stepped` with a
plain frame and `ornament.corner.stepped.double` with a double or a checked one; another style is given its own, of the same seed, or where no
pack has them the old ones stay and it is said. Nothing else moves what a map names:
`tools/it::finish::stepped_corners_follow_the_frames_lines_and_leaves_go_with_all`.

D291: `finish.frame`'s `outside` says whether the map ends at the frame (`paper`, what a new frame gets) or goes on (`map`); a frame there keeps
its own, and the answer names the names it cuts (`cut`; the notice, `finish::CUT_NAMES`, has their ids): `tools/it::finish::a_frame_ends_the_map_unless_told_not_to`. The hit index knows what is cut away
whole (`HitIndex::cut_away`; `cut_away` for objects it does not hold, a name by its letters alone (`letters_of`), not its point nor its pointer line: `tools/it::select::a_name_is_cut_by_the_frame_where_its_letters_are`), and a shape does not select it: `tools/it::finish::a_box_round_what_the_frame_cuts_away_selects_nothing`. D292: `look.outline` gives the
names of one text style an outline of the map's own, but for names with one of theirs (those in `follow` give it up), says how many changed, and `label.edit` takes `halo` by itself:
`tools/it::look::the_outline_of_a_text_style_is_the_maps_own`. An outline has a colour too (`halo_colour`; `look.outline`'s `colour`), and `label.restyle` and `object.restyle` lead to `finish.title` for a title: `tools/it::label::an_outline_has_a_colour_of_its_own_by_name_and_by_style`.

D272: `route.draw` and `river.draw` take `colours` by role, given in the same step, and `object.restyle` leaves objects without the role as they are, in `without`, refusing only when none has it: `tools/it::look::lines_are_drawn_in_colours_of_their_own_in_one_step`. `label.add` takes a `size` in map units and answers with one: `tools/it::label::a_name_is_placed_at_the_size_it_is_to_have_on_the_map`. A stroke's samples without a scale have 1.

D272: `symbol.place`'s `more` places the same symbol at many points in one undo step, each with a rotation, scale, mirror or seed of its own if given, a slot's variants differing by `seed_for`: `tools/it::symbol::a_symbol_is_placed_at_many_points_in_one_step`. Beside streets each faces its own, the streets read once: `tools/it::facing::houses_placed_together_each_face_their_street`. An edit that names several ids under one name answers with all of them under the plural (`ids.objects`).

`map.new`'s `shape` (square, A4, Letter, 4:3, 16:9, 21:9; the longer side kept, so the scales too; `upright` stands it on its shorter side) makes maps every tool takes: `tools/it::map_scale::a_new_map_takes_a_standard_shape`.

## R5 EX3: the scale bar and the frame

`finish.scale_bar` puts the map's one scale bar on its Finish layer, or moves and changes it, in one undo step. Its length is given in the map's unit (`map.set_distance`, needed first); a new bar takes a round distance of at most a quarter of the map's width. Stored is the length in map units, so the figures stay true, though perhaps not round, when the map is said to measure something else. `finish.frame` puts the map's one frame round its page (plain, double or checked), or changes it; it needs no distance; its `thickness` (#788; 0.25 to 8, 1 as the style is made, which is then not stored) grows inwards: `derive/it::finish::a_frames_thickness_grows_inwards`. Its `corners` (D290) are none or the ornament of the slot `ornament.corner`, `corner_seed` choosing the drawing and `corner_size` its size, half to twice what the frame asks; from another pack than the look's, that is said, and where no pack the map draws from has one for its kind (a City map today) they are refused: `tools/it::finish::a_frame_gets_corners_in_one_step_and_keeps_them`, `tools/it::finish::corners_are_borrowed_and_said_or_refused`. Guards: `tools/it::finish::a_map_has_one_frame_that_keeps_what_it_is_not_told`, `tools/it::finish::the_scale_bar_measures_what_it_says`, `tools/it::finish::a_map_has_one_bar_that_keeps_what_it_is_not_told`, `tools/it::finish::a_bar_the_map_cannot_have_is_refused_and_changes_nothing`.

`finish.title` (N-W-22) puts the map's one title box on its Finish layer, or moves and changes it: its text (the map's own title when new; its own afterwards, so renaming the map leaves it), a smaller line under it, a border, a size and a text style (the look's ordinary one, `names.default`, when new). A new one is sized for its text to take at most about a quarter of the page's width, its panel's room included (`TITLE_WIDTH`), by how many letters it has (a command has no fonts to measure with), at the size its layer draws names; one too long for the page at the smallest size is said. It moves and groups like any object and is not duplicated. `tools/it::finish::a_map_has_one_title_box_that_keeps_what_it_is_not_told`, `tools/it::finish::a_new_title_box_fits_its_page_or_says_it_may_not`. Its `weight`, `colour`, `outline`, `outline_colour` and `panel` are kept when not told and taken back by name: `tools/it::finish::a_titles_lettering_is_kept_and_taken_back_piece_by_piece`.

`finish.travel_grid` (N-W-16, `src/travel_grid.rs`) lays a World map's travel grid or changes it: a setting of the map, not an object, so its lines catch no click. A cell's size is given as a distance in the map's unit or in map units; a new grid's is round, and one too fine for the page is refused with the least size that is taken. It is moved by `offset` or `offset_distance`, or started within the frame (`at_frame`, `derive::frame_inside`; D333): `tools/it::travel_grid::a_travel_grid_is_moved_and_started_at_the_frame`. Guards: `tools/it::travel_grid::a_map_has_one_travel_grid_that_keeps_what_it_is_not_told`, `tools/it::travel_grid::a_travel_grid_that_would_not_be_drawn_is_refused_with_one_that_would`.

`map.measure` (N-W-12, N-B-10, `src/measure.rs`) reads only. `Scale` is what a map measures in: its `map.set_distance`, or on a Battle map its cells and their unit, 5 feet when none is stored (D13). A closed way's area counts ground it goes round twice once (`MultiPolygon::from_loops`). A realm is its shape on land without the map's painted water, of which only the regions near it are read (`dress::dry_land`). Working one area out has a budget (`budget`), so a way that crosses itself without end is refused: `tools/it::measure::a_way_that_crosses_itself_without_end_is_refused_and_a_long_one_measured`. The editor calls the same functions: `tools/it::measure::a_way_and_an_area_are_measured_in_what_the_map_measures`, `tools/it::measure::a_battle_map_measures_in_cells_and_feet`, `tools/it::measure::a_realm_is_measured_on_land_without_its_lakes`.

R5 CO2b (E2.7): `object.move` moves land and water whole (`Painted::moved`, journalled as `PaintedMove`); what stands on
it stays unless it is named too, and a move past the map's limits changes nothing. Deep edits, settling and new strokes
afterwards give what doing them first and then moving does: `tools/it::move_land::moving_a_landmass_moves_every_entry_and_its_outline_exactly`,
`tools/it::move_land::land_moves_with_the_selection_or_not_at_all`,
`tools/it::move_land::land_moves_only_where_its_strokes_can_still_be_edited` (`Tx::painted_extent`: the strokes' bodies count,
an eraser's too),
`tools/it::move_land::durability::a_moved_land_its_undo_and_its_redo_survive_a_crash`. Mark groups do not move yet, and
neither does one island of a landmass of several.

D239 RP2d: a rolled sheet is exported rolled when the whole map is: `tools/it::paper::a_rolled_sheet_is_exported_rolled_and_a_part_of_the_map_flat` (the result says `rolled`, the roll is not said to be missing; the same area asked for as a part is drawn flat, says so and looks different; a whole map larger than `render::rolled::MAX_ROLLED_PIXELS` is written flat and says so, not refused). A new roll leaves the whole map in sight (`paper.roll`'s `whole_map`, D330), and then what is exported is larger than the page by the rolls: `tools/it::paper::a_whole_map_is_exported_with_the_rolls_beyond_it`; without them where they make it too large: `tools/it::paper::a_whole_map_as_wide_as_a_picture_can_be_is_exported_without_its_rolls`.

## D203: names find room

`label.arrange` moves names at a point that cover another name or a symbol placed by hand (or lie along much of a
coast, a road or a border) to the nearest place where they cover less, in one undo step; the module doc of
`crates/tools/src/label_arrange.rs` has the costs. A name with little under it, a locked one and one along a curve stay, and
where every name found room a second run moves none: `tools/it::label_arrange::names_that_cover_something_find_room_and_the_rest_stay`.
A town's name stays nearest to its town: `tools/it::label_arrange::a_name_stays_with_its_own_symbol`. Names asked for by id,
refusals, the page's edge and the names reported as crowded still:
`tools/it::label_arrange::only_the_names_asked_for_move_and_never_off_the_page`. A World road (`derive::build::is_road`: a road
or trail) is in a name's way, across it as along it, weaker than a symbol (`ROAD` per text height covered, at most `ROAD_MOST`),
and never makes a name crowded: hemmed in by roads, a name stays on one and is not reported (the coordinator's crossings job;
before it a name might lie across a road):
`tools/it::label_arrange::a_name_moves_off_a_road_where_it_can_and_a_road_is_no_symbol`. Hundreds at once:
`tools/it::label_arrange::hundreds_of_names_are_arranged`. Names are measured as drawn, so one in a
hidden layer, or with no font, is left and counted. Not yet: painted marks are not seen.

## R4 K2: the map's look

`look::SPECS`: `look.list` and `look.apply` (`crates/tools/src/look.rs`; `look::offered` lists them for a panel). A look applied is
stored in the map (every group of its `MapLook`, its pack listed) in one undo step, and the map is drawn in it, the look's own pack
asked first for a symbol placed by slot; no object changes, and undo brings back the same drawing:
`tools/it::look::a_look_applied_draws_the_map_and_one_undo_puts_the_old_one_back`. It stays with the map; a look no loaded pack has,
or one drawn from another version of its pack, is said by every list: `tools/it::look::a_look_is_kept_with_the_map_and_a_missing_one_is_said`.
A map with a pack that is not here is opened, seen, edited, exported and saved with all it names, and is as it was once the pack is
there (D328): `tools/it::absent::a_map_keeps_what_it_names_of_a_pack_that_is_not_here_through_edits_and_saving`.
Symbols picked by hand and objects' own colours stay and are counted: `tools/it::look::look_apply_counts_what_stays_and_refuses_looks_it_cannot_draw`.
Scales are checked on the look's own symbols: `tools/it::look::sizes_are_checked_on_the_looks_own_symbols`. A land's held drawing
is made again for another look: `engine/it::looks::a_map_drawn_in_another_look_has_its_lands_water_line_made_again`.
The space a fill gives a symbol is the first loaded pack's, whatever the look, so a change of look never moves a fill's symbols.
World Pencil's Graphite look is loaded by every host; its theme says which of its drawings fill a map's slots:
`tools/it::look::pencil_draws_a_map_made_in_parchment_with_its_own_places`. Its Ink look is the same drawings in near-black, their tone as dots:
`tools/it::look::pencils_ink_look_draws_the_same_symbols_with_dots_alike_at_every_size`.
World Marker (D279) is a third World look, black and white after the owner's own hand-drawn map; it replaces none and a new map's look
stays Parchment: `tools/it::look::marker_draws_a_map_in_its_own_drawings_and_leaves_it_as_it_was`.
The editor chooses looks in the Paper tab's Look sheet and, for a new map, on the Start screen (`look::offered_new`;
`ui-egui/it::start::a_look_chosen_on_the_screen_is_the_pictures_and_the_maps`).
Not there: a look for some groups only, a theme's `extends` chain for slots, resetting own colours.

## D257: Lex Gwyndor

Every face a host pack's text style names is one a font build gives, by family, version and hash: the craft-fonts faces
of `platform::LABEL_FONT_HASHES` and the faces kept here (`platform::KEPT_FACES`: Lex Gwyndor, which the Pencil theme names first, and Stone and Timber's two, D264):
`tools/it::packs::every_face_a_host_packs_text_style_names_is_one_a_font_build_gives`.

## #653: a one-sample spray

#653: one/equal samples spray and preview a masked half-width disc, with a centre fallback at positive density: `tools/it::scatter::a_one_sample_spray_previews_and_commits_a_disc`.

## Moved

#871, terraced rows, is in city's companion (`crates/city/STATUS.md`); the Battle commands are in battle's (`crates/battle/STATUS.md`).

## N-S-35: objects between maps

`src/copy_paste.rs`: `object.copy` gives objects as an arrangement, data that names nothing of its map; `object.paste` places it in any map of the same kind. Both use `object.duplicate`'s copying rules (`object_edit::copy_of`), and a paste checks what it is given as a stored map's contents are, so an arrangement may come from anywhere. What was copied keeps its layer, order and distances, a province its realm when both were copied: `tools/it::copy_paste::a_copy_goes_into_another_map`, `tools/it::copy_paste::a_province_copied_without_its_realm_is_a_realm`; a Battle map's things keep to a grid of the same cells, and one of other cells is said: `tools/it::copy_paste::what_stood_on_the_grid_does_after_a_paste`; a name's text style the map's look has not becomes one it has, said: `tools/it::copy_paste::a_name_takes_a_style_the_map_has`; what a map cannot hold is refused whole, naming the thing: `tools/it::copy_paste::an_arrangement_this_map_cannot_hold_is_refused_whole`, `tools/it::copy_paste::provinces_no_command_would_make_are_refused`, `tools/it::copy_paste::symbols_this_map_cannot_draw_are_refused_wherever_they_stand`. Not carried: painted land and marks, whole fills and road joins. `layers` names the user layers they go into, at most one in a core layer: `tools/it::copy_paste::a_paste_goes_into_the_layers_named`.

## What an agent was not told (D272, run 3)

An agent drawing a whole map through MCP alone found answers that hid what happened. A name that runs past the edge of
the page says it is cut off there (`src/label.rs`): `tools/it::label::a_name_past_the_edge_of_the_page_says_it_is_cut_off`. An
item named without its pack comes from the map's look's own pack first:
`tools/it::symbol::an_item_without_a_pack_comes_from_the_maps_look`. `symbol.list` gives the size of each drawing, not of its box,
and marks the development pack's plain shapes as `placeholder`: `tools/it::lists::every_symbol_listed_can_be_placed`. A fill's row in
`object.list` counts its children and lists the first 64 of their ids unless `include_children`:
`tools/it::scatter::a_large_fills_row_counts_its_children_and_lists_the_first`.

## dev-world

Our placeholder shapes (D328): no new map names them, is offered them or can be given them by a command (`packs::filled_from`, `packs::offered`), and maps from development
that name them have them still: `tools/it::look::a_new_map_does_without_the_development_shapes_and_an_old_one_keeps_them`. Only the kind
`forest.tree` is theirs alone; our packs have `tree.broadleaf` and `tree.conifer` for it.

## basics

`packs/basics/` (M3) is what every new map names beside its look's packs: the three land brushes the window's shores paint with (`land-beach`,
`land-ragged`, `land-rocky`), the papers (`plain`, `aged`, `rolled`) and the plain letters. They are the same as in `shores` and the
development pack, which it stands in for: `tools/it::packs::basics_has_the_brushes_papers_and_letters_there_were`. Those two are loaded still, for
the maps that name them; a map that names `basics` and not them is given nothing more from them (`engine::looks::left_behind`), so that it
lists every pack its brushes are from: `tools/it::look::a_new_map_takes_brushes_and_papers_from_basics_and_an_old_one_from_the_packs_it_names`.
Not in it: `land-rough` (`land-rocky` under another name) and the ink brushes `solid-rough` and `dry`, which no window offers. A newer
version keeps all it had (docs/map-format.md 4.4).

## Symbols picked from an earlier version of a pack (#992)

`symbol::pinned` finds a symbol a map names by its exact drawing, through `pack::resolve_item`: drawing, `symbol.used`, colours,
swaps, fills and sprays laid again, area checks and the town's landmarks agree. What the map names stays until a person picks again:
`tools/it::packs::a_symbol_picked_from_an_earlier_version_is_drawn_from_the_newer_one_only_when_it_is_the_same`.
A symbol picked now comes from the version the map lists while it is loaded, else from the newest (`find_item`), and names that one.

`look.list` and `look.apply` do the same: on a map whose version of a pack is not loaded, that pack's looks are listed, the map's own as
current, and applying one names the loaded version with the map, says so and is one undo step:
`tools/it::look::a_look_applied_on_a_map_from_an_earlier_version_names_the_loaded_one`. Another pack's look leaves the listed version.

A drawing the newer pack declares in the place of the map's is shown for it (`Resolved::Art { redrawn }`), said once with the count and
the kinds (`Notice::Redrawn`), and `symbol.renew` has the map name every such symbol as it is drawn now, in one undo step that changes
nothing on the picture: `tools/it::packs::symbols_drawn_anew_take_the_place_of_the_ones_a_map_names_and_it_is_said_once`. No house, fill or
tower is worked out for it, and a town left undone stays marked so (`Tx::changes_nothing_drawn`):
`tools/it::houses::renewing_the_names_of_a_streets_houses_leaves_the_town_as_it_stands`. Every pack content
with symbols that main has carried is a row of `tests/it/carried.rs`, and every symbol of each is shown by the pack carried now, but
for those a row names with the reason: `tools/it::carried::every_symbol_of_every_pack_ever_carried_is_shown_by_the_pack_carried_now`. A pack
raised to a new version adds its row, and takes out what its record now covers: `tools/it::carried::every_pack_with_symbols_carried_now_is_recorded`.

## Colours in a mix

A symbol of a mix may be given `colours` by role (`scatter.fill`, `scatter.update`, `scatter.spray`), refused where no drawing of it paints the role
(`src/scatter.rs`'s `style_of`), and for houses. Each symbol placed wears its item's as colours of its own, so drawing, looks, copies and exports know
nothing of mixes. When a fill is derived again (`recoloured`) those that are not by hand follow the mix, in place; one that is pinned or held by a lock
stays as it is. `object.restyle` marks a fill's symbol as coloured by hand (`PlacementOverrides::coloured`) only where the mix gives colours, else
any colours of its own are by hand as before; a reset is by hand too, of a symbol that has none yet as well:
`tools/it::scatter::a_symbol_reset_before_its_mix_has_colours_keeps_the_looks`. `scatter.release` gives it the mix's again. `look.keep_colour` with `follow` repaints the mix with the
symbols. `tools/it::scatter::a_mixs_colours_are_worn_by_its_symbols_but_those_coloured_by_hand`,
`tools/it::scatter::a_fill_that_adapts_gives_its_mixs_colours_and_keeps_those_by_hand`,
`tools/it::scatter::a_mixs_colours_go_with_a_copy_and_follow_the_palette`,
`tools/it::scatter::a_paste_in_another_map_keeps_the_mixs_colours_and_those_by_hand`, `tools/it::look::another_look_keeps_a_mixs_colours_and_those_by_hand`, `tools/it::scatter::sprayed_symbols_wear_their_mixs_colours`,
`tools/it::scatter::colours_a_mix_cannot_have_are_refused`. `scatter.update` changes the mix a fill has
by place: `symbols` (which of its own symbols, one named twice standing twice), `weights` and `colours`, the exact drawings kept:
`tools/it::scatter::a_symbol_stands_twice_in_a_mix_in_two_colours`. It says how many symbols keep colours given by hand.

## Rough edges

`biome.paint` takes a `roughness` (0, the round brush's edge, when left out) and a `seed` (the map's when left out): the stroke's
outline is moved in and out by `worldgen::rough_edge`, by up to half the radius, before it is added or cut. It is part of the area
stored, so the map file has no field for it. The same stroke again changes nothing, and it is one undo step:
`tools/it::biome::a_rough_edge_wanders_about_the_round_brushs_and_is_the_same_again`. What it cuts and what it adds follow one edge, so
no bare ground shows between, and Erase takes it too:
`tools/it::biome::a_rough_stroke_leaves_no_bare_ground_in_what_it_replaces_and_an_eraser_can_be_rough`.
Erasing with a `layer` takes from that user layer alone: `tools/it::biome::erasing_keeps_to_the_layer_named`.

An old paper keeps a straight, whole edge unless `edge_jaggedness`, `edge_wear` or `burn` tears it (paper recipe 10). On a sheet of an
older recipe age still tears it, and `paper.adjust` then says to set the paper again:
`tools/it::paper::an_old_papers_edge_is_straight_unless_an_older_recipe_made_it_and_that_is_said`.

## A pack that is not here

A map opened without one of its packs loses nothing (D328). What another pack could put right (`crate::wanting`: a pack or version not here, two that
disagree, a slot none has) waits; what none could (its very pack has no such symbol) ends as any fault: `tools/it::adapt::only_what_a_pack_could_put_right_waits`.
- **A fill** whose mix has such a symbol waits (`dependents::Waits`): it stays as it stands, goes on adapting and is no longer settled, so the first
  edit it is due in with the pack here derives it whole; it is never switched off meanwhile, for want of work either. Each edit's `not_adapted` lists
  it; the person is told once in a session for each missing drawing: `tools/it::adapt::a_fill_whose_pack_is_not_here_waits_for_it`,
  `tools/it::adapt::a_fill_that_waits_is_kept_when_the_edits_work_runs_out`.
- **What a fill keeps off** without a drawing takes no known ground: the fill is arranged as if it were not there, its settled mark holds which those were,
  however far off (`scatter::settled_against`), and it is derived whole by the next edit near it once they are drawn:
  `tools/it::adapt::a_fill_gets_off_a_town_whose_pack_comes_back`, `tools/it::adapt::a_fill_gets_off_a_town_far_larger_than_any_drawing_here`,
  and the look at those far off takes no work from the edit: `tools/it::adapt::many_kinds_far_away_take_no_work_from_an_edit`.
- **A town** with a kind that waits stays as it stands (not laid out again from the kinds left), and a wall with such a tower or gate; said once, and
  again when the edit asked for houses (`houses::town::asks`): `tools/it::houses::a_town_whose_pack_is_not_here_waits_for_it`. One that lacks another
  drawing it is built from or keeps off is laid out about each edit as ever, with what it lacked kept beside its mark (`doc::MapSettings::houses_lacking`), and whole once that
  changes: `tools/it::durability::what_a_town_lacks_is_journalled_checkpointed_and_undone`. A river's joins ask no pack.
- Weak: a fill whose symbol another pack draws in its pack's absence is arranged by that one's size, and whole again when its own is back. One missing
  kind makes the whole town wait.

## What the tools say

- `look.list` says what our looks' drawings are like in a sentence (`drawings` in `crates/tools/src/look.rs`: a new look of ours needs one) and what
  names are lettered in; `look.text_styles` says it for each style: `tools/it::look::a_look_listed_says_what_its_drawings_and_lettering_are_like`.
- Names are no layer to keep to or off: `scatter.link` refuses one, and a fill made or derived with one says what keeps clear of them, `places`
  (below): `tools/it::adapt::a_fill_keeps_off_names_by_a_setting_and_not_by_their_layer`.
- `places` of `scatter.fill`, `scatter.update` and `scatter.spray` (`doc::FillArea::off_places`; `src/scatter/stands.rs`, `Off`): whole symbols stand
  clear of every settlement, landmark and other single thing on a World map, in any layer, by all that is drawn of it and a little room, and of
  its names. On by default for a fill told nothing to keep to or off, and in the editor's strokes; what a dressing lays goes without, as it was.
  A name's place comes from its letters, each as wide as in the widest of the looks' faces, and its style's size (`strips`), not the fonts, so
  it is alike on every computer and no narrower than drawn, on past a short curve's ends too:
  `tools/it::stands::a_wood_stands_clear_of_all_of_a_name_however_wide_it_is`; one far off costs a look, a near one what it is long, once:
  `tools/lib::scatter::stands::tests::a_far_name_costs_a_look_and_a_near_one_what_it_is_long`; an adapting fill
  follows it as it does a town. What stands there is never moved. A stroke of 600 symbols takes 6 ms more on a map of 3,300 objects:
  `tools/it::stands::trees_and_mountains_stand_clear_of_places_and_names`, `tools/it::stands::a_wood_makes_way_for_a_name_and_follows_it`.
  On a City map it does nothing to a fill: `tools/it::stands::a_park_told_to_keep_off_places_stands_as_one_that_is_not`. Of `scatter.spray` it keeps
  symbols there off every building set by hand in Ground, by its footprint (`Off::built`; a tree, bush or hedge is none), also one that may fill
  areas: `ui-egui/it::city_brush::a_house_in_ground_that_may_fill_areas_is_kept_off_too`. A stroke keeps off the masonry of the town walls in a layer
  named, too (`GroundPlan::town_walls`): `ui-egui/it::city_brush::trees_keep_off_a_town_wall_and_a_river`. It reads and counts those near it alone, and
  of the others their box: `tools/lib::scatter::sources::tests::a_stroke_reads_and_counts_the_town_walls_near_it_alone`; beside 300 far walls of 4000
  corners each a preview takes 2 ms. A fill keeps off neither: its trees may stand on such a building or on a wall between its towers and gates.
- `colour` of `symbol.place` and `scatter.spray` is the symbol's body (`derive::main_role`, #1017), a mountain's or hill's ground and a tree's foliage among them, the shaded side as much darker as the
  look's is (`derive::main_colours`; a look's dotted or translucent shade is left): `tools/it::look::a_colour_for_what_is_placed_paints_each_symbols_main_colour`; it follows a kept colour whole: `tools/it::look::a_mountains_shaded_side_follows_the_kept_colour_it_was_made_from`; and when asked (`with_shade` of `object.restyle`, which Properties asks, `colour` of a mix's symbol, which goes by what the map's look draws the slot with: `tools/it::body::a_mixs_colour_goes_to_the_body_the_look_draws`) a colour given to its main part, unless the shade was given one by itself (`derive::shaded_sides`): `tools/it::look::a_shaded_side_follows_its_main_colour_unless_it_was_given_one`.
- `label.add` and `label.move` along a curve answer the name's `length` and the `curve_length`, and with `centred` carry a short curve on at both
  ends in its own bend (an eighth of a turn at most): `tools/it::label::a_name_is_centred_on_a_curve_however_long_it_is`.
- The samples of a `synthetic` path need no `t_ms` (all or none): they are timed at one pace (`engine::tools::brush::{paced, times}`):
  `tools/it::biome::a_synthetic_path_needs_no_times`.

## The packs the program carries are read at once

`packs::host_packs` gives all who ask the same packs, shared; it reads those with drawings the first time each on a thread of its own, as far as the computer runs that many at once
(`base::parallel::Threads`: a browser reads them on its one). They are kept for the process as before; their order and the first refusal are
those of reading them one after another, and a panic while one is read is a refusal that names it:
`tools/lib::packs::tests::packs_read_at_once_give_each_its_own_and_a_panic_is_a_refusal`. Shapes are still all read at the start.

## River ends, banks, bridges and room for roads

- `src/joins.rs`: a river's end that joins a river or a lake is let into it by `river.draw` and `river.edit` (its step moves to the middle of the river, or
  into the lake; `let_in` in the outcome), or refused with how far it is: `tools/it::joins::an_end_that_joins_a_river_lies_on_its_middle`,
  `tools/it::joins::an_end_that_joins_a_lake_lies_in_its_water`. A river drawn into another joins it, but not at its tips.
  An end short of any water joins the river or lake nearest it when it is given a `snap`, each end by itself, by `river.draw`, `river.edit` and `river.brush`;
  the mouth is the end at the sea, else in a river, else in a lake, the larger of two, whichever was drawn first; water that land lies all
  round is a lake, though it is cut out of the land as the sea is (`joins::enclosed`), but for an end given by name:
  `tools/it::joins::a_river_out_of_a_lake_flows_to_the_sea_drawn_either_way`, `tools/it::joins::an_end_short_of_water_joins_it_within_its_reach`,
  `tools/it::joins::an_end_beside_another_rivers_tip_does_not_join_it`, `tools/it::joins::a_brushed_river_joins_the_river_it_ends_in_or_near`,
  `tools/it::joins::a_river_dragged_into_other_water_has_the_mouth_of_one_drawn_there`. What keeps off water keeps off it as it is drawn, so a river that
  is narrowed into one that changed counts as changed too (`joins::redrawn`): `tools/it::joins::a_fill_follows_a_rivers_end_as_the_river_it_ends_in_changes`;
  a preview's stamp holds every river such a one is drawn by (`Reads::stamp`): `tools/it::joins::a_preview_beside_a_river_is_stale_once_a_river_on_from_it_changes`. In the same step as an edit
  (first of `houses::adapt`'s dependents), a river follows the water it joins, an end whose water is gone is free, and a road forgets a river that is gone:
  `tools/it::joins::an_end_follows_the_water_it_joins_and_is_free_when_that_is_gone`. A road's `joins` stays a reference.
- Codex's review of it: each river comes after everything it joins, whatever was drawn first (`in_order`): `tools/it::joins::a_river_follows_after_everything_it_joins_whatever_was_drawn_first`.
  A round of rivers is refused, and in a file its ends stay: `tools/it::joins::rivers_do_not_go_round`. Who follows is looked up once, in the step's work, and what does not fit is
  told in one notice: `tools/lib::joins::tests::finding_what_follows_is_paid_for_and_linear_and_what_does_not_fit_is_told`. By itself a river joins only one that is seen:
  `tools/it::joins::a_river_joins_by_itself_only_one_that_is_seen`.
- A new river that comes out of a lake (the end that is not its mouth) starts with 0.4 of its mouth's width (a stored `taper` below 0), unless it is
  given a taper; one from a spring starts as a point (`river::out_of_a_lake`): `tools/it::joins::a_river_out_of_a_lake_starts_with_width`. An edit leaves the taper.
- `river.edit`'s and `river.draw`'s `bank`: `tools/it::joins::a_rivers_banks_are_given_and_taken_back`. `route.edit`'s and `route.draw`'s `bridges`, for all or for one
  river: `tools/it::joins::a_roads_bridges_are_sized_all_or_over_one_river`; a copy keeps the size for all.
- `roads` of `scatter.fill`, `scatter.update` and `scatter.spray` (`doc::RoadRoom`): whole symbols off the roads a fill keeps off, a new one's usual, or
  their feet. A road of dashes alone counts as wide as they are; before, nothing kept off one. A stored fill that says neither is arranged as it was:
  `tools/it::joins::a_fill_keeps_its_symbols_or_only_their_feet_off_a_road`.
- Whole symbols kept off water are kept off the line of its bank too, half as wide as that is past the water (`sources::bank_of`):
  `ui-egui/it::fill::a_tree_beside_a_wide_bank_stands_clear_of_it`. A river without a width of its own (`bank_mu`) and a lake count for a fill as
  wide as the look drew them when it was made (`FillArea::bank_mu`, absent for 0.15; `sources::drawn_banks`; of the packs here Marker draws 4 and Pencil
  0.8), so it moves for no look: `tools/it::joins::a_fill_keeps_the_width_of_the_banks_it_was_made_beside`. A stroke's symbols are stored where they
  stand, so it keeps off the line as the look draws it then: `tools/it::joins::a_stroke_stays_off_the_line_of_a_bank_as_the_look_draws_it`. A preview's
  stamp binds the width (`bound_banks`).
- A stroke (`scatter.spray`) with something to keep off works out the ground about itself only (`sources::Close`): lines that come
  nowhere near are passed over by their steps, a road is built along the stretches near it, rivers and bands are kept once laid out (`derive`'s
  `laid_river`; `line::BANDS`, at most 8 MiB a process, 2 MiB in a browser, in no session's memory account either), and only edges near it are swept: `tools/lib::scatter::sources::tests::a_strokes_ground_costs_what_is_near_it_and_not_the_map`.
  It is swept by the symbols' own outline of few corners (`sweep_by`), not their box and their footprint's circle beyond it, as a fill's still is:
  `tools/lib::scatter::sources::tests::a_mountain_is_kept_off_water_by_its_slopes_and_not_its_box`. What falls on water or a road stands beside it, on the
  stroke's side (`scatter::spray_aside`): `tools/it::joins::a_stroke_beside_a_river_gives_mountains_beside_it`. One that places nothing says why (`none_fits`).
  The swept edges are not united: `scatter` asks them one by one, with what it keeps of small cells (`shape::Hulls`, `Outlines`), and places what it did when
  they were (400 strokes in the test, 60,000 once: not a symbol elsewhere): `tools/lib::scatter::sources::tests::a_strokes_ground_asked_in_parts_is_what_it_was_united`.
  What a stroke or a fill places goes on the map in one go (`Tx::apply_all`, `Patch::apply_all`), and a preview lays it on a copy only where a fill may
  be re-arranged for it (`adapt::any`).
- `water` of the same commands (`doc::FillArea::water`), a choice of its own for the rivers and lakes kept off: whole symbols in a new fill or spray; a
  stored fill that does not say keeps their feet off, as it was arranged: `tools/it::joins::a_fill_keeps_its_symbols_or_only_their_feet_off_water`. Water's
  outline is followed only as closely as the symbols are large (`scatter::sources`' `swept_water`), some sweeps united at a time and only those near the fill or the stroke, so a long river beside large symbols is no more
  shapes than the budget takes: `tools/it::dress::a_large_map_is_dressed_within_what_one_deletion_removes`.
- A new river's banks are thin but seen where the look draws a hairline (World Parchment), unless it is told (`river::new_bank`: `river.draw`, `river.brush`,
  `world.dress`): `tools/it::river::a_new_river_has_banks_that_are_seen`.
- `route.restyle` (`src/line_restyle.rs`): widths in percent of what is usual for each kind, one width all along, the class, banks and bridges for several rivers and
  roads in one undo step, each as `river.edit` or `route.edit` makes it: `tools/it::line::several_lines_are_restyled_as_one_by_one_in_one_step`.
  The road network is read once and settled once however many roads there are: `tools/lib::junction::tests::many_roads_are_restyled_with_one_reading_of_the_network`.

## A range of mountains

With no spacing given, mountains (slots of `terrain.mountain` and `terrain.range`) stand in rows that overlap, the nearer in front, however steep or
broad they are drawn (`scatter::own_spacing`); barrels, boulders, crates and sacks stand at under half the side-by-side
spacing, a few touching, as in a full store; other symbols, rubble among them, stand side by side. A lower density first spreads a range or a
store out until its symbols stand side by side, then leaves places empty. Fills and sprays already made keep their spacing. `scatter::density_of` and `scatter::spread_of` say a stored
fill's density beside that and what `scatter.update` takes for another: `tools/it::scatter::mountains_overlap_in_a_range_unless_a_spacing_is_given`,
`tools/it::stands::a_full_store_stands_close_and_a_stored_fill_stays_as_it_was`.

## A title box stays on its page

`finish.title` with a new size or text and no place moves a box that reaches past the page's edge in, as far as it takes:
`tools/it::finish::a_title_box_of_another_size_stays_on_its_page`.

## Rubbing out

`object.erase` and `object.erase_preview` (`src/erase.rs`) take the placed symbols of one user layer that a round brush passes over, by the
foot: of the kinds named, or of every kind when that is said. Locked and hidden ones stay and are counted, and so do a group's and another
layer's; roads, rivers and names are never taken. A fill's symbol leaves its place empty. One undo step:
`tools/it::erase::a_stroke_takes_what_stands_under_it_of_its_kind_and_layer_and_nothing_else`,
`tools/it::erase::a_fills_symbols_stay_gone_and_what_is_locked_or_hidden_stays`,
`tools/it::erase::groups_and_other_layers_fills_stay_and_one_undo_brings_all_back`,
`tools/it::erase::thousands_go_in_one_undo_step`. With `only`, of those the ids a preview named, so nothing put there since goes:
`tools/it::erase::a_stroke_kept_to_what_was_shown_takes_no_newcomer`.

A point query finds a symbol by what it draws; one whose box alone is there comes after what is drawn there. `HitIndex::followed` makes an
index of the one before where only placed symbols changed, and answers as one built whole:
`tools/it::select::an_index_that_follows_changed_symbols_answers_as_one_built_whole`, after any row of edits and undos, over symbols in
colours of their own too (`derive::styled_instance_list`): `tools/it::select::after_any_edits_an_index_made_of_the_one_before_is_one_made_anew`.
A symbol whose foot melts into its ground is found by its shape as any: `tools/it::select::a_mountain_that_melts_into_its_ground_is_found_by_its_shape`.

What is selected or under the pointer is marked by the edge of what a person sees of it, once (D334; `src/interact/mark.rs`, `HitIndex::outlines_of`): not
its stones, boards, tufts, furrows, dashes or soft bands, nor what a clip hides (a floor's boards past its walls, a biome at sea):
`tools/it::marked::a_thing_is_marked_once_and_only_where_it_is_seen`. A Battle map's rooms by their walls' outer edge and their openings:
`tools/it::marked::rooms_are_marked_by_their_outer_edge_and_their_openings`. The box a menu or a search result keeps to is as large as the mark.
A mark is of the parts' shapes, never their boxes (`tools/lib::interact::mark::tests::parts_are_told_apart_by_their_shapes_not_their_boxes`), ends at a
coast, the paper's edge or a frame that ends the map, where a thing wholly past it has none (`tools/it::marked::a_mark_ends_with_the_map`), and is kept
only when whole (`tools/lib::interact::mark::tests::a_mark_cut_short_is_the_whole_outline_and_not_kept`). A symbol is marked by the box round what it
draws, not its symbol's own: `tools/it::marked::a_prop_is_marked_by_the_box_round_what_is_drawn_of_it`.

## Turning and resizing

`object.transform` (`src/transform.rs`, `src/transform/carry.rs`) takes every kind but the frame, painted marks and a Battle map's walls, up to `MAX_CARRIED` objects, one undo step; what
goes with them is what `object.move` takes. All of a map goes round one point as one drawing: `tools/it::resize::everything_selected_turns_and_grows_as_one_drawing`.
Land is `brush-model`'s `Painted::carried`: its coast point by point, its strokes made the base's runs, so each piece keeps its brush, seed and roughness in map units:
`tools/it::resize::land_is_turned_and_resized_with_its_coast_as_it_was_drawn`. Its small notches are others than before, as the edge's noise is not turned. Lines and walls keep
their widths but for `line_widths`; a river's bends and a fill's spacing and sizes grow. The title, scale bar and key stay upright, said:
`tools/it::resize::what_stands_upright_is_carried_and_says_so`. Houses, towers and gates are laid out anew along what is carried, each as large as it was, so half a street has
half the houses: `tools/it::resize::a_town_is_laid_out_along_what_is_carried`; what was changed by hand among them goes with it, and a locked one keeps all:
`tools/it::resize::what_was_changed_by_hand_goes_with_its_street_or_wall`. A window asks `transform::goes_with` and `transform::line_carried` before it is done.

## Layers that come when they are needed

`battle.terrain` and `battle.trees` (D338) are in no new map; the edit that first needs one brings it (`engine`'s `Tx::map_with`, `tx::core_ids` for its id) and its
undo takes it away: `tools/it::later::a_layer_comes_with_what_first_needs_it_and_goes_with_its_undo`, also when an edit before it is withdrawn
(`tools/it::later::an_edit_brings_the_layer_when_the_one_before_it_is_withdrawn`) and out of the recovery journal
(`tools/it::later::a_layer_an_edit_brought_is_recovered_from_the_journal`). They take symbols and fills. A command that puts something in a layer it
does not take from an object already there asks `map_with` for the map first. A layer a map lacks is empty, never an error, to what only reads.

## The Ground brush of Battle maps (D338)

`surface.paint` (`src/surface/paint.rs`) lays grass, dirt, bog, stone, water, deep water or rock along a stroke, or takes ground away, with the Biome
brush's stroke (`biome::Brushed`). The same kind joins, later wins and nothing bare is left between two soft kinds (but **water runs on**: of the Water layer, ground and Terrain's rock the water is seen,
whichever came first, and takes nothing from either, `tools/it::ground::water_runs_on_over_ground_and_through_rock`; moved or copied onto rock too,
`tools/it::ground::water_moved_onto_rock_runs_through_it`, worked out for what the edit moved within one budget (`paint::RUN_STEPS`); rock of an older map that covers water
goes on covering it, `tools/it::ground::a_cliff_of_before_covers_the_water_it_covered`, and so does its copy, `tools/it::ground::a_copied_cliff_looks_as_the_one_it_is_a_copy_of`):
`tools/it::ground::the_same_kind_joins_and_what_is_painted_later_wins`; water and rock end at the brush's edge: `tools/it::ground::a_hard_edge_is_the_brushes_own`.
Deep water is laid with water round it, directly above it in one user layer, its fade never past it: `tools/it::ground::deep_water_lies_with_the_water_that_holds_it`,
`tools/it::ground::deep_waters_colour_never_reaches_the_edge_of_its_water`. A soft edge, a biome's too, is not picked: `tools/it::ground::a_fade_is_neither_clicked_nor_in_the_way_of_a_lasso`. Caves keep their shape, erasing too, and what is painted in one shows:
`tools/it::ground::erasing_leaves_the_cover_caves_and_what_is_locked`, `tools/it::ground::what_is_painted_in_a_cave_shows`. Water
goes to `battle.water` and rock to `battle.terrain`, which come with it: `tools/it::ground::water_and_rock_bring_their_layers`; old water in Ground is joined
there: `tools/it::ground::water_that_lies_in_ground_stays_and_is_joined_there`. Erasing with a `core` or `layer`: `tools/it::ground::the_eraser_in_one_user_layer_leaves_the_others`.
`surface.draw` draws them too, always under the rooms, and cuts the rock that would lie over them: `tools/it::ground::ground_drawn_over_rock_is_seen_and_water_runs_on`. `cuts` says so with a layer named too. With `roughness` it is laid as a stroke is (`paint::poured`), a pool with its bank: `tools/it::ground::a_pool_is_poured_as_the_brush_lays_water`. Either tells `water_runs_on` where water is seen over what was laid, and `covers_water` where an older map's is not. A tabletop's file says that painted rock and trees
block no sight: `tools/it::vtt::painted_rock_is_said_to_block_no_sight`.

## Things into another layer

`object.to_layer` (`src/to_layer.rs`) puts objects on top of another user layer, a core layer's current one or a new one, ids, places and drawing order kept, in one undo step. What
goes where is `can_go`: a symbol placed on its own into any core layer that keeps symbols, anything else into its own core layer's. What stays refuses them all by name.
`tools/it::to_layer::symbols_go_into_another_layer_and_one_undo_puts_them_back`, `tools/it::to_layer::what_stays_refuses_them_all`. Deep water and its water go together:
`tools/it::to_layer::deep_water_goes_with_the_water_it_lies_in`.

A command that does several things names its step in History (`Tx::call_it`): "Paint water", "Paint a cliff", "Erase ground", "Draw a pool", "Dig a tunnel", "Erase land".
`tools/it::to_layer::an_undo_names_what_was_painted`.

## Streams and bridges, said

A river whose mouth joins one with colours of its own takes them, and says so, unless it has its own (`river::colours_of`):
`tools/it::river::a_stream_has_the_colours_of_the_river_it_joins`. `route.restyle` with a size of bridges says why none is drawn, a ford or no river crossed (`route::unbridged`):
`tools/it::line::a_road_says_why_it_has_no_bridge`. What is locked, by itself, its layer or its fill, is as it was after any command, and a refused one changes nothing: `tools/it::hunt::no_command_changes_what_is_locked`. Commands with files meet bad files, full disks and lost power: `tools/it::hunt::every_assembled_file_spec_survives_bad_files_and_faults`.

## Strangers' maps

`paper.place_reference` keeps a picture without its private data, never compressing it again: `tools/it::reference::placed_reference_pictures_leave_private_metadata_out_of_the_map`. One laid before keeps its own, through opening and saving too, until `paper.adjust_reference` is given `remove_private_data`, one undo step, also while it is locked: `tools/it::reference::old_reference_metadata_stays_until_asked_and_cleaning_is_one_undo_step`. The Reference picture sheet offers it.

`world.generate` with `replace` refuses land that was settled, its record left as it was, and says what to do: `tools/it::world::replacing_settled_generated_land_refuses_without_changing_its_record`. Settled land of which no coast was left is not known any more, nor told from deleted land, so while the map holds settled land that is refused too: `tools/it::world::replacing_settled_land_of_which_no_coast_is_left_refuses_too`.

## Agent guidance

What a person reads of a command in the editor is its plain `beginner` line, never the `summary`, which is for agents, in English, and not among the texts for translators:
`tools/it::registry::every_command_has_a_plain_line_for_a_person`.

Every parameter field, including nested preview and update fields, has a nonempty description:
`tools/it::every_tool_field_has_a_description_including_previews_and_updates`. Preview fields preserve the generation settings' meanings, with preview-specific seed guidance. Update descriptions distinguish retained settings from defaults for a new house row:
`tools/it::update_descriptions_distinguish_retention_from_creation_defaults`. The summaries explain preview stamps, symbol discovery, river contacts and coordinate rectangles without changing stored map content or drawing recipes.

What can be changed of an object is told as the command that changes it takes it (`src/object_settings.rs`, in `object.describe` alone): sent back as it is, it changes nothing, and a
new parameter of such a command that is not told fails: `tools/it::scatter::a_fill_is_told_as_the_command_that_changes_it_takes_it`,
`tools/it::houses::rows_quarters_and_walls_are_told_as_the_commands_that_change_them_take_them` (also the seed `houses.row` answers with). At most 512 points and 64 rows are told, more are counted. A river's
and a road's `steps` stand beside their settings, by the index the step edits count: `tools/it::line::rivers_and_roads_are_told_as_the_commands_that_change_them_take_them`. What is gone is left out. A quarter says when nothing of its own stands in it: `tools/it::houses::a_quarter_that_cannot_be_filled_says_so`.

## Things drawn as a pack's (D364)

`finish.borders` (`src/title_borders.rs`) lists the program's own borders and those of the packages shown, or of one named, of the version the map uses, else the newest offered. `finish.title` with
`drawn_as` lists that very package in the map in the same undo step and writes `plain` beside it; any other change of the box keeps the border, its package here or not; a border of ours takes it off:
`tools/it::finish::package_title_borders_are_discoverable_kept_and_undone_with_their_pack`.

Painting keeps what a ground is drawn as where it cuts it, and paints no plain ground into one that has it:
`tools/it::ground::cutting_future_drawings_retains_them_and_plain_strokes_do_not_absorb_them`. A paste into a map that does not list the pack lists it, or leaves the ground its plain kind where the pack is not
here, said; `map.set_ground` takes the map's own off, as `battle.restyle` a floor's and a wall's: `tools/it::ground::a_packs_ground_brings_its_pack_along_and_a_chosen_one_takes_its_place`.
