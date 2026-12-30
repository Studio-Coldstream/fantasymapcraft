# An old paper with a straight edge, ragged lakes, and ground colour with an irregular edge

Three things that gave a map made through MCP alone away beside one drawn by hand.

- `paper`: recipe 10. Age darkens the sheet and tears no edge of its own: with `edge_jaggedness`, `edge_wear` and `burn` at 0 the sheet is
  the whole page, corners included, at any age. An edge that is torn wears further with age as before. A sheet of an older recipe is drawn as it was.
- `engine`: the built-in papers (development pack 4) are on recipe 10, drawn as on recipe 9.
- `tools`: `land.outline` with `lake` takes `rockiness`, which makes the bank ragged and rounds and moves the outline's corners (0 when left out: the same lakes as before).
  `biome.paint` takes `roughness` and `seed`, for an edge that wanders in and out, painting or erasing. It is part of the area stored: the map
  format is as it was. `paper.adjust` says which setting tears the edge, and on a paper of an older recipe how to get a straight one.
- `worldgen`: `rough_edge`, the irregular edge, by noise fixed on the map, so strokes agree where they meet; `ragged_lake`, a lake's bank
  with bays and points of many sizes.
- `ui-egui`: the Lake tool, and Outline to land making a lake, have a Bank (Smooth, Uneven, Ragged), and a lake's wander starts as its size asks; the shape's sides are thin dashes off
  the bank once the map shows it. The Biome brush has a Roughness, as the Land brush has, seen while the pen is down (made beside the frames, so a long stroke is not held up); its bar is divided in groups, and cut only where it has not the room.

No roadmap item moves.
