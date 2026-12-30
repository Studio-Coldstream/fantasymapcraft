# The window's leftovers: more room for symbols, one place for each tool, and a shorter way through a large map (#995)

- `ui-egui`: the Symbols sheet's two scales are folded under one line, Sizes, that says how large things are beside a usual map ("Sizes: symbols
  ×1.5"); in a small window its tags are folded too, so two rows of symbols show at 900 x 700. The development pack's bare tree is no longer offered
  beside a look's own trees.
- `ui-egui`: Outline to land asks what to make, land or a lake, and then its shore or bank; land again has the shore it had.
- `ui-egui`: Symbols is last before Measure in every layer's tray, tools of a second row start under the first tool, and the zoom controls stay
  on the first row's line. An empty layer says so at every width, and the Paper layer names its sheet.
- `ui-egui`: in a narrow window the map stays where it is from layer to layer: every layer has as many rows for tools as the one that needs the
  most. The Paper sheet closes with its layer, and a value typed in it, or for the reference picture, is kept.
- `ui-egui`: by keyboard and screen reader a fill is one item with its count, opened with Enter to its symbols; objects called alike are told
  apart by number and place over the whole map ("Broadleaf, 3 of 24, north-west"), and those out of view are listed too. A map of 100,000
  symbols is read once: an edit reads what it changed, a pan or a zoom only the places kept.
- `derive`, `text`, `ui-egui`: what is said of names and areas that are not drawn as asked is in a map maker's words. In the window it says first
  what is wrong, without the numbers objects go by, and "Show it" leads to the name; the command line and MCP keep the measures.

No roadmap item moves.
