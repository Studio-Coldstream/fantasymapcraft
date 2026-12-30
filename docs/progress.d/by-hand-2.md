# Making a map by hand takes fewer presses

- Undo in a field takes back only what was typed there, and is the map's while nothing is; Properties no longer opens in Name (F2 goes there).
- Mountains filled, sprayed or placed by command stand in overlapping rows by themselves; the density spreads a range out. Fills have a density
  by hand too. Fills and strokes on maps stay as they are.
- One drag of a mountain or forest brush places all it went along, however fast; before, its end could be left out.
- "Only the active layer" holds for clicks and drags, and lets go of what is selected in other layers; a drag with Shift draws a box from an object too, and adds.
- "Select all rivers", "Select all mountains" and so on (`A`, the Edit menu, Properties); a mixed choice has sizes, colours, widths, banks and bridges for those that have them.
  `route.restyle` changes several rivers and roads in one undo step.
- A size before placing for each brush, the fill, the symbol in hand and each text style; a new name begins in step with the map's symbols.
- A river let go just short of another river or a lake flows into it, as a road's end joins a road (`snap` on a river's ends, and of `river.brush`).
  An end inside a river joins it without `snap`, in `river.brush` too, whose `from_water` takes a river for water. Of two ends in water the mouth is the
  one at the sea, then the one in a river, then the first; before, it was the first. Rivers on maps stay as they are.
- A river that ends in a narrower one narrows into it with a round end, where a square end stood past the other's far bank; its own width is kept.
- A river shows its points only to edit them; new rivers in Parchment have banks that are seen; new fills and sprays keep whole symbols off rivers and
  lakes as off roads (`water` of the scatter commands, and of a fill in the map file, left out by older ones).
- Messages in the window name things; the title bar shows the file's name; a title box made smaller at the page's edge stays on it; Enter waits for a
  lake still being made, and the next shape is a new one.
- A road over a river with a rough bank is bridged wherever the river is wide enough; now and then it had a ford.

Crates: `doc`, `format` (its text and schema), `lines`, `tools`, `ui-egui`. No roadmap item moves.
