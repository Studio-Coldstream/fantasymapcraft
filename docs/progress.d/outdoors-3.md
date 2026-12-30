# On Battle maps water runs on, over a path and through a cliff

What a second tester of Battle maps outdoors stumbled on (D338). `tools`, `derive`: water of the Water layer is seen over ground and through rock, whichever was
painted first, and takes nothing from them: erased, the path and the cliff are whole. `doc`, `format`: rock says so (`water_through`), the first feature a file
lists in `uses`, so an earlier program asks to be updated instead of drawing the rock over the water; a map without it looks as it did. `ui-egui`: strokes that
water runs through say so; the Ground brush begins with earth on grass; Area on Ground has bog and stone; Reeds are called that; the Scatter brush and Fill put
symbols where a click does and say where; Search finds Pool, Area, Table and a bridge of planks, and takes every tool on the tab it belongs to, on all maps; one cell is "1 cell".
The workspace is version 0.1.1, the first that opens a map with such a cliff, and what such a file asks for.
