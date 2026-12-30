# fantasymapcraft-battle

Agent card. `cargo xtask cards` checks its headings, its dependency line and that the tests and paths it names exist, not that what it says is true; a PR that changes an invariant or contract updates this card.

## Purpose

Rooms, walls and openings on a Battle map's grid (HP-10), each wall keeping its id through joins, merges, cuts and splits, so that a style on one stretch of wall
and a door on it stay where they were put. R7's spike S2 (model A, a planar arrangement): pure functions, no I/O; the plan's stored form (`doc::WallPlan`, R7 §3) and
what a stored plan is drawn as are `stored`'s.

## Layer and dependencies

Layer L4. Depends on: base, doc, geom. Used by: derive, engine, format, tools, ui-egui.

## Public API

- `Plan`: walls (`WallId` → `Wall { a, b, style, left, right, free, blocks, support }`, `support` the line it was drawn along), rooms (`RoomId` → `Room { floor }`), openings (`OpeningId` → `Opening { host, at, width, kind, state }`),
  read with `walls()`, `rooms()`, `openings()`; `room_region(room)` gives a room's ground as `geom`'s `MultiPolygon`; `check()` states the invariants below.
- `ops`: `draw_room`, `draw_wall` and `draw_wall_as` (freestanding, blocking or not), `merge` (the floor given, else the larger room's, the first's on a tie:
  `Report::floor_from`), `cut`, `split`, `move_vertex`, `restyle`, `change_wall` (style, blocking), `change_room` (floor, the style of every wall round it), `place_opening`, `slide_opening`, `set_opening_state`, `set_opening_kind`, `delete_opening`, `delete_wall` (a freestanding wall; one of a room's outline is refused, `BoundsRoom`), `delete_room` (`change_rooms` and `delete_rooms`: several at once). Each takes `&Plan`
  and returns a new plan and a `Report` (walls added, split as `(parent, child)`, joined as `(kept, gone)`, absorbed, removed, moved, restyled; rooms new and gone; what
  is said: `Said::OpeningGone { why: Gone::HostRemoved | Gone::TooShort }`, `Said::OpeningClamped`; `stray_crossings`, 0 unless snap rounding failed), or a `BattleError` and no change. `ops::MAX_POINTS` caps an outline;
  `plan::WORK_MAX` caps the steps of one operation, `plan::MAX_WALLS` and `plan::MAX_OPENINGS` a plan's size.
- `carry`: `carry` takes rooms whole somewhere else (`To::By`), to another box (`To::Box`) or as copies (`How`), each keeping its walls and openings, a shared one
  too; `alone` gives rooms on a plan of their own and `put` puts those of such a plan into another: [STATUS.md](STATUS.md#rooms-carried-whole).
- `stored`: `read` (a `doc::WallPlan` as a `Plan`, refused unless the operations could have made it: doc's shape, every corner in its support's band, `Plan::check`),
  `write`, `opening_ends` (where `drawn` puts a gap's ends, in quanta), `drawn` (floors, each wall's piece of a band `WALL_SUBS` (5) sub-cells thick centred on its line, mitred where walls meet, with its line, and
  opening gaps as `Gap`s with their wall, middle, direction, width, ends, state and rooms, in quanta), `band`, `band_open`, and the names of styles, floors, kinds and
  states.
- `sight`: `sight` (what stops sight on a stored plan and round its caves, R7 B9 and B10: the faces of rock outside the rooms, blocking walls cut at their openings, the openings as `Way`s, wall ends no wall meets as `LooseEnd`s with the wall just past them, in quanta; a secret door is wall unless asked).
- `mitre`: `joined` (walls' lines as pieces of one band that close round every corner, T-junction and slanted join; bevelled past `MITRE_LIMIT`, squared at
  free ends: the lines' smooth-band mitres of HP-02, here for a graph). Unit tests `mitre::tests` (L, T, sharp joins).
- `grid`: `SUB` (16 sub-cells a cell), `MAX_COORD`, `snap` (a point to its pixel's centre), `length`, `cross`, `dot`, `side_in`. `snap`: snap rounding
  (hot pixels and routing), `in_band`.

## Invariants

1. **Planar (HP-10 rules 3.1, 3.2).** Walls meet only at their ends: none cross, overlap or touch one another inside, so two rooms that touch share one wall, which names
   both. Every corner is a sub-cell point (integers by type). Every state is checked on its own terms by `tests/it/support.rs`'s `independent` (walls pairwise:
   no crossing, no corner inside another, none alike; each room's walls closing up round positive ground; beside every wall, on each side, the room it names and no
   other), over the 500-operation corpus: `battle/it::corpus::the_identity_corpus_keeps_every_wall_id_style_and_opening_through_500_operations`; corners
   after the corpus, and the same run twice bit for bit: `battle/it::corpus::after_the_corpus_every_corner_is_on_the_grid_and_a_rerun_is_identical`; partly touching rooms:
   `battle/it::rules::rooms_that_touch_share_one_wall_naming_both`; ends near crossings and T-junctions:
   `battle/it::snapping::crossings_near_ends_and_t_junctions_split_the_wall_met`. With `Plan::check` turned off and overlaps left uncut, nine tests fail;
   with right sides unlabelled, four; with one room id left on two faces, five (`independent` counts each room's pieces of ground).
2. **Snap rounding, bounded drift (rule 3.1).** Each wall keeps its support, the line it was drawn along; a crossing off the grid makes a hot pixel, and every wall whose
   course passes through a hot pixel is cut at its centre (`snap`, after Hobby, and Guibas and Marimont). So every corner of a wall lies within half a sub-cell on each axis
   of its support (√½), however many operations cross it; parts join only on one support. A corner moved by hand gives its walls new supports. Every state of the corpus,
   against each wall's line as the test follows it from operation to operation (not the crate's `support`), a part also staying under √2 from the walls it came from and
   never past their ends along its line's main axis: the corpus test; walls crossed thousands of times: `battle/it::drift::long_walls_crossed_again_and_again_stay_by_their_lines`; the review's zigzag, in one operation and in many:
   `battle/it::snapping::a_zigzag_along_a_wall_bends_it_no_farther_than_half_a_sub_cell`.
3. **Ids (rule 3.3).** A split wall keeps its id on the part at its start, the other parts get new ids and its style; two walls in line meeting alone at a corner, alike
   in style, rooms and being free, join keeping the lower id; ids are never reused; every id that comes or goes is in the report. The corpus test, and
   `battle/it::rules::walls_split_and_join_by_the_id_rules_and_keep_their_styles`.
4. **Openings (rules 3.4, 3.5).** An opening lies on its wall with its whole width. After an edit it keeps its place on whichever of its wall's descendants lies under its
   middle (within `plan::OPENING_REACH`), or, on a wall turned by a moved corner, its offset from the wall's start (D-a); clamped, said; gone, said, where its wall went
   (D-h, proposal) or is shorter than it: `battle/it::rules::a_door_on_a_shared_wall_goes_with_a_merge_said_and_comes_back_with_undo` (HP-10 §5 test 2),
   `battle/it::rules::a_door_on_a_shortened_wall_is_clamped_or_goes_said`, `battle/it::rules::deleting_a_room_keeps_a_shared_wall_and_its_door`; a wall moved through
   another keeps the offset on the part that holds it: `battle/it::snapping::an_opening_on_a_wall_moved_through_another_keeps_its_offset`.
5. **Rooms.** Each room is one face (with any holes); a room cut or split into parts keeps its id on the one with most ground net of holes
   (`battle/it::snapping::a_split_room_with_a_hole_keeps_its_id_on_the_part_with_more_ground`), the others are new with its floor:
   `battle/it::rules::a_cut_across_a_room_leaves_two_rooms_the_larger_keeping_its_id`, `battle/it::rules::a_split_divides_a_room_and_keeps_its_ground`. A freestanding wall
   splits no room (D-f): `battle/it::rules::a_freestanding_wall_across_a_room_splits_nothing`. Overlapping rooms and folds are refused:
   `battle/it::rules::overlapping_and_folding_are_refused_and_change_nothing`, `battle/it::snapping::self_touching_outlines_and_collapsing_rooms_are_refused`. A room
   whose walls round onto each other on the grid refuses the operation (`BattleError::Collapses`): no operation succeeds with a room missing but the one it removes
   (a deleted room, the one merged away, a cut room whose ground the exact shape takes whole), and every new room it reports is there with ground; a cut
   leaves no part without some of the exact remainder, decided with no crossing rounded (`exact`, rational points on the edges):
   `battle/it::snapping::a_room_its_walls_round_onto_each_other_is_refused_not_drawn_missing`,
   `battle/it::snapping::a_cut_that_leaves_its_room_a_sliver_is_refused_and_a_whole_cut_removes_it`,
   `battle/it::snapping::a_cut_leaving_a_remainder_with_fractional_corners_does_not_remove_its_room` and the corpus test.
6. **Bounded.** Each operation has one allowance (`plan::WORK_MAX`) from its start, and every loop that grows with the plan or its input charges it before the work,
   the copy of the plan and each union-find step included, so an operation ends, done or refused; ids come from counters by `checked_add`, refused
   (`BattleError::Exhausted`) at `doc`'s `MAX_PLAN_ID`: `battle/it::stored::a_plan_at_its_largest_ids_refuses_new_ones_and_reads_none_past_them`; coordinates past `MAX_COORD`, even `i64::MIN`, are refused without overflow (and are in no band for `snap::in_band`): `battle/it::snapping::coordinates_past_the_edge_are_refused_without_overflow`.
7. **Stored whole.** Every plan the operations make is stored and read back to the same plan, and a stored plan they could not have made (walls crossing or along one
   another, a corner off its line, a room on no face, an opening past its wall) is refused: `battle/it::stored::every_plan_the_operations_make_is_stored_and_read_back_whole`,
   `battle/it::stored::stored_plans_the_operations_could_not_make_are_refused`; deletions and states: `battle/it::stored::walls_and_openings_are_deleted_and_states_set_as_asked`.
8. **Undo (rule 3.9).** Operations never change the plan they are given, so undo is that plan, bit for bit. No hash maps, no floating point stored; the one `f64` use picks
   the wall nearest an opening and is `+ − × ÷` only.

## Contracts

- With `doc` and `format`: `doc::WallPlan` holds the plan; `format` runs `stored::read` on every plan it reads or a patch writes, as `doc` cannot (it is below).
  Styles 0 and 1 are stone and timber, floors 0 to 3 flagstone, planks, dirt and grass; others are stored as stone and flagstone.
- With `geom`: room ground is built as `geom` rings (counter-clockwise outer, clockwise holes) and checked with `geom::boolean`; coordinates stay within `MAX_COORD`
  (4,096 cells), far inside `geom`'s kernel range.
- The defaults for the R7 questions (dashboard N180) sit each in one place: `SUB` (D-g), `ops` and `plan::Editor::settle_openings` (D-a, D-h), `Plan::cycles` (D-f).

## Status

D364: what a pack draws on a floor or a wall (`drawn_as`) is stored, split and carried with it; walls of which one has another do not join; a floor or a material that is chosen takes its place. Guards: `battle/it::stored::stored_package_drawings_survive_topology_and_carrying`, `battle/it::stored::a_chosen_floor_or_material_takes_the_place_of_a_packs`.

Spike (R7 S2): model A works and passes HP-10 §5 tests 1 to 4 and test 7's time (`examples/s2_budget.rs`, with hard layouts). Snap rounding bounds drift; a room rounded away is refused (reviews of
#881). R7 §3: stored in the document as `doc::WallPlan`, with opening states and walls that block or not; drawn (`stored::drawn`): B0 gives walls their mitred bands (`mitre`; a free end squared off with no notch:
`battle/lib::mitre::tests::a_free_end_is_a_square_cap_with_no_notch`), and `derive` draws floors, walls, shadows and doors by code in the look's palette; the
`battle.*` commands (`tools`). Not yet: textures, the pack's drawings for every opening state, UVTT export (tests 5 and 6). Weak: snap rounding can leave a corner that only a collinear wall
passes (counted as `stray_crossings`, never seen); the allowance is in steps, not time. A join's floor and a kind changed (R7 B8 follow-up) are guarded through the
commands: [STATUS.md](STATUS.md), this card's companion, holds the Battle commands' notes and guards (moved from `tools`').

## Read first, by task

- The design and the id rules: `src/lib.rs`. The arrangement (insertion, snapping, faces, joins, openings): `src/plan.rs`; snap rounding: `src/snap.rs`; the operations:
  `src/ops.rs`; the arithmetic: `src/grid.rs`.
- Tests: `tests/it/support.rs` (the fixture, the seeded operations and the relation checks), then `tests/it/corpus.rs`, `tests/it/rules.rs`,
  `tests/it/snapping.rs` and `tests/it/drift.rs` (`BATTLE_DRIFT=SxN` for a longer run).

## Checks

`cargo test -p fantasymapcraft-battle`, `cargo clippy -p fantasymapcraft-battle --all-targets -- -D warnings`, `cargo xtask wasm`, `cargo xtask determinism --static`;
the time of a merge and a cut on the large workload: `cargo run --release -p fantasymapcraft-battle --example s2_budget`; the same through the commands and in the editor, with 2,000 props, and its pan: `cargo run -p fantasymapcraft-ui-egui --example canvas_budgets --profile release-checked -- --scenarios battle`.
