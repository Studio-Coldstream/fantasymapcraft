# Symbols on the canvas (D166 J3, R5 V5 lean)

- `ui-egui`: added the **Symbols** sheet (`src/panels/library.rs`, `Sheet::Symbols`) listing loaded symbol slots
  grouped into Terrain, Trees, Settlements, Landmarks and Ornaments, with a search box filtering by slot name and
  small thumbnails rendered once off the UI thread on a `jobs::Worker` and cached per `(mode, packs, look)`.
- `ui-egui`: choosing a symbol arms the canvas (`Editor::arm_symbol`); each click or `Space` at the keyboard cursor
  sends `symbol.place` by slot (AGENTS.md rule 14), targeting the active layer when it accepts placed symbols else
  the slot's natural layer (`terrain`/`tree` → Terrain, `settlement`/`landmark` → Places, `ornament` → Finish), one
  undo step each; `Escape` disarms and announces the change in the status line's live region.
- `ui-egui`: updated `panels::area_of` so Water, Terrain, Places and Finish offer Symbols in their trays, removing
  the "No tools on this layer yet." placeholder on those tabs, and wired roving-focus arrow-key navigation with
  `request_focus` and AccessKit roles/names/selected states (rule 21).
- Guarded by `ui-egui/it::symbols::*` and `ui-egui/lib::panels::library::tests::*`.
- `ui-egui`: Escape on a focused tile disarms and keeps focus; switching layer tabs disarms; placing into a hidden layer
  says so; the typed `symbol.place` form stays in Commands; tiles have themed text and a 3:1 border; an empty sheet
  focuses and announces its message.
- Roadmap: advances R5.3 (library and symbol brushes in the editor, V5); R5.3 stays partial.
- J3 follow-ups: accessible tile positions count within each group (regression test); thumbnail tests guard first-pack
  precedence; the empty sheet records sheet focus; the card restores clock, test-hook, Start, Save and GPU contracts.
