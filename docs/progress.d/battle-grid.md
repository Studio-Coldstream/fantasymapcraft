# The Battle grid is drawn, and the Export sheet takes pixels a cell

- `derive`: the Grid layer of a Battle map sized in cells now draws a hairline on every multiple of the cell from the origin. The lines use the palette's grid colour at the map's own grid opacity, and a list holds only the lines near its area. An older Battle map draws no grid and says why (R7 B0).
- `render`: a new `PathStyle::Hairline`, each ring drawn as one straight line one pixel wide at any scale. In a raster it is crisp on pixel edges and the same in every tile; in SVG it is an open non-scaling 1 px stroke, and in PDF an open 0.75 pt stroke.
- `derive`: a grid whose cells are too small to see draws at most 4,096 lines each way, one line in so many, and says so; building the lines checks for a cancel.
- `ui-egui`: on a Battle map the Export sheet offers Pixels per cell (70, 100, 140 or typed) for PNG, SVG and PDF, by keyboard, and announces the widened area (R7 B7).
- `tools`, `engine`: the export at pixels a cell is tested on a stored grid, below the origin and in every file format (the review of #884).
- `apps/fantasymapcraft-cli`: the table-set sheet example draws the map's own grid, not lines of its own.
