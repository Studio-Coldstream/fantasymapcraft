# The paper's marks layer is placed and hidden by command and from the Paper sheet

D240 (D239 AP5c). `tools`: `paper.place_marks` puts the paper's marks (stains, spots, burn, folds and grain) just above
the paper or over the whole map, and shows or hides them, as one undo step; the default place is stored as none, so a
map that never placed them hashes the same. It refuses a map with no paper. `ui-egui`: the Paper sheet's Marks row, a
"Show the paper's marks" checkbox and "Under the map" and "Over the map" choices, each said. `docs/tools.md`
regenerated.
