# World Parchment in every host, with its Colour look (D166 J2)

- `packs/world-parchment/`: authored Colour look `looks/parchment.toml` (`palette = "parchment"`, styles for
  `world.paper`, `world.land` with water line, `world.water`, `world.terrain`, `world.places`, `world.realms` in the
  palette's own colours), bumped pack version 1 → 2, appended coordinator receipts in
  `pipelines/approvals/world-parchment.toml`, and rebuilt `ledger.toml` (`cargo xtask assets --base origin/main`).
- `tools`: compiled `packs/world-parchment/` into `src/packs.rs` (`// sorted` `include_bytes!`, parsed once per process
  via `OnceLock`), exposing `world_parchment_pack()`, `host_packs()` (World Parchment first so its art wins shared
  slots, then `development`, then `dev-world` for pinned maps) and `host_look(kind)` (Parchment for World, development
  otherwise), keeping `development_packs()` unchanged for existing tests. Guarded by
  `tools/it::symbol::host_packs_and_look_use_world_parchment_for_world_and_development_otherwise`.
- `ui-egui`, `fantasymapcraft-cli`, `mcp`: wired every host (editor sessions and start-screen preview, CLI open/empty/
  recovered sessions, MCP new/reopen/keep_map sessions) to `host_packs()` and `host_look(kind)` together (AGENTS.md
  rule 14). Guarded by `ui-egui/it::world_maps_use_world_parchment_and_match_cli_png_export`,
  `cli/it::world_maps_use_world_parchment_in_cli_and_mcp_and_city_keeps_development`, and
  `mcp/it::a_new_world_map_uses_world_parchment_and_a_city_map_keeps_the_development_look`.
