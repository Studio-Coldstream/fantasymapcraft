# A Biome brush in the editor

The Land layer has a third brush: choose grassland, woodland, farmland, marsh, desert, highland, tundra or wasteland and drag over the land to colour it with a soft edge, or choose Erase to take biomes away. The area the stroke covers shows under the pen until the map shows it. Size (`[` and `]`), soft edge and the colours are on the context bar, and all of it works by keyboard.

Crates: `ui-egui` (`canvas/biome.rs`), `engine` (`Session::drawn_has`), `derive` (`ground_colour`, the colour a look gives a biome). Roadmap R5.2: biomes are done for World maps; textures within a biome stay open.
