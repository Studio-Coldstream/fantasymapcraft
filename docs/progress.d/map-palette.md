# Change one of the map's colours and everything drawn in it follows

`look.recolour` gives a map its own colour for one role of its look (the land, the sea, the ink, a
realm, a kind of land), `look.colours` lists them, and the editor has a Palette sheet in the Paper
tab with a swatch for each. The own colour is drawn by layers, symbols, names, swatches and
previews alike, is stored with the map and stays under another look (#787, decision D251, part 1).
The map format already held it; until now it was not drawn. Crates: derive, tools, ui-egui.
