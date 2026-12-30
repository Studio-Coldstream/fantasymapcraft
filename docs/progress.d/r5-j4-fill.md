# Fill an area with symbols (D166 J4, R5.3/V5)

- `ui-egui`: added **Fill with symbols** (`scatter.fill`) to the Terrain tray (beside Symbols; omitted from Places
  because `CoreKind::WorldPlaces` does not accept `FillArea` and World fills avoid `world.places` by default). Kept the
  typed `scatter.fill` schema form reachable from All commands.
- `ui-egui`: extended the shared steps tool (`src/canvas/steps.rs`: `StepsKind::{Fill, accepts_lasso}`,
  `Steps::{fill_slots, fill_seq, is_fill, has_fill_slot, toggle_fill_slot, clear_fill_slots}`,
  `StepsView::accepts_lasso`, `canvas::Events::lasso`, `Editor::fill_slots`) with a
  freehand lasso drag on the canvas (`src/canvas/mod.rs`, reusing `select::LASSO_PT` sampling and `scatter`'s
  `MAX_LASSO_POINTS` cap, live closed-loop overlay, Escape cancellation) alongside click/Space polygon placement,
  Backspace removal, double-click/Enter completion and Escape cancellation.
- `ui-egui`: extended the Symbols sheet (`src/panels/library.rs`) with multi-selection when Fill with symbols is active
  (`Role::ListBox` multiselectable, tile `selected` state and vector checkmark badge so colour is never the only signal,
  roving arrow focus kept in the grid while toggling slots, `Shift+F6` hint to move to the canvas, `Draw on map` and
  `Clear mix` actions), kept an open History sheet beside the canvas as other steps tools do (with the spoken hint
  naming `Symbols…` on the context bar when that sheet is closed), announced Fill ending when
  switching to Symbols, and added context-bar slot summary / `Symbols…` toggle and Properties summary.
- `ui-egui`: submits fills through `scatter.fill` with the command's own density, spacing, land/avoidance and AD1
  defaults in one undo step, checking no-slot and < 3 points up front and running read-only `scatter.preview` before
  committing with the preview's `stamp` so too-small, locked or off-land areas are refused assertively without modifying
  the document (rule 14, 15, 16, 21).
- Updated `crates/ui-egui/README.md` (Public API, Invariant 25, Contracts, Status).
- Guarded by `ui-egui/it::fill::*`.
- Roadmap: advances R5.3 (symbols and scatter brushes, V5); R5.3 stays `[~]` until spray/range brushes and per-instance
  recolour (SC5).
