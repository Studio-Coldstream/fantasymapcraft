# A map comes back after its browser page was closed

- The editor in a browser keeps every edit in the browser's storage for the site, as the desktop app does in its recovery folders, and offers
  a map that was open when the page was closed, loaded again or killed (`platform::kept`). One page at a time keeps edits; another says that
  its map is kept in the page only. When the storage is full the work goes on and the page says that edits are no longer kept.
- A map file opened while edits of an earlier session wait for that map now offers them, in every app; it was refused with "the recovery
  folder already holds a map".

Crates: platform, ui-egui, the browser app. Roadmap: none.
