# The Library sheet's review leftovers: the lock message and the ghost agree, search text follows the language, a partial `symbol.used` (#475)

- `ui-egui`: the status line's "layer is locked" reads the newest view, as the placement ghost and a click's
  `symbol.place` do, so while a lock or an unlock is pending they no longer disagree for a frame.
- `ui-egui`: the Symbols sheet's search text (tags as shown) is made again when the editor's language changes, so
  the search matches the words on screen; the thumbnails are kept. No language can be chosen yet.
- `tools`: `symbol.used` on a map too large to read whole within its work answers with what it read instead of
  failing whole: `truncated`, `capped` (the 1024-slot cap), and `read` of `objects` (always given); its unresolved
  count is then "at least". The Library says "In this map" and the use counts cover only part of the map, naming
  the slot cap too when both apply, and a tile's count is "at least".
- `ui-egui`: tests for the tag chips by keyboard (real focus, pressed state, the count said), "Clear search and
  filters", and the ghost after an undo.
- Not changed: the placement seed can repeat a variant sequence at an equal object count (place, undo, place); the
  issue keeps the note.
- Roadmap: R5 V5a follow-up; no item changes state.
