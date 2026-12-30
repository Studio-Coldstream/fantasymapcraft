# fantasymapcraft-brush

Agent card. `cargo xtask cards` checks its headings, its dependency line and that the tests and paths it names exist, not that what it says is true; a PR that changes an invariant or contract updates this card.

## Purpose

The brush evaluator's stroke geometry (CONCEPT §2, Appendix B; HP-00): from a ribbon's knots and a recipe, on canonical
arithmetic and headless, it computes the spine, the chain (at once or for a growing stroke) and the dry body, and adapts
recipes to the Hand (`brush::hand`). It does not draw (that is `render` and `gpu`), store (`doc`, `format`) or define the
brush types (`brush-model`); the Hand that makes knots is `stroke`'s. The lattice looks are `marks`
(`crates/marks/README.md`) and the land region with its consequences `region` (`crates/region/README.md`), both ranked
above this crate (R3.9). Unstable: built for the P1 feel rig, and it changes with it.

## Layer and dependencies

Layer L4. Depends on: base, brush-model, geom, stroke. Used by: derive, engine, feelrig, gpu, marks, region, testkit, ui-egui. Dev-dependency of: cli.

## Public API

- `capsule_depth` / `TaperedSeg` — the exact tapered capsule of B.1, the one primitive the dry body and the wet shader share.
- `Spine` / `SpinePoint` — centripetal Catmull-Rom through the knots, flattened by B.6's rule into the canonical chain of points; a `SpinePoint` is one flattened point with its stored `u`, time, pressure and speed.
- `Evaluator` / `Chain` / `ChainVertex` / `Segment` / `Chain::segments` / `OutTaper` — radius and outputs at every point (size, dynamics, end taper, out-taper); `SPEED_FULL_PX_PER_S` — the speed the `Speed` input reads as 1.
- `IncrementalChain` (`push`, `push_with_tail`, `tail`, `chain`, `finish`) — the same chain for a growing stroke: stable segments kept, the provisional tail recomputed; `incremental::capsule` — a segment's capsule, which `marks` samples.
- `MonotoneCurve` / `Dynamics` / `Inputs` / `Outputs` / `MIN_CURVE_STEP` — the monotone piecewise-cubic curve (neighbouring points at least `MIN_CURVE_STEP` apart in input) and the input → curve → output maps.
- `body` / `ribbon_body` / `BodyBudget` — the dry body as canonical polygons; `segment_has_area` — its per-segment rule; `body::hull_loops` — the hulls whose union is the body, which `region` grows and unites; `body::union_input` — the vertices it gives the union, counted without a polygon and without `hull_loops`' other checks (no map limits, positions or radius reach: each nonpositive radius contributes one disc point, adding two to the count without validating tolerance; otherwise the radius must be finite and the scaled tolerance finite and positive, within the disc vertex budget; empty input returns zero without validation; a caller's reservation, #271b, guarded in `engine` by `engine/memory::a_body_union_past_its_room_is_refused_first`).
- `hand::hand_override` / `hand_params` / `new_hand` / `HandSetup` / `speed_to_pressure` / `speed_sets_pressure` / `knot` / `hand_knot` / `MouseOutTaper` — the Hand adapter (`new_hand` refuses with `HandSetup`, below).
- `BrushError` — every refusal of `brush`, `marks` and `region` except `hand::new_hand`'s `HandSetup` (a `BrushError` curve refusal or a `stroke` `HandError`), with a reason (`is_edge_budget`: one of the three edge limits, which a land stroke's final is refused for, #328 PR 3b1, `brush/lib::error::tests::the_edge_budget_predicate_matches_exactly_the_edge_limits`); `ALGORITHM_VERSION` — the version stored results name.

## Invariants

1. The capsule's closed form is its definition (the deepest disc along the segment), bit-identical under translation by whole quanta for grid-integer coordinates — every chain segment's ends are grid points, and the test shifts fractional segments and points by whole quanta to the same bits: `brush/it::capsule::depth_is_the_deepest_disc_along_the_segment`, `brush/it::capsule::depth_does_not_depend_on_where_the_segment_is`, `brush/it::capsule::the_reviews_counter_example_is_inside`.
2. Spine, chain and body do not depend on how knots are batched; stable segments never change as the stroke grows; the incremental chain is the evaluator's, and after pen-up its stable vertices are the evaluator chain's vertices (but `stable_segments` then counts every segment, the vertices minus one, where before pen-up it is the evaluator chain's stable count on the final knots alone): `brush/it::spine::any_split_of_the_knots_gives_the_same_spine_chain_and_body`, `brush/it::spine::stable_segments_never_change_as_the_stroke_grows`, `brush/it::lattice::the_incremental_chain_is_the_evaluators_chain_after_every_push`, `brush/it::lattice::the_incremental_chain_follows_the_evaluator_through_awkward_knots_and_refusals`.
3. The dry body is within τ plus grid rounding (half a quantum per coordinate, and the booleans' snapping of crossings) of the exact union of capsules, both ways, as regions; its rings are canonical (B.6 "Order"): `brush/it::bodies::the_body_is_within_tolerance_of_the_exact_union_both_ways`, `brush/it::bodies::a_hole_or_a_missing_piece_in_the_body_is_measured`, `brush/it::bodies::every_body_ring_is_canonical`.
4. Curves pass through their points and never turn back; one too steep is refused: `brush/it::dynamics::curves_pass_through_their_points_and_never_turn_back`, `brush/it::dynamics::curves_too_steep_to_evaluate_are_refused`, `brush/it::hostile::curves_from_hostile_numbers`.
5. A refused push changes nothing, and one out-taper length serves a whole stroke: `Spine::push`, `IncrementalChain::push` and `push_with_tail` leave the spine, the stable vertices and the stored out-taper length as they were (a `push_with_tail` whose provisional knots refuse rolls its final knots back too), and a second out-taper length is refused (`BrushError::TaperChanged`): `brush/it::lattice::a_refused_push_with_tail_leaves_the_spine_and_chain_unchanged`, `brush/it::lattice::the_incremental_chain_follows_the_evaluator_through_awkward_knots_and_refusals`, `marks/it::lattice::an_out_taper_of_another_length_is_refused`.
6. Taper distances are differences of the stored material coordinate `u`, never recomputed from the geometry, and pixel lengths are converted once with the ribbon's draw scale when the `Evaluator` is made, so flattening does not move them. Replaying the same recipe with the stored draw scale reproduces its pixel lengths independently of current zoom; changing the recipe's lengths can change the result: `brush/it::spine::the_spine_passes_through_the_knots_with_their_values`, `brush/it::spine::a_growing_stroke_always_ends_tapered`, `brush/it::dynamics::pixel_lengths_follow_the_draw_scale_and_map_lengths_do_not`.

Across all of it: canonical bytes on every target (`brush/it::golden::the_corpus_hashes_to_the_recorded_bodies`);
hostile input is refused or computed, never a panic (`brush/it::hostile::ribbons_from_hostile_knots`); refusals come before the work they size, the one exception being the body's outline budget (`max_vertices_per_mu`), which measures the finished outline after the hulls and the union (`brush/it::bodies::bodies_out_of_bounds_are_refused_before_work`).

## Contracts

- **`gpu` wet pass, capsule vectors.** `testdata/capsule_vectors.json` (our own; depth and `s*` in `f64`, decimals and
  bit patterns as `f64::to_bits` in hex, most significant digit first): `brush/it::vectors::the_vector_file_is_what_capsule_depth_gives`,
  `brush/it::vectors::the_decimals_and_the_bit_patterns_agree`; read by `gpu/it::wet::gpu_wet_capsule_depth_matches_the_shared_vectors`.
- **`segment_has_area`** is the body's per-segment area rule at the same tolerance; `gpu::wet` calls it
  (`crates/gpu/src/wet.rs`) with the default disc budget and draws a segment it refuses (`unwrap_or(true)`), and the rule
  checks no map limits, so wet ink can exist where the dry body refuses the whole chain (an off-map disc, a disc over
  budget): `brush/it::dry::segment_has_area_is_the_bodys_rule`, `gpu/it::wet::gpu_wet_ink_exists_only_where_the_dry_body_has_area`.
- **`brush::hand`** is the one recipe-to-Hand adapter for `engine` (`crates/engine/src/stroke.rs`), the feel rig
  (`apps/fantasymapcraft-feelrig/src/stroke.rs`) and `testkit`'s conformance run: `brush/lib::hand::tests::recipe_hand_settings_reach_the_hand_by_the_rule`,
  `brush/lib::hand::tests::a_written_value_applies_even_when_it_equals_a_device_default`, `brush/lib::hand::tests::mouse_pressure_falls_with_speed_along_the_recipe_curve`,
  `brush/lib::hand::tests::only_mouse_and_touch_ribbons_have_an_out_taper`, `brush/lib::hand::tests::knots_convert_both_ways_without_loss`,
  `brush/it::hand::prediction_ms_written_and_absent_resolve_by_the_rule`, `brush/it::hand::mouse_ribbons_have_a_mouse_out_taper`,
  `brush/it::hand::speed_sets_pressure_is_false_exactly_for_a_constant_curve`.
- **Versions.** `ALGORITHM_VERSION` (now 2: `geom`'s pairing rule at touching points, P1b-O1b) changes whenever the
  same ribbon and recipe would give a different body or region;
  `engine` records it beside `stroke`'s `HAND_VERSION`. The golden hashes here and in `marks` and `region` catch an
  unbumped change; this corpus includes a body under a `Speed` map and a body under `MouseOutTaper`, so both paths are
  hashed (`brush/it::golden::the_corpus_hashes_to_the_recorded_bodies`).
- **`marks` and `region`** build on this crate: `marks` samples the chain's capsules, `region` applies the body and grows
  its hulls; both refuse with `BrushError`.

## Status

- R5 CO2b: a moved ribbon's spine and body are worked out where it was drawn and shifted (worked out where it is, a body could differ by some quanta, and the land's outline with it).
- `brush` 1 (P1 feel rig): the exact tapered capsule for the round nib with its shared test vectors; the centripetal
  Catmull-Rom spine flattened canonically and independent of how knots arrive; the monotone curve and the dynamics maps for
  pressure and speed to size, load and roughness; radii with the end taper on the current end; the dry body as the union
  of integer hulls. The elliptical nib and the other inputs and outputs are refused.
- `brush` 2: the chain of a growing stroke at a cost that follows the new knots; and `brush::hand`, the recipe-to-Hand
  adapter with its precedence rule, the mouse's speed-to-pressure map and tapers, and lossless knot conversion. A
  constant curve is a set width (`speed_sets_pressure` false; land, D60), which the rig's tuning keeps.
- `brush` 3: `segment_has_area`, the body's rule for a segment with area, which the wet pass follows (`gpu::wet` calls it).
- R3.9 (P1b-0a): the lattice looks moved, unchanged, into `marks` and the region target with its consequences into
  `region`; `brush::X` became `marks::X` or `region::X`, and `brush::region::X` became `region::X`.
- Fix #271b: under the union's byte cap (`BodyBudget::boolean`'s `max_bytes`, a caller's reservation) `body::hull_loops` refuses the union's edge term (`geom::BYTES_PER_EDGE` an input vertex) before any polygon, so the bound's own counting stays within it; `body::union_input` lets `engine` reserve a body's union. Nothing changes without a cap.
- Fix #561 (card audit, D200): this card corrected to the code — the public API additions above, the refused-push, taper-ruler and draw-scale invariants, and the `within τ`, refusals-before-work, `BrushError`, translation, post-finish `stable_segments` and `segment_has_area` qualifications — and `body::union_input`'s doc corrected with it. Tests added: `brush/it::lattice::a_refused_push_with_tail_leaves_the_spine_and_chain_unchanged`, `brush/it::hand::prediction_ms_written_and_absent_resolve_by_the_rule`, `brush/it::hand::mouse_ribbons_have_a_mouse_out_taper`, `brush/it::hand::speed_sets_pressure_is_false_exactly_for_a_constant_curve`, `brush/it::dynamics::softness_changes_nothing`, and speed-map and `MouseOutTaper` bodies in `brush/it::golden::the_corpus_hashes_to_the_recorded_bodies`.
- Refused, not approximated (`BrushError`): the elliptical nib; inputs `TiltAltitude`, `TiltAzimuth`, `Direction`,
  `Twist`, `Distance`, `Random`; outputs `NibAngle`, `Softness`, `Scatter`; `Feather`. The stroke's `softness` override
  is read by nothing here (`brush/it::dynamics::softness_changes_nothing`).

## Read first, by task

- To change the chain: read `src/spine.rs`, `src/chain.rs`, `src/incremental.rs`, `src/dynamics.rs`. Spec: CONCEPT §2.1–§2.3, B.6.
- To change the capsule or the body: read `src/capsule.rs`, `src/body.rs`, then `crates/gpu/src/wet.rs`; bump
  `ALGORITHM_VERSION`. Spec: CONCEPT B.1, B.6.
- To change the Hand adapter: read `src/hand.rs`, then `crates/engine/src/stroke.rs`. Spec: CONCEPT §2.7; P1 plan §3.8.
- To change a refusal: read `src/error.rs`; `marks` and `region` refuse through it too.

## Checks

- `cargo test -p fantasymapcraft-brush` (the `it` target and the unit tests).
- `cargo clippy -p fantasymapcraft-brush --all-targets -- -D warnings`
- `cargo xtask wasm`
- A changed primitive, chain or body: `cargo test -p fantasymapcraft-marks -p fantasymapcraft-region` (their golden
  hashes), then `cargo test -p fantasymapcraft-gpu` (needs an adapter; llvmpipe) and `cargo xtask conformance`. A vector
  test prints the new file text on a deliberate change.
