# A World map can have a travel grid

- `finish.travel_grid`, and "Travel grid" in the Finish tab, lay hexes or squares over a World map to count journeys by, sized as a distance in the
  map's unit, with each cell numbered if wanted. It is drawn beneath the names and shown with the Finish layer.
- It is a new setting in the map file (`docs/map-format.md`, `travel_grid`), added while the format is still a draft.

Crates: `doc`, `derive`, `tools`, `ui-egui`; `format`'s specification; `testkit`'s reference world. Requirement N-W-16.
