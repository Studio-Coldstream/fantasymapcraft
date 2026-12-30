# An edit shows on a large map in a quarter of the time

- `ui-egui`: the canvas draws several tiles at once, and the navigator's small picture of the whole map waits until every tile on screen is drawn. In a dungeon of 312 walls and 2,300 props the view showed an edit after about 1.1 s; now after about 0.25.
- Roadmap: R7 Battle mode moves. No item flips.
