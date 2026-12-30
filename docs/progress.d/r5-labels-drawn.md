# R5 TE2 labels laid out and drawn, with halos: glyph runs on the CPU and as outlines in SVG

`derive` lays the label payloads out (`build/labels.rs`, one dispatch arm) with `text`, the faces passed in on the
view (`derive::Fonts`, keyed by family, version and the SHA-256 of their bytes, as a text style names them; the engine
passes none until EH1, so labels there are reported for their missing font). A style resolves in the look's theme,
else in the loaded packs' themes; its text and halo colours come from the look's palette, else its own pack's. A point
label is placed by its alignment and raised by its offset; a curve label follows its curve, smoothed canonically (a
quadratic B-spline through the stored points, flattened by `geom` within 0.02 em, at most 4096 points), flipped upright
when drawn right to left. Glyph outlines are on the grid before they enter the list (E5.4). Each label is one
`Item::Glyphs` run (now constructible: `GlyphRun::new(ink, colour)`) in its object's group; its halo is a filled path
placed with every other halo of the layer beneath every label's glyphs. A style whose faces are missing draws nothing and
is reported with every missing face named (`MissingFont`; `NoFonts` when the host gave none), never drawn in another
face. A stored size, letter spacing or curve offset past what `text` takes is held to it and the label drawn plainer;
`text`'s refusals (`Undrawable`), its warnings (`LabelWarnings`), labels of spaces only (`BlankLabels`), halos narrowed
or left out, values held and flips not drawn (`LabelsPlainer`) and styles below 4.5:1 with their halo drawn
(`LowContrast`, a translucent halo judged on the worse ground) are notices.
The display list's cache key names the fonts. `render` draws glyph runs as fills on the CPU and as `<path>` outlines in
SVG (no `<text>`, no font embedded); lists without labels give the same bytes as before. E5.3's PNG and SVG half is
`render/it::labels::a_label_draws_alike_in_png_svg_and_pdf` (the PDF half is EX1's), and a labels golden pins the
builder's output on every target.

Advances R5.1 and R5.5 (TE2; E5.3's PNG and SVG half, E5.4 for labels). No roadmap checkbox changes: label commands are
TE3's, the label tool V7's, the session's fonts EH1's, PDF EX1's. Crates: `derive`, `render`, `text` (card), `engine`
(no fonts yet; card), with `View`'s new field in `testkit`, `tools` tests, `ui-egui` and the CLI's example.
