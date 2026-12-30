# fantasymapcraft-paper

Agent card. `cargo xtask cards` checks its headings, its dependency line and that the tests and paths it names exist, not that what it says is true; a PR that changes an invariant or contract updates this card.

## Purpose

Weathered paper from plain parameters (N-W-15, D12, D17): the map's paper sheet (`doc::PaperSheet`) and its page to the
trim outline (the sheet's ragged, worn edge, which is also the mask the map is clipped to, D17a), the sheet's age tint,
and a report of the parameters it does not draw yet (rule 15). A port of our own R3.3a vector-paper spike's edge
displacement, edge wear and age tint, with the arithmetic made canonical. The design notes are in the private plan.

## Layer and dependencies

Layer L4. Depends on: base, doc, geom, pack. Used by: derive, testkit, tools. Dev-dependency of: packtool.

No engine, no commands, no `brush`, no `render` (r5-plan §3.2). External: none (`craft-testkit` for tests).

## Public API

- `sheet(paper, page, limits, parallel)` → `Sheet`: `outline` (a canonical `geom` region), `colour` (a `pack::Colour`),
  `margin` (quanta), `drawn`, `not_drawn`, `marks` (the vignette, recipe 8, the mottle, recipe 7, and the grime, recipe 8, first, then the stains, recipe 2, the foxing, recipe 3, then the char of a burnt edge, recipe 4, then the folds, recipe 5, each kept to the sheet), `grain` (recipe 6: tiles a caller repeats over the sheet; from recipe 9 the fibres' two tiles after the grain's).
  `sheet_points(paper, page)`: the most points it is made of, for a caller that admits it first (#780): `paper/it::sheet::a_sheet_has_no_more_points_than_its_paper_asks_for`. `bare_sheet(…)`: `sheet` without its marks and grain, for a caller that draws none (#800).
- `Drawn` (`of`, for a recipe): jaggedness, wear and tint after age. `NotDrawn` (`of`, `param`, `Explain`): stains, foxing, folds, burn, grain, the roll.
- `tint_colour`, `aged_colour` (a look's paper colour aged along the ramp, D105), `Recipe`, `RECIPE` (`paper` v10, made for a new sheet), `RECIPES` (1 to 10, each drawn as made), `STAINS_FROM`, `FOXING_FROM`, `BURN_FROM`, `FOLDS_FROM`, `GRAIN_FROM`, `MOTTLE_FROM`, `TONE_FROM`, `FIBRES_FROM`, `STRAIGHT_FROM`, `MIN_SIDE_MU`, `MARGIN_SHARE`, `MAX_SAMPLES`, `PaperError`.
- `edge` (the module is public for `MARGIN_SHARE`, `MAX_SAMPLES`, `CHAR_BANDS` and `MAX_CHAR_POINTS`): the walk is crate-private, and the
  rays and the depth are private to the module (its module doc is the algorithm). Private: `noise` (SplitMix64
  streams and periodic gradient noise, our own), `params`, `tint`. `stain` (D239): `Mark` (a translucent region and
  its colour), `STAIN_INK`, `TIDE_CANDIDATES`, `RING_CANDIDATES`, `MAX_STAIN_POINTS` (for a caller's budget); the
  generator is crate-private, behind `sheet`'s checks; tide stains and cup rings (module doc). `fox` (D239):
  `FOX_INK`, `FOX_CORE`, `CLUSTER_CANDIDATES`, `MAX_CLUSTER_SPOTS`, `SPECK_CANDIDATES`, `MAX_FOX_POINTS`; clusters of
  spots, most near the edges, and single specks (module doc); its generator is crate-private too. `fold` (D239):
  `FOLD_DARK`, `FOLD_LIGHT`, `FOLD_GRIME`, `MAX_FOLD_POINTS`; creases, facet shading, wear and crossings (module doc). `grain`:
  `GrainTile`, `GRAIN_DARK`, `GRAIN_LIGHT`, `TILES`, `MAX_TILE_POINTS`, `MAX_GRAIN_COPY_POINTS`, `MAX_GRAIN_POINTS`; seamless speck tiles (module doc).
  `mottle`: `MAX_GRID_SIDE`, `MAX_LEVEL_POINTS`, `MAX_MOTTLE_POINTS`; posterised noise fields, contoured (module doc).
  `tone`: `MAX_TONE_POINTS`; the vignette, its light and the grime (module doc); `edge::RIM_BANDS`, `MAX_RIM_POINTS`. `fibre`: `FIBRE_TILES`, `FIBRE_INKS`, `MAX_FIBRE_POINTS`; seamless strand and hair tiles (module doc). `roll` (RP1): `rolls`, `Roll` (`local`, `p3`, `point`, `theta`, `normal`, `paper_end`, `span`, `sample_step`), `RollEdge`, `MAX_COLUMNS`, `MAX_COLUMN_SAMPLES`; the rolled sheet's surface, not drawn yet (module doc); `mesh`, `RolledMesh`, `MAX_MESH_VERTICES`: it as a grid mesh, flat positions as its texture's; `beyond`, `Beyond` (D330): the larger sheet of a map that lies whole beside its rolls, and what is seen of it.

## Invariants

1. The same sheet, page and seed give the same outline and colour with one worker or many, in any order; the page's
   position changes only where the sheet is. Another seed gives another edge only when jaggedness or wear is drawn
   above zero: at zero drawn jaggedness and wear the seed cannot move the edge. The recipe's outline and colour for
   fixed inputs hash to one recorded digest on every target the gate runs (E1.8, E7.1), a departure from rule 28 as
   in `worldgen`: a change of output needs a new recipe version:
   `paper/it::sheet::the_same_parameters_give_the_same_sheet`.
2. Raising jaggedness, wear or age moves the edge inward and never out: every sample moves further along its own fixed
   ray, and neighbouring rays never cross within the margin, so each higher setting's outline lies inside the lower
   one's but for grid rounding (under 2 quanta), over several seeds and aspect ratios; every edge of the outline, whole,
   stays inside the page within `margin` of its edge; a sheet drawn with zero jaggedness and wear is the page but
   for its slightly rounded corners (before recipe 10): `paper/it::sheet::more_raggedness_moves_the_edge_inward_within_its_margin`.
   However long and thin the page, every corner is walked at the full step, so no edge cuts across it:
   `paper/it::sheet::a_long_thin_page_keeps_its_corners_and_whole_edges_within_the_margin`. For the one tested
   pair, more jaggedness is a longer edge, not only a smaller sheet: `paper/it::sheet::a_rougher_edge_is_longer`.
3. Age and tint darken the sheet's colour: `paper/it::sheet::age_and_tint_darken_the_sheet`; `aged_colour` keeps a colour at
   tint 0 and never lightens a channel as the tint rises: `paper/it::sheet::the_age_tint_darkens_a_looks_paper_colour_monotonically`.
4. A roll, stains under recipe 1, foxing under 1 and 2, burn under 1 to 3, folds under 1 to 4 and grain under 1 to 5, are reported in `not_drawn` when set, and change
   nothing that is drawn: `paper/it::sheet::parameters_not_drawn_yet_are_reported`.
6. Stains (recipe 2): raising the share only adds stains, each where it was; full stains stain the sheet:
   `paper/it::stain::more_stains_only_add_stains_where_they_were`; the same on every worker count, another seed
   elsewhere, none at 0 (where recipe 2 is recipe 1's sheet) and none from recipe 1:
   `paper/it::stain::stains_are_the_same_on_every_worker_count_and_none_at_zero`; translucent, stronger with more:
   `paper/it::stain::stains_are_translucent_and_stronger_with_more_stains`; held inside the page (the hostile sweep).
7. Foxing (recipe 3): raising the share only adds spots, each where it was:
   `paper/it::fox::more_foxing_only_adds_spots_where_they_were`; it gathers near the edges:
   `paper/it::fox::foxing_gathers_near_the_edges`; the same on every worker count, and at 0 recipe 3 is recipe 2's
   sheet: `paper/it::fox::foxing_is_the_same_on_every_worker_count_and_none_at_zero`.
8. Burn (recipe 4): a burnt stretch's depth is the deeper of the torn edge and a smooth scallop past
   the deepest tearing, so more burn only moves the edge inward (invariant 2) and only adds char,
   which lies on the sheet: `paper/it::burn::more_burn_moves_the_edge_inward_and_only_adds_char`; the same on every
   worker count, and at 0 recipe 4 is recipe 3's sheet:
   `paper/it::burn::burn_is_the_same_on_every_worker_count_and_none_before_recipe_four`.
9. Folds (recipe 5): each fold adds a crease across the sheet near its share of the way, kept to the sheet:
   `paper/it::fold::each_fold_adds_a_crease_across_the_sheet_near_its_share`; the same on every worker count, and
   without folds recipe 5 is recipe 4's sheet: `paper/it::fold::folds_are_the_same_on_every_worker_count_and_none_before_recipe_five`.
10. Grain (recipe 6): each tile repeats without a seam: `paper/it::grain::each_grain_tile_repeats_without_a_seam`; more
   grain only strengthens the same specks, and both tiles are made, within the pattern bound, from the smallest sheet to
   a large one: `paper/it::grain::more_grain_only_strengthens_the_same_specks_on_any_sheet`; the same on every worker
   count, none before recipe 6, and on a page too large for its copies left out and said:
   `paper/it::grain::grain_is_the_same_on_every_worker_count_and_none_before_recipe_six`. Sized by the sheet's area, so a
   long, thin grained sheet draws: `render/it::paper::a_long_thin_grained_sheet_draws`.
11. Mottle (recipe 7, from the age): each field's bands deepen inwards and don't overlap (D247), over about half the sheet, all kept to it
   and within the bound: `paper/it::mottle::the_mottle_is_bands_that_deepen_inwards_over_about_their_share_of_the_sheet`; age only
   deepens the same shapes: `paper/it::mottle::older_paper_only_deepens_the_same_mottle`; the same on every worker
   count, none at age 0 or before recipe 7:
   `paper/it::mottle::the_mottle_is_the_same_on_every_worker_count_and_none_at_age_zero_or_before_recipe_seven`; a long, thin sheet's within its bound: `paper/it::mottle::a_long_thin_sheets_mottle_stays_within_its_bound`.
12. The straight edge (recipe 10): with jaggedness, wear and burn at 0 the sheet is the whole page at any age, its border as dark into the corners; age tears further only what they tore, and older recipes keep their edge: `paper/it::sheet::an_old_sheet_whose_edge_is_not_torn_is_the_whole_page`. Edge tone (recipe 8): `paper/it::tone::the_vignette_darkens_the_corners_and_its_light_keeps_the_middle_pale`, `paper/it::tone::the_grime_gathers_along_the_torn_edge`, `paper/it::tone::the_rim_hugs_the_edge_in_nested_bands`.
13. Fibres (recipe 9): seamless, thinner than the specks, the grain unchanged: `paper/it::fibre::each_fibre_tile_repeats_without_a_seam_and_its_strands_are_thinner_than_the_specks`; bounded on any sheet, more grain only stronger: `paper/it::fibre::more_grain_only_strengthens_the_same_fibres_within_their_bounds_on_any_sheet`; `paper/it::fibre::the_fibres_are_the_same_on_every_worker_count_and_none_before_recipe_nine`.
14. The roll (RP1): no stretch across it, the flat sheet flat: `paper/it::roll::each_column_keeps_its_paper_length_and_the_flat_sheet_stays_flat`; turns as asked, looser wider: `paper/it::roll::the_roll_turns_as_asked_and_a_looser_roll_is_wider`; `paper/it::roll::the_free_ends_flare_open`; `paper/it::roll::the_rolls_are_the_same_on_every_worker_count_and_bounded_on_any_sheet`; no panic on an empty page or a sliver: `paper/it::roll::an_empty_or_tiny_page_or_a_degenerate_outline_gives_no_panic`. Of a map that lies whole (`RollSurface::whole_map`, D330) a roll covers nothing, however it is shaped: `paper/it::roll::a_roll_beyond_the_map_covers_none_of_it`. The mesh: `paper/it::roll::the_mesh_covers_the_sheet_and_keeps_its_area_when_rolled`, `paper/it::roll::the_mesh_is_bounded_and_the_same_on_every_worker_count`. `RolledMesh::merged` (#809, the 3D export's faces): the flat part's cells in larger squares, the same sheet without a crack: `paper/it::roll::the_flat_parts_cells_merge_without_a_crack`.
5. Invalid parameters or surface, an unknown recipe version, a page outside the limits or smaller than
   `MIN_SIDE_MU` are refused before any work; hostile parameters and pages are refused or give a sheet inside its
   page, never a panic: `paper/it::sheet::unknown_recipes_and_invalid_parameters_are_refused`,
   `paper/it::sheet::a_page_outside_the_limits_is_refused` (extent error with zero parallel jobs), `paper/it::sheet::an_invalid_surface_is_refused`,
   `paper/it::hostile::parameters_and_pages_from_hostile_bytes_are_refused_or_make_a_sheet_within_its_margin`.

## Contracts

- Canonical (architecture §4.3): only `+ − × ÷ √`, `floor` and `ceil`, `base::canon`'s rounding and the crate's
  own noise; the `clippy.toml` repeats `geom`'s canonical-arithmetic bans; no hash maps, clocks or randomness
  (`cargo xtask determinism --static`). Work on a `Parallel` is joined in input order.
- Age raises each drawn parameter, `1 − (1 − value)(1 − share)` with a share of 0.65·age, 0.85·age^1.25 and
  0.75·age for jaggedness, wear and tint (recipe 10: the first two times value / 0.2 below 0.2), so a sheet of age 0 draws its parameters and none ever falls as age
  rises: `paper/it::sheet::drawn_at_age_zero_is_the_parameters_and_never_falls_as_age_rises`.
- A unit is a thousandth of the page's shorter side: the sheet's look does not depend on the page's size (the
  margin is a share of the shorter side, and the same aspect at another size scales with the page), and at most
  `MAX_SAMPLES` samples are taken: each corner, from the margin before it to the margin after it, always at the
  full step; a very long, thin page gets a coarser step only along its straight stretches, so its outline has no
  more vertices than `MAX_SAMPLES`: `paper/it::sheet::the_margin_is_a_share_of_the_shorter_side`,
  `paper/it::sheet::the_same_aspect_at_another_size_scales_with_the_page`,
  `paper/it::sheet::a_capped_long_thin_page_has_no_more_vertices_than_max_samples`.
- The outline is a well-formed region (`MultiPolygon::from_loops`): one polygon with one ring and no holes,
  within `[page.min, page.max]`: `paper/it::sheet::the_outline_is_one_polygon_with_one_ring`.
- The sheet's `preset` and `id` are not read: varying either gives an equal sheet:
  `paper/it::sheet::changing_preset_or_id_changes_nothing`.

## Status

- R5 PA1: the edge displacement (wobble, roughness, grit, fibre, varied along the edge by a damage envelope), edge
  wear (rounder corners, nicks gathered in clusters, broad asymmetric tears with shoulders and broken tips, lost
  corners) and age tint of recipe `paper` v1, with E1.8's `paper` tests. (An earlier draft, never merged, had needle-like tears
  and cut across the corners of very long, thin pages; it never merged, so the merged recipe is v1.)
- The preset sheet is `pipelines/packtool/examples/paper-sheet.rs` (`render` is above this crate).
- R5 PA2: `derive` draws the sheet (its outline, tint and clip) and reports `not_drawn` as notices.
- D239 AP1: recipe 2 makes the stains (`stain`: tide stains and cup rings, warm amber, translucent); the preset
  sheet draws them over each sheet. `derive` does not draw them yet (where they go is N163) and reports them as not
  drawn; the editor's built-in papers stayed on recipe 1 until D239 AP5a moved them to recipe 6, and D241 to recipe 9.
- D239 AP2a: recipe 3 adds the foxing (`fox`), drawn and reported as the stains are.
- D239 AP2b: recipe 4 burns the edge (calm scallops along burnt stretches, in the walk) and makes its char (ten
  bands from a brown gradient to a dark crust). Not yet: burnt holes in the sheet (they would give it holes).
- D239 AP3: recipe 5 makes the folds (`fold`): creases with a dark line and a light lip, facets shaded towards
  them in stepped bands, grime and rubbed runs along them and a spot where two cross, stronger with age. Not yet:
  holes worn through at the crossings.
- D240: `derive` draws the marks as a layer of their own, above the paper or over everything.
- D239 AP4a: recipe 6 makes the grain (`grain`): specks in two seamless tiles of co-prime sides, which `derive` repeats over the sheet as patterns beneath the marks. Not yet: the spike's turned tiles.
- D239 AP4b: recipe 7 makes the mottle (`mottle`), following the age: three noise fields (one warped) cut at their
  quantiles into translucent bands (D247), in a darker and a lighter shade of the sheet's own colour, beneath the
  other marks. A corner cut keeps at most a cell, so cuts meeting the page's edge keep its corners.
- D239 AP4c: recipe 8 makes the edge's tone (`tone`, contours shared in `poster`): a vignette with a paler middle,
  grime following the torn edge, and a rim of nested bands just inside it (`edge::rim_bands`). The built-in papers stay
  on recipe 6 until D241 moved them to recipe 9; now 10, whose edge age alone leaves straight and whole. Recipe 9 adds the fibres (`fibre`): short bent strands and a few curly
  hairs in two more seamless grain tiles, co-prime with the grain's.
- D239 RP1: the roll's surface (`roll`), ported from the spike's: per rolled edge, sections by arc length on a shrinking radius, with taper, waviness, flare and wear dents; not drawn yet (RP2). RP2a: the rolled mesh (`roll::mesh`), the spike's grid with faces inside the outline, and apart (`rim`, which a picture cuts along the edge) those of the cells it cuts. Not yet: corner curls, crushed ends, part-rolls, bowed sides.

## Read first, by task

- The module docs of `src/lib.rs` and `src/edge.rs`; age and the report: `src/params.rs`; the noise: `src/noise.rs`. The spike it ports: the private plan's vector-paper spike (`build_outline`, `paper_color` and its curl module).

## Checks

`cargo test -p fantasymapcraft-paper`, `cargo clippy -p fantasymapcraft-paper --all-targets -- -D warnings`,
`cargo xtask wasm`, `cargo xtask determinism --static`. Look at the sheet:
`cargo run -p fantasymapcraft-packtool --example paper-sheet --release` writes the review sheet to target/pipeline/paper/sheet.png.
