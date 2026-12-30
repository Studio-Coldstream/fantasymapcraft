# fantasymapcraft-packtool

Agent card; update it when an invariant or contract changes.

## Purpose

The pack pipeline tool (R4 plan §3.1): an unshipped binary where pack art is made from code, reproducibly (D77: no
image models; code-drawn vector art), reviewed on sheets, approved by receipts and assembled into packs with their
ledgers. Generators draw symbols as `pack` reads them; sheets are drawn by `render` the way the app draws. Nothing
depends on this package, and no generator runs in the app. Commands and flags: `cargo run -p fantasymapcraft-packtool -- --help`.

`gen`, `sheet` (and `sheet palette THEME`), `check THEME`, `lines`, `text` and `font` write only inside the disposable target/pipeline/
(`--out` must name a folder there). `accept` writes the record folders: the pack folder packs/ID/, the receipts pipelines/approvals/ID.toml,
sheets in pipelines/approvals/sheets/ and parameter and palette snapshots in pipelines/snapshots/, each record named by its SHA-256;
`build` writes packs/ID/ledger.toml; a new version needs `--base origin/main`, so that it records the earlier ones. Exit 1: relations broken or a record rule refused; 2: could not run.

## Layer and dependencies

Tool. Depends on: base, derive, geom, lines, pack, pack-build, render, text. Used by: none.

`derive`: sheets are display lists of `Item::Path`. `pack-build`: the relations of art and of palettes, which `check` and `palette` here pass on under their own names. External: `serde`, `toml`, `skera` and `skrifa` (the lettering face's cut, D257). Dev-dependencies (review-sheet `examples/` of crates above `render`): `doc`, `paper`, `scatter`, `worldgen`. `examples/paper-rolled.rs` rolls an aged sheet (RP2b); `examples/before_after.rs` draws a theme's drawings beside the ones its pack has.

## Public API

The command line is the binary (`src/main.rs`); the library `packtool` is what it and `tests/it` drive.

- `generators` (folder `src/gen/`): `Theme`, `Slot`, `Params`, `Generator` (`id`, `version`, `draw`, `run`), `Draw`,
  `REFERENCE`, `KIT`, `theme` (built in, or a theme file through `Repo`), `from_file`, `builtin`, `generate`, `generate_default` (each slot's own seeds, `Theme::seeds_of`), `MAX_SEEDS`,
  `Candidate`, `write`, `candidates_dir`; `generators::reference`; `generators::kit`; `generators::ink` (`GENERATORS`, `check`, `SCALE`; W1 `mountain`, `hill`, `tree`; W2 `settlement`, `landmark`, `compass`); `generators::prop` (B1: `GENERATORS`, `check`, `VERSION`, `CELL`, `SHADOW`, `DETAIL`; `wood` with `seating`, `stone`; B2: `fittings`, `cloth`, `opening`, `room` with `Presets`, `Joint`, `WallCap`, `WallShadow`, `Vignette`, `Placing`; `Theme::presets`, `Theme::vignette`); `generators::town` (C1: `GENERATORS`, `ROOFED`, `check`, `VERSION`, `Roof`; `building`, `wall`, `water`, `green`; R6 C9: `landmark`); `generators::pencil` (`GENERATORS`, `check`, `Touch`, `smudge`, `shifted`; `terrain`, `tree`, `place`, `landmark`, `compass`, `scene`); `generators::marker` (`GENERATORS`, `ID`, `VERSION`, `Kind`, `Params`, `marker`).
- `hand`: `Hand` (`check`, `light`), `HandError` and the primitives (`pen`, `hatch`, `stipple`, `crown`, `ridge`, `roof`, `ring`; shapes and bounds in each module's docs).
- `sheet` (`read`, `build`, `build_painted`, `build_for` (a theme's, with its band beside `Theme::beside` and a Battle theme's vignette, `Sheet::vignette`), `svg`, `write`, `index`, `Cell`, `Sheet`, …), `check` (E6: `read`, `check`, `check_symbols`, `Rules`, `Relation`, `Report`), `lines_sheet`, `text_sheet`, `pencil_sheet` (`build`, `write`, `looks`, `Look`, `paint`, `grain`, `stipple`, `HAND_FACE`, Lex Gwyndor compiled in), `font` (D257, D264: `Face` with `LEX_GWYNDOR`, `BARLOW_CONDENSED`, `NOTES` in `FACES`, `Source`, `faces` (platform's `KEPT_FACES`, read from its file), `source`, `source_in`, `source_upstream`, `cut`, `check`, `names`, `KEPT`; the `font NAME` command), `out` (`Out`), `rng::Stream`, `Error`.
- Records (R4 plan §3.3–3.5): `snapshot::Snapshot` (`of`, `to_bytes`, `sha256`, `read`, `path`); `receipt`
  (`Receipt`, `Identity`, `Evidence`, `Source`, `Approvals`, `check`); `accept` (`generated`, `authored`, `derived`, `palettes`,
  `staged`, `Approval`, `Derivation`, `code_digest`); `ledger` (`assemble`, `build`, `check`, `Assembly`, `PackCheck`,
  `Registry`, `Base` with `from_git` and `head`, `History`, `unchanged`, `is_approvals_file`); `versions` (`Versions`, `Content`, `Record`); `assets` (`run`,
  `Summary` with `to_toml`, `Verdict`, `Finding`, `NewApproval`, `SUMMARY_FORMAT`); `transform` (`Transform`,
  `PALETTE_PRINT`, `PALETTE_SRGB`); `policy` (`Policy`, `Repo`); `rules` (`Rule`, `Refusal`, `origin`, `KIND_TABLE`, `kind_fits`, `approvable`, `plain_path`, `record`).
- Palettes (E7): `palette` (`load`, `palettes` with `Palettes::looks`, `colour`, `srgb`, `snapshot`, `print`, `check`, `seen_of`, `translucent`, `SMUDGES`, `OUTLINED`, `Rules`, `Relation`, `Finding`, `View`, the
  floors `LABEL`, `CONTROL`, `FLOOR`, `PRINT_STEP`; Oklab, contrast and simulation functions); `palette_sheet`.

## Invariants

1. One expected digest on every target (E1): the reference generator's candidates for seeds 1 to 12, the kit's
   specimens for seeds 1 to 4, and a pack built from approved reference hills, hand-written files and a derived
   palette, each hash to one digest on Linux, under Wine and on the boxes:
   `packtool/it::generators::the_reference_generator_matches_the_one_expected_digest`, `packtool/it::generators::the_kit_matches_the_one_expected_digest`,
   `packtool/it::records::the_reference_pack_matches_the_one_expected_digest`; Parchment's terrain, seeds 1 to 6: `packtool/it::ink::the_parchment_terrain_matches_the_one_expected_digest`, its places, each slot's seeds: `packtool/it::ink::the_parchment_places_match_the_one_expected_digest`;
   Stone and Timber's props, seeds 1 to 4: `packtool/it::prop::the_stone_and_timber_props_match_the_one_expected_digest`, B2's: `packtool/it::battle::the_second_half_matches_the_one_expected_digest`; Market Town's pieces, seeds 1 to 4: `packtool/it::town::the_market_town_pieces_match_the_one_expected_digest`; Parchment's D274 drawings, each slot's seeds: `packtool/it::ink::the_parchment_alternatives_match_the_one_expected_digest`; Pencil's symbols, seeds 1 to 4: `packtool/it::pencil::the_pencil_symbols_match_the_one_expected_digest`; Marker's, each slot's seeds: `packtool/it::marker::the_marker_symbols_match_the_one_expected_digest`; `ink.vale`'s and `pencil.vale`'s, each slot's seeds: `packtool/it::vale::the_vale_drawings_match_the_one_expected_digest`, their creatures' `packtool/it::creatures::the_creatures_match_the_one_expected_digest`. A slot's `walls = "paper"` (and a Pencil mound's `rise = "open"`) changes what fills a drawing and nothing else of it (D302; in Pencil's city and walled town the ground between the houses keeps the land's colour and a tower's notches are filled), and is left out of a snapshot when it is not asked for: `packtool/it::walls::walls_in_the_papers_colour_change_nothing_else`.
2. A candidate is a function of its seed; seeds draw different geometry; candidates read back as written, no fill
   touching the box's sides or top (or, seen from above, bottom): `packtool/it::generators::the_same_seed_gives_the_same_bytes_and_another_seed_other_geometry`,
   `packtool/it::generators::every_candidate_reads_back_canonical_and_inside_its_box`.
3. Sheets draw every candidate at 4× and map size in its numbered cell, and each slot's map band: `packtool/it::sheet::every_candidate_is_drawn_twice_inside_its_own_cell`,
   `packtool/it::sheet::every_candidate_also_stands_on_its_slots_land_beside_its_siblings`, `packtool/it::sheet::the_index_names_each_candidate_by_a_slash_separated_path`;
   a Battle sheet on the floor, under the grid: `packtool/it::prop::a_battle_sheet_stands_props_on_the_floor_under_the_grid`; a City sheet on the ground, its bands paved: `packtool/it::town::a_city_sheet_stands_pieces_on_the_ground_and_its_bands_on_the_street`; `tests/it/lines_sheet.rs`, `tests/it/text_sheet.rs`.
4. `gen` and the sheets write only inside target/pipeline/, never through `..` or a link (`tests/it/out.rs`); the
   record commands and theme files read only plain paths under `pipelines/policy.toml`'s input roots, never plan/ or
   inbox/, never through a link: `packtool/it::records::inputs_outside_the_input_roots_are_refused`,
   `packtool/it::records::a_link_in_a_pack_is_refused_before_anything_is_read`,
   `packtool/it::records::accept_reads_every_candidate_on_its_sheet_through_the_input_checks` (both Unix).
5. Each primitive keeps its relation (`tests/it/hand.rs`, one test per primitive); generators, the hand kit and the
   palette arithmetic call no platform transcendental, by a token scan blind to comments and literals
   (`packtool/it::scan::generators_the_hand_kit_and_palettes_call_no_platform_transcendental`; it does not see macro-built
   names, renamed functions, float-to-integer casts or unordered iteration: review covers those).
6. `check THEME` holds candidates to E6's relations, each with a fixture breaking only it (`tests/it/check.rs`), under
   thresholds calibrated on W1's anchor sheet (`check::Rules`), enforced on the variants a pack ships (more seeds are reported, not enforced), as B1's sheet keeps them: `packtool/it::ink::the_anchor_sheets_variants_keep_every_relation`,
   `packtool/it::prop::the_anchor_sheets_props_keep_every_relation`, `packtool/it::town::the_anchor_sheets_pieces_keep_every_relation`. Variants of a slot declared to be things lying apart (`gen::vale::SCATTERED`: loose houses, a ring of stones) or lying otherwise each time, however they join (`gen::vale::SPREAD`: clustered houses, a dry tree; each of these also covers enough of the middle of its place: `packtool/it::vale::a_drawing_whose_middle_is_gone_is_refused_though_it_fills_the_same_place`), as those of strokes alone, are one family by the place they fill: `packtool/it::check::things_lying_apart_are_one_family_by_the_place_they_fill`; any other slot's that came to pieces are refused: `packtool/it::check::a_hill_in_pieces_is_not_taken_for_things_lying_apart`. `check packs/ID` holds a pack's symbols to the same but the slot-folder relation; `assets` refuses a committed pack that breaks one (#199's decision 2(b)):
   `packtool/it::assets::a_committed_pack_whose_art_breaks_e6_is_refused`; anchor/box refusals match typed pack rules.
7. Generators draw from their parameter snapshot as it reads back (`gen`, `accept` and the rebuild alike); a snapshot
   is refused in another spelling (a number re-spelled, keys reordered), with a non-finite number or a model or prompt
   key, and a hill's parameters out of range before drawing: `packtool/it::records::hostile_records_are_refused_before_work`.
8. A built pack (E1): the same inputs give the same ledger and content hash, it checks, and an approved change is a
   new pack: `packtool/it::records::the_same_inputs_build_the_same_pack_and_it_checks`. With `--base` the ledger also records every content the pack's versions had in the base's history, merged branches included, and which drawings are the same in each (`src/versions.rs`, #992): `packtool/it::records::a_new_version_records_the_earlier_ones_and_which_drawings_are_the_same`, `packtool/it::records::every_content_behind_a_merge_train_is_listed_for_what_it_was`. A version the base has is never another content (raise the version): `packtool/it::records::a_merged_version_with_other_content_is_refused`; its record is checked again, and a shallow clone refused: `packtool/it::records::a_false_merged_record_and_a_shallow_history_are_refused`.
9. Records (every test listed in `src/ledger.rs`'s module docs). E3, approvals bind exact output, an edited receipt
   needs a base: `packtool/it::records::a_receipt_edited_in_place_with_its_file_and_code_is_refused_against_a_base`.
   E4, unknown kinds, model or prompt keys and kind changes refused, authored files LF:
   `packtool/it::records::a_paths_kind_is_fixed_and_fits_the_kind_table`. E2, every pack file but the ledger has one
   entry, its hash, an allowed licence: `packtool/it::records::every_pack_file_has_one_entry_with_its_hash_and_an_allowed_licence`.
   Rules 1, 7, 9: `packtool/it::records::with_a_base_a_changed_or_removed_record_is_refused_and_new_receipts_are_listed`.
10. `assets` (every test in `src/assets.rs`'s module docs): all packs, cross-pack identities, record names, orphan
    approvals, new receipts, attribution from ledgers, rebuilds on each target; each rule has a failing fixture:
    `packtool/it::assets::each_record_rule_has_a_fixture_that_breaks_it`; the xtask contract's shared format: `packtool/it::assets::the_summary_format_matches_the_shared_golden`.
11. E7: theme palettes keep label, halo and mark contrast, tints apart under three simulations (biome colours too, with labels readable on them), print distinct;
    each relation has a fixture breaking only it, the committed themes pass, sRGB round-trips through Oklab:
    `packtool/it::palette::each_relation_has_a_fixture_that_breaks_it_and_only_it`, Battle's wood, shadow and grass kept apart from its floors (grass from timber by their patterns alone where red or green is not seen, D327): `packtool/it::palette::battle_wood_and_shadow_are_held_apart_from_the_floors`,
    `packtool/it::palette::the_committed_themes_keep_every_relation`, `pack-build/it::palette::srgb_bytes_round_trip_through_oklab`.
    In a pack (#227) they are derived, the Colour by `palette.srgb` from the palette snapshot (a pipeline input read through rule 8),
    rebuilt from that record, not the theme file; ones breaking E7 are refused at `accept`: `packtool/it::palette::a_themes_palettes_join_its_pack_derived_from_its_palette_snapshot`,
    `packtool/it::palette::a_pipeline_input_outside_the_input_roots_is_refused`, `packtool/it::palette::palettes_that_break_a_relation_are_not_accepted`.
12. W1's ink generators (light from the upper left only): a shade is a face inside its body, away from it (N53), and variants break their
    pattern now and then (N56): `packtool/it::ink::every_shade_is_a_face_of_its_body_away_from_the_light`,
    `packtool/it::ink::now_and_then_a_variant_breaks_its_pattern`; range pieces rise and fall:
    `packtool/it::ink::range_pieces_rise_from_the_left_and_fall_to_the_right`; a theme file naming a parameter wrongly
    is refused on reading: `packtool/it::ink::a_theme_file_is_refused_at_once_for_a_wrong_parameter`; its sheet paints
    its palette: `packtool/it::ink::a_theme_files_sheet_paints_its_palette`, and its cells are approved and rebuild:
    `packtool/it::ink::a_theme_files_cells_are_approved_and_rebuild`. W2's places: shaded away from the light,
    `packtool/it::ink::every_place_is_shaded_away_from_the_light`; settlements grow, walled towns walled: `packtool/it::ink::settlements_grow_from_hamlet_to_walled_town`;
    a rose dark on each point's clockwise side, by convention, whatever the light (D143): `packtool/it::ink::a_compass_rose_is_dark_on_each_points_clockwise_side`;
    N56: `packtool/it::ink::now_and_then_a_place_breaks_its_pattern`; the sheet stands them beside approved terrain: `packtool/it::ink::the_sheet_stands_places_beside_the_approved_terrain`.
13. B1's prop generators (any light the hand states, seen from above only): a cast shadow lies away from the light, on the floor and over lower pieces, a shade is a face away from it (N53), props
    break their pattern now and then (N56), no two pieces of a kind overlap, a wrong parameter (a piece or shadow that could pass its box) is refused on reading, and a prop cut at its bottom is found: `packtool/it::prop::every_cast_shadow_falls_away_from_the_light`,
    `packtool/it::prop::a_taller_pieces_shadow_falls_on_the_lower_ones`, `packtool/it::prop::every_shade_is_a_face_of_its_body_away_from_the_light`, `packtool/it::prop::now_and_then_a_prop_breaks_its_pattern`,
    `packtool/it::prop::no_two_pieces_of_one_kind_overlap`, `packtool/it::prop::a_theme_file_is_refused_at_once_for_a_wrong_prop_parameter`, `packtool/it::prop::a_prop_cut_at_its_bottom_is_found`; a long table's chairs in facing pairs (D125): `packtool/it::prop::a_long_tables_chairs_sit_in_facing_pairs`.
    B2: the six openings differ by shape in one frame, colour aside (N-S-30): `packtool/it::battle::the_six_openings_differ_by_shape_not_colour`; the smallest whole-cell box a slot accepts holds it at its largest, for the committed ranges at their far ends only (not every range a check admits; a door's check bounds every leaf corner over its whole swing, Codex's probes among the refusals): `packtool/it::battle::the_smallest_box_a_slot_accepts_holds_it_at_its_largest`; N56: `packtool/it::battle::now_and_then_a_b2_prop_breaks_its_pattern`; a rug folds rarely and ends at its fold, its flap its plain back (D149): `packtool/it::battle::a_folded_corner_cuts_the_rug_at_its_fold`; wrong parameters, presets or vignette refused: `packtool/it::battle::a_theme_file_is_refused_at_once_for_a_wrong_b2_parameter`; the vignette's room from the presets, a wall cut per opening, joints on the cell lines, the wall shadow deeper where the light comes over: `packtool/it::battle::the_vignette_lays_the_room_from_the_presets_and_cuts_a_wall_for_each_opening`.
14. C1's town generators (any light the hand states, seen from above only; the roof preset `[symbols.roof]` given to the roofed ones): a roof's faces in shade and every cast shadow lie away from the light (N53), pieces break their pattern now and then (N56), a wrong parameter is refused on reading, and the smallest whole-unit box a slot's check accepts holds it at its largest: `packtool/it::town::everything_in_shade_lies_away_from_the_light`, `packtool/it::town::now_and_then_a_piece_breaks_its_pattern`, `packtool/it::town::a_theme_file_is_refused_at_once_for_a_wrong_town_parameter`, `packtool/it::town::the_smallest_box_a_slot_accepts_holds_it_at_its_largest`; the roof preset is the theme's alone and always checked: `packtool/it::town::the_roof_preset_is_the_themes_alone_and_always_checked`. Wall pieces are centre-anchored and join by placed overlap (no end anchors yet).
15. The pencil (D141, D142): E6 on the anchor seeds `packtool/it::pencil::the_anchor_seeds_keep_every_relation`; a smudge inside its face, darkest towards the light, on the body's side away from it: `packtool/it::pencil::a_smudge_lies_in_its_face_darkest_towards_the_light`, `packtool/it::pencil::every_smudge_is_a_face_of_its_body_away_from_the_light`; the looks paint the same marks on paper bodies, Graphite alone with grain and construction, the sheet's grain only through light marks, the stipple paper-anchored: `packtool/it::pencil::the_two_looks_paint_the_same_marks_graphite_alone_with_grain_and_construction`, `packtool/it::pencil::the_paper_shows_through_light_marks_not_pressed_or_hidden_ones`, `packtool/it::pencil::the_stipple_is_anchored_to_the_paper`; a World smudge may be translucent, measured over the land: `packtool/it::pencil::a_world_smudge_may_be_translucent_and_is_measured_over_the_land`; E7's one exemption, crowns painted as the land: `packtool/it::pencil::only_outlined_crowns_may_share_the_lands_colour`; both looks' palettes join a pack, each from its own snapshot: `packtool/it::pencil::both_looks_palettes_join_a_pack_each_from_its_own_snapshot`; water runs on unbroken where a river joins a lake: `packtool/it::pencil::no_shore_line_crosses_a_river_mouth`, its water united with the lake's, only the shore it reaches opened: `packtool/it::pencil::a_mouth_on_a_thin_lake_leaves_its_far_shore`, `packtool/it::pencil::a_mouth_at_a_shallow_angle_reaches_the_shore_with_both_banks`, `packtool/it::pencil::a_mouth_at_a_subdivided_corner_opens_only_the_corner`, `packtool/it::pencil::a_river_ending_inside_a_thin_lake_leaves_the_far_shore`, `packtool/it::pencil::a_mouth_keeps_only_the_land_before_the_water_not_round_it`; a river meeting no water keeps its banks: `packtool/it::pencil::a_river_meeting_no_water_keeps_its_tapered_banks`; the later places (walled town, tower, temple, port) sized among the approved ones, each with its telling mark: `packtool/it::pencil::the_later_places_sit_among_the_approved_ones_in_size`, `packtool/it::pencil::each_later_place_shows_its_telling_mark`; wrong parameters refused: `packtool/it::pencil::a_pencil_theme_file_is_refused_at_once_for_a_wrong_parameter`, also by the public drawing functions: `packtool/it::pencil::the_public_drawing_functions_refuse_hostile_parameters`. Lex Gwyndor (D257): the committed cut is renamed, Latin only and covers the Latin blocks, `packtool/it::font::the_committed_lex_gwyndor_is_renamed_and_latin_only`; it rebuilds byte for byte from the pinned source (with `CRAFT_FONTS_DIR`; a skip says so on standard error, and fails under `CRAFT_FONTS_REQUIRED=1`), `packtool/it::font::the_committed_lex_gwyndor_rebuilds_from_craft_fonts`; another source is refused, `packtool/it::font::a_source_other_than_the_pinned_one_is_refused`. Stone and Timber's faces (D264): Barlow Condensed Bold, its name kept, and Lex Tirador Sans, renamed from Fira Sans (D268), are Latin only, keep their copyright and kerning and ship their licence, `packtool/it::font::stone_and_timbers_faces_are_latin_only_named_as_platform_names_them_and_licensed`; each face's copyright and licence records are its source's word for word (`Face::notices`) and its licence text the pinned one (`Face::licence_sha256`), a changed record refused, `packtool/it::font::a_cut_that_changes_its_copyright_or_licence_record_is_refused`; each committed cut is the file and name platform's `KEPT_FACES` gives, `packtool/it::font::platform_names_each_kept_face_as_its_committed_cut_does` (their rebuild needs the upstream files, which no checkout holds: `font NAME --source FILE --check`, run by hand).

## Contracts

- Generators: pure functions of a snapshot's parameters and a seed to one `pack::Symbol`, with an id and a `VERSION`
  (§3.2); only `+ − × ÷ √`, `base::canon`, `geom`'s flattening and integer booleans and the hand kit. A change to what one draws bumps its `VERSION`, and its approved art then needs new receipts.
- Candidates are `pack`'s symbol files under a comment naming generator, version and seed; an accepted symbol is the candidate's bytes. Sheets are `derive` display lists drawn by `render`.
- Records (R4 plan §3.3–3.4): receipts are append-only TOML, one identity per kind (generated: generator, version,
  seed, snapshot; authored: path and revision; derived: transform, version, input hashes); the ledger is derived from the files and receipts in `pack`'s schema (S3), and `pack::Pack` reads it.
- `assets` prints its summary as TOML, format 1 (`SUMMARY_FORMAT`), which `xtask/src/assets.rs` reads: a field or format
  change bumps it on both sides. Exit 0 passed, 1 refused (the summary still printed), 2 could not run.

## Status

- R4 P0–P2: `gen`, `sheet`, `check THEME`, `reference.hill` v2, the hand kit, `kit` (v3), the scan. R5: `lines`, `text`.
- R4 P3: snapshots, receipts, `accept` (generated, authored, derived), `build`, `check packs/ID`, the policy, §3.5's rules 2–6, 8, 9 (papers/ and brushes/ have no kind row yet); rule 1 against `--base` (`check` defaults to `HEAD`,
  `build` to none; else not run); rule 7's evidence, reviewers and new receipts. Transforms `palette.print` v1, `palette.srgb` v1 (#227).
- Refuses: an unknown theme or slot, a theme file's wrong parameter; an output outside target/pipeline/; a sheet of 0 or over 64 candidates, a check of over 256; every §3.5 cause by rule, path and reason.
- R4 X1: `assets`, the rules over the whole repository for `cargo xtask assets` (in `ci` and the gate): rule 3 across
  packs, every record's name, orphan approvals files, rule 1 against a base's records, new receipts, ATTRIBUTION.md's
  generated rows; `rebuild` and `attribution` are `assets`. Art relations (E6) on a committed pack refuse (W1).
- R4 L1: theme files `pipelines/themes/<id>/theme.toml` (through `Repo::read`), palettes in Oklab (Parchment, its Print by `palette.print`; Market Town; Stone and Timber); `check palette`, `sheet palette`.
- Art drawn, theme by theme; what each generator draws, its approvals and the tests that hold it: [STATUS.md](STATUS.md#art). Parchment and Pencil
  (`ink.*`, `pencil.*`), Marker (`marker.draw`), Market Town (`town.*`), Stone and Timber (`prop.*`, `opening.*`); the lettering faces' cuts (`font`).
- Newest, by `ink.vale` and `pencil.vale` in one set of shapes (`src/gen/vale/`): sea monsters, animals, great landmarks, creatures of legend, slender
  conifers and hatched low mountains; in Parchment 11 and Pencil 12: [STATUS.md](STATUS.md#sea-monsters-animals-and-creatures).
  An old landscape's (a third sheet each), in Parchment 12 and Pencil 13: [STATUS.md](STATUS.md#an-old-landscape).

## Read first, by task

- To write a generator: `src/gen/ink/mod.rs` (W1's), `src/gen/prop/mod.rs` (B1's, top-down), `src/gen/town/mod.rs` (C1's, roofs) or `src/gen/pencil/mod.rs` (two looks), `src/gen/marker/mod.rs` (one pen), `src/gen/vale.rs` (shapes both World hands draw), `src/hand/mod.rs`, then `src/gen/mod.rs` and `src/rng.rs` (R4 §3.2).
- Whole-repository assets: `src/assets.rs`. Records: `src/rules.rs` (the rules), `src/receipt.rs`, `src/accept.rs`, `src/ledger.rs`; the plan is R4 §3.3–3.5.
- Palettes `src/palette.rs`, `src/palette_sheet.rs`. Sheets `src/sheet.rs`; candidates read by `src/check.rs`, the relations themselves in `crates/pack-build`; writes `src/out.rs`, reads `src/policy.rs`; CLI `src/main.rs`.

## Checks

- `cargo xtask assets`; `check palette` on each theme in pipelines/themes/.
- `cargo test -p fantasymapcraft-packtool`, `cargo clippy -p fantasymapcraft-packtool --all-targets -- -D warnings`.
  Not tested: the command line beyond the library's tests (`check`'s default base, the source commit; `Base::from_git` only on Linux); the sheet's look.
