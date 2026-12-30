# What the canvas gives out is given once

- `ui-egui`: a list of tiles that needs more memory than was set aside for it takes only what the last frame left, not what the hit index or another was
  given since its batch began. Closes #1053.
- `ui-egui`: a batch of tiles that was let go is counted, with the drawings its threads still have in hand, until it has ended; the canvas drops no tile for
  it. Closes #536.
