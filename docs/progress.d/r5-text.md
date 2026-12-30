# `text`: fonts from bytes, shaping, glyph outlines on the grid and labels along a curve (R5 TE1)

- New crate `text` (L4, rank 40): faces parsed from bytes (skrifa) and a style's fallback chain; lines shaped with
  bidi runs (craft-text, UAX #9), a face per grapheme and HarfRust, clusters never split; labels at a point (one or
  several lines, aligned) or along a curve, each cluster rigid on the chord under it and within a stated bound of
  the curve; glyph outlines put on the grid before they leave the crate; footprint and halo; missing glyphs, curves
  too tight, overflow and flips reported, never dropped. Every setting bounded before work; a hostile sweep with
  malformed fonts.
- Dependencies: harfrust 0.16, skrifa 0.50, craft-text (craft-libs, bidi only), unicode-segmentation; craft-fonts as
  a dev input for the stand-in faces until R4-FN1. Adapted: craft-libs font-catalog's run shaping and outline pen,
  vectorcraft's arc length and text on a path.
- `packtool text`: the crate's specimen sheet (gentle and tight curves, a right-to-left curve, mixed direction,
  several lines, halo, footprint, missing glyphs). `xtask`: `text` is present in the determinism geometry list.
- Roadmap: R5.5 moves (E5.1, E5.2 and E5.4's half in the crate); labels in `derive` and `render` (TE2) and the label
  commands (TE3) follow. HP-07's solution note is in the private plan.
