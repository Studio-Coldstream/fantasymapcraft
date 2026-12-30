# A browser no longer keeps something of every map that was closed

- What a closed map leaves for a retried request (a small file) was kept in the browser's storage for good, and read at each start. The page
  clears it when it starts, as the desktop app does since #961.

Crates: `platform`, `ui-egui`. Roadmap: R8.
