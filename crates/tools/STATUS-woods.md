# tools: trees and rocks on Battle maps

Companion of the [card](README.md) (D338). The commands are the World map's; what differs on a Battle map, and what guards it.

- **Where they go.** Named no layer, a tree goes to `battle.trees`, rocks and reeds of the ground (`terrain.` slots) to `battle.terrain`, a mix by the first of
  those it has (`symbol::core_of_mix`), and the eraser looks where its `slots` go: `tools/it::woods::trees_and_rocks_go_to_their_own_layers`.
- **What there is.** Stone and Timber 8 has broadleaves, conifers, bare trees, bushes, rocks and reeds (`terrain.marsh`), eighteen drawings (D344, D348,
  D349), and lists all six as slots that fill areas.
- **How close.** Their footprint is a circle about what stands of the drawing, its shadow left out (`scatter::ground_shapes`), and trees stand `CROWNS` of the
  middle crown's width apart, over the drawings and kinds of the mix by weight, so bushes among oaks have no clearing each: `tools/it::woods::crowns_meet_and_there_is_room_between_the_trunks`. New World woods bring crowns together by each kind's feet (D362, below). A tree keeps off by the widest crown of its slot, whichever of them it shows, as every fill does.
- **Sprayed** (`Footprints::spread_along`), a wood's density reaches farther than a fill's: one stroke at 1 closes the crowns (`CLOSED`), at 0.5 they overlap a
  little, at 0.4 and below they stand clear of one another: `tools/it::woods::a_dense_stroke_closes_the_crowns`.
- **Open ground** (`src/scatter/open.rs`). `keep_on_land` on a Battle map keeps symbols off closed ground: laid floors and paving, water, rock, pits, walls and the ways
  through them, whatever lies uppermost counting. It is on for fills and sprays into the two layers when nothing is said:
  `tools/it::woods::trees_stand_on_open_ground`. What each kind of ground is, is said in one place, `ground_of`. A new kind of ground or a cover that
  closes the ground is a line there. An area counts by its kind in whatever layer it lies, Ground, Water, Terrain or Floors, and without its fade. A bog is wet
  ground and open. Ground without a cover is open, solid rock as it looks today too, or a new map could hold no tree.
- **Giving way.** What closes the ground is among what a fill reads (`sources::Members::open`), and only the rings of it that changed near the fill are where it is
  worked out again: `tools/it::woods::a_wood_gives_way_and_comes_back`. A wall plan's floors are worked out once however many fills ask, before an edit and
  after it, and a plan far off costs a look: `tools/lib::scatter::open::tests::a_large_dungeon_is_worked_out_once_for_all_its_woods`. Thousands of areas over one another are
  joined some at a time, within what is left of the edit's work, and open ground over nothing closed not at all:
  `tools/lib::scatter::open::tests::thousands_of_areas_over_one_another_are_open_or_closed_as_one_is`. A wood whose pack is away waits and keeps
  off what was built meanwhile once it is here: `tools/it::woods::a_wood_without_its_pack_waits_and_then_keeps_off_what_was_built_meanwhile`. Symbols a
  stroke placed are no fill's and stay.
- **Among each other.** Fills in Props, Trees and Terrain lie through each other where one names the other's whole core layer (`sources::beside`;
  docs/map-format.md 4.6, `sources`), and a tree placed by hand stands in a wood as one of its trees
  (`stands::akin`).
- **Shadows** are `derive`'s ([its companion](../derive/STATUS-woods.md)); a tree is not found by its shadow, in the hit index too when it follows a change:
  `tools/it::woods::the_shadows_of_a_wood_are_one_beneath_its_crowns`.
- **A tabletop's file** says that they do not block sight: `tools/it::woods::a_tabletops_file_says_that_trees_and_rocks_do_not_block_sight`.

## How a fill's symbols keep off

A new fill has recipe 2 (`doc::object::FILL_BY_OUTLINE`): its symbols keep off by the outline of their drawings, or of their footprints, as a stroke's of the brush do
(`src/scatter/sources.rs`, `Outlined`), where recipe 1 took the circle about a footprint and the box about a drawing: a mountain 90 wide on a foot 7 deep kept 45 off above and
below too, so an agent's fifteen ranges between roads, rivers and villages came out with six peaks in all, and have 133 now:
`tools/it::ranges::a_range_between_roads_and_rivers_has_its_mountains`. The places tried are the same, so a wood or a range with nothing beside it is as thick as before. Each edge of what is
kept off is swept by itself and asked about by itself (`scatter::Mask::hulls`), so an edit is still worked out in a window. The shore is kept by the footprint, as before. A fill on a map keeps its
recipe until another seed places all its symbols anew: `tools/it::ranges::a_fill_of_before_keeps_its_way_until_it_is_shuffled`.

**Why one is empty.** A fill that places nothing says so first, then what keeps symbols off, by how many of the places tried each does, the most first (`sources::sparse`; `report.kept_off`):
`tools/it::ranges::an_empty_fill_says_what_keeps_its_symbols_off`. They are counted as the symbols are placed (`scatter::fill_told`), a place for each thing in its way but symbols placed by hand among the fill's own, which count only where one of its own would stand; the words promise no more.

**Which edits ask it.** Only what changes where one of its symbols could be in its way has a fill arranged again (`adapt::Reached`, its outline in rows; each edge looked at is paid for: `tools/lib::scatter::adapt::tests::a_long_road_round_an_intricate_fill_is_looked_at_within_the_budget`), a road by its stretches; a road's bridges and colours, a rename and a
name moved elsewhere do not: `tools/it::ranges::only_what_changes_beside_a_fill_has_it_arranged_again`. What there is no room for in the step stays as it stands and goes on adapting, no longer settled
(`Fills::leave`): the next edit beside it, or `scatter.rederive`, arranges it whole. One beside a long river may need the latter each time: the river's outline alone can cost more than a step has.

## Adaptive fills (R5 AD1a, AD1c)

Adaptive fills (R5 AD1a, AD1c; D110, D117): after each edit moving what it reads (roads, rivers, land), a fill is what deriving it whole gives: `tools/it::adapt::adapting_equals_a_fresh_rederivation_with_the_same_pins`; chunk bounds equal whole bounds and the whole fill: `tools/lib::scatter::adapt::tests::local_bounds_equal_whole_bounds_and_the_whole_fill`, outside them a coast is unchanged: `tools/lib::scatter::local::tests::outside_its_chunk_bounds_a_coast_is_what_it_was`; a route is bounded whole: `tools/lib::scatter::adapt::tests::a_road_of_near_degenerate_crossings_edited_far_from_them_is_bounded_whole`; a coast edit's window work is alike at 15k and 250k vertices (not its fill and map walks): `tools/it::adapt::the_work_of_a_coast_edit_does_not_grow_with_the_coast`; the window's `scanned` steps are charged beside its `matched` and `merging` (one line in `plan_local`; no test isolates the charge), and the scatter window's closing loop falls back past its scan budget (`locality.fallback: "scans"`): `scatter/it::hostile::a_pinned_moved_chain_adding_a_slot_a_round_has_bounded_scans`; edit and trees are one undo, recovered together: `tools/it::adapt::a_road_and_the_trees_it_moved_are_one_undo_step`, `tools/it::adapt::a_pond_painted_into_a_forest_rearranges_it_at_pen_up`, `tools/it::durability::adapting_edits_and_their_undo_recover_to_the_same_hash`; off, frozen; on, derived once keeping pins; hand edits stay until released, re-arranging only adapting fills (D129): `tools/it::adapt::a_frozen_fill_does_not_move_and_switching_it_on_rederives_once_keeping_pins`, `tools/it::adapt::a_hand_moved_swapped_or_deleted_tree_stays_until_released`, `tools/it::adapt::a_hand_edit_rearranges_an_adapting_fill_and_leaves_a_frozen_one`; a fill not settled (`FillArea::settled`) derives whole once; an unlock never stops a due one: `tools/it::adapt::an_unsettled_fill_derives_whole_once_then_in_windows`, `tools/it::adapt::an_unlock_beside_an_upstream_change_still_derives_and_its_downstream_follows`; a bound link derives whole; defaults follow later layers: `tools/it::adapt::linking_or_unlinking_a_bound_source_rederives_the_whole_fill`, `tools/it::adapt::defaults_follow_roads_rivers_water_and_land_including_layers_added_later`; locked fills left, locked instances held; cycles that can carry a change (a member's area is an object's), what reads them, fills past four edges switched off, refused saying why; mutual avoidance adapts (#224): `tools/it::adapt::locked_fills_are_left_and_named_and_locked_instances_held_in_any_layer`, `tools/it::adapt::cycle_components_their_downstream_and_deep_fills_are_frozen_and_named`, `tools/it::adapt::two_forests_that_keep_off_each_other_keep_adapting`; each fill adapts, is switched off or the edit refused; undo fits: `tools/it::adapt::each_fill_adapts_or_freezes_or_the_edit_is_refused_and_undo_always_fits`; due is found at commit: `tools/it::adapt::a_fill_appearing_or_growing_beneath_a_pending_edit_is_adapted_at_commit`; previews show what Keep re-arranges, Keep after reads changed is `base_changed`: `tools/it::adapt::a_preview_and_its_keep_rearrange_the_same_instances`, `tools/it::adapt::a_keep_after_adapting_fills_their_roles_or_membership_changed_is_base_changed`, `tools/it::adapt::a_world_preview_shows_what_it_rearranges_and_its_keep_is_bound_to_the_forest`, `tools/it::adapt::an_outline_preview_shows_what_it_rearranges_and_its_keep_is_bound_to_the_forest`, `tools/it::adapt::a_brush_preview_shows_what_it_rearranges_and_its_token_is_bound_to_the_forest`; no ids for an edit moving nothing read: `tools/it::adapt::a_brush_preview_survives_an_edit_that_moves_nothing_a_fill_reads`; roles' members as sets (`tools/lib::scatter::adapt::tests::an_object_moved_between_roles_makes_a_fill_due_though_no_object_changed`, `tools/it::adapt::reordering_road_layers_does_not_make_a_stale_forest_due`); lines built as bands within what is left (`tools/lib::scatter::adapt::tests::a_long_river_is_not_built_when_the_allowance_left_is_short`, `tools/lib::scatter::adapt::tests::a_source_routes_dashes_are_never_built_and_cost_nothing`); discovery charged its exact cost (`tools/lib::scatter::adapt::tests::discovery_on_a_map_of_many_objects_is_charged_what_it_costs_not_per_object`); one allowance, unread fills off: `tools/it::adapt::a_fill_reading_a_complex_coast_with_little_allowance_left_is_switched_off_not_run`, `tools/it::adapt::fills_discovery_could_not_read_are_marked_and_the_edit_refused_only_when_that_does_not_fit`; trees kept said by why: `tools/it::adapt::every_tree_pinned_under_a_new_road_is_said_though_nothing_moves`; rederive holds locked trees: `tools/it::adapt::rearranging_now_holds_a_locked_tree_as_adapting_does`; a stroke overtaken by dependents' ids recovers: `tools/it::durability::a_stroke_overtaken_by_a_forest_rearranged_by_an_edit_taking_no_ids_is_restored_and_recovered`

R7 exit: a fill reads a Battle map's walls near it alone (`src/scatter/sources.rs`'s `near_of`: its bounds and as far round as a footprint can be read; `battle::stored::kept_clear_near`), united alone, for the whole fill as for a window. An edit that changed none of them leaves a settled fill out of its step; one a lock once kept from an edit derives whole at the next beside it (`tools/it::rooms::rubble_a_lock_kept_from_a_wall_makes_room_at_the_next_wall_beside_it`). Before, every fill in a dungeon united every wall of it, twice, on every edit: joining two of 144 rooms took about 415 ms and takes 15 (`ui-egui`'s `canvas_budgets --scenarios battle`). `tools/it::rooms::a_fill_is_rearranged_by_the_walls_near_it_alone_and_stands_as_the_whole_would`.

Symbols placed by hand in a fill of their kind (`src/scatter/stands.rs`, `akin`, `apart`): a mountain, a hill or a tree in a
mountain fill stands among its symbols as one of them. It takes those nearer than the fill lets its own stand (in proportion
to the two footprints, and never farther than they touch), and no other moves. On a Battle map a prop takes its
room instead, before a fill of its own kind too, and only rubble lies on rubble:
`tools/lib::scatter::stands::tests::a_prop_placed_by_hand_takes_its_room_whatever_fills_areas`. Before, it kept its whole foot clear of
their whole drawings, as a town does, and the fill was dealt again around it: 12 mountains placed in a fill of 73 left 21, 14
of them where they had stood; now 56, all in place. A town, a castle or a house keeps its ground clear of the drawings as
before, and the fill still arranges itself around it: arranged first and cleared after, a room with five beds held 2 pieces
of rubble in place of 4. So does a mountain placed in a wood. The digest a settled fill records changed its date, so a stored
fill derives whole once at its next re-arrangement.

A fill kept off (by its layer or by name) keeps its whole area clear, not only its symbols: two fills that keep off each other
then never wait for what the other places. When what a fill keeps off turns away most of its places, `sources::sparse` says
what covers them (other fills by name, water, or roads, walls and symbols) and what to change; adapting does not say it. Symbols placed by hand that took most of those it had chosen are said too:
`tools/it::stands::a_fill_emptied_by_symbols_placed_by_hand_says_so`. A symbol's family is that of the slot it stands in on
a map: `tools/lib::scatter::stands::tests::a_lent_symbol_is_of_the_family_of_the_slot_it_stands_in`.

## One table of instances a step

Adaptive fill plans share one instance table per step, retaining the old allowance charges and lookup fallback for ordinary re-derivation. `tools/lib::scatter::adapt::tests::all_fills_share_one_membership_walk` guards object visits; `tools/lib::scatter::adapt::tests::indexed_plans_match_scans_through_seeded_edits_and_allowance_exhaustion` moves a road past three woods, takes trees and a wood away, ends the allowance between any two of them, and compares patches, reports, notices, generations, ids and exhausted-budget choices with the old scan.

## D362: new World woods

New World trees stand three quarters of their former footprint spacing apart, except slender conifers, which keep their spacing.
The packs' own sizes determine each kind's spacing; no drawing or footprint changes. New fills and strokes share this rule.
At 50 percent, spacing widens toward side by side before empty places are introduced: about half the symbols per area,
with boundary and avoidance effects. Battle and City defaults and mountain and hill rules are unchanged.
`tools/it::world_woods::new_world_woods_are_denser_by_their_own_feet_and_slender_trees_stay` checks the packs, two sizes,
half density and old recipes through reload, re-derivation and shuffle. `tools/it::world_woods::a_world_woods_edge_follows_the_pen_at_the_new_thickness`
checks that the edge follows the pen's bent path. Existing woods use their stored spacing and density; neither the recipe version nor settled digest changes.
Decorate resolves each nonempty forest against the same default rule, then uses no wider than three quarters of its former spacing
and no lower density: its already close-packed woods get thicker too. Empty areas ask for no symbols.
`tools/it::dress::new_decoration_forests_are_denser_than_the_previous_recipe` checks more trees in the same forest areas;
`tools/it::dress::a_map_without_land_is_refused_and_what_found_no_room_is_said` checks absent land and areas that fit nothing.
The existing replacement and large-map guards check Decorate's budget. A full wood is refused rather than truncated, with its symbol limit
and remedies named; thinning it fits again: `tools/it::world_woods::a_world_wood_past_the_symbol_limit_is_refused_and_can_be_thinned`.
Mountain and hill spacing rules stay as before. Decorate retains their previous budgeted sizes and spacing;
only forests grow farther if the denser recipe needs it, with separate notices for terrain and forests.
