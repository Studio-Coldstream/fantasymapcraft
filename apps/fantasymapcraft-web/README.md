# fantasymapcraft-web

Agent card. `cargo xtask cards` checks its headings, its dependency line and that the tests and paths it names exist, not that what it says is true; a PR that changes an invariant or contract updates this card.

## Purpose

The editor (`ui-egui`) in a page of a browser: the same app as the desktop one, with the browser's file picker and downloads in the place
of file dialogs. Built for `wasm32-unknown-unknown`; as a program of a computer's own it only says what it is.

## Layer and dependencies

App. Depends on: base, engine, platform, ui-egui. Used by: none.

## Public API

None: `packaging/web/package.sh` makes the files a web server gives out. `packaging/web/index.html` holds the canvas and the few lines of
JavaScript that load the app, the only ones written by hand (rule 11): a page starts WebAssembly by no other way.

## Invariants

- A map made in a page is the map the same strokes make on a desktop: `ui-egui/it::export::a_map_made_without_threads_is_the_one_made_with_them` (the way of working, on this computer; not a browser's arithmetic).
- A file the browser refuses is not said to be saved, and the map before it stays: `platform/it::tab::a_file_the_browser_does_not_take_leaves_the_one_before`.
- One it takes is said to be downloaded, not saved, and "Save" before a map is closed asks whether the file is there first (`Dialogs::written_is_kept`): `ui-egui/it::saving::a_map_is_not_let_go_on_a_save_the_host_cannot_vouch_for`.
- A map comes back after its page was closed, whenever that was: `engine/it::durability::pages::kill_test_a_page_closed_at_any_moment_leaves_the_map_as_it_was` (the changes a page hands over, on this computer; not a browser's storage).
- The editor's chords do not also do what they mean to the browser (Ctrl D, F1), and are the browser's system's (Cmd on a Mac): `ui-egui/lib::keys::tests::a_page_keeps_the_editors_chords_from_its_browser_and_leaves_it_the_rest`, `ui-egui/lib::keys::tests::keys_follow_the_system_of_the_page`; `options` in `src/page.rs` does as they say, tried by hand.
- The page holds the open map's file and one chosen, no more: `platform/it::tab::maps_that_are_gone_from_the_editor_are_let_go`.

## Contracts

- `platform::kept::site` holds the recovery folders; without them (a second page, a browser that gives no storage) the editor runs with `Host::app` `None` and says that the map is kept in the page only.
- `platform::tab::TabFiles` holds the page's files; `src/files.rs` gives it what the person chose and gives the browser what was made.
- `Dialogs` answers `Choice::Later` to a question a page cannot wait for; the file then comes by `Editor::open_path` or `Editor::place_picture`.
- The work `ui-egui` does beside its frames elsewhere takes turns with them here (`crates/ui-egui/src/threads.rs`).

## Status

Packaging fingerprints WASM, generated glue and the icon (`packaging/web/assets.sh`); `packaging/tests.sh` checks old and new references against retained assets. HTML revalidation and retention are deployment obligations in `packaging/README.md`; a cached upgrade in real browsers is still to be tried.

Tried by hand in headless Chromium, with WebGPU and with WebGL 2: the three kinds of map made, a world dressed, painted, saved, opened
again and exported as PNG; a setting kept over a reload; the question before a page with unsaved edits is left; a map recovered after a
reload and after the browser was killed a second after a stroke; a second page; a full storage. No automatic test runs it in a browser; `cargo xtask wasm` compiles and lints it. In Firefox (162, WebGL 2): the three kinds of map made, a world painted and recovered after a reload and a kill, a street lined with houses, a map saved, a PNG and a PDF exported (it opens the PDF in a tab before ours). Safari was not tried.

What differs from the desktop app:

- **Edits are kept by the browser, as long as it wants**: a map that was open when its page closed is offered at the next start. The
  browser has an edit a moment after it shows, when the page is next idle; what was made in that moment can be lost. It may throw the
  site's storage away when its disk is short, when the person clears the site's data, or at the end of a private window. When it is full
  the work goes on and the page says that edits are no longer kept.
- **One page at a time keeps edits**: a second one says that its map is kept in the page only.
- **No list of maps**: those saved are downloads.
- **Saving is a download**: each save makes a new file where the browser puts them, and the app cannot tell whether it was kept. The browser asks before the page is left only until the map was downloaded.
- **One thing at a time**: while a long piece of work runs, such as a large export, the page does not answer, and it cannot be cancelled. The coast's ripples follow when the pen lifts, not under it.
- **No screen reader**: eframe gives a page no accessibility tree. It works by keyboard, except for the shortcuts the browser keeps for itself (Ctrl N, Ctrl W).
- No programs connect to it (`mcp`).
- A release build cannot save while the map format is a draft, as everywhere (`format::bundle::SAVES`).

## Read first, by task

- `src/page.rs`, then the `ui-egui` card; files: `src/files.rs` and `platform::tab`; the package: `packaging/README.md`.

## Checks

`cargo xtask wasm`, `cargo clippy -p fantasymapcraft-web --all-targets -- -D warnings`, and by hand in a browser.
