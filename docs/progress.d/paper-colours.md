# The aged paper's colours are nearer its recipe

- `paper`: the mottle's and the edge tone's nested levels are made as bands that do not overlap, each in the opacity of the levels it lay under (recipes 7 to 9, D247). Blended level by level in 8 bits, some forty roundings had added a faint green and blue-grey cast that the paper's inks do not have; most of it is gone.
- Maps with paper of recipe 7 or later look a little warmer. No parameter or seed changes, and no mark lies elsewhere, and drawing takes as long as before; making the sheet, once for each paper, takes about a sixth longer.
- Each contour now bounds two bands, so the most points a sheet may hold is counted higher: what making a rolled sheet is admitted for (`derive::rolled::ROLLED_PAPER_BYTES`) rises by about 40 MB.
- `derive`: lists made for picking (`LeaveOut::PICKING`) leave out the paper's marks and grain, which no click can hit. The editor's hit index no longer holds an aged sheet's contours, so more of a tight memory allowance goes to the canvas.
- Roadmap: no item moves.
