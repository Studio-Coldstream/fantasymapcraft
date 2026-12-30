# fantasymapcraft-pack-build

Agent card. `cargo xtask cards` checks its headings, its dependency line and that the tests and paths it names exist, not that what it says is true; a PR that changes an invariant or contract updates this card.

## Purpose

What a pack is judged by, whoever made it (D328): the relations its art keeps and the ones its palettes keep. packtool, which
makes our packs from code, judges them with this crate, and so will the commands and the window for packs made by others.
Later a pack is made here from drawings as well; nothing of that exists yet.

## Layer and dependencies

Rank 65. Depends on: base, derive, geom, pack. Used by: packtool.

`derive` for the tones a realm is drawn at (`FILL_TONE`, `BAND_TONE`). No external crate.

## Public API

- `check` (`src/check.rs`): `check(inputs, rules) -> Report` for candidates in their slots' folders, `check_symbols` for the symbols of a
  built pack; `Input` (where a file came from, and its bytes), `Rules` and `Budget` (the thresholds), `Relation`, `Finding`, `SlotSummary`,
  `Report` (`passed`, `fails`, `lines`); `SCATTERED` and `SPREAD`, the slots judged by the place they fill.
- `palette` (`src/palette.rs`): `check(colour, print) -> Vec<Finding>` and `not_held` (what is shown with its numbers, not held); `Rules::of(mode)`,
  `Surface`, `Label`, `Mark`, `Group`, `Relation`, `Finding`, `NotHeld`, `View`; the floors `LABEL`, `CONTROL`, `FLOOR`, `PRINT_STEP`; the exemptions
  `OUTLINED` and `DRAWN_APART`; `seen_of`, `colour_of`, `grey_of`; the roles that may take an alpha or a pattern (`translucent`, `patterned`); Oklab,
  contrast and the simulations of colour vision.

## Invariants

1. A relation broken is a finding, never an error or a panic, and every measure of art is integer arithmetic on the grid: a report depends only on
   the bytes. Each relation of art has a fixture that breaks it and only it, in packtool, whose reference generator draws them:
   `packtool/it::check::the_reference_candidates_keep_every_relation`, `packtool/it::check::a_near_copy_under_another_id_is_a_copy`,
   `packtool/it::check::things_lying_apart_are_one_family_by_the_place_they_fill`.
2. Each relation of palettes has one too, on our theme files: `packtool/it::palette::each_relation_has_a_fixture_that_breaks_it_and_only_it`,
   `packtool/it::palette::battle_wood_and_shadow_are_held_apart_from_the_floors`.
3. Colour arithmetic is `+ − × ÷` with roots by Newton's method, the same bytes on every target:
   `pack-build/it::palette::srgb_bytes_round_trip_through_oklab`, `packtool/it::scan::generators_the_hand_kit_and_palettes_call_no_platform_transcendental`.
4. No file, clock or thread (its `clippy.toml` bans the first two), so a browser can run it later. It is above the rank `cargo xtask wasm` builds.

## Contracts

- `packtool` uses both modules under names of its own (`packtool::check`, `packtool::palette`), beside what reads its folders and theme files.
- What knows a generator, a receipt, a record or a theme file stays in `packtool`.

## Status

- Moved from packtool, unchanged: a report on the committed packs is the same as before. The thresholds of `check::Rules` and the coverages of
  `check::SPREAD` were measured on our own drawings and are to be looked at again with the first packs from outside.
- Not here yet: making a pack from drawings, its commands, and fixtures of this crate's own for the relations (they come with `pack check`).

## Read first, by task

- A relation of art or its threshold: the module doc of `src/check.rs`. Of palettes: the module doc of `src/palette.rs`, then `Rules::of`.

## Checks

`cargo test -p fantasymapcraft-pack-build -p fantasymapcraft-packtool`, `cargo clippy -p fantasymapcraft-pack-build --all-targets -- -D warnings`,
`cargo xtask assets --base origin/main`.
