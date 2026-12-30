# A placed spray's symbols stay drawn until the tiles show them (#784)

- `ui-egui`: after pen-up, the spray brushes (Mountains, Hills, Forests, Scatter) draw what they placed as ghosts until every tile on screen shows it.
  - Before, the ghosts were cleared at pen-up, and the symbols vanished for about a second until their tiles were drawn: a click of the trees brush "blinked" (UT6, D243).
  - The ghosts go at once when the edit is withdrawn, fails or is undone, and after three seconds at most, as the Biome brush's lifted stroke does.
