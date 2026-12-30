# A bundle's id floor must be past every id a payload names, so a new object never captures a dangling reference

- `doc`: `Payload::reserved_ids` (what `Map::max_id` and `format`'s patch floor count) now holds every id a payload names: an instance's fill, a realm's parent and a fill area's source objects and layers, besides a line's ends and junctions (#213).
- `format`: so the bundle reader refuses (`Inconsistent { field: "id_floor" }`) a hand-edited floor at or below such an id, and the writer always writes a floor past them.
