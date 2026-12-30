# PDF export: maps print and share as vectors

R5.6 EX1, `render` and `engine`.
- `render` draws the shared display list to PDF through craft-pdf (krilla): vector paths, glyph outlines with halos,
  patterns, transformed symbols, clips and opacity groups. No raster item exists in the display list, so none is
  written; never JPEG.
- `export.pdf` shares crop, the text and decoration toggles, presets, file capabilities and "export again" with PNG
  and SVG. A map anywhere on the grid fits its page, centred, in SVG's aspect. `dpi` is refused, because nothing in a
  PDF is raster today.
- Memory: expanded symbols and per-use patterns are bounded by `MAX_SCENE_POINTS`, and the writer's estimate is
  checked against the export allowance, with PDF cases in the memory tests.
- The surface and paint mapping are adapted from storytold/vectorcraft (recorded in `third_party/vendored.toml`, NOTICE
  and ATTRIBUTION.md). PDF reading is a test-only dependency.
- The root patch block mirrors craft-libs' vendored krilla and hayro, and the crates beside them, as git entries at the
  one craft-libs rev; `cargo xtask pins` now checks those mirrors.
- Read-back tests guard geometry, glyph paint, clips, opacity, patterns, presets and crops.
- ROADMAP: R5.6 names EX1 as done; R5.6 stays partial until the export panel (EX2b).
