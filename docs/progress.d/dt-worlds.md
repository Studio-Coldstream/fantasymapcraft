# The same commands make the same world on every computer, checked

`cargo xtask determinism` now also replays the 149 commands that make the reference World map (land generated and drawn
from an outline, biomes, rivers, mountains and forests, roads, realms, names) and compares the map after every command
and the drawing at the end: on one worker, on several and with nothing worked out ahead, and between Linux, Windows and
macOS by `determinism compare`. This is R5's E7.1 and its part of E2.2, E3.2 and E5.4.

Crates: `testkit`, and `fantasymapcraft-cli`'s tests, which share the session.
