# fantasymapcraft-worldgen

Agent card. `cargo xtask cards` checks its headings, its dependency line and that the tests and paths it names exist, not that what it says is true; a PR that changes an invariant or contract updates this card.

## Purpose

The world generator's land, the coast synthesiser and the dress pass (HP-08, D64), as pure functions of parameters and a
seed: land share, roughness, landmasses, size spread, detail and extent to land on a map (N-W-01); a sketched outline, a
shore character and a seed to a landmass with long beach arcs, jagged rocky runs and inlets ("outline to land", D64);
and any land to the courses of its rivers and the areas of its mountains, hills and forests (N-W-24). The land is
ordinary land, one canonical `geom` region, for a command to store as a polygon entry (WG2). The design and
its decisions: hard problem HP-08's solution note, in the private plan.

## Layer and dependencies

Layer L4. Depends on: base, geom. Used by: testkit, tools. Dev-dependency of: packtool.

No engine, no commands, no `brush` (r5-plan §3.2). External: none (`craft-testkit` for tests).

## Public API

- `land`: `generate_land`, `generate_land_within` (an area of its box), `LandParams` (`check`), `Land`, `LandReport` (`note`, `share_met`), `LAND_RECIPE`,
  `SHARE_TOLERANCE`, the bounds `MIN_SIDE_MU`, `MAX_LANDMASSES`, `MAX_DETAIL`, `MAX_ASPECT`.
- `dress`: `dress_land`, `DressParams` (`check`), `Dress` (`notes`), `River`, `Settlement`, `SettlementSize`, `PlaceName`, `Named`, `Road`, `RoadClass`, `Roads`, `keeps_to` (whether a path lies on a land, exactly), `DRESS_RECIPE`, the bounds `LONG_CELLS`, `MAX_RIVERS`, `MAX_TOWNS`, `MAX_NAMES`, `MAX_ROADS`, `MAX_ROAD_WORK`, `MAX_AREA_RINGS`, `MAX_AREA_POINTS` (`scatter.fill`'s). `names`: `Namer` (`new`, `styled`), `Language` (five, `ALL`), `NameStyle`, `NameLength`, `NameForms`, `NameKind` (our own tables).
- `outline`: `outline_to_land`, `OutlineParams` (`check`), `Coast` (with `lost_mouths`), `CoastRun`, `Inlet` (with
  its `river`), `Shore` (`band_share`), `OUTLINE_RECIPE`, the bounds `MAX_SKETCH_POINTS`, `MIN_BAND_MU`, `MAX_BAND_MU`, `MAX_OUTLINE_DETAIL`, `MAX_INLETS`,
  `MAX_MOUTHS`, `MOUTH_REACH`, `INLET_REACH`.
- `rough`: `rough_edge`, `RoughEdge`, `MAX_ROUGH_POINTS`: an area's outline moved in and out by noise fixed on the map, for `biome.paint`. `lake`: `ragged_lake`, a lake's ragged bank. `Recipe` (id and version), `MAX_VERTICES` and `MAX_RINGS` (`land.fill_polygon`'s limits), `WorldgenError`.
- Private: `noise` (integer-hash gradient noise, our own), `march` (marching squares, our own).

## Invariants

1. Land share at moderate interior settings is met within ±2 points of the map (`SHARE_TOLERANCE`), the report's
   `land_share` matches the measured share, and `LandReport::share_met` says so:
   `worldgen/it::land::land_share_is_within_its_tolerance`. Asking 0 makes empty land at every seed (and the share
   is met: 0 of 0 asked), asking 1 fills the map past 99.9 % in that test. The share is fitted against the land
   after its cleanup (specks, islets past the ring limit); at speck-losing extremes it can still miss past the
   tolerance, and then `share_met` is false and `note` says so (the share has first priority); it is met in at
   least three of four such generations in the test: `worldgen/it::land::the_land_share_is_met_after_cleanup_or_reported`.
   Land stays inside the map at the settings tested: `worldgen/it::land::land_stays_inside_the_map`; made within an area it stays in it, takes its share of the area's ground, and its coast is its own, not the area's edge, but where the share leaves no sea: `worldgen/it::land::land_within_an_area_keeps_to_it_with_a_coast_of_its_own`.
2. At the moderate interior settings tested (share met, as in invariant 1), a one-point change of share, roughness
   or size spread at the same seed moves the coast some, under 5 % of the map and under a sixth of what a new seed
   moves (no silent re-roll): `worldgen/it::land::a_small_change_moves_the_coast_a_little`. At share 0 the land is
   empty whatever the seed, so neither a change nor a new seed moves anything there (`land_share_is_within_its_tolerance`).
3. Every kept polygon is counted in the report as a landmass (at least a quarter of the smallest landmass asked
   for) or an islet, so `landmasses + islets` equals the polygon count:
   `worldgen/it::land::the_reported_landmasses_and_islets_count_every_polygon`. The count asked for (`asked`) is met
   in at least three of four generations at the moderate settings tested:
   `worldgen/it::land::the_landmass_count_is_as_asked_or_reported`. `note()` reports the first that applies —
   share past its tolerance, then islets left out, then `landmasses` other than `asked` — and is `None` only when
   none applies. Cleanup drop counts and their notice are guarded by
   `worldgen/lib::land::tests::cleanup_counts_omitted_polygons_and_reports_dropped_islets`. Summed over the tested seeds, rougher land has a longer coast:
   `worldgen/it::land::rougher_land_has_a_longer_coast`; and even smooth land has gulfs and peninsulas (recipe 3):
   `worldgen/it::land::a_smooth_landmass_still_has_gulfs_and_peninsulas`.
4. One worker or many, in any order, give the same land: `worldgen/it::land::the_same_seed_gives_the_same_land_on_any_worker_count`.
   Each recipe's land geometry for fixed inputs hashes to one recorded digest, on every target the gate runs; a
   change of that geometry needs a new recipe version and digest:
   `worldgen/it::land::the_land_recipe_matches_its_recorded_digest`, `worldgen/it::land::land_within_an_area_matches_its_recorded_digest`,
   `worldgen/it::outline::the_outline_recipe_matches_its_recorded_digest`. The digests cover the land's ring points
   only — not the report, the runs, the inlets or `lost_mouths` — so a change confined to those is not caught by
   them. These assert exact values, a departure from rule 28: the digests are E7.1's compatibility contract (the
   same recipe makes the same land everywhere).
5. Outline to land (E2.2): one simple sketch with no inlets and no narrow neck gives one polygon, and every coast point lies within
   the band of the sketch, and the sketch within the band over the sine of half its sharpest corner's angle of the
   coast (corners are rounded off): `worldgen/it::outline::the_coast_stays_within_its_band_of_the_sketch`.
   A sketch that crosses itself resolves into its lobes and can give several polygons, and a narrow neck can be
   split (or lose pieces) by the displaced coast or a cut: `worldgen/it::hostile::sketches_and_outline_parameters_from_hostile_bytes_are_refused_or_make_valid_land`,
   `worldgen/it::outline::what_is_reported_is_on_the_final_coast`. The same sketch, parameters and seed give the
   same coast wherever the sketch starts and whichever way it runs; another seed another coast:
   `worldgen/it::outline::the_same_sketch_and_seed_give_the_same_coast`.
6. Shore character (E2.3), on average over the tested seeds: a coast at rockiness 0.5 mixes beach and rocky runs,
   and beach runs turn and wobble less than half as much as rocky ones (point-weighted over seeds 1 to 6, per
   sketch): `worldgen/it::outline::beach_runs_are_smoother_than_rocky_runs`. Every reported run point and inlet
   head is a vertex of the final land, the land's coast runs straight between a run's consecutive points (a cut
   between two surviving samples splits the run), and every river mouth has an inlet or is in `lost_mouths`:
   `worldgen/it::outline::what_is_reported_is_on_the_final_coast`. Over the tested seeds, rockiness 0 is all beach,
   1 all rocky, and between them more rockiness makes a larger rocky share:
   `worldgen/it::outline::more_rockiness_makes_more_rocky_coast`.
7. A river mouth opens an inlet (most often an estuary; an open bay dented into the coast, or a cove) whose head
   lies inland past the band (within `INLET_REACH`, three bands) with open water at its mouth, unless the mouth
   is lost (`lost_mouths`); a mouth far from the coast is refused:
   `worldgen/it::outline::a_river_mouth_opens_an_inlet`,
   `worldgen/it::outline::what_is_reported_is_on_the_final_coast`. No inlet takes the coast past `INLET_REACH`:
   `worldgen/it::outline::inlets_stay_within_their_reach_of_the_sketch`; an open bay drawn deeper than that is
   held short of it: `worldgen/it::outline::a_deep_bay_is_held_within_the_inlet_reach`.
8. A ragged lake keeps to its band and leaves the sides and corners drawn: `worldgen/it::lake::a_ragged_bank_keeps_to_its_band_and_leaves_the_straight_sides_and_corners`; hostile ones: `worldgen/it::lake::hostile_lakes_are_refused_or_keep_to_the_limits`. A rough edge wanders both ways within its bounds, the same for one seed: `worldgen/it::rough::a_rough_edge_wanders_both_ways_about_the_outline_and_no_farther_than_asked`; outlines agree where their edges meet: `worldgen/it::rough::outlines_agree_where_their_edges_meet`; one too long is refused: `worldgen/it::rough::an_outline_too_long_for_its_notches_is_refused_and_one_at_the_limits_stays_in_them`. Every parameter is checked before work; hostile parameters and sketches are refused or give canonical land
   inside the limits, never a panic: `worldgen/it::hostile::land_parameters_from_hostile_bytes_are_refused_or_make_valid_land`
   (land detail swept 0 to 10 over a small seeded extent),
   `worldgen/it::hostile::sketches_and_outline_parameters_from_hostile_bytes_are_refused_or_make_valid_land`
   (outline detail swept 0 to 8, with a sketch that crosses itself into more lobes than `MAX_RINGS`). At the
   finest land detail (10) the land stays within `MAX_VERTICES` and `MAX_RINGS` and the report's `vertices`
   counts the land's vertices:
   `worldgen/it::land::the_finest_detail_land_stays_within_its_caps_and_reports_its_vertices`.
9. The dress pass: rivers start in the sea or beside an earlier, greater river and run over land; too few are reported: `worldgen/it::dress::rivers_run_from_the_sea_inland_and_tributaries_meet_the_river_they_join`.
   Areas lie on the land and grow with their shares: `worldgen/it::dress::each_area_lies_on_the_land_and_grows_with_its_share`; any share fits one fill, and land to the map's edge drains over it: `worldgen/it::dress::whole_land_under_one_kind_fits_a_fill_and_land_to_the_edge_drains_over_it`.
   Recorded output on fixed land made in the test (not the land generator's, so a land recipe does not move it), whatever the workers, with recipe 1's rivers and areas apart: `worldgen/it::dress::the_dress_recipe_matches_its_recorded_digest_whatever_the_workers`; a settlement too wide is left out and said: `worldgen/it::dress::a_settlement_too_wide_for_the_map_is_left_out_and_said`. Settlements on open land, apart, by water more often than the land is: `worldgen/it::dress::settlements_stand_on_open_land_apart_and_by_water_more_often_than_the_land_is`; names unique and on what they name: `worldgen/it::dress::names_are_unique_and_stand_on_what_they_name`, `worldgen/it::dress::a_namer_gives_plain_names_none_twice_and_the_same_for_the_same_seed`; every language, length and share of forms gives its own names, none twice, the same for one seed, longer for longer settings: `worldgen/it::dress::every_name_style_gives_its_own_names_none_twice_and_the_same_for_the_same_seed`. Roads join every settlement of a land, mostly round the mountains, more with `Many`, and move nothing else; their steps and the straight pieces between them lie on the land exactly (each step a road takes, each chord and each smoothed step tested against the coast, so a strait narrower than a cell is not crossed; #890's review): `worldgen/it::dress::roads_join_every_settlement_on_its_land_over_dry_ground_and_round_the_mountains`, `worldgen/it::dress::roads_do_not_cross_a_strait_narrower_than_a_cell`; the guided search finds the least-cost path (its bound from each step's rounded cost): `worldgen/lib::dress::roads::tests::the_guided_search_finds_the_least_cost_path_along_diagonal_roads`; a road crosses a river where it is narrow, and not twice where going round costs less: `worldgen/lib::dress::roads::tests::a_road_crosses_a_river_where_it_is_narrow_and_not_twice_for_nothing`; their search is charged to `dress_land`'s meter, which can stop it: `worldgen/it::dress::laying_roads_is_charged_and_stops_when_the_meter_says`.

## Contracts

- Stored results (synthesis §5.4): only `+ − × ÷ √`, `floor`, `base::canon` and `geom`'s integer booleans; the
  `clippy.toml` repeats `geom`'s canonical-arithmetic bans; no hash maps, clocks or randomness
  (`cargo xtask determinism --static`). The noise is this crate's own, so no dependency update moves a continent.
- Seeds are `base::Seed`; each stage and ring draws from its own derived stream.
- Output fits `land.fill_polygon` (at most `MAX_VERTICES` points and `MAX_RINGS` rings): the land generator leaves out
  islets past the ring limit and counts them in its report (`left_out`), and the coast synthesiser checks its
  final land and refuses past either limit (`TooDetailed`, `TooManyRings`); specks of land or water below twelve
  grid cells (land) or half a band square (outline) are not kept.
- Land lies in `[0, width] × [0, height]` in quanta; outline land lies in the sketch's own coordinates.
- `generate_land` at share 0 returns empty land (land share: 0 made of 0 asked; no polygons counted).
  `report.asked` retains the requested landmass count. The
  `world.generate` command refuses empty land ("The generator made no land at this land share: raise the land
  share."), so a zero share makes nothing storable: `crates/tools/src/world.rs`.
- Seeded inlets are best-effort: `OutlineParams.inlets` asks for inlets at seeded beach bays, and fewer may be
  placed when the candidates run out — no error, and no shortfall is reported (the surviving ones are in
  `Coast.inlets` with `river` `None`). River mouths are accounted for one by one: each is within `MOUTH_REACH`
  of the sketch or refused, and ends as an inlet or in `lost_mouths`.
- Only stretches of at least 4 points are reported in `Coast.runs`; shorter stretches well inside a run, and
  stretches the final land cut away, are left out.

## Status

- R5 WG1: the land generator (recipe `worldgen.land` v2: the share fitted again after cleanup) and the coast
  synthesiser (`worldgen.outline` v3: rocky runs with per-run headland scale and a fine jag; inlets as open bays
  dented into the coast, estuaries and now and then coves cut from it), with E2.2's and E2.3's `worldgen` tests and
  E7.2's; E7.1 holds through the recorded geometry digests on the gate's targets.
- The review sheet is `pipelines/packtool/examples/worldgen-sheet.rs` (`render` is above this crate).
- R5 WG2: the commands, previews, generation records and "replace generated land only" are `tools`' (`world.generate`,
  `land.outline`). Start already runs `world.generate` for a generated start. N-W-17: `generate_land_within` lifts the land's field by the
  distance from the area's edge (`src/ground.rs`), without which the land is what it was. Not yet: generated land through the
  coast synthesiser (its shore character comes from roughness and the ruggedness field only); the cross-target replay of these recipes in the DT corpus. Outline land supports stored shore tips:
  `land.outline` stores tips subject to resolution and size limits, with a reported smooth fallback;
  `world.generate`'s land has no such stretches and stays smooth: `crates/tools/src/land.rs`.

- N-W-24, the dress pass (recipe `worldgen.dress` v3: settlements and names, R5.7; roads, a seeded least-cost search on the dress grid, v3), drawn by
  `tools`' `world.dress`. Its relief is inferred (no elevation is kept), it makes no lakes; a road crosses a river where it is narrow,
  at a cost per crossing (`Dress::crossings` counts them; `derive` draws each a bridge or a ford), does not read rivers already on the map. Names come in five languages of our own (plain, northern, flowing, southern, old English: D267), at three lengths and three shares of forms; the default style gives the names version 2 gave. The roads' costs are fixed, not a parameter.
  **Records** are provenance, never run again (`doc::GenerationRecord`): what a dressing drew stays as drawn whatever version made it,
  and only one version is built. A new version keeps what it does not mean to change, and the digest test keeps each older version's part.

## Read first, by task

- The module doc in `src/lib.rs`, then `src/land.rs` (an area's: `src/ground.rs`), `src/outline.rs` or `src/dress.rs`; noise and contours: `src/noise.rs`,
  `src/march.rs`.
- Why it is built this way: HP-08's solution note, in the private plan.

## Checks

`cargo test -p fantasymapcraft-worldgen`, `cargo clippy -p fantasymapcraft-worldgen --all-targets -- -D warnings`,
`cargo xtask wasm`, `cargo xtask determinism --static`. Look at the sheet:
`cargo run -p fantasymapcraft-packtool --example worldgen-sheet --release` writes the review sheet to target/pipeline/worldgen/sheet.png.
