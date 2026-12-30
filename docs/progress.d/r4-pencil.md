# R4 pencil: the Pencil theme's Graphite and Ink looks, its pencil generators and the first anchor sheet

The Pencil theme (D141) is drawn by code in one stroke model and painted by either of two looks:
`pipelines/themes/pencil/theme.toml` gives the Graphite palette and, as `[looks.ink]`, the Ink one (theme files may
now give other looks' palettes; a role may be painted with a named pattern, and a World palette's `shade` may be
translucent, measured as it lies over the land: the pencil note's gap 2). The pencil generators in
`pipelines/packtool/src/gen/pencil/` (`pencil.mountain`, `pencil.range`, `pencil.hill`, `pencil.broadleaf`,
`pencil.conifer`, `pencil.settlement`, `pencil.landmark`, `pencil.compass`, v1) reuse W1's mountain geometry and add
the pencil's restated lines, smudge bands (darkest towards the light, fading out across the face) and pressed accents;
bodies are the paper in both looks, so tone comes only from shading away from the light; restated
strokes and guides are construction (`forest_shade`, which Ink paints as its paper) and pressed accents are the
darkest grey (`settlement`); E7 gains one narrow exemption (crowns painted as the land, told apart by their line).
The theme gives fifteen slots, seeds 1 to 6, which keep every E6 relation. `packtool pencil` draws the anchor sheet
(plan 09 §8: fourteen cells, Graphite and Ink side by side, at 4x and at map size, the vignette last), its labels hand-lettered in LXGW WenKai Lite when `CRAFT_FONTS_DIR` names a craft-fonts checkout). The Graphite
grain on it is the sheet's own seeded tooth (gap 1, the real grain paint rendered from the map's tooth, is a
follow-up); the Ink look's stipple is drawn by the sheet, as patterns are names until #216 and FL1. The sheet is
approved by the owner as the theme's look (N89, N92; D145). No pack ships yet: owner receipts bind a
`sheet THEME` that `accept` redraws byte for byte, which this two-look sheet with its scenes is not, and the Ink
look's palette has no palette snapshot to derive it from yet.

Advances R4 (pencil, D141, D142; E6, E8 for World). No roadmap checkbox changes. Crates: `fantasymapcraft-packtool`.
