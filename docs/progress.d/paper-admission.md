# Exports of a map with paper are admitted for its sheet

- An export reserves memory before it starts, and the paper sheet was not counted (#780): an SVG of a map with aged paper took more than it had reserved. Every export, and the preview, now counts the sheet from what the paper asks for (its size, marks and recipe), and a rolled sheet from its own size and rolls: the rolled PNG of the memory test (2048 px) asks for 487 MB in place of 845.
- `paper::sheet_points` is that count; the mottle and the edge's tone have a most for all their cuts together, over twice what any of 13,000 measured sheets came to, so no paper looks different.
- Crates: `paper`, `derive`, `engine`, `ui-egui` (a test's map). With very little memory, an export that fitted by luck may now be refused, and says so.
