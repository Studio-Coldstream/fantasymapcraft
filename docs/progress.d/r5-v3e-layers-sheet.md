# The All layers sheet: the map's layer tree, with rename, eye, lock, reorder and "Switch layer when I select something" (R5 V3e)

- "All layers" on the tab strip opens the sheet (03b §13, mockup 13): core layers top first with their object counts,
  eye and lock; inside each its user layers and groups (a group holding only its own same-named layer is one row);
  inside a user layer its objects, the first 200 and then how many more. A click on an object's row selects it, a
  click on a core row enters that layer.
- Rename in place (F2, Enter keeps, Escape cancels), the eye and the lock, Ctrl Shift ↑ ↓ or a drag to reorder among
  siblings, "+ Layer in …" and Delete (what `layer.remove` refuses said in words first): each one registered command
  (`layer.rename`, `layer.set_visible`, `layer.set_locked`, `object.set_locked`, `layer.reorder`, `layer.add`,
  `layer.remove`), one undo step, said in the status line's live region.
- Keyboard (rule 21): the tree is one Tab stop, its current row, with egui's focus moved by Up, Down, Home, End,
  Right and Left; the row's eye and lock are the next Tab stops. F2 and Delete are the row's while it has the
  keyboard; Ctrl Shift ↑ ↓ are new keymap entries (`layers.move_up`, `layers.move_down`) sent only then. Each row is
  an AccessKit `TreeItem` named by its label, what it is, its count and its states, with expanded, selected and level.
- One count of objects for the sheet and the tab strip, a fill's tombstones (deleted trees) left out, counted once per
  view. Delete on an object's row deletes that object alone and keeps the map's selection; a hidden or locked
  object's row is not selected, and that is said. Each row says its place among its siblings (n of N).
- "Switch layer when I select something" (D21), on and kept until the editor closes: off, selecting an object on
  another layer, on the map or by its row, leaves the tab where it is.
- Not here: thumbnails (V3g), the layer section with opacity and the adapt chip and Group (V3f), the dimming toggle
  (V3h).
- Crates: `ui-egui` (card updated). Roadmap: R5.1's All layers sheet (V3e of V3a–V3h).
