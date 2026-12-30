# A map can be drawn in pencil: the Graphite look

- `look.apply` with pack `world-pencil` and look `graphite` draws a World map in the Pencil theme: its approved symbols, graphite tones on near-white paper, names in spaced capitals, and a shoreline with three broken lines stepping out to sea.
- A theme can say which of its pack's symbols fill a map's slots, also under other names. Pencil's places and compass now stand in for a map's towns, cities and compasses; what a look has no drawing for is drawn from another pack, and said.
- The Symbols sheet shows the drawings of the look the map is in.
- A pack may say how large a slot's symbols are placed (`pack.toml`'s `[sizes]`). Pencil's trees are placed smaller than they were first drawn for, so a dense wood does not look stacked.
- World Pencil is version 5 and loaded by the editor, the CLI and MCP. The Ink look waits until patterns (its stipple) are drawn.
- Crates: `pack`, `derive`, `tools`, `ui-egui`, the CLI. Roadmap R4.2 (K2, K3).
