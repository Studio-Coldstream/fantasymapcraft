# Ground on a Battle map: water, pits, grass, dirt, planks and paving (R7 B1)

- `doc`: areas of ground (`Surface`) of a Battle map's kinds, in its Ground and Floors; a kind is refused on a map that does not have it.
- `tools`: `surface.draw` works on Battle maps, on the plan's lattice. An area inside rooms goes on their floors, any other under them, and the result says so.
- `derive`: rooms and areas share their patterns (`battle_floors.rs`), clipped and built in blocks, so a tile builds only what it shows. Water has a banded edge, a pit depth, grass tufts and dirt pebbles; a room's grass and dirt floors are no longer stone grey. Two overlapping doorways cast no shadow between them (review of #900).
- `ui-egui`: the Area tool on the Ground and Floors tabs, and "Stone round the rooms" in Properties.
- Roadmap: R7 Battle mode moves. No item flips.
