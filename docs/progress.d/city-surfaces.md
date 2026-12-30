# Squares, gardens, fields, water and quays on City maps

- `surface.draw` draws an open area of a town from its outline, with straight edges or a smooth curve, and with holes (a pond in a garden, an island in a harbour).
- Streets open into a square and a river opens into a harbour, with no line between them. A field has furrows along its longest side.
- An area can be selected, moved, copied, grouped, locked and named like anything else, and a fill can keep off it or stay on it.
- The map format gains the object kind `surface`, in a City map's ground, water and street layers.
- Not yet: tools for it in the editor, and changing an area's outline or kind after it is drawn.
- Crates: `doc`, `format` (specification), `derive`, `engine` (the command group), `tools`, `ui-egui` (its names). Roadmap R6.
