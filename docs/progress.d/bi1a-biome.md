# Biomes: soft areas of ground colour on World maps

`biome.paint` paints grassland, woodland, farmland, marsh, desert, highland, tundra or wasteland along a freehand stroke, or erases biomes along it, as one undo step. A biome shows on land only, over the land's colour and under everything else, and fades out softly. Parchment (version 7) and Pencil (version 3, both looks) have colours for all eight, told apart in the colour-blind simulations and in print.

Crates: `doc` (`Payload::Biome`), `pack` (eight roles), `derive` (`build/biomes.rs`), `tools` (`biome.paint`), `brush-model` (`MAX_BANDS` 24, was 8, so wide fades show no steps), `packtool`; packs `world-parchment`, `world-pencil`. Roadmap R5.2 stays `[~]`: the symbols' ground colour on a biome (BI1b) and the editor's Biome brush (BI1c) are next.
