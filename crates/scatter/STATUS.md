# scatter status

#597: whole-fill grid cost falls back at once, including equality. D179 (#427): test constructors explicitly create visible fills; placement evaluation ignores visibility (the renderer owns it), preserving instances while a fill is hidden.

R5 SC1: fills (cell-keyed darts, conflict rounds by hashed priority, density and edge falloff by hashed rank, mixes,
size and rotation ranges, land and avoid masks), sprays along a spine, and re-derivation that keeps slots, pins and
tombstones. The review sheet is packtool's `scatter_sheet` example. Early timings (release, one worker): about 2,850
instances in 14 ms, 11,700 in 54 ms, 30,000 in 131 ms; a 4,000-instance fill with one vertex moved by a spacing keeps
99.6 % of its instances. Commands: `tools`' `scatter.*` (R5 SC4), which read the masks from the map by reference; adaptive fills (R5 AD1a) are `tools`' too. R5 AD1c: `rederive_within`, the window of the design note §3.4 closed for a settled fill (`src/window.rs`: its proof; `tools` keeps fills settled and marks them, `doc::FillArea::settled`), and `Clip` (`src/clip.rs`). The window's fill and reads follow the window; its indexes of the fill's instances are built whole, so a call is O(fill + window), and `tools`' walk of the map is O(map). A route edit's window holds the old and new routes' whole bounds, by design: the band's boolean rounds round after round, and how far that carries a change is not bounded yet (#271), so its window grows with the route, not the edit. Not here, by plan: drawing (SC3), per-instance recolour (SC5), ordered
ranges along a ridge (HP-05 §4.7), forest canopy masses (D-f), live exclusion dependencies (HP-11, AD1a in `tools`), footprint overlap
between different fills, and the 20k-instance workload measured end to end (BU1).

## Card audit (#564, D200)

The card now distinguishes fresh spacing from hand-kept positions, result caps from work budgets,
and shared lattice slots from placement fate. The three audit (T) guards cover a moved pair,
edge insertion refusals for fills and spray masks, and spray exclusion footprints.

Coverage limits: `scatter/it::fill::falloff_thins_and_shrinks_toward_the_edge` compares interior
counts, not full placed values. Spray falloff, hidden-fill equivalence, spray size/mix/zero-weight
refusals, exact orphan membership and per-id accounting multiplicity have no dedicated assertions.
The existing accounting assertions check totals; the orphan assertion checks inclusion.
These are documentation-only audit items, not additional tests requested as (T).

Mutation checks: resetting a moved x coordinate to its fresh value failed the moved-pair
position assertion. Disabling the edge insertion check failed the fill refusal; separately
bypassing the spray mask insertion budget failed the spray refusal. Allowing an avoid shape
when either outside or clear failed the spray footprint assertion. Each mutation was restored.
The pinned, moved tombstone regression already exists as
`scatter/it::rederive::a_windowed_rederivation_beside_a_pinned_moved_tombstone_equals_the_whole_fill`.

## Symbols placed by hand among a fill's

`Mask::stands` replaced `Mask::loops`. Ground a symbol keeps clear (`Stand::Ground`) is still a shape to avoid, read before
the rounds: the fill arranges itself around it. A symbol that stands among the instances (`Stand::Among`: a mountain in a
mountain fill) is read after them. Read before, it changed which candidates win within `LOCALITY_SPACINGS` of it, so each
one dealt that part of the fill again. The recipe's streams are unchanged, and so is every fill without such a symbol
(`RECIPE_VERSION` stays 1). `Report::taken` counts those it takes, which are also in `masked`. Each is bucketed by its own
distance, so one that reaches far does not have every other compared, and `Stand::compared` bounds the comparisons a caller
charges: `scatter/lib::fill::tests::a_far_reaching_stand_does_not_have_every_other_compared`.

## Tools integration guards

Coast reads, chunk bounds, whole-route bounds, removal causes and window fallback are guarded by:

- `tools/lib::scatter::local::tests::a_coast_of_far_chunks_joined_by_long_edges_reads_as_the_whole_coast`
- `tools/it::adapt::a_forest_on_a_long_straight_shore_follows_a_road_drawn_along_it`
- `tools/lib::scatter::local::tests::a_chunk_end_moved_alone_is_in_its_bounds`
- `tools/lib::scatter::local::tests::an_island_cut_in_two_by_a_channel_is_in_its_bounds`
- `tools/lib::scatter::local::tests::runs_paired_anew_are_in_their_bounds`
- `tools/lib::scatter::adapt::tests::a_road_of_near_degenerate_crossings_edited_far_from_them_is_bounded_whole`
- `tools/lib::scatter::adapt::tests::an_instance_removed_outright_is_put_back_as_the_fill_adapts`
- `tools/lib::scatter::adapt::tests::a_window_that_falls_back_needs_no_more_than_the_whole_fill`
