# fantasymapcraft-cli

Agent card (a stub: invariants and contracts are not all listed yet). `cargo xtask cards` checks its headings, its dependency line and that the tests and paths it names exist, not that what it says is true; a PR that changes an invariant or contract updates this card.

## Purpose

Every registered command from the command line, previews, exports, recovery and the MCP server (`mcp`). Paths on the
command line are opened under the user's authority; `mcp` runs under the confined one.

## Layer and dependencies

App. Depends on: base, derive, engine, format, mcp, pack, platform, render, tools. Used by: none.

## Public API

Subcommands: `new`, `run`, `batch`, `render`, `export`, `copy`, `update`, `tools`, `recover`, `mcp`, `pack`, `licences`; `--version`. Exit status 0 for a commit or a
successful query, 1 refused or failed, 2 usage error, 3 committed and kept in the recovery folder but not written.
`run TOOL --map-id ID` and `mcp --map-id ID` open the map a recovery folder holds instead, and keep it there.
`mcp --connect [--client NAME]` works on the map open in the editor instead (R5 AU3b; the `mcp` card has its contract), once the person let automation connect.

`pack make|add|list|show|remove|on|off` keeps the symbol packs a person added (`tools::shelf`), which every command here loads: `cli/it::a_person_adds_a_pack_uses_it_and_takes_it_away`; `mcp` only with `--packs mine`.
`pack list` gives full content sums; `--hash SUM` selects one of several packages with the same id and version. Adding different contents at an existing version needs `--same-version`: `cli/it::packages_with_the_same_version_are_chosen_by_their_sum`.
`licences` says what the program is under, as the editor's Help menu does (`platform::about`), and with `--all` every licence and notice in it.

## Invariants

- The World, City and Battle agent transcripts in `docs/guide.md` run as written through MCP's Tools interface, substituting only their documented earlier-result references. They discover, edit, preview, export decodable PNGs and save map files: `cli/it::guide::a_world_agent_runs_the_transcript_in_the_guide`, `cli/it::guide::a_city_agent_runs_the_transcript_in_the_guide`, `cli/it::guide::a_battle_agent_runs_the_transcript_in_the_guide`. The test uses the workspace's existing MCP server crate as a dev-dependency.

1. Every command is reachable from the CLI, and MCP lists exactly the registry: `cli/it::every_command_is_reachable_from_the_cli_and_mcp_lists_exactly_the_registry`.
2. The MCP server refuses to start without both roots (AGENTS rule 18): `cli/it::the_mcp_server_refuses_to_start_without_both_roots_or_over_app_storage`.
3. The agent cannot touch files outside its roots: `cli/it::the_agent_cannot_touch_files_outside_its_roots`.
4. An agent session killed mid-work is recovered: `cli/it::an_agent_session_killed_mid_work_is_recovered_edited_and_exported`.
5. `export.again` repeats an agent session's export byte for byte; `run` and `batch` refuse it and say why (each command is a session of its own): `cli/it::export_again_repeats_an_agent_sessions_export_and_the_command_line_says_why_it_cannot`.
6. Past 256 strokes on a land object, CLI and MCP results carry the depth warning and its action (`painted.settle`), which runs as given (P1b-T4): `cli/it::past_the_depth_warning_cli_and_mcp_results_offer_settling_all_but_the_latest_64`.
7. After a crash, the strokes it caught are listed, restored (the map `recover` writes is the uninterrupted one) or discarded (the map as before, then nothing left to offer) with `run brush.recovered|restore|discard --map-id ID`, and offered to an agent on `mcp --map-id ID`; one already handled is refused (D66 Q3, #110); `run --map-id` says first, in `recover`'s words, which edits were saved but never reported (rule 15): `cli/it::a_stroke_a_crash_caught_is_listed_restored_or_discarded_from_the_cli`.
8. World maps in the CLI and MCP use World Parchment's Colour look and symbols (`tools::packs::host_packs()`, `host_look(kind)`), matching the host export path byte for byte with no missing-colour or stand-in realm notices, while a City map is drawn in Market Town's look: `cli/it::world_maps_use_world_parchment_in_cli_and_mcp_and_city_maps_market_town`.

9. Label add/edit/move/restyle work through CLI ids and MCP tool names: `cli/it::labels_are_placed_and_edited_by_cli_and_mcp_command_ids`.
10. CLI new, run and batch, and MCP title edits refuse controls and U+2028/U+2029 without changing the map (`cli/it::titles_are_refused_through_cli_and_mcp_without_changing_the_map`).
11. Outline to land gives an island the `shores` tips through the CLI and MCP; past `tools::land::MAX_TIPPED_VERTICES` it stores smooth land and both results say "Coast too long for shore tips; drawn smooth." (R5 CO2a a4, rule 15): `cli/it::a_coast_too_long_for_shore_tips_is_stored_smooth_and_the_cli_and_mcp_say_so`.
12. An agent makes a finished World map from nothing, with every World command, over one MCP session (`crates/testkit/testdata/reference/world.json`, one command a line), and exports PNG, SVG and PDF (R5 AU2; `FMC_SPECIMENS=<folder>` keeps copies): `cli/it::reference::the_reference_world_map_is_built_through_mcp_alone`. A new World command joins the session, or the test's list of those left out, with why. Each of its edits is undone and redone to exactly the same map (E1.5): `cli/it::reference::every_edit_of_the_reference_map_is_undone_and_redone_to_the_same_map`; every editing command that works on a City map is likewise undone and redone whole on a representative town: `cli/it::reference::every_edit_of_a_city_map_is_undone_and_redone_to_the_same_map`. The same for a Battle map (R7's exit check, `crates/testkit/testdata/reference/dungeon.json`): a dungeon with every command only Battle maps have, exported on its cells as PNG and for virtual tabletops, saying only what that format cannot hold: `cli/it::reference::the_reference_dungeon_is_built_through_mcp_alone`; each edit undone and redone: `cli/it::reference::every_edit_of_the_reference_dungeon_is_undone_and_redone_to_the_same_map`.
13. `map.save` writes a session's map to a file (an agent's, beneath its write roots; `run --map-id`'s, or a copy of `--map`'s): over a file only as the engine's card says: `cli/it::an_agent_saves_its_map_to_a_file`.
14. A map only a later program reads is refused by every command and never written over (D303): `cli/it::a_later_programs_map_is_not_opened_and_never_written_over`. An edit of a map file an older version made (D304) is refused before anything is done unless `--out` names a new file or `--replace-older` lets the old one go, and `new --force` and `recover --force` need `--replace-older` too: `cli/it::an_older_programs_file_is_written_over_only_when_that_is_said`, `cli/it::a_recovered_map_goes_over_an_older_programs_file_only_when_that_is_said`. `update --folder` writes each older map of a folder to a new file beside it and changes none that is there: `cli/it::a_folder_of_older_maps_is_brought_up_beside_them`.
15. `render` goes over what was there before it drew and nothing else: `cli/it::a_map_that_comes_while_render_draws_stays`.

## Contracts

- `--json` prints one object with the invocation id and the status; the exit statuses above are stable for scripts.

## Status

`pack make FOLDER [--out FILE.fmpack]` validates regular files with the reader's limits and writes through the canonical archive writer, refusing an existing destination: `cli/it::a_maker_packages_a_folder_without_overwriting_a_file`.

Three agent transcripts in the guide are replayed through MCP's Tools interface, with real confined exports and saves. Host sessions install optional parsed faces once per session through `tools::host_fonts`, shared with MCP. Unset font build input still runs and reports labels with no fonts.

`apps/fantasymapcraft-cli`: `new`, `run`, `batch`, `render`, `export`, `copy`, `tools`, `recover`, `mcp`. `run` and `batch` write to the map's own file or, with `--out`, a new one. An edit keeps the map
in its app-private recovery folder while it runs, saved there before it is reported, then written atomically. `run --map-id` runs a command on a recovery folder's map (Restore or Discard for the strokes a crash caught) and keeps it there; `recover` says when strokes still wait. Every session loads `tools::packs::host_packs()` (World Parchment, Market Town, Stone and Timber, the engine's development pack, `dev-world`, World Pencil, World Marker and, since R5 CO2a a2, the engine's `shores` land tips, so `brush.stroke` takes `land-beach`, `land-ragged` and `land-rocky`) and `tools::packs::host_look(kind)` (Parchment's Colour look for World, Market Town's for City, the development look for Battle, though `map.new` gives a new Battle map Stone and Timber's as its own; D166 J2). World Parchment's look supplies its own `names.default` for World label commands, and is also the fallback for a World look without a theme, since it loads first (#423); the loaded development theme supplies City's (TE3, D166).
Examples (not shipped): `examples/look_check.rs` (P1's look check), `examples/table_set_sheet.rs` (R7 B5's table sets on a Battle map, with the set's candidate drawings), `examples/battle_room_sheet.rs` (R7 B0's sample rooms, in Stone and Timber, through the commands: a hall and a corridor with their openings and props, and an L-shaped room beside one with slanted walls, a door in each state; R7 B8's two rooms with a door between them, then joined and with two corners cut), `examples/v2b1_hits.rs` (R5 V2b1's timings of the hit index; `--tile-only 1` times a tile's list alone, `--tile-at coast` one on the coast, #337; `--save 1` a save's frame block with the write on a thread, R5 V3c2, `--save 2` the whole save on the frame, V3c), `examples/agent_town.rs` (R6's exit check: a market town of about 300 houses built through `mcp` alone, as an agent would, every call and answer written to a transcript, a new file never written through a link, its folder written `<root>`; a protocol error stops it as a refusal does).

## Read first, by task

- The module doc in `src/main.rs`; arguments: `src/args.rs`; tests: `tests/it/main.rs`.

## Checks

`cargo test -p fantasymapcraft-cli`, `cargo clippy -p fantasymapcraft-cli --all-targets -- -D warnings`.
