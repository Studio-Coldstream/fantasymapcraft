# Bog, bare stone, rock and deep water on Battle maps, painted by command

- A Battle map's ground may be bog, bare stone, a mass of rock or deep water, and grass, earth, bog, stone and deep water may have a soft edge
  (D338). They are drawn by code in the look's colours, and told apart in print and by who sees no red or no green.
- `surface.paint` paints them, and grass, earth and water, along a stroke, or takes ground away: the same kind joins, later wins, and deep water
  always has shallow water round it. `surface.draw` draws them by an outline.
- What fades is only drawn: beside a bog, or a World map's biome, in its soft edge, there is nothing to click, and a lasso round the area has it.
- `canvas_budgets --scenarios ground` measures a page of soft ground: its list, its picture, its PDF and the editor's frames.
- A virtual tabletop's file says that painted rock and trees block no sight.

The window has no brush for it yet. In the map file: four kinds of `surface` and its optional `softness`; other maps are written as before.
Crates: `doc`, `derive`, `engine`, `tools`, `ui-egui`, `render` and `packtool` (tests). No roadmap item moves.
