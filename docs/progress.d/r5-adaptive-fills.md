# R5 AD1a adaptive fills: forests that make room for roads, rivers, water and land as they are drawn

Moves R5.3 (symbols and scatter brushes) and R5.4 (rivers, roads, regions); no roadmap item flips.

`doc` gains `FillArea::adapts`, written and hashed only when on, so maps from before it keep their bytes and hash.
`engine` gains dependents (`src/dependents.rs`): what re-arranges itself as an edit commits, run once in
`prepare_front` on the committed map, in the edit's group and undo step, planned once per transaction, with a fixed
block of ids every edit but an undo or redo reserves, one work allowance, and the forward edit and its whole undo
charged; a dependent that does not fit is switched off and named, and the edit is refused only when even that does
not fit; a commit unlike its staged result rebases later views. `tools` registers adaptive fills as those
dependents: a fill that adapts (on by default; a world fill given no links keeps to land and off roads, rivers and
water, layers added later included) is derived again whole when what it reads changes, for commands and brush strokes
alike, keeping pins and tombstones; locked fills are left and named, locked instances held; cycles and fills past four
edges are switched off and named. New commands: `scatter.adapt`, `scatter.adapting`, `scatter.link`,
`scatter.unlink`, `scatter.release`; `scatter.rederive` holds locked symbols as adapting does. `scatter.preview`,
`world.preview`, `land.outline_preview` and `brush.preview` show what an edit would re-arrange, and their stamps and
tokens bind what adapting fills read. Local re-arranging (a window) is AD1c; the layer row's switch is AD1b.
