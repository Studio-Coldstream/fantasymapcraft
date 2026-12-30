# Distances and areas are measured in the map's own unit

- `map.measure`, and "Measure" last in every tab's tray, say how long a way is and how large the area is that one goes round: in the map's unit
  (`map.set_distance`), and on a Battle map in cells and what a cell stands for (5 feet when the map says nothing else). It changes nothing on the map.
- A realm's area, on land and without lakes, is in its Properties (`map.measure` with the realm's `id`).

- A test holds that an export is admitted for the travel grid's lines and numbers.

Crates: `tools`, `ui-egui`; `engine`'s tests. Requirements N-W-12 and N-B-10.
