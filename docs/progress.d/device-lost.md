# The window survives the loss of its graphics device

- When a graphics driver is reset or updated, or the computer sleeps, the window closes and opens again by itself with the same map, view, tool and
  history. A stroke under the pen is kept as far as it was drawn, and what was typed in a field is still there. One line says what happened (#323).
- After three losses in ten minutes, or where the graphics card gives no window, the map is drawn without it. When no window can be opened at all, the
  map is closed with its file untouched, and its edits are offered at the next start.
- Before, the program ended without a word, and the map had to be recovered at the next start.
- In a window larger than the graphics device can draw, the map no longer lies beside its frame and the pointer.
- For developers: `FMC_LOSE_DEVICE=15` loses the device on purpose in a development build (the app's card).

Crates: `gpu`, `ui-egui`, `fantasymapcraft`. No roadmap item moves.
