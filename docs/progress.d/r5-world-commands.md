# R5 WG2 tools: world.generate, world.preview and outline to land as commands

`tools` gains `world.generate` / `world.preview` and `land.outline` / `land.outline_preview`: `worldgen`'s land and
coast as ordinary land (one polygon entry on a land region's stack, applied by the stack rule) with a generation
record; "generate again" replaces only generated land, and only when asked; one undo step each, record included.
`tools::preview::Stamp` (r5-plan §3.4) makes Keep commit exactly what a preview showed, or refuse with
`base_changed`. `format` gains the `Records` patch for generation records and its undo arm (#121, D103), additive:
the earlier patches keep their bytes; `engine`'s write tracking counts it as a whole-map write.

Advances R5.1 (the commands), R5.2 (E2.2's outline to land as a command) and R5.7 (E7.3, E7.4). No roadmap checkbox
changes: the editor's generator and Outline to land tools are V8's.
