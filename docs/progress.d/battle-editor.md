# Battle editor: room, wall, door and delete tools; rooms drawn in Stone and Timber

- `derive`: a wall plan's floors are drawn in the Floors layer, its walls in Walls, and each opening's gap and the pack's drawing of it in Openings, so hiding a core layer hides only its part. The plan's user layer and its groups hide and fade all three parts. Under Stone and Timber, floors and walls take their kind's palette roles. Still drawn simply, and the map says so.
- `battle`: `stored::drawn` gives each wall's line and each gap's middle, direction, width and rooms; `band` is public.
- `tools`: the new command `battle.slide` slides an opening along its wall. `rooms::seen` and `Seen::{wall_near, opening, found_at}` find what is where; a click on a door's drawing finds the door. Locked Openings or Floors layers refuse the edits drawn in them.
- `ui-egui`: the Battle trays gain Room, Wall, Door or window, and Delete. Points sit on half cells or sixteenths of a cell; with a Battle tool in hand, the arrows step the keyboard cursor, and a focused corner, along that lattice. Alt and an arrow slide the opening placed last. Results are said in the live region.
- `fantasymapcraft-cli`: `examples/battle_room_sheet.rs` draws the B0 sample room.
- Roadmap: R7 B0 (rooms, walls and openings in the editor) moves; it is not done (drawing is still flat).
