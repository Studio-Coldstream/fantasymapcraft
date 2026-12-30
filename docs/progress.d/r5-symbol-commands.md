# R5 SC2 symbol commands: symbol.place, object.transform and symbol.swap, with the fixture pack

`tools` gains `symbol.place` (a slot, its variant by seed, or one item pinned to its exact pack, at a point with an
optional rotation, scale and mirror), `object.transform` (move, rotate, scale and mirror placed symbols by a nudge or to
a typed value, N-S-08) and `symbol.swap` (another variant of the slot, or an item that fills it, keeping the id and
transform). Each is one undo step; locked objects and layers refuse (D54); every parameter is bounded before work and
refusals name what they refuse. `symbol.rs` is the one place pack slot, item and pack ids become document ids (r5-plan
§3.5). The fixture pack `crates/tools/packs/dev-world/` (hand-drawn placeholder mountains, hills, trees and a town;
ATTRIBUTION row) is compiled into `tools` and loaded by the editor, the CLI and MCP beside the engine's development pack. It is a
development pack: its version is bumped with any change (its digest is pinned by a test), and maps made with it are
development maps with no migration promised at R4-K3.

Advances R5.1 (SC2; E3.1's command half). No roadmap checkbox changes. Placed symbols are stored but not drawn until
SC3, and every symbol command says so; the editor's placing tools come with V5. Crates: `tools`, `mcp`, `ui-egui`,
`fantasymapcraft-cli`.
