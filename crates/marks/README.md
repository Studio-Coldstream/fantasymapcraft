# fantasymapcraft-marks

Agent card. `cargo xtask cards` checks its headings, its dependency line and that the tests and paths it names exist, not that what it says is true; a PR that changes an invariant or contract updates this card.

## Purpose

The lattice looks of mark brushes (CONCEPT §2.4, B.3; HP-00): from `brush`'s chain, on canonical arithmetic and
headless, it computes seeded noise, the lattice samples of a growing stroke and their sparse paged store, the dry
contours, a ribbon's ink per tile, mark composition and a stored ribbon's ink and body at once. It does not draw
(`render`, `gpu`), store (`doc`, `format`) or make the chain and body (`brush`). Moved out of `brush` unchanged (R3.9).
Unstable: built for the P1 feel rig, and it changes with it.

## Layer and dependencies

Rank 42. Depends on: base, brush, brush-model, geom. Used by: derive, engine, gpu, region, testkit.

## Public API

- `noise::Fractal` / `NoiseKey` / `Purpose` / `band_weight` — seeded value noise from an integer hash, with the band limit (`region`'s rough edge uses it too).
- `Look` / `deepest_pass` — the one number per lattice point (rough edge, `Tooth`, `RunDry`, `Bristles`).
- `Sampler` / `SampleBudget` — lattice samples of a growing stroke; `SampleStore` / `PageKey` / `PAGE` — its sparse pages (dirty, scratch).
- `contour::saddle_joins` / `crossing` / `Level` — marching squares on the bilinear reconstruction, with B.3's saddle decider.
- `ink_shapes` / `ink_shapes_in` / `ready` — ink shapes per tile and level, the ink-swap predicate; `TileKey` / `tiles_reading` — the tile grid.
- `compose_tile` / `compose_in` / `MarkEntry` — mark composition: erasure first, then `Layer` and `Unite` runs.
- `composition_in` / `Composition` / `delete_entry` / `Recomposed` — the same with every ink entry's kept shapes, and an entry (a mark or an eraser, under later ones too) deleted from it, composed again only where it reached (D66).
- `ribbon_ink` / `stored_body` — a stored ribbon's dry ink and body at once, what `derive` draws mark groups from.
- Refusals are `brush::BrushError`.

## Invariants

1. Every lattice sample is the deepest pass of the whole stroke (the later of two equal), nothing else is written, and the samples do not depend on batching or budget: `marks/it::lattice::every_sample_is_the_deepest_pass_of_the_whole_stroke_and_nothing_else_is_written`, `marks/it::lattice::of_two_passes_of_equal_depth_the_later_one_is_read`, `marks/it::lattice::the_samples_do_not_depend_on_batching_or_budget`, `marks/it::lattice::every_sample_matches_a_test_local_deepest_pass_oracle`.
2. Noise is seeded per purpose and continuous; the band limit removes octaves finer than four cells: `marks/it::lattice::noise_is_seeded_per_purpose_and_continuous`, `marks/it::lattice::the_band_limit_removes_octaves_finer_than_four_cells`, `marks/it::lattice::noise_seeding_differs_for_every_pair_of_purposes`.
3. The store stays within its page limit or the call is refused; a page is dirty exactly when a value in it changed, and scratch pages never are: `marks/it::lattice::pages_stay_within_the_limit_or_the_call_is_refused`, `marks/it::lattice::a_page_is_dirty_exactly_when_a_value_in_it_changed_and_scratch_pages_never_are`.
4. Tiles recomputed for dirty pages equal tiles computed afresh, join exactly into the one-rectangle result, and a stored ribbon dries to what its tiles dried to: `marks/it::dry::tiles_recomputed_for_dirty_pages_equal_tiles_computed_afresh`, `marks/it::dry::tile_shapes_join_into_the_one_rectangle_result`, `marks/it::dry::a_stored_ribbon_dries_to_what_its_tiles_dried_to_while_painted`, `marks/it::dry::tiles_reading_and_pages_read_are_inverses_over_varied_pitches`.
5. Contours follow the saddle decider; fitting stays within a quarter cell and keeps every ring and the levels' nesting; rounding that would change topology is refused, never dropped: `marks/it::dry::saddles_follow_the_sign_at_the_saddle_point`, `marks/it::dry::fitted_rings_stay_within_a_quarter_cell_and_keep_their_arrangement`, `marks/it::dry::deposit_levels_nest_inside_each_other_and_the_silhouette`, `marks/it::dry::a_ring_the_grid_cannot_hold_is_refused_not_dropped`, `marks/it::dry::rings_rounded_onto_a_shared_edge_are_refused`.
6. Erasers take away only earlier ink, whatever the tile window; `Unite` runs merge alike neighbours only: `marks/it::dry::erasers_take_away_only_earlier_ink`, `marks/it::dry::erasing_does_not_depend_on_the_tile_window`, `marks/it::dry::unite_runs_merge_alike_neighbours_only`, `marks/it::dry::unite_runs_end_at_a_different_ladder_and_at_an_eraser_between`.
7. Deleting an entry equals composing the stack rebuilt without it, given the same entries, rect, limits and budget the given composition was composed from (kept shapes and runs are not rechecked, so with a tighter budget or other limits it may succeed where a fresh composition is refused) (P1b E7: in `Add A, Remove E, Add B`, E takes only A's ink, deleting E restores A, deleting A leaves E and B as they were, B never changes); a deleted eraser computes again only the ink below it its body's bounds reach, the ink changes only inside its body (but for the grid's rounding of the crossings, and for two `Unite` runs it joins), and an eraser missing an ink is not in that ink's boolean: `marks/it::dry::an_eraser_between_two_marks_takes_only_the_first_and_deleting_it_restores_it`, `marks/it::dry::deleting_any_entry_equals_composing_the_stack_rebuilt_without_it`, `marks/it::dry::deleting_an_eraser_composes_again_only_the_ink_its_body_reaches`, `marks/it::dry::deleting_past_the_stack_or_with_a_mismatched_composition_is_refused`.

8. A tile may show its dry result (`ready`) only when the result is that ribbon's on that base view, includes every final
segment whose halo reaches the tile, no provisional segment's halo reaches it, and, before seal, it is outside the tip zone;
the caller must give every final segment in order, every provisional segment that can still change (the tail, with the
Hand's provisional knots, the predicted tip and the out-taper; empty once sealed), the look's halo (`SwapView::halo`) and,
before seal, a tip zone (`TipZone`) of at least the end taper's reach, and may advance a tile's segment count
(`DryTile::advance`) only when the pages the tile reads were not dirtied while those segments were sampled — the tip zone
alone is not enough to hold a tile back, because a provisional tail can turn back far from the end:
`marks/it::dry::the_swap_predicate_waits_for_every_reaching_segment_and_the_seal`, `marks/it::dry::a_provisional_tail_turning_back_holds_the_tiles_it_reaches`.

Across all of it: canonical bytes on every target (`marks/it::golden::the_corpus_hashes_to_the_recorded_samples`, `marks/it::golden::the_corpus_hashes_to_the_recorded_dry_marks`);
hostile input is refused or computed, never a panic (`marks/it::hostile::dry_marks_from_hostile_samples`, `marks/it::hostile::lattice_samples_from_hostile_strokes`); refusals come before the work they size and within a bounded allocation, except the dry vertex refusal (`OverVertexBudget`), which follows the fitting and the region build because it measures the result (`marks/it::dry::over_budget_tiles_are_refused_before_the_work`, `marks/memory::ribbons_past_their_budgets_are_refused_within_a_bounded_allocation`).

## Contracts

- **`gpu` lattice mirror.** `gpu` mirrors `SampleStore` pages (`PAGE`, `PageKey`) bit for bit and uses `saddle_joins`,
  `crossing`, `Fractal` and `noise::MAX_OCTAVES` (`crates/gpu/src/lattice.rs`, `crates/gpu/src/noise.rs`):
  `gpu/it::lattice::gpu_lattice_mirror_reads_back_the_store_bit_for_bit`, `gpu/it::lattice::gpu_lattice_saddles_follow_the_decider_and_the_tail_replaces_the_stable_values`.
- **`region`'s rough edge** draws its noise from `noise` (purpose `RegionEdge`); a change to the noise changes the
  region vectors (`crates/region/README.md`).
- **`derive`'s painted builder** (`crates/derive/src/painted.rs`) draws mark groups with `ribbon_ink`, `stored_body` and
  `compose_in`.
- **`brush`**: samples follow its chain's capsules (`incremental::capsule`). Its `ALGORITHM_VERSION` does not cover the
  golden hashes here: whoever changes the chain or these looks so that samples or shapes move must re-record the golden
  hashes deliberately, and bump `ALGORITHM_VERSION` where stored brush results would change.

## Status

- R5 CO2b: `Fractal::moved`, the same field read from a moved origin; `gpu` sends the moved anchor, so both read alike: `gpu/it::region::gpu_noise_hash_and_values_match_brush`.
- `brush` 2, lattice part: seeded value noise from an integer hash with the lattice's band limit; the lattice samples of
  the two mark brushes, one number per lattice point from the deepest pass for the rough edge and the deposit's tooth,
  run-dry and bristles, the same for any batching and budget; the sparse paged sample store with dirty and scratch pages,
  which both evaluators now read (the dry contours here and `gpu`'s lattice mirror); `derive` draws mark groups from stored
  ribbons with `ribbon_ink` and `compose_in`.
- `brush` 3 (dry marks, drawn by `derive` for stored ribbons; per-tile drying and the ink-swap predicate `ready` are not
  live yet): marching squares on the bilinear reconstruction of the stable
  samples at the strict silhouette and the deposit levels, with the saddle decider; fitting within a quarter cell that
  keeps every ring and the levels' nesting, with block-line vertices fixed; a ribbon's ink shapes per canonical
  256-map-unit tile, recomputed for dirty pages only and equal to a fresh computation, the tiles joining exactly; mark
  composition, erasure first, then `Layer` and `Unite` runs; the ink-swap predicate.
- `brush` 5, the drawing part: a stored ribbon's dry ink and body at once.
- R3.9 (P1b-0a): moved here from `brush`, unchanged.
- R3.9 (P1b-O7): deleting a mark or an eraser from a mark group, under later ones too (D66: erase and delete only; no
  restyle, reorder or cut), composed again inside its body from the kept shapes of a `Composition`; an eraser is left
  out of the boolean of ink its bounds miss. `delete_entry` has no production caller yet: `derive` composes a group
  afresh with `compose_in`, and the engine's `stroke.delete` (P1b-T3) exists without it.
- Fix #567 (card audit, D200): this card corrected to the code — the `brush` contract and golden hashes, the refusals
  before the work with the dry vertex refusal after it, what is live (`derive`'s `ribbon_ink` and `compose_in`; per-tile
  drying, `ready` and `delete_entry` not called in production), the `ready` invariant with its `SwapView` caller duties,
  and the delete equality's same-entries, rect, limits and budget. Tests added: `marks/it::dry::unite_runs_end_at_a_different_ladder_and_at_an_eraser_between`,
  `marks/it::dry::tiles_reading_and_pages_read_are_inverses_over_varied_pitches`, `marks/it::lattice::every_sample_matches_a_test_local_deepest_pass_oracle`,
  `marks/it::lattice::noise_seeding_differs_for_every_pair_of_purposes`, `marks/it::dry::deleting_past_the_stack_or_with_a_mismatched_composition_is_refused`.
- Review #567: the sample oracle is complemented by analytic tapered-segment pass and interpolation checks;
  the ladder fixture isolates threshold, strictness and tone. The redundant noise self-comparison was removed.
- Not here yet: the wet lattice looks on the GPU (P1-G2b).

## Read first, by task

- To change the lattice or noise: read `src/noise.rs`, `src/look.rs`, `src/sampler.rs`, `src/store.rs`, then
  `crates/gpu/src/lattice.rs` and `crates/gpu/src/noise.rs`; a noise change also regenerates `region`'s vectors.
  Spec: CONCEPT §2.4, B.3.
- To change dry contours: read `src/contour.rs`, `src/fit.rs`, `src/tile.rs`, `src/dry.rs`, `src/compose.rs`,
  `src/sealed.rs`. Spec: CONCEPT §2.4 "Bounded dry processing", B.3.

## Checks

- `cargo test -p fantasymapcraft-marks` (the `it` target and the `memory` binary in `tests/memory/main.rs`).
- `cargo clippy -p fantasymapcraft-marks --all-targets -- -D warnings`
- `cargo xtask wasm`
- A changed sample layout or noise: `cargo test -p fantasymapcraft-region`, `cargo test -p fantasymapcraft-gpu` (needs
  an adapter; llvmpipe) and `cargo xtask conformance`.
- Throughput (H6, logged, not asserted): `cargo run --release -p fantasymapcraft-marks --example dry_throughput`.
