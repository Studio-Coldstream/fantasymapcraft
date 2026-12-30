# A whole World map made by an agent

A test now makes a finished World map from nothing over one MCP session, the way an AI agent would: land, biomes, rivers, mountains and forests, towns, roads, realms, names, frame and scale bar, then PNG, SVG and PDF. It uses every World command (all but three, listed with why), so a new command must join it or that list. The session is `apps/fantasymapcraft-cli/tests/it/data/reference-world.json`, one command a line; `FMC_SPECIMENS=<folder>` keeps copies of its exports.

Crates: `fantasymapcraft-cli` (tests). Roadmap R5.6 (AU2, exit check E6.5).

`derive`: an export of a map with a forest no longer says its fill areas are not drawn yet: their symbols are. The
reference map found it, since its exports may leave nothing out but the sheet's textures.
