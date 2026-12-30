# R5 IC1 the editor's icon catalogue: Lucide's glyphs and our 24 map icons through craft-ui's SvgIconSet

The editor now has one icon catalogue (D148, D150), id to SVG, in `ui-egui`'s `icons` module. It holds the 15 Lucide
1.84.0 glyphs that V2 shows first, copied unchanged with Lucide's licence (ISC, and MIT for the icons derived from
Feather), and our own 24 map icons (land, sea, rivers, roads, realms, the compass rose, the cartouche and the rest),
drawn by hand on Lucide's grid. craft-ui's `SvgIconSet` prepares them once: drawn white and tinted from the theme at
draw time, with Lucide's stroke of 2 drawn at the suite's 1.75. egui_extras' SVG loader (resvg) rasterises them, and
the editor installs it when it first draws. Nothing shows an icon yet; V2 shows the first.

New dependencies, in `ui-egui` only: `craft-ui` at the shared craft-libs rev (no rev move) and `egui_extras` with only
its `svg` feature, which bring resvg and its SVG stack (23 crates, every licence on our list). This advances R5 (IC1,
before V2). No roadmap checkbox changes. Crates: `ui-egui`.
