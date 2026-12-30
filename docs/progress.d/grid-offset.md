# A travel grid can be moved, and started at the frame; its numbers are whole and begin at 0101

D333. `doc`, `format`: a World map's travel grid has an optional offset, `offset_mu`, to the right and down from the page's upper left corner, held
within one step of the grid so that a grid in one place is written one way. `derive`: the moved grid covers the page. The numbers of every grid,
moved or not, now begin at 0101 with the first cell whose number is whole on the page, or within a frame that ends the map, and none is cut at an
edge: on maps made with a development build, numbers under a frame may change, and those cut at an edge are gone. `tools`: `finish.travel_grid`
takes `offset`, `offset_distance` and `at_frame`. `ui-egui`: two fields and "Start at the frame" in the Travel grid sheet.
