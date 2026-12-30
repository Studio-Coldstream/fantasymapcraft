# ui-egui: dropped held input is said once and in order (#616)

- Crates: `ui-egui`. Escape cancelling a press held for the selection index now removes its
  queued waiting notice with the press, so "Getting the selection ready…" is never said after
  "Drag cancelled.". Grabbing a transform handle now drops keys held, or held for the index,
  once and aloud (the selection-or-view-changed reason), with repeats ignored until the keys
  are let go; the handle drag itself goes on. No roadmap item changed.
