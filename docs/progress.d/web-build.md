# The editor runs in a browser

`apps/fantasymapcraft-web` is the desktop app's editor in a page, and `packaging/web/package.sh` makes the folder a web server gives out
(R8 W1, first part). All three kinds of map can be made, painted, dressed, saved, opened and exported there; files are chosen and
downloaded through the browser, and no map leaves it.

- A page has one thread, so what the editor does beside its frames elsewhere takes turns with them there (`crates/ui-egui/src/threads.rs`).
  The same strokes make the same map and the same picture either way.
- `platform::tab` holds the page's files; the settings are kept in the site's storage.
- Still missing there: recovery after the page is closed, a screen reader's view of it, cancelling a long export. The app's card has the list.

Crates: engine, platform, tools, ui-egui, the new app, xtask. Roadmap: R8 stays `[~]`.
