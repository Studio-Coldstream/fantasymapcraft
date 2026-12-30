# Rooms in a large dungeon are joined and cut without a wait

- `tools`, `battle`: a scattered fill reads only the walls near it, and an edit elsewhere leaves it alone. In a dungeon of 60 by 60 cells, 312 walls, 80 openings and 2,300 props, joining two rooms took about 415 ms and takes 15.
- `ui-egui`: `canvas_budgets --scenarios battle` makes that dungeon and times its edits, in the engine and in the editor, and its pan.
- Roadmap: R7 Battle mode moves. No item flips.
