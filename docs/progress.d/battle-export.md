# Battle maps export at pixels a cell

`engine`, `tools`: `export.png`, `export.svg` and `export.pdf` take `px_per_cell` on a Battle map, so the picture's cells line up with a virtual tabletop's grid (70, 100 or 140 pixels a cell are common; 8 to 1024 are taken). The picture is always whole cells, and every cell corner falls exactly between pixels. A map or crop that is not whole cells is widened outward to whole cells rather than cut. The result says so and gives the cells across and down. The Universal VTT file and drawing the grid come later.

R7: Battle mode, B7 (export at pixels a cell). No roadmap item changes state.
