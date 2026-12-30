# R5 LO1 user layers and groups composed at their opacity, and `layer.set_opacity`

`derive` draws the opacity DM1 stores on user layers and groups (`build/layers.rs`): a node below 100 % is one group at
its opacity around its objects' groups, so the layer is composed first and then faded, and overlapping objects in a
half-opaque layer do not show through each other; nested groups multiply. Fully opaque layers add nothing, so lists of
maps whose layers are all opaque are unchanged and no existing golden moved. A node at 0 % (or inside a group at 0 %)
draws nothing, as a hidden one does, unreported, in every pass (lakes, river mouths and realm borders included); it is not
hidden. A faded layer's water lines stay at the bottom of its core layer, under the land below it, faded with it. The paper sheet and core layers stay opaque. The
tree is drawn in list order: a translucent group whose layers have others between them is faded in parts, reported by name
(`Notice::GroupInParts`; #175 will keep a group's members together). The partition cuts translucent groups at pending targets, each piece at its opacity. The
display list's cache key now hashes each node's opacity. PNG, SVG (one `<g opacity>` per layer) and the canvas (tiles
from `render`) agree; a golden pins two overlapping areas in a 50 % layer on every target. `tools` adds
`layer.set_opacity` (0–100 percent, one undo step, locks refused by name, D54), reachable from the CLI and MCP.

Advances R5.1 (LO1; E1.4's opacity half). No roadmap checkbox changes: the opacity slider in the All layers sheet waits
for the editor lane, and the PDF case for EX1. Not covered: a stroke being painted into a translucent layer shows its
wet ink at full strength until it is committed (the compositor's target runs have no group opacity). Crates: `derive`,
`tools`, `render` (tests and golden), `testkit` (canvas parity test).
