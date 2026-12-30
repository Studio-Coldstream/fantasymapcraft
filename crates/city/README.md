# fantasymapcraft-city

Agent card. `cargo xtask cards` checks its headings, its dependency line and that the tests and paths it names exist, not that what it says is true; a PR that changes an invariant or contract updates this card.

## Purpose

Houses in rows along streets, town walls with towers and gates, and quarters that fill themselves (HP-09), each building with a key of its own, so that an edit of a street or a
wall changes only what stands beside it and nothing the user did by hand is lost. Pure functions: no document, commands, drawing or I/O.

## Layer and dependencies

Layer L4. Depends on: base, doc, geom. Used by: format, tools. Dev-dependency of: packtool, testkit.

## Public API

- `Town` (`streets`, `rows`, `styles`, `obstacles`): everything rows are worked out from. `Street` (id, `Step`s with a `StepKey` each, full width, `Line::Straight` or
  `Line::Curved` with one polyline per stretch), `Row` (a street, a `Side`, optionally `between` two steps, a style), `RowStyle` (`HouseKind`s with footprint and weight,
  `set_back`, `stagger`, `yards`, `gap`, `density`, `variety`, `seed`), `Yards` (the `share` of lots that want a front yard and its least and greatest `depth`;
  `Yards::of(share, units_per_metre)` gives 3 to 8 m; `CENTRE` and `EDGE` are shares to start from).
- `rows(town, limits, budget) -> Rows`: the houses with nothing yet standing, and how many lots are `thinned` (density) or `blocked` (nothing fits); `yards`, the ground before
  each house that stands back, by its key.
- `rederive(town, standing, limits, budget) -> Rederived`: the plan after an edit for the houses that stand (`Standing`: id, key, kind, footprint, transform,
  `doc::PlacementOverrides`): `keep`, `update`, `create`, `remove`, `orphaned`, the reports `adopted`, `held`, `in_the_way`, and all the `yards` there are after it.
- `rewall(wall, streets, water, standing, limits, budget) -> Rewalled`: towers, gates and the wall's body. `Wall` (`steps` with keys of their own, `closed`, `width`, `TowerStyle`
  with footprint and `spacing`, `GateStyle` with footprint and `opening`); `Rewalled`: `parts` (a `Rederived` by `PartKey`), `body` (rings by stretch), `ground` (what houses keep
  off), and the reports `narrow`, `shut` and `over`. `PartKey`: `Gate` (street, number of the crossing), `Corner`, `Bank`, `Between`; `slot` and `from_slot` as for houses.
- `blocks(town, limits, budget) -> Vec<Block>`: the ground that streets enclose, with walls, water and other obstacles where those close it, and the sides of stretches round
  each.
- `fill(town, quarters, standing, backs, trees, limits, budget) -> Filled`: `rederive` for a town with quarters. `Quarter` (an id, an area, a row style, a `BackStyle`: `kinds`,
  `yard`, `full`, a `TreeStyle`: `kinds`, `share`); `Filled`: `houses` (a `Rederived`), `backs` (one by `BackKey`, the lot and a number behind it), `trees` (one by `TreeKey`, the
  quarter and a cell), `given` (which quarter lines a side of a stretch), `behind` (whose ground a lot's back buildings are on), `sizes` (houses by quarter) and `reach`.
  `BACK_RANKS` (2) is the most behind one lot.
- `reach(town, limits, budget) -> Mu`: the `r` of the guarantee (invariant 1). `row_styles(town, limits, budget)`: the style of each run of the town's own rows, by a `HouseKey`'s step, way and side (`tools` stands a terraced row's houses by it, #871). `rederive_near` and `fill_near`, given where an edit changed what they read (`changed`): the same plan only about it (invariant 17), `Filled::laid_out` the ids it laid out again.
- `House` (`HouseKey`, kind, `doc::Xform`, footprint ring); `HouseKey` (step, `Way`, `Side`, ordinal), stored as a `doc::SlotKey` by `HouseKey::slot` and `HouseKey::from_slot`. The stored row, back-building, tree, tower and gate layouts and extension limits are specified in `docs/map-format.md`; its examples are checked by `city/it::the_published_city_keys_decode_and_encode_without_losing_identity`.
- `CityBudget` (clamped to `MAX_POINTS`, `MAX_LOTS`, `MAX_CELLS`, `MAX_CHECKS`), `CityError` (implements `Explain`), `RECIPE_VERSION` (1), `MAX_KINDS`, `MAX_WEIGHT`,
  `MAX_LENGTH_MU`, `MIN_HOUSE_MU`, `SIZE_VARY`.

## Invariants

1. **The guarantee.** *Changed ground* is every stretch (the street between two neighbouring steps), as it was and as it is now, whose line, street's width or rows changed, every
   obstacle that changed and every house changed by hand. A house whose own stretch did not change, and which lies farther than `reach` from all changed ground, keeps its key,
   kind, place, footprint and yard bit for bit. For steps moved, widths and row styles changed on untidy towns (stretches from 0.05 to 160 map units, hairpins, closed streets,
   straight and smooth), with the reach worked out by the test: `city/it::random::any_edit_leaves_houses_out_of_its_reach_bit_for_bit`; where wide lots carry an edit farthest:
   `city/it::quarters::the_reach_covers_a_lane_whose_neighbour_takes_ground_from_a_wide_lot_behind`; for every step and crossing of a tidy town, with at least nine houses in ten
   unchanged by any of them: `city/it::edits::moving_a_step_by_a_lots_depth_leaves_the_rest_bit_for_bit`; for an obstacle and a house dragged by hand:
   `city/it::edits::a_landmark_or_a_house_moved_by_hand_changes_only_the_houses_about_it`.
2. What was done by hand survives: pinned, moved and resized houses stand exactly where they were, deleted ones stay deleted, a chosen kind is kept; one whose lot is gone is
   reported (`orphaned`), over thirty seeded edits (steps moved, inserted and deleted, streets cut, joined, turned round, removed and added):
   `city/it::edits::what_the_user_did_by_hand_survives_thirty_edits`. No two houses ever have one key, and once a plan is carried out, orphans made obstacles, a second one
   changes nothing: `city/it::random::one_key_holds_one_house_and_a_second_look_changes_nothing`. A deleted house whose key is gone takes over the nearest lot as any other does,
   but none that a standing house, which then goes, stood closer to: `city/it::edits::a_deleted_house_takes_no_lot_that_a_house_which_goes_stood_closer_to`.
3. Cutting a straight street at a step both halves share, and joining it again, changes no house: `city/it::edits::cutting_a_street_and_joining_it_again_changes_no_house`. A step
   put into a straight street, or turning a street round, loses nothing done by hand, and each house stays on its side near its place, those turned or resized by hand too:
   `city/it::edits::a_step_put_into_a_straight_street_or_its_turning_round_loses_nothing_done_by_hand`; with yards no more ids are lost than without:
   `city/it::edits::houses_with_yards_keep_their_ids_when_their_street_gets_a_step`.
4. Every front is at the set-back (at most the stagger behind it, and the yard where there is one), on its side, parallel to its street: exactly on a straight one but for the
   grid, within 5° on a curve: `city/it::rows::houses_face_their_street_at_the_set_back`.
5. No generated house covers a street, an obstacle or another house: `city/it::rows::no_house_covers_a_street_an_obstacle_or_another_house`. Houses kept by hand may, and are
   reported (`in_the_way`) when a street or an obstacle comes to lie there. Where a house has a yard, no street, obstacle or house lies in it, and yards cost no house its place,
   kind or size: where a lot, a street or an obstacle lies behind, the yard is smaller or there is none:
   `city/it::rows::some_houses_have_a_yard_before_them_and_it_costs_no_other_house_its_place`. A kind chosen by hand keeps its yard only where that takes nothing from those
   behind: `city/it::edits::a_house_given_a_deeper_kind_by_hand_does_not_push_its_yard_into_the_houses_behind`; a house moved back by hand has a yard only as deep as its style
   makes them: `city/it::edits::a_house_moved_by_hand_has_a_yard_only_as_deep_as_its_style_makes_them`. Past the end of the map there is no room either:
   `city/it::edits::near_the_end_of_the_map_yards_are_smaller_and_the_houses_the_same`.
6. Raising the density only adds houses: `city/it::rows::raising_the_density_only_adds_houses`. Gaps stay in their range and variety mixes kinds and sizes:
   `city/it::rows::neighbours_stand_within_the_gap_range_and_variety_mixes_kinds`.
7. The wider street keeps its corner whether or not the other has houses, and its row runs up to the other street:
   `city/it::rows::the_wider_street_keeps_its_corner_and_both_rows_run_up_to_it`. A row between two steps has the houses the whole street has there:
   `city/it::rows::a_row_can_be_one_side_between_two_steps`; on a closed street it runs from the first step ahead to the second:
   `city/it::rows::a_row_on_a_closed_street_runs_ahead_from_its_first_step_past_the_start`.
8. The order of streets, rows and obstacles does not matter: `city/it::rows::the_order_of_streets_rows_and_obstacles_does_not_matter`.
9. Refusals, stored keys and hostile numbers: [STATUS.md](STATUS.md#refusals-keys-and-hostile-numbers).
10. **Walls.** A street that crosses the wall on land has one gate there, square to the wall and as wide as it needs, or the crossing is reported (`shut`, `narrow`). Not so: a
    street across the water gets no gate, the wall and its towers keep out of its way instead; one that only ends on the wall's line gets a gate from one side and from the other
    none; a gate kept by hand whose crossing has moved away is an orphan, the crossing gets a new one and the wall runs on under the old. Wherever the wall or a tower then stands
    in a street, for whatever reason, that is reported (`over`): `city/it::walls::a_street_the_wall_stands_in_is_reported`. No tower stands in a gate or another tower; there is
    one at every bank, save by a bridge; no wall on land is bare for longer than the spacing and a tower, and nothing but a gate by the water's edge and what is kept by hand
    stands in the water: `city/it::walls::every_street_gets_a_gate_it_fits_through_and_towers_stand_between`,
    `city/it::walls::an_open_wall_ends_in_towers_and_stops_at_the_water`; the latter is reported:
    `city/it::walls::a_tower_or_gate_kept_by_hand_where_water_comes_to_lie_is_reported`. Streets that cross twice, run along the wall, touch it or share a gate:
    `city/it::walls::a_street_may_cross_twice_run_along_the_wall_or_meet_its_steps`,
    `city/it::walls::a_street_through_a_step_of_the_wall_gets_one_gate_if_it_comes_out_on_the_other_side`.
11. **What a wall edit changes** (`src/wall.rs` has the exact words): towers and gates no farther from the changed stretches, crossings and water and from parts changed by hand
    than the largest gate and tower together, and no others, with three exceptions: a chain of overlapping gates or towers carries a change on; a gate's number changes with the
    crossings before it on its street; water laid across a stretch before a bank's tower hands that tower's id, and what was done to it by hand, to another bank of the stretch:
    `city/it::walls::moving_a_step_of_the_wall_or_a_street_changes_only_what_stands_by_it`. With `ground` among the town's obstacles houses keep clear of it all, and only those
    within `reach` of changed ground change: `city/it::walls::houses_keep_clear_of_the_wall_and_only_those_near_an_edit_of_it_change`.
12. Towers and gates pinned, moved, deleted or given another kind by hand survive edits of wall and streets or are reported, and a second plan changes nothing:
    `city/it::walls::what_the_user_did_to_towers_and_gates_survives_edits_of_wall_and_streets`,
    `city/it::walls::a_deleted_gate_stays_deleted_while_its_street_moves_and_crosses_more_often`. So does a deleted house:
    `city/it::edits::a_deleted_house_stays_deleted_when_its_street_moves_far_and_then_gets_a_step`.
13. **Blocks** are the ground a flood from outside the town does not reach: `city/it::quarters::blocks_are_the_ground_a_flood_from_outside_does_not_reach`. A block has no key,
    and nothing hangs on one: it is known by its sides, which stay when a street in it moves, and are split or joined with it: `city/it::quarters::a_block_is_known_by_the_sides_of_streets_round_it`.
14. **Quarters.** Every longer side of a street that faces a quarter's blocks has houses; nothing covers anything or stands on open ground; a back building has a clear yard
    before and behind it: `city/it::quarters::a_filled_quarter_has_houses_along_its_blocks_and_yards_behind_them`. Filling more only adds back buildings, and large blocks keep an
    open middle: `city/it::quarters::filling_more_only_adds_back_buildings_and_leaves_the_houses_as_they_are`. A quarter ends where it is drawn, at the last house whose middle it
    holds: `city/it::quarters::a_quarter_ends_where_it_is_drawn_and_leaves_rows_of_the_towns_own_alone`,
    `city/it::quarters::a_quarter_drawn_short_of_its_streets_is_filled_as_far_as_houses_stand_on_it`. With nothing standing yet, rows of the town's own have the houses and front
    yards `rows` gives them without quarters, bit for bit: `city/it::quarters::rows_of_the_towns_own_are_the_same_whatever_quarters_lie_round_them`. Trees stand in what is left
    of the blocks, off streets, obstacles and buildings, and a greater share only adds:
    `city/it::quarters::trees_stand_in_what_is_left_of_a_quarters_blocks_and_a_greater_share_only_adds`; one keeps its place through edits, as what was done to it by hand does:
    `city/it::quarters::a_tree_keeps_its_place_through_edits_and_so_does_what_was_done_to_it_by_hand`.
15. **The guarantee for quarters** (`src/quarter.rs` has the exact words): invariant 1 with `Filled::reach`, for back buildings too, where ground that comes to another quarter is
    changed ground, for buildings whose ground is as enclosed as it was. So an edit of a street changes only the blocks it bounds, and one of a quarter (drawn, taken away, given
    another style) only what is near its ground: `city/it::quarters::an_edit_changes_only_what_stands_near_it_and_in_blocks_it_opens_or_closes`,
    `city/it::quarters::a_quarter_elsewhere_changes_nothing_here`. What was done by hand survives:
    `city/it::quarters::what_was_done_by_hand_in_a_quarter_survives_edits_and_a_second_look_changes_nothing`.
16. Round a landmark only the houses whose place it takes make way, and the row goes on beside it: `city/it::quarters::a_landmark_is_offered_places_and_the_rows_close_up_round_it`.
17. **Near an edit.** `rederive_near` and `fill_near` give what they lay out again as `rederive` and `fill` give it, and keep the rest, over seeded edits with what was done by hand; a plan that let nothing go, carried out, is settled (laid out again, nothing changes):
    `city/it::near::rows_laid_out_near_an_edit_are_those_laid_out_everywhere`, `city/it::near::quarters_laid_out_near_an_edit_are_those_laid_out_everywhere`.

## Contracts

- **Step keys are the caller's, and identity hangs on them**: unique over the town's streets, kept when a step moves, never used again. Cutting a street leaves the cut step's key
  on both halves, which is the one case where two streets share a key; before such a half is turned round or joined end to end the wrong way, that end needs a new key
  (`CityError::StepTwice` otherwise). The street's id is in no key.
- A new step between two others renames the houses nearer to it than to them; `rederive` then gives each of them the lot that lies where it stands (`adopted`). That works on the
  line as it was: a command that inserts a step and drags it in one go should re-derive at the insertion, then at the drag.
- **An orphan is no longer a house of its row**: its key is free and may be given to a new house in the same plan. The caller stores it as an ordinary building (one deleted by
  hand it drops), never passes it as `Standing` again, and lists its footprint among the obstacles. So a deletion lasts as long as its lot.
- A wall goes first: `rewall`, then its `ground` joins `Town::obstacles` for `rederive`. An orphaned tower or gate is the caller's as a house is, but the wall and its parts do
  not keep off it, and it no longer opens the wall.
- A quarter's rows are worked out by `fill`, not stored as `Row`s; a side with a row of its own is left to it. Back buildings and trees are keyed and passed apart from houses (a
  tree's key holds its quarter's id), and `city` looks nothing up by a kind's id: that one id means one drawing, among houses and back buildings alike, is the caller's to see to.
- Where a landmark fits: `fill` a copy of the town whose style has only its footprint (density 1, variety 0, no yards); every house of the answer is a place for it on a street.
  Then pass it, with its own yard if it has one, as an obstacle.
- `lines` is of the same layer, so the caller passes `lines::route_spans`' spans as `Line::Curved`. A curve's point list must be the same bit for bit where the street did not
  change.
- A kind's footprint is the caller's, about the drawing's anchor; its bottom edge (largest `y`) is the front. A gate's has its way in the middle of its width: the caller evens it where the drawing's has not. `city` never reads a pack. Transforms are `doc`'s, unmirrored.
- Changing every house of the rows that use the style: kinds, weights, gaps, variety, set-back, stagger, yards and seed. Density is not.
- `rederive` and `fill` work the whole town out again at each call, `rederive_near` and `fill_near` only `changed` grown by twice the reach (blocks are always found whole); `Rederived` is what changed.
- Canonical arithmetic (architecture §4.3): IEEE `+ − × ÷ sqrt` and `base::canon` in a fixed order; overlap of footprints is decided in exact integers. Numbers are hashed from
  the seed and the key (`src/hash.rs`); changing any stream or rule that moves a house raises `RECIPE_VERSION`. It is still 1, front yards included, since no map stores a row
  yet.

## Status

Partial: rows, walls and quarters work; `tools` stores rows, quarters and walls and lays them (`houses.row`, `houses.quarter`, `walls.draw`, `walls.edit`, calling `rewall` on every edit). Measurements and known weak points: [STATUS.md](STATUS.md). Placement-key bytes are unchanged; their published decoding examples now guard their identities. Closed discriminator sets require a format feature to extend.

## Read first, by task

- The design: the crate documentation in `src/lib.rs`. Lots and corners: `src/lots.rs`; what stands in the way and smaller houses: `src/fit.rs` on `src/ground.rs`; edits:
  `src/rederive.rs`, for houses, walls and quarters alike; walls: `src/wall.rs`; blocks and quarters: `src/blocks.rs`, `src/quarter.rs`; shapes: `src/plane.rs`.
- Tests: `tests/it/support.rs` (the seeded towns), `tests/it/main.rs` (independent geometry), then the module for the behaviour.

## Checks

`cargo test -p fantasymapcraft-city`, `cargo clippy -p fantasymapcraft-city --all-targets -- -D warnings`, `cargo xtask wasm`,
`cargo xtask determinism --static`; the pictures: `cargo run --release -p fantasymapcraft-packtool --example town_sheet -- <folder>`; the time of an edit:
`cargo run --release -p fantasymapcraft-city --example edit_timing`.
