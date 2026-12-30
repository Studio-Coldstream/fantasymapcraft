# Selection shapes on the canvas: Box, Polygon and Lasso, Alt for the active layer, the left-out card, Ctrl A (R5 V2d)

- Select's context bar holds the shape switch, Box · Polygon · Lasso (Q2), kept between uses and a new map, moved by
  the arrows with the focus, and "Only the active layer (Alt)"; F6 reaches the bar when it holds them. A box and a
  lasso are dragged from empty map or the ground; a polygon is placed by clicks, Space or Enter at the keyboard cursor
  and closed by a click on its first point, a double-click or Ctrl Enter; Backspace takes a point back and Escape
  cancels. Alt, or the tick, keeps a shape to the active layer.
- Every shape runs through `HitIndex::within` on the box's worker path, as `object.within` runs it for the same ring
  and layers, kept to the area the index searched.
- What a shape leaves out (locked, or not checked whole) is outlined, named with what locks each on a small card over
  the canvas (Q5; Tab reaches its Close) and announced; the next gesture puts the card away. Ctrl A selects every
  unlocked, shown object of the active layer and leaves the locked ones out the same way.
- Crates: `ui-egui` (card updated). Roadmap: R5.1's selection (V2d of V2a–V2g).
