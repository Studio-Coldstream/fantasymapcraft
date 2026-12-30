# Selecting on the canvas: Select by default, click, Shift-click, a box, hover, the tag and pruning (R5 V2c)

- Select (`V`, the tray) is the editor's default tool and Pan sits beside it (D157): a click selects the topmost
  unlocked object (Space at the keyboard cursor too), Shift adds or removes, a click on empty map or Escape clears, a
  click in another core layer enters it (D21), and the tabs holding selected objects carry a dot. A drag from empty
  map or the ground (land, sea) draws a box that selects what lies wholly inside it; brushes and the polygon tool
  still draw on a press, Escape puts a brush away, and right-click stays the brush picker in every tool (D19).
- The hit index is built on a worker (`jobs::Worker`) from a snapshot of the map, keyed by the view, the look and
  packs' digest (once per view) and an area, the newest key only, superseded builds cancelled; while it is pending,
  pointer selection pauses and the status line says so, and Escape stops it. A box's containment runs on a worker
  too. The index is counted with the caches, and dropped (said) when the memory left cannot hold it.
- The selection is pruned on every view change (undo, redo, an agent's command, a lock or a hidden layer), never on a
  pan, and says which objects left and why. Hover names the object in the status line, never announced.
- `canvas::overlay` draws `tools::interact::overlay` over both canvas paths: outlines decimated, clipped and capped,
  shapes, handles of every kind and state (24-point hit targets at any zoom), tags, and ghosts drawn by `render`.
- Crates: `ui-egui` (card updated; earlier Status prose moved into `src/lib.rs`'s docs), `tools`
  (`HitIndex::outlines_of`). Roadmap: R5.1's selection (V2c of V2a–V2g).
