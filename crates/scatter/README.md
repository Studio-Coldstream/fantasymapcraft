# fantasymapcraft-scatter

Agent card. `cargo xtask cards` checks its headings, its dependency line and that the tests and paths it names exist, not that what it says is true; a PR that changes an invariant or contract updates this card.

## Purpose

Placing symbols so that they stay put (HP-05, N-W-08): mountains, hills and forests filled into an area in one
gesture, or sprayed along a stroke, with weighted mixes, size and rotation ranges, edge falloff and exclusions ("kept
on land", shapes to avoid). Every instance has a slot key (a lattice cell and a dart), and every number it draws comes
from a hash of the seed and that key, so editing the area changes only the instances near the edit, and re-deriving
keeps pins, tombstones and hand edits. Pure functions: no engine, no commands, no drawing, no I/O. The design and its
open questions: hard problem HP-05's solution note, in the private plan.

## Layer and dependencies

Layer L4. Depends on: base, doc, geom. Used by: tools. Dev-dependency of: packtool.

## Public API

- `fill(area, footprints, mask, limits, budget, parallel) -> Scattered`: a `doc::FillArea`'s instances; `footprints`
  (one radius per mix item, map units at scale one) and `Mask` (`land`, `avoid`, `stands`: symbols others placed, `Stand::Ground` or `Stand::Among`; `hulls`: convex loops no anchor stands in) are the caller's.
- `fill_told(…, (mask, Some(Told)), …)`: `fill`, counting by the caller's marks for the mask's shapes what keeps symbols off (`Scattered::kept`): `scatter/it::fill::what_keeps_symbols_off_is_counted_while_they_are_placed`.
- `spray(spine, spray, footprints, mask, limits, budget) -> Scattered`: `Spray` (the mix and ranges of a fill, a
  `spacing` and a `half_width` either side of the spine, `keep_on_land`, a seed). A nonempty path
  without length fills a disc of that radius; positive density has a masked centre fallback. `spray_aside(…, aside, …)`: beside the mask nothing stands in `Aside::outlines` (closed loops) nor in `Aside::hulls` (convex, over one another, asked one by one: `src/shape.rs`, `scatter/lib::shape::tests::loops_asked_by_cells_answer_as_every_edge_does`), and what is kept off stands within `Aside::by` of where it fell instead, the nearest free place on the spine's side of the outlines (rings of 16 places; after its station's others): `scatter/it::spray::what_falls_on_water_stands_beside_it_on_the_strokes_side`.
- `rederive(fresh, existing, spacing, budget) -> Rederived`: `Existing` (id, slot, symbol, transform,
  `doc::PlacementOverrides`) matched by slot; `Rederived` (`keep`, `update`, `create`, `remove`, and the reports `orphaned`, `held`, `duplicates`, `blocked`).
- `rederive_within(Settled, Dirty, limits, budget, parallel, shapes) -> Within` (R5 AD1c): the whole fill's plan
  worked out in a window around where an edit changed the mask (`Dirty::mask`) or the instances (`Dirty::near`), the
  mask read per grid by the caller (`Shapes`); `Within::Local` (plan, `Counters`, window) or `Within::Whole`
  (`Fallback`: `Growths` past `MAX_GROWTHS`, `Cost` when grids span at least the whole fill, `Scans` past the closing loop's scan budget); `MAX_RECTS`.
  `Counters`: cells, matched, growths, grids, merging, and `scanned` (scan steps). `Clip` (`Stretch`, `winding`): a shape read for a window, exact inside it.
- `Scattered` (`placed`, back to front; `report`), `Placed` (`slot`, `mix`, `choice`, `xform`: `doc`'s own types, so
  SC2 stores them as they are), `Report` (where every candidate went).
- `ScatterBudget` (cells, instances, mask vertices, spine points, edge insertions, instances to re-derive; clamped
  to `MAX_CELLS`, `MAX_INSTANCES`, `MAX_MASK_VERTICES`, `MAX_SPINE`, `MAX_INSERTS`, `MAX_EXISTING`), `ScatterError`
  (implements `Explain`).
- Constants: `RECIPE_VERSION` (2: as 1, but the caller keeps symbols off by hulls instead of footprints), `DARTS`, `ROUNDS`, `FALLOFF_SPACINGS`, `SHRINK`, `LOCALITY_SPACINGS` (the stated
  locality radius `r` of an area edit, 6), `MASK_LOCALITY_SPACINGS` (of a mask edit, 14), `MAX_FOOTPRINT_SPACINGS`.

## Invariants

1. Instances lie inside their area and at least the spacing apart, and the report accounts for every candidate:
   `scatter/it::fill::instances_lie_inside_and_apart`. Sprays stay in their band and apart (lengthless paths fill a disc):
   `scatter/it::spray::a_spray_stays_in_its_band_and_apart`.
2. Kept on land, no footprint (a disc of the item's footprint at the instance's scale) reaches the water; a shape to
   avoid is kept clear the same way: `scatter/it::fill::kept_on_land_places_none_in_water`,
   `scatter/it::fill::a_hole_to_avoid_is_kept_clear`, `scatter/it::spray::a_spray_kept_on_land_places_none_in_water`,
   `scatter/it::spray::a_spray_keeps_footprints_clear_of_an_avoid_hole`. A `Stand::Among`
   takes those too near it, moving no other: `scatter/it::fill::a_symbol_among_the_instances_takes_those_near_it_and_moves_no_other`.
3. Locality: after an area edit (a vertex moved, the whole area shifted, its bounds' corner moved), every instance
   farther than `LOCALITY_SPACINGS` spacings from the changed region keeps its slot, symbol and transform, and
   re-deriving keeps it by id: `scatter/it::rederive::an_area_edit_keeps_the_slots_of_untouched_cells`. After a mask
   edit, at the largest footprints, the same beyond `MASK_LOCALITY_SPACINGS`:
   `scatter/it::rederive::a_mask_edit_keeps_the_slots_far_from_it`. Extending a spray keeps what it placed
   before the stroke's last segment: `scatter/it::spray::extending_a_spray_keeps_what_it_placed`.
4. Re-deriving keeps pins and tombstones, never refills a tombstoned slot, keeps what was moved or swapped by hand,
   reports overrides whose slot is gone, assigns every existing id to keep, update or remove, and keeps fresh
   instances the spacing away from those kept by hand: `scatter/it::rederive::rederiving_keeps_pins_and_tombstones`; fresh placements keep the spacing from obstacles,
   but instances moved or kept by hand can stand closer together:
   `scatter/it::rederive::two_instances_moved_together_are_kept_even_inside_the_spacing`. Nothing changed by hand is removed:
   `scatter/it::rederive::instances_kept_by_hand_keep_fresh_ones_the_spacing_away`, and when holding one crowds
   another, over thirty blobs at two lattice offsets:
   `scatter/it::rederive::no_instance_changed_by_hand_is_removed_when_held_ones_crowd_it`; an unchanged area keeps
   everything: `scatter/it::rederive::rederiving_an_unchanged_area_keeps_everything`.
5. Raising the density only adds instances: `scatter/it::fill::raising_the_density_only_adds_instances`. Heavier mix
   items appear more often: `scatter/it::fill::heavier_mix_items_appear_more_often`; sizes and rotations stay in their
   ranges: `scatter/it::fill::sizes_and_rotations_stay_in_their_ranges`; falloff thins and shrinks only the edge band:
   `scatter/it::fill::falloff_thins_and_shrinks_toward_the_edge`.
6. The same inputs give the same instances on one worker or many, and a new seed others:
   `scatter/it::fill::the_same_area_gives_the_same_fill_on_any_worker_count_and_a_new_seed_another`.
7. Parameters and work budgets are checked; the instance cap refuses the placed result after placement, never truncates it.
   Degenerate areas and extreme spacings give valid fills or honest refusals; hostile numbers never panic:
   `scatter/it::hostile::every_setting_out_of_range_is_refused_by_name`,
   `scatter/it::hostile::work_past_the_budget_is_refused_before_it_is_done`,
   `scatter/it::hostile::tiny_edge_insertion_budgets_refuse_a_fill_and_a_spray_mask`,
   `scatter/it::hostile::degenerate_areas_and_extreme_spacings_give_valid_fills`,
   `scatter/it::hostile::fills_and_sprays_from_hostile_numbers`; re-deriving is bounded and refuses a spacing that is
   not a number in range: `scatter/it::hostile::rederiving_is_bounded_and_refuses_a_bad_spacing`. A window's scans
   walk its indexes of the instances, not its rectangles' rows (`Counters::scanned` counts every step), so each scan
   costs at most the instances in its index, however far its rectangle reaches; a mask rectangle is clipped to the whole fill grown
   by one cell (`Dirty::near` is not: see 8), so the window keeps to the fill and a taller one scans no more:
   `scatter/it::hostile::a_tall_dirty_rectangle_is_clipped_to_the_fill_before_scanning`; pinned instances moved
   far off, which merge the window's rectangles into ones far taller than the fill, cost no more scanning when a
   hundred times farther apart, and the plan is the whole fill's:
   `scatter/it::hostile::far_off_pinned_instances_bound_the_window_scans_by_the_instances`. A pinned, moved chain
   adding a slot a round rescans its rectangles across the instances each round; doubling it at most doubles
   `Counters::scanned`, and past its scan budget (`MAX_RECTS` passes over the instances) the loop falls back:
   `scatter/it::hostile::a_pinned_moved_chain_adding_a_slot_a_round_has_bounded_scans`.
8. A window whose grids span at least the whole fill falls back for `Cost` before another closing scan;
   the small fully pinned regression fixture scans fewer steps than its cells: `scatter/it::hostile::a_fully_pinned_fill_falls_back_before_scanning_the_whole_window_again`.
   On a settled fill, a windowed re-derivation that stops changes exactly what the whole fill's would (pins, far moves into the window, scalings, tombstones, a twin slot, held chains across
   its edge): `scatter/it::rederive::a_windowed_rederivation_that_stops_equals_the_whole_fill`,
   `scatter/it::rederive::a_windowed_rederivation_beside_a_pinned_moved_tombstone_equals_the_whole_fill`; an orphan
   far outside the fill whose override is reset, with `Dirty::near` covering it, is removed as the whole fill removes
   it: `scatter/it::rederive::an_orphan_far_outside_the_fill_with_its_override_reset_is_removed_as_the_whole_fill_removes_it`. A shape read for a
   window winds as the whole shape at every point inside it:
   `scatter/lib::clip::tests::a_shape_read_for_a_window_winds_as_the_whole_shape_inside_it`,
   `scatter/lib::clip::tests::a_far_ring_around_the_window_winds_around_it_and_one_beside_it_is_dropped`. The window's rules are each
   needed: a held chain freed far from the edit, and the largest footprints beside a long road:
   `scatter/it::rederive::a_held_chain_freed_far_from_its_window_is_followed_to_its_end`,
   `scatter/it::rederive::the_largest_footprints_and_a_long_road_change_fresh_places_far_from_it`.

## Contracts

- Canonical arithmetic (architecture §4.3): positions are grid integers; inside tests use exact integer cross products
  and spacing tests exact squared integer distances. Footprint clearance and fill falloff distances use floating-point
  `sqrt` after integer projection tests; spray falloff uses floating-point across-band distance,
  and spray frames use IEEE `+ − × ÷ sqrt`; no trigonometry. Its `clippy.toml` carries geom's
  canonical-arithmetic bans, and it is in `cargo xtask determinism`'s geometry list. The seed hash is
  counter-based SplitMix64 over (seed, stream, slot) (`src/hash.rs`): changing a recipe's streams changes
  `RECIPE_VERSION`.
- The lattice is anchored to the map's origin (cell side = spacing), not to the area, so an area that moves or grows
  keeps the lattice slots it still covers. Two fills with one seed and spacing share candidate slots and their hashes,
  not placement fate: shapes, masks and conflict neighbours can differ across their boundary.
- Outputs are stored results (§5.4): SC2/SC4 write `Placed` as `doc::Payload::Instance` with `area: (id, slot)`, and
  apply a `Rederived` plan in one transaction. Re-deriving reads slots, symbols, transforms and overrides; whether an override is kept
  on newly invalid ground is reported (`orphaned`), and one kept as it was because its fresh place is blocked
  (`held`); the command decides what to tell the user. Every non-tombstone instance kept somewhere other than its fresh place is an
  obstacle (bucketed by cell): fresh places within the spacing of it stay empty. A tombstone is never an obstacle,
  even when pinned and moved: its point never blocks a fresh place (#559, Issue A).
- `rederive_within` assumes a settled fill before the edit, unchanged area, parameters and footprints, and a complete
  dirty set: mask changes in `Dirty::mask`; added, changed or removed instances in `Dirty::near`, covering old and new
  places and slot cells. The shapes closure returns the new mask exact inside each requested window, with the mask’s
  own edges within a quantum of it. Duplicate slots are resolved by lowest id; the others are removed or kept as
  orphans for overrides. In a local plan, `keep`, `held`, `orphaned`, `duplicates` and `blocked` cover the window only;
  instances outside it remain unchanged.
- Spray size endpoints must be in range and ordered; mix length is bounded and every item must have nonzero weight.
  Invalid sizes or mix lengths are named parameter refusals; invalid mix items use `ScatterError::Area`.
- Footprints come from the pack (the caller): `scatter` never names a `pack` type.

## Status

#653: stationary spray discs, spacing and masks: `scatter/it::spray::a_stationary_path_sprays_its_disc_and_respects_spacing_and_masks`. Paths with length are unchanged.

Partial: fills, sprays and re-derivation, including settled window plans. History, limitations and
card-audit coverage gaps: [Status](STATUS.md).

## Read first, by task

- Fills: the crate doc in `src/lib.rs` (the four steps and why each is local), then `src/fill.rs` and `src/shape.rs`.
- Sprays: `src/spray.rs` and `src/track.rs` (adapted, see its header); re-deriving: `src/rederive.rs`; in a window:
  `src/window.rs` and `src/clip.rs`.
- Tests: `tests/it/main.rs` (the seeded inputs and independent geometry), then the module for the behaviour.

## Checks

`cargo test -p fantasymapcraft-scatter`, `cargo clippy -p fantasymapcraft-scatter --all-targets -- -D warnings`,
`cargo xtask wasm`, `cargo xtask determinism --static`; the sheet:
`cargo run --release -p fantasymapcraft-packtool --example scatter_sheet -- <out.png>` (`--timing` for the numbers).
