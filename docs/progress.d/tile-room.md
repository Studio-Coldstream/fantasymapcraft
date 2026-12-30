# A tile of the canvas is not left empty for want of room that another gave back

- With the graphics canvas nearly full, a tile split for a stroke still wet could take the slots other tiles on screen needed. They were then
  not asked for again when the slots came free, and stayed empty until something else changed the map or the view (#532, seen as a wait that
  never ended). A tile is split only where every other tile on screen keeps a slot, and one without room is asked for again once there is one.
- Tests: no tile on screen is without room while a stroke dries; a wrong pixel of the two tests that found one now and then (#532, #583) is
  said, with its place and both colours.

Crates: ui-egui. Roadmap: R8.
