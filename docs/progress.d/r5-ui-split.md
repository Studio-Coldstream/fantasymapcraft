# `ui-egui`: the editor's flat files split into folders, code moved unchanged (R5 V1)

- `ui-egui` (move-only, no behaviour change): `app.rs` into `app/` (`mod.rs`, `files.rs`, `export.rs`), `panels.rs`
  into `panels/` (the window's frame in `mod.rs`, one file per sheet, the start screen and the prompts), `canvas.rs`
  into `canvas/` (`mod.rs`, `tiles.rs`, `navigator.rs`). Public paths, strings, AccessKit names and tests are
  unchanged; the card's "Read first" names the new files.
- Roadmap: R5's two `ui-egui` lanes (canvas, panels) can start; no roadmap item flips.
