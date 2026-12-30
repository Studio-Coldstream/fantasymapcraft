# A City map is drawn in Market Town's look, 1 km across

- A City map, new or saved before this, is drawn in the Market Town look: warm sand ground, pale streets with a thin kerb, terracotta and slate roofs, names in the streets' halo. Its 56 approved town plan pieces (houses, church, hall, wall, towers, quay, trees) can be placed on every City map with `symbol.place`, from the editor's All commands, the CLI and MCP.
- A new City map measures 1 km across (changed as before with `map.set_distance`), so the scale bar works at once, and its symbols start at a scale where a town house is about 12 m wide; its names are half the size of a World map's, to suit. A symbol scale left as it was on the Start screen follows the kind of map.
- The pack `city-market-town` is version 3: a look, a theme with four name styles (landmarks, quarters, streets, waters) and the same drawings.
- Not yet: tools for them on the editor's City tabs, street and alley widths of their own, painting water and green areas, houses that line up along a street, walls that grow their towers.
- Crates: `pack` content, `tools` (`packs`), `doc` (`MapSettings::{scale_of, scale_for_extent, distance_for}`), `engine` (`map.new`), `ui-egui`, the hosts. Roadmap R6, its first step.
