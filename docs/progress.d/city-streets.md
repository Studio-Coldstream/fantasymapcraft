# A town's streets have widths of their own

- `route.draw` and `route.edit` take three new classes: `main_street` (12 m wide), `street` (7 m) and `alley` (3.5 m), each with a thin kerb line. They are in proportion to the houses, where a World map's road was about 3 m wide in a town.
- On a City map the Streets tab's tool is called Street and offers Main street, Street, Alley and Trail; it starts with Street. World maps keep Road, Trail and Sea route.
- A new City map's symbol scale no longer grows with the map: a larger one holds more town, not larger houses.
- The map format gains the three names for a route's `class`. Maps without them are stored and hashed as before.
- Crates: `doc`, `engine`, `tools`, `ui-egui`. Roadmap R6.
