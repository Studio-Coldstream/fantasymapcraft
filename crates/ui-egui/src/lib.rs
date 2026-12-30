//! FantasyMapCraft `ui-egui` (layer 8): the editor in egui (architecture §10.1 P0c, 03-editor), at
//! skeleton fidelity.
//!
//! - [`app`]: the [`Editor`], its [`Host`] (the user's files, the recovery folders, the clock and
//!   the [`Dialogs`]) and everything it does, each change to the map through a registered command
//!   (AGENTS.md rule 14): new, open, save, recover and close with the same durability as the CLI;
//!   edits admitted as transactions that History shows pending until they commit; undo and redo;
//!   the paper picker (`paper.set`); `land.fill_polygon` by placing points on the canvas;
//!   exports as jobs with progress and cancel;
//! - [`panels`]: the anatomy of 03-editor §4: title bar and menus, context bar, canvas, one right
//!   sheet at a time (History, New map, Paper, Export, a command's argument sheet, all commands),
//!   the status line, the layer tabs (a tab list) and the tool tray (the registry's commands of
//!   the active layer, the ones not finished marked so);
//! - [`canvas`]: tiles from `render` on the GPU canvas ([`canvas::gpu`]: `gpu`'s atlas and
//!   compositor on the host's device, shown by a paint callback, [`canvas::present`]) or, without
//!   one, as egui textures (§5.2's fallback, said in the status line), pan and zoom, a keyboard
//!   cursor, the polygon being placed, the brush picker (D19, [`canvas::picker`]) and the navigator;
//! - [`jobs`]: exports off the frame;
//! - [`schema_form`]: argument sheets generated from command schemas;
//! - [`i18n`], [`keys`], [`theme`]: English-keyed text through `craft-i18n`, shortcuts through
//!   `craft-keymap`, theme tokens;
//! - [`icons`]: the editor's icons (Lucide's and our map icons) through craft-ui's `SvgIconSet`,
//!   rasterised by egui_extras' SVG loader, tinted from the theme;
//! - [`canvas::brush`]: the Land and Sea brushes (R5 V4a), through the engine's stroke session,
//!   drawn wet on the GPU canvas ([`canvas::wet`], R5 V4c).
//!
//! - [`canvas::select`], [`canvas::overlay`]: selecting on the canvas (R5 V2c, D157; Box, Polygon,
//!   Lasso, Alt, the left-out card and Ctrl A, V2d) and the overlay API over both paths.
//! - `panels::properties` and [`app`]'s actions: the Properties sheet and the selection's rename,
//!   lock, duplicate, delete, copy and paste (R5 V2f).
//! - `canvas::nodes`: the map's objects as keyboard-reachable AccessKit nodes (R5 V2e).
//! - `panels::layers`: the Layers panel, the map's layer tree (R5 V3e).
//!
//! Not here yet: land edge v2 drawn wet (#328), the All
//! layers sheet's layer section and Group (V3f), object actions on nodes beyond Focus and Click (architecture §7.7),
//! `--connect` for automation in the open window (so no agent steps reach this History yet, though
//! it labels them), and translations.
//!
//! **Status before R5 V2e** (moved here from the crate's card, which has room for one line a change):
//!
//! The depth warning's action (P1b-T4) sits first in the status line while the last commit offered it.
//! The icon catalogue (R5 IC1): Lucide 1.84.0's 15 glyphs V2 needs, unchanged in `crates/ui-egui/assets/icons/lucide/`
//! (provenance in `third_party/vendored.toml`), and our 26 map icons in `crates/ui-egui/assets/icons/map/`; the tray's brushes show `land` and `sea`.
//! The Land and Sea brushes (R5 V4a, CPU path): in the Land tray with IC1's `land` and `sea` icons, `B` takes the Land
//! brush, `[` `]` the size in map units (D213: fixed from the opening Fit view, independent of zoom;
//! the Hand's pixel lengths scale in proportion to the brush, fixed at pen-down), the footprint and readout on the canvas; a gesture is stamped on `Host::monotonic` (input stage A, synthetic times), fed
//! to `StrokeSession` through the Hand and sealed at pen-up; `Editor::settle` runs `Session::work` on the frame (one
//! worker, not while the pen is down) and commits what is ready (`commit_ready`), so a stroke appears when its tiles are drawn again. Plain-letter shortcuts are held back only while a text field has focus.
//! The GPU canvas at rest (R5 V4b): with the host's device, tiles at the screen's pixels (the zoom snapped to whole
//! quanta per pixel, the centre to the pixel grid) in `gpu`'s atlas (at most 256 slots, as many as the surface
//! allowance holds beside the target and mask), composited as one static run and shown by the paint callback (while a
//! zoom's tiles are drawn, the last complete picture warped to the view); a view past the texture side, too little memory or a device failure takes the CPU path, and the status line and the
//! canvas's name say how it draws (the device, "a software renderer" for llvmpipe or WARP, C10) or why on the CPU.
//! Wet strokes on the GPU (R5 V4c): a Land or Sea stroke's capsules drawn wet from pen-down, the user layer strokes
//! paint into a target run (tiles its capsules cross split there: below, the layer, above, and the sheet's coverage as
//! its mask), handed off per tile as the views holding its result are drawn, whole again once dry; clipped once by the
//! sheet; at the layer's opacity from the map (C9); past what the ledger or the atlas's slots allow, the frame simplified
//! and said. The desktop app presents with `Fifo` on native Wayland, else `AutoNoVsync` with a 240 Hz frame cap (60 for other work) (C6).
//! The brush picker (R5 V4d, D19, mockup 06 without Save current, recents or the Library link, which are V5's): opened by a right-click at the pointer or by Shift F10 or the context-menu key at the keyboard cursor, the active layer's brushes as buttons with their icons and a typed size in map units; so the canvas pans by a middle or Space drag, no longer a right-drag.
//! Selecting on the canvas (R5 V2c, D157, mockup 12): Select (`V`, the tray) is the default tool and Pan sits beside it; a
//! click selects the topmost unlocked object, Shift adds or removes, Escape clears, a drag from empty map or the ground
//! draws a box (on a worker); the hit index is built on a `jobs::Worker`, keyed by view, digest and area, the newest only;
//! pruned on every view change and said; hover in the status line; tag and tab dots; the overlay API drawn for V5, V6, V8. V2d: Box · Polygon · Lasso on Select's context bar (kept between uses, F6 reaches it), Alt or "Only the active layer", polygon by keyboard (Enter, Ctrl Enter), the left-out card, Ctrl A.
//! Properties and the selection's actions (R5 V2f, U3, mockups 04 and 12): the sheet ("Properties ›" on the context bar, F2) shows the tool's settings (Select's shape and tick, V2d), one object's name, kind, layer and a symbol's typed position, or several with "Mixed", the edit commands of their kind with the ids filled in, and Duplicate, Copy, Paste, Lock, Delete; F2, Ctrl C, Ctrl V, Ctrl D and Delete; each one registered command. A paste or Ctrl D selects its copies (`Select::replace`); in another map, or its own opened again, a paste places what was copied (`object.paste`).

//! Labels (D166 J7b, V7 lean): the canvas draws and hits labels in the session's faces (`Host::fonts`); the Names layer's Label tool opens a text field where it is clicked (or at the keyboard cursor with Space), Enter adds the label (`label.add`), Escape adds nothing; a selected label is moved by a drag (`label.move`) and retyped in Properties (`label.edit`).

//! Automation (R5 AU3b, `app/agents.rs`): programs the user lets in (File ▸ Let automation connect) work on the open map through `Automation`, the host's connection.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

pub mod app;
pub mod canvas;
pub mod i18n;
pub mod icons;
pub mod jobs;
pub mod keys;
pub mod lost;
pub mod panels;
pub mod schema_form;
pub mod theme;
pub mod threads;
mod typing;

/// The platform's label faces, parsed once per process: what the desktop app gives [`Host::fonts`].
pub use fantasymapcraft_tools::host_fonts;

pub use app::{
    After, Automation, Browser, ByHand, ChangedChoice, Choice, ClipboardWatch, CloseChoice, Dialogs, Downloads, Editor, ExportFormat, FetchState, HelpPage,
    Host, Kept, Listing, LookFailed, LookState, MAPS_ARE_DRAFTS, MapsFolder, NewVersion, NewerFile, NoListing, NotFetched, NotInstalled, Offer, OlderChoice,
    OlderFile, Out, PendingEntry, PictureFacts, Place, Prompt, RecoverEntry, RecoveryFolders, Replacing, Sheet, StartGenerated, StartLand, StartLook,
    StartPaper, StartRecipe, SystemTheme, UpdateState, UpdateWay, Updates, Wanted,
};
#[doc(hidden)]
pub use app::{FramePart, FrameTimes};
pub use panels::MENDS;
