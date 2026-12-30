# Coasts stay smooth when you zoom in

R5.2 (CO2c, E2.8) stays `[~]`: from twice the view of the whole map and closer, the canvas draws coasts, coast lines,
ripples, biomes, realms, rivers, roads and the sheet's edge as curves through their stored points. Corners stay corners,
nothing stored changes, and exports draw what is stored.

Crates: `geom` (`refit`), `derive` (`refit_list`), `ui-egui` (tiles and the live coast).

Not yet: the same for exports at high resolution, and the outline drawn round a selection.
