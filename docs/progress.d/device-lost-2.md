# A graphics device that does not come back ends the program with a word

- When the driver never answers after the graphics device was lost, the program no longer stays without a window: after 45 seconds it ends, and a
  dialog says why and that the map is kept (#323). The next start says it too.
- Two losses close together are two recoveries, each with its whole time.
- Of all panics only the drawing library's own, on a lost device, is gone on from. Anything that goes wrong in the editor itself ends the program as
  before, so that nothing is written from a half-changed map.
- A wet stroke is no longer cleared on a device that is gone.

Crates: `gpu`, `ui-egui`, `fantasymapcraft`, `feelrig`. No roadmap item moves.
