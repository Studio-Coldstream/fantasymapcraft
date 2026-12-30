# R5 LI2 line commands: rivers, routes and realms that stay editable

`tools` gains `river.draw`, `river.edit` and `river.reseed` (the river line tool's rivers, D56: steps, a preset and a
seed; the mouth is the end at water, a lake it joins or the sea outside land, else the first step), `route.draw` and
`route.edit` (roads, trails and sea routes: steps, class and style), and `realm.draw`, `realm.split` and `realm.merge`
(realms and provinces kept as their intent shape, r5-plan R13). A split nodes the realm's intent at the cut so the two
realms share their border vertex for vertex on the grid (E4.3); a merge folds one realm into another, taking its
provinces. Every line is built by `lines` before it is stored, so presets, styles and seeds `lines` refuses are refused
by name. Each command is one undo step; locked objects and layers refuse (D54); every parameter is bounded before work.

Advances R5.1 (LI2; E4.1's command half and E4.3's split). No roadmap checkbox changes. Rivers, routes and realms are
stored but not drawn until LI3, and every command says so; the canvas tools come with V6 and the river brush with LI4.
Crates: `tools` (and the `lines` card's "used by" line).
