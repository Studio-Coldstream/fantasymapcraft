# The generator in the Land tab

`ui-egui`, `tools`: Generate (`G`) in the Land tray proposes land on the open map, drawn as it would look, with the start screen's settings (land share, roughness, landmasses, size spread, detail and seed). Keep (Enter) stores exactly what was shown in one undo step, Try another changes the seed, Discard (Escape) changes nothing. On a map that already has generated land, the new land takes its place and painted land stays, or is added beside it. The proposal runs `world.generate` on a copy of the map off the frame, so Outline to land can be shown the same way next.

R5.7: the generator in the Land tab is done; the dress pass is still to come.
