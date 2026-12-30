# The torn edge of rolled paper is drawn finely

- `render`: the rolled view shows the flat picture's own torn edge where the sheet lies flat, and on a roll draws the cells the edge cuts, cut by the picture, in place of steps 1/400 of the page each (#801). `Surface` holds those cells (`rim`), `Rolled` the rolls' zones.
- `engine`, `ui-egui`: PNG, SVG and PDF exports and the canvas draw it so.
