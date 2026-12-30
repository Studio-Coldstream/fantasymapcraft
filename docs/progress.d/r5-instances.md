# R5 SC3 placed symbols drawn: a paint per role, on the canvas and in exports, placeholders reported

`derive` turns every placed symbol into an instance in its object's group (`build/instances.rs`, one module and one
dispatch arm): a `Pinned` choice resolves by its exact pack (`pack::resolve`), a `Slot` in the view's loaded packs in
order (the first with the slot in the map's mode, the variant by its seed and weight); derived, never stored. The
transform (mirror, scale by the symbol's placed size, turn about the anchor, move) uses `base::canon` sines only. Each
symbol is defined once per list, so SVG holds one `<symbol>` per symbol and paints (E3.5). A symbol not found, refused or
of another mode draws R4-R1a's marked placeholder and is reported as a notice in the list's words, the same in the
editor, the CLI and MCP; one too large for the list is left out and reported; one no palette paints is reported, not
drawn invisibly; a tombstoned instance draws nothing. Culling allows for a line's reach past the box, as `render` does.
The editor's canvas lists the notices of every tile on screen, not only the last one drawn. A golden of placed symbols
through the builder pins its transforms on every target. `derive::View` carries the loaded packs; the engine's previews and exports and the editor's canvas pass the session's (`Session::packs` is public). The
symbol commands no longer say placed symbols are not drawn. dev-world 2 adds its own palette, which paints its symbols
under looks without one (the development looks).

Advances R5.1 (SC3; E3.1's drawing half, E3.5). No roadmap checkbox changes. Layer opacity is LO1's; per-instance
recolour SC5's; slot resolution by the map's look R4-K2a's. Crates: `derive`, `render` (tests), `engine`, `tools`,
`ui-egui`, `doc` (a comment), `testkit` and `fantasymapcraft-cli` (callers).
