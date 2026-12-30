# fantasymapcraft-mcp

Agent card (a stub: invariants and contracts are not all listed yet). `cargo xtask cards` checks its headings, its dependency line and that the tests and paths it names exist, not that what it says is true; a PR that changes an invariant or contract updates this card.

## Purpose

The MCP server an agent drives the engine through, over stdio. The protocol itself is `craft-mcp-server`'s; the host
(`fantasymapcraft-cli mcp`) builds the confined authority. `window` is the same on the map of an open editor (`mcp --connect`).

## Layer and dependencies

Layer L8. Depends on: base, derive, doc, engine, format, pack, render, tools. Used by: fantasymapcraft, cli.

## Public API

- `McpServer` (`McpServer::new` refuses any authority but the confined one) and `serve` (the stdio loop), with `MAX_LINE` bounding request lines; `Setup::reopen` opens a map from its recovery folder.
- `window`: the editor's side, `Window` (`open`, `clients`; dropping it stops) giving `engine`'s `AgentCall`s; the command line's, `connect(Connect, …)`; `fingerprint`, `PERSONS_OWN`.

## Invariants

1. The server runs only under a confined authority with at least one read root and one write root (AGENTS rule 18): `mcp/it::transport::confined_authorities_need_both_read_and_write_roots`; `mcp/lib::tests::the_server_runs_only_under_a_confined_authority`.
2. A cancel reaches its call and no other; unknown ids do nothing and finished calls are pruned even when ids are reused: `mcp/it::transport::second_call_cancellation_ignores_unknown_ids_and_prunes_finished_calls`; `mcp/lib::tests::a_cancel_for_a_call_reaches_that_call_and_no_other`.
3. The queue admits at most 64 waiting requests and `MAX_QUEUED_BYTES` (2×`MAX_LINE`) bytes; at most `MAX_OUTGOING` (256) messages wait to be written. Waiting calls stay cancellable: `mcp/it::transport::near_limit_lines_are_refused_by_queued_bytes_before_the_request_count`; `mcp/lib::tests::a_waiting_call_stays_cancellable_however_many_follow_and_the_queue_refuses_past_its_bound`.
4. An edit admitted behind work that cannot commit yet (a stroke being drawn in the same session) is answered `pending`, not refused and not saved, names the transaction it will be in the map's history as, and commits after that work as that transaction. Its outcome is never sent later and no status call exists yet (#124): `mcp/it::a_call_during_a_stroke_says_pending_not_failed`.
5. On a map reopened after a crash, an agent is offered the stroke it caught; restored, the map is the uninterrupted one; discarded, the map is as before, also after another crash; an unknown or already handled stroke is refused (D66 Q3, #110): `mcp/it::an_agent_restores_or_discards_a_stroke_a_crash_caught`.
6. A reopened map says what its recovery found (journal command ids of edits saved but never reported), in the instructions and the first call's result (rule 15): `mcp/it::a_reopened_map_says_which_edits_were_saved_but_not_reported`.
7. A new World map uses World Parchment's Colour look and symbols (`tools::packs::host_packs()`, `host_look(kind)`), with palette colours for realms and styled Places roads, while a City map takes Market Town's look and houses: `mcp/it::a_new_world_map_uses_world_parchment_and_a_city_map_market_town`; the CLI end-to-end guard is `cli/it::world_maps_use_world_parchment_in_cli_and_mcp_and_city_maps_market_town`.

8. A client of an open editor works under a confined authority the editor makes from that client's own roots, and for the request it named last; it cannot make a map, and is called as it calls itself (`clientInfo`) unless `--client` names it; with no editor listening it is told what to ask the person for (R5 AU3b): `mcp/it::window::a_client_works_on_the_open_map_under_its_own_folders_and_request`.

9. `run-steps` runs up to 256 other tools in one call, each as if sent alone (its own undo step, authority and saving), and stops at the first refused, waiting or lost; what was done before it stays, the answer says which it was, gives each step's number and what it was called beside its ids, and is bounded in size (D272): `mcp/lib::steps::tests::a_lost_or_waiting_step_ends_the_run_and_long_results_are_left_out`, `mcp/it::many_steps_run_in_one_call_until_one_is_refused`. A step with an argument that is none (`arguments` for `params`), and a call whose required argument was given another name, are refused by that name; the first edit of a client that named no request says so, once: `mcp/it::window::a_client_works_on_the_open_map_under_its_own_folders_and_request`.

10. `map-save` writes the map file beneath the write roots as the window's Save does; the greeting names it. A client of an open editor has no such tool: that map is the person's to save (`PERSONS_OWN`): `cli/it::an_agent_saves_its_map_to_a_file`. Over a map file an older version made only with `replace_older`, over one that needs a later version never: `cli/it::an_older_programs_file_is_written_over_only_when_that_is_said`.

11. `pack-load` takes a pack file beneath the read roots into the session; the packs a person added are never an agent's but where the person starts the server with them (`Setup::packs`, `mcp --packs mine`), and are never changed: `cli/it::an_agents_pack_is_for_its_session_and_the_persons_stay_theirs`.

## Contracts

- Outstanding editor calls share one count (64) and byte allowance (2×MAX_LINE) across clients, including clients that left. Their charges follow them through editor queues until answer or withdrawal; excess work is refused before handoff: `mcp/lib::window::admission_tests::departed_clients_keep_their_charge_until_answer_or_withdrawal`, `mcp/lib::window::admission_tests::outstanding_bytes_refuse_before_the_call_count`.
- Both greetings mark document text as untrusted content and explain coordinates and paths: `mcp/it::greeting_marks_document_text_as_content_and_explains_coordinates`, `mcp/it::window::a_client_works_on_the_open_map_under_its_own_folders_and_request`. This is guidance, not a claim that assistants obey it.
- Registry tools tell their modes in their MCP descriptions, and their parameter limits where these are not the usual ones, which the greeting has: `mcp/it::every_registry_tool_explains_its_modes_and_request_limits`. Of a schema an agent gets what tells it something (`trim` in `src/lib.rs`); one tool and all of them have a most in bytes, with room for new ones: `mcp/it::the_catalogue_an_agent_reads_stays_small`.
- A call past its own tool's limits is refused before it waits: `mcp/lib::window::admission_tests::a_call_past_its_tools_own_limit_is_refused_before_it_waits`.
- What this crate says only an assistant reads, in English: no translator is given it (`FOR_AGENTS`, `xtask/src/i18n.rs`).

- `window`'s channel is `craft-control`'s: loopback only, a fresh token each time in a file only the user can read, in the app's private folder. Both sides must have the same commands (`fingerprint`). A command that changes something is sent once: a connection lost after that is an error that says so.
- The host of `window::Window` answers every `AgentCall`, an edit once it has committed (`ui-egui`'s `Automation`).
- Tools are the registry: tools/list is built from `engine`'s registry, named by CLI name; besides them only `run-steps` (`src/steps.rs`), `pack-load` (`src/packs.rs`) and, on an open editor, `request-begin`.

## Status

Agent calls to the editor are bounded across clients by count and bytes until answer or withdrawal; both greetings and the catalogue carry the guidance in Contracts. `window` (R5 AU3b), dropped, hands on nothing more and refuses what comes; what it had handed on can be answered for 30 seconds, and then the connections end. It has no progress and no cancel: a client waits, or is told after some minutes that its command is still running. A client that was killed stays listed until automation stops or sixteen others come. An editor window the system does not draw (minimised, on some systems) answers when it is drawn again.

Server instructions list PNG, SVG and PDF export; all three are registry tools.

Host faces are installed for new, opened and recovered sessions (including the empty session temporarily substituted while assigning a host look) (`mcp/it::new_opened_and_recovered_sessions_share_the_host_faces`).

`mcp`: the MCP server over stdio: every registered command a tool, under the confined authority only, with progress
and cancellation; durable once a map exists (kept in its recovery folder, for `fantasymapcraft-cli recover`, also once it is saved to a file), unless attaching its recovery folder fails.
Then the result of every edit made or pending says it is not saved there (why, once made), until attaching succeeds (`mcp/it::every_unsaved_edit_says_so_until_the_recovery_folder_attaches`);
reads do not warn about unsaved edits (`mcp/it::a_read_does_not_warn_about_an_unsaved_edit`);
bounded queues; JSON-RPC batches refused; a call still pending behind a stroke answered `pending` (P1b-T1); a map reopened from its recovery folder (`Setup::reopen`, `mcp --map-id`), where `brush-recovered`, `brush-restore` and `brush-discard` offer the strokes a crash caught (#110). The session loads `tools::packs::host_packs()` (World Parchment, the engine's development pack, `dev-world`, `shores`, World Pencil and World Marker) and `tools::packs::host_look(kind)` (Parchment Colour look for World, development look otherwise; D166 J2).

## Read first, by task

- The module doc in `src/lib.rs` (architecture §4.2).

## Checks

`cargo test -p fantasymapcraft-mcp`, `cargo clippy -p fantasymapcraft-mcp --all-targets -- -D warnings`; the end-to-end tests are in `fantasymapcraft-cli`.
