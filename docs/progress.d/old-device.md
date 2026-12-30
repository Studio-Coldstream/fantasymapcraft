# A lost graphics device is let go before the next one is asked for

- `fantasymapcraft`, `ui-egui`: when the window is opened again after its graphics device was lost, the editor, its canvas and what egui keeps of ours no longer hold the
  old device while the new one is made (found by Codex). Two devices at work at once had ended a test program on Windows (#53); nobody has seen it end the program. That the old one is gone by then was seen
  in the real window too, on a virtual screen with a software device: after a loss, after one while a frame was drawn, and where OpenGL draws from then on.

Crates: `fantasymapcraft`, `ui-egui`. No roadmap item moves.
