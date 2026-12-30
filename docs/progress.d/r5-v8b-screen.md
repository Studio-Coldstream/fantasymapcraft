# The start screen: a kind, a start and a paper, then Start, and your maps beside them (R5 V8b)

- `ui-egui`: the start screen (mockup 01 without its picture) fills the window while no map is open, and New map
  (Ctrl N, the File menu, `map.new` in All commands) shows it over an open map, the bars and the sheet hidden and the
  editor's keys held back (only New map and Open), with "Back to *title*" and Escape. Its steps: the kind (World,
  City, Battle), the start (World: generated land with land share, roughness, landmasses, size spread, detail and the
  seed, or empty sea), and the paper (the development papers; no step for Battle). The choices resolve to one
  `StartRecipe` whose seeds are drawn when the screen opens; Start (Enter at launch) makes it through
  `Editor::start_map`, closing the open map only then. What nothing can do yet is left out (template, dressing the
  land, page size, units, look, other seeds); the picture's place says it is not drawn yet. Your maps lists the maps
  folder's `.fmap` files by name (at most 50, the rest through Open a map…), and a row opens its map as Open does.
  Every control takes egui's focus and is named by its label; a change that hides controls is said.
- The New map sheet is gone. Tests make maps on Empty sea (a World with paper and no land); the keyboard invariant
  starts on the defaults and counts its polygon beside the starting land; tests that relied on no paper, or on the
  canvas fitted to a taller area, were made relative to the start (listed in the PR).
- Roadmap: R5.1 (the start screen, U1) moves on; its live picture is V8c.
