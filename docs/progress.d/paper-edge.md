# paper: recipe 8 darkens the sheet towards its edges: a vignette, grime along the torn edge and a rim (D239 AP4c)

- `paper`: recipe 8 (`TONE_FROM`) adds the edge's tone, from the sheet's age (`tone`):
  - a vignette darker towards the corners, with a paler middle;
  - grime that follows the torn edge, from a distance field to the outline (pushed about by noise and roughened);
  - a darkened rim of five nested bands just inside the edge (`edge::rim_bands`, along the edge walk's rays).
  The mottle's grid and contours move to `poster`, which both share (a move, in its own commit).
- `derive`: a toned sheet's bound is charged before it is made.
- Roadmap: D239 AP4 (aged paper's surface) moves on; fibres remain. The built-in papers stay on recipe 6.
