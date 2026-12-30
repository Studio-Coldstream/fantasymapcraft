# fantasymapcraft-lines

Agent card. `cargo xtask cards` checks its headings, its dependency line and that the tests and paths it names exist, not that what it says is true; a PR that changes an invariant or contract updates this card.

## Purpose

The geometry of rivers and routes (HP-06; decisions D55, D56, D100). The river line tool's river: a few steps and a
saved preset (meander amplitude and wavelength, mouth width, taper, jaggedness, irregularity, seed) give a river that
winds along every step, widest at the mouth and narrowing to a long sharp point at the source; the river's recipe
version picks the recipe that draws it, every known version kept bit for bit. Routes (roads, trails, sea routes): a
casing, a fill and dashes laid out by arc length per segment. Pure functions: no document, no commands, no I/O.
The design and its open questions: hard problem HP-06's solution note, in the private plan.

## Layer and dependencies

Layer L4. Depends on: base, geom. Used by: derive, packtool, testkit, tools.

## Public API

- `river(steps, mouth, preset, limits, budget) -> River`, and `river_into`, which narrows its ends into the rivers they are in (`src/confluence.rs`: a round end inside the far bank, `Entry`): `RiverPreset` (with `check`; `irregularity`, `recipe`: 1 to
  `RECIPE_VERSION`, 3, the newest; `SMOOTH_RECIPE`), `Mouth` (`First`, `Last`:
  which end is at the sea or a lake), `River` (`centreline` mouth first, `half_widths`, `left` and `right` banks,
  `outline`, `meander`: the amplitude reached, `relaxed`: bank points folding back in tight bends). Bounds:
  `river::{MAX_AMPLITUDE_MU, MIN_WAVELENGTH_MU, MAX_WAVELENGTH_MU, MIN_MOUTH_WIDTH_MU, MAX_MOUTH_WIDTH_MU}`; shape
  constants `MAX_SWING`, `FLARE`, `FLARE_LENGTH`, `JAG`, `TIP`, `SAG`; version 2's `AMPLITUDE_VARY`, `WAVELENGTH_VARY`,
  `SLOW_AMPLITUDE`, `SLOW_WAVELENGTH`, `EVENT_RATE`, `KINK`, `KINK_SWING`, `STRAIGHT`, `INLET`, `INLET_LENGTH`,
  the joints' least half side `MIN_HALF`.
- `route(steps, style, limits, budget) -> Route`: `RouteStyle` (`casing`, `fill`, `dash`; `ROAD`, `HIGHWAY`, `TRAIL`,
  `SEA_ROUTE`; `check`), `DashPattern`, `Route` (`casing`, `fill`, `dashes`), `Dash` (`segment`, `from`, `to`,
  `region`). Bounds: `route::{MIN_WIDTH_MU, MAX_WIDTH_MU, MIN_DASH_MU, MAX_DASH_MU}`.
- Smooth routes (D179): `route_spans(steps, smooth, limits, budget)` (each stored span flattened on its own, its
  endpoints retained; at most `MAX_SPAN_SEGMENTS` segments a span),
  `curved_route(steps, smooth, style, limits, budget)` (a casing, fill and dashes following the smooth spans).
  `flattened_route(points, style, …)`: its casing and fill along a stretch of those spans; `Span`: one span before it
  is flattened (its box, its cost). With `smooth` false, `curved_route` is `route`
  (as it is with two steps) and the spans are the straight step pairs; past the sample budget a smooth route is
  refused `LinesError::CurveSamples`.
- `junction` (R5 LI5a): `nearest(steps, p) -> Option<Nearest>` (`Place::Step` or `Place::Segment`, the point, the
  squared distance), `project` (onto a segment, clamped), `crossing` (of two segments) `-> Option<GridPoint>`,
  `d2`: exact integer arithmetic, rounded half to even onto the grid. `nearest` is `None` for no steps and
  `crossing` for parallel or disjoint segments; `project` and `d2` return their value directly. No `Limits` is
  taken: callers keep every point inside the `Limits` extent the exact arithmetic assumes.
- `bridge` (R6 C8; `swath`, a whole band of any width about a line, for R7 B10's tunnels): `Water::new(area, budget)` (the water's edges in a grid of cells, built once for many lines), `wet_runs(steps, &Water, budget) -> Wet` (`Run`: arc lengths in and out, how steeply it meets the edge, by the crossing and by the run as a whole; `read`: the edges read, for a caller's budget), `strip` (a stretch's band, square ends), `bridges(steps, &Water, BridgeStyle, limits, budget) -> Crossings` (`Bridge`: deck, parapets with wings, planks where the style has them; `Unbridged`: `Along`, `Ends`, `TooLong`), `shadow(deck, &Water, …, meter)` on the water near it, charging the deck's points and that water's before its boolean; `crossings(steps, &Water, CrossingStyle, limits, budget, meter) -> RoadCrossings` (a road over rivers, its flattened curve up to `max_samples` points: `Bridge`s and `Ford`s, each ford its gap reaching past a slanting river's meeting with the road's sides, the river in it widened to `CrossingStyle::least` or what its stones need, and its stones, two to `MAX_STONES`, wholly in the water; every edge read and crossing built charged to `meter` first (a crossing by the road's points along its whole reach and a ford by the points of the water near it, which alone it reads), `LinesError::Stopped` when it says no); decks end square to the way they run into their ends (a road hooking away by an end cuts none of the deck), wings only where the road runs on straight; `LinesError::Crossings` past the boolean budget's segment pairs.
- `LinesBudget` (steps, samples, dashes, the boolean's budget, the round joins' tolerance, version 2's joint rounds;
  clamped to `MAX_STEPS`, `MAX_SAMPLES`, `MAX_DASHES`, `MAX_JOINT_ROUNDS`), `LinesError` (implements `Explain`).

## Invariants

1. A river stays within its meander amplitude of its steps (every centreline vertex, after rounding), starts on its
   mouth step and ends on its source step, and with an amplitude it does leave the line:
   `lines/it::river::a_river_stays_within_its_amplitude_of_each_step`; so does every point between its vertices, round
   sharp corners too: `lines/it::river::the_centreline_between_its_vertices_stays_within_the_amplitude`. Bend spacing
   and reach change from one bend to the next: `lines/it::river::bends_vary_from_one_to_the_next`; every bend keeps a
   curved apex, no flat tops: `lines/it::river::every_bend_keeps_a_curved_apex` (version 2: each side of the apex
   on its own, as a kink turns sharper to one side; a flat top beside a sharp shoulder fails that measure:
   `lines/it::river::a_flat_top_beside_a_sharp_shoulder_is_not_a_curved_apex`). Version 2's bends vary more along the river, four bends
   at a time: `lines/it::river::irregular_bends_vary_more_along_the_river_than_version_1`; kinks and straighter
   stretches come only with irregularity, more as it rises:
   `lines/it::river::kinks_and_straighter_stretches_come_with_irregularity`; its inlet is rough and the roughness stays
   in it: `lines/it::river::irregular_rivers_have_rough_inlets`.
2. The width never shrinks downstream, the source is a point, and the banks are wider apart near the mouth than near the
   source, over 200 seeded rivers of every taper and jaggedness (whose outlines in that sweep are also one region
   without holes): `lines/it::river::width_grows_toward_the_mouth`. That hole-freedom is no version-1 promise: a
   version-1 outline keeps a hole, rarely, where a fold or a self-touch closes land off (Status below). A longer
   taper is thinner upstream and changes neither the
   centreline nor the mouth: `lines/it::river::a_longer_taper_is_thinner_upstream`; below 0 it starts that share of its mouth's width, as wide all along at −1: `lines/it::river::below_no_taper_a_river_starts_as_wide_as_asked`; rougher banks stray further from
   the profile: `lines/it::river::rougher_banks_stray_further_from_the_profile`. However narrow the mouth, the outline
   runs to the source step: `lines/it::river::a_narrow_river_reaches_its_source`. A version-2 outline is one region
   without holes (its outer rings; joints where a few-quanta hairpin comes apart) or the river is refused by name,
   `LinesError::InPieces`, never returned in parts:
   `lines/it::river::a_version_2_river_has_no_hole_where_its_pieces_leave_a_gap`,
   `lines/it::river::a_version_2_hairpin_a_few_quanta_wide_stays_one_region`,
   `lines/it::river::a_version_2_river_that_crosses_itself_is_one_region_without_holes`.
3. Bends tighter than the half width are reported, and the outline (overlapping hulls of consecutive bank pairs)
   stays canonical:
   `lines/it::river::a_bend_tighter_than_the_half_width_is_relaxed_and_reported`. The outline stays within the local
   bank distance (widened by `SAG`) of the centreline, or of version 2's joint squares where it took them, round a
   corner sampled far more coarsely than the river is wide too:
   `lines/it::river::the_outline_stays_within_the_banks_round_a_corner`.
4. The same inputs give the same river, one worker or many; a new seed gives other meanders with the same ends:
   `lines/it::river::the_same_inputs_give_the_same_river_and_a_new_seed_another`,
   `lines/it::river::one_worker_or_many_give_the_same_rivers`.
5. Straight routes' dashes are anchored per segment: moving one step changes the dashes of the two segments that meet there and no
   others; a step always falls in a gap: `lines/it::route::an_edit_leaves_the_dashes_outside_it_unchanged`,
   `lines/it::route::a_step_falls_in_a_gap`. When a casing is present and at least as wide as the fill, a casing
   holds its fill and is one band: `lines/it::route::a_casing_holds_its_fill`. Smooth routes space their dashes by
   the arc length of each stored span, keeping the on/off ratio, with nonempty regions reaching both butt ends;
   `curved_route` without smooth is the straight `route`:
   `lines/it::route::smooth_dashes_keep_arc_length_spacing_and_butt_ends`,
   `lines/it::route::curved_route_without_smooth_is_the_straight_route`.
6. Every setting and budget is checked before work and refused by name; hostile numbers are refused or give canonical
   geometry: `lines/it::hostile::every_setting_out_of_range_is_refused_by_name`,
   `lines/it::hostile::lines_past_the_budget_are_refused_before_work`; an unknown recipe version is refused by name,
   never a panic: `lines/it::hostile::an_unknown_recipe_is_refused_by_name`; a line within the step limit that needs
   no extra samples (amplitude 0, so no corner cutting multiplies its stations) is not refused for them:
   `lines/it::hostile::a_line_within_the_step_limit_is_not_refused_for_its_samples` (with amplitude, base cutting
   multiplies stations and such a line can be refused for samples). A smooth route past its sample budget is
   refused as `LinesError::CurveSamples`: `lines/it::route::a_smooth_route_past_its_sample_budget_is_refused_as_curve_samples`;
   the hostile sweep also runs the smooth spans and route: `lines/it::hostile::rivers_and_routes_from_hostile_numbers`.
7. Every known recipe stays evaluable bit for bit (D100): version 1 as it was before versions, version 2 as it was
   made: `lines/it::recipe::version_1_rivers_are_unchanged_bit_for_bit`,
   `lines/it::recipe::version_2_rivers_are_unchanged_bit_for_bit` and version 3 draws alike but for a river without an amplitude, a smooth curve through its steps: `lines/it::recipe::a_version_3_river_without_an_amplitude_curves_through_its_steps`. Invariants 1, 3, 4 and 6 hold for all, and invariant 2's widths for both, over seeded rivers of every irregularity (the tests' 200 seeded rivers are 100
   of each); invariant 2's hole-freedom is version 2's alone.
8. The nearest point of a route is no farther than any step, nor than any point of a segment beyond the grid's
   rounding, and a projection that rounds onto a step is that step:
   `lines/it::junction::the_nearest_point_on_a_route_is_no_farther_than_any_step_or_segment`; projections clamp to the
   segment and crossings lie on both: `lines/it::junction::projections_clamp_to_the_segment_and_crossings_lie_on_both`;
   the absolute point is rounded once, so a segment's ends or two segments in either order give the same point:
   `lines/it::junction::half_quanta_round_as_coordinates_whatever_the_order_of_the_ends`.

## Contracts

- Canonical arithmetic (architecture §4.3): only `+ − × ÷ sqrt`, `floor` and `base::canon` (`canon_sin_cos` in
  turns, rounding onto the grid), in a fixed order; seeded variation is a SplitMix64 hash of the seed (`src/noise.rs`),
  so the same inputs give the same bits on every target. Its `clippy.toml` carries geom's canonical-arithmetic bans,
  and it is in `cargo xtask determinism`'s geometry list.
- Recipes (D100): a known recipe version never changes; a change to the river's shape is a new version, and the
  stored river names its version (`doc`'s `LineShape::River::recipe_version`).
- Outputs are derived, never stored: LI2 stores steps and presets (DM2's payloads) and LI3 derives drawings from them; `derive`
  (`crates/derive/src/build/lines.rs`) is the one place a stored line becomes these inputs, and draws realm borders with `route`'s band.
- Routes draw per class: every casing below every fill (HP-06 §3.7); LI3 orders the display list.
- Widths are in map units (rivers scale with the map).

## Status

R6 C8: where a line crosses water (`src/bridge.rs`): wet runs by arc length, robust to a crossing at a vertex or a touch (`lines/lib::bridge::tests::a_crossing_at_a_corner_of_the_water_is_one_run`); a line from the bank goes in there, one along the bank is dry, one of a point has none (`lines/lib::bridge::tests::a_street_from_the_bank_is_bridged`, `lines/lib::bridge::tests::a_street_along_the_bank_or_of_one_point_has_nothing_to_say`); the index reads few edges (`lines/lib::bridge::tests::a_river_crossed_many_times_gets_a_bridge_at_each_and_reads_few_edges`); a street's bridges, none where it runs along the water (also by the run's chord, so a dip that then follows the bank counts), ends in it or crosses too much (`lines/lib::bridge::tests::a_street_across_water_gets_a_bridge_and_one_along_it_is_told_why_not`, `lines/lib::bridge::tests::a_bridge_follows_the_street_and_the_water`); `strip` is a pier's band (`tools`' `surface.pier`). A road over rivers: bridged where at least `band` across, forded where narrower (a brook crossed square too, while a short run at a shallow angle only brushes the bank), none where it ends in the water, two arms close together one crossing: `lines/lib::bridge::tests::a_road_bridges_a_wide_river_fords_a_brook_and_crosses_nothing_it_does_not_cross`. A ford shows the water across both road edges and widens a thin brook, a deck ends square, wings only on a straight road, the search metered, a flattened road of many points crosses: the tests derive's STATUS names ("A world road's crossings"). A world road's bridge closer to its next crossing than `CrossingStyle::join` goes over both: `lines/lib::bridge::tests::crossings_closer_than_their_bridges_reach_are_one_bridge`. A rough bank whose tooth lies along the road where it is crossed does not make a ford of a wide river: `lines/lib::bridge::tests::a_rough_bank_along_the_road_is_bridged_all_the_same`.
D179 (#428): `route_spans` and `curved_route` interpolate clicked points with limited angle-bisector cubic handles; monotone span projection prevents local loops, and departure is at most chord/6 plus two quanta. Canonical flattening refuses beyond 256 segments per span or the total sample budget; dashes follow arc length per stored span with butt caps. Straight `route` remains unchanged. #449: a smooth route's bands join consecutive segments along their mitre instead of a disc at every point of the curve: at most the round joins' tolerance from a round band, with a disc where a corner is too sharp for that (hairpins, reversals, closed roads and bends tighter than the band: `lines/it::route::a_smooth_band_is_as_wide_as_asked_all_along_its_curve`), with fewer vertices and many times faster on a long road. A step put on the curve (a road junction) moves it only from the step before its span's to the step after it, by under a sixteenth of the span's chord: `lines/it::route::a_step_put_on_a_smooth_route_shifts_it_little_and_only_beside_it`. Guards: `lines/it::route::smooth_spans_interpolate_without_local_loops_and_have_bounded_deterministic_samples`, `lines/it::route::smooth_casings_fills_and_dashes_follow_the_same_curve`, `lines/it::route::curved_route_without_smooth_is_the_straight_route`, `lines/it::route::a_smooth_route_past_its_sample_budget_is_refused_as_curve_samples`, `lines/it::route::smooth_dashes_keep_arc_length_spacing_and_butt_ends`.

R5 LI1: rivers from the river line tool's steps and presets, with width profiles, banks, outlines and relaxation;
routes with casings, fills and per-segment dashes; the review sheet is packtool's `lines` command. R5 LI1b (D100):
recipe versions, and version 2's seeded irregularity (bends that grow, shrink and stretch slowly along the river, now
and then a kink or a straighter stretch, a rough inlet); the sheet shows each natural preset at three irregularities.
R5 LI3 draws them (`derive`'s builder): rivers clipped to land, mouths that break the coast's line, casings below fills,
realm borders as route bands. R5 LI5a: where a point meets a route (`src/junction.rs`), for `tools`' road networks.
Not here, by plan: mouths that follow coast edits, clean junction drawing (`derive`'s, R5 LI5b, from these bands), the freehand river brush (D55; LI4, Part 2). Meanders do not migrate or cut off into oxbow lakes; a
river that touches itself makes an outline with a hole by version 1 (HP-06 §4.1, left open); so, rarely, does a bend
much tighter than the river is wide (12 in 20 000 seeded rivers of the tests' ranges). Version 2 draws both as water
(none in 480 000 seeded version-2 rivers had a hole or a second part). No command upgrades a river's recipe yet.

## Read first, by task

- Rivers: the module doc of `src/river.rs` (the six steps, the recipes), then `src/path.rs` (corner cutting, positions by arc
  length); routes: `src/route.rs`, `src/curve.rs` (the smooth spans); junctions: `src/junction.rs`.
- Tests: `tests/it/main.rs` (the seeded inputs), `tests/it/recipe.rs` (the recorded digests), `tests/it/river.rs`, `tests/it/route.rs`, `tests/it/junction.rs`, `tests/it/hostile.rs`.

## Checks

`cargo test -p fantasymapcraft-lines`, `cargo clippy -p fantasymapcraft-lines --all-targets -- -D warnings`,
`cargo xtask wasm`, `cargo xtask determinism --static`; the sheet: `cargo run -p fantasymapcraft-packtool -- lines`.
