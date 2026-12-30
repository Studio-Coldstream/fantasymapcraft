# A new map takes a standard shape

- `map.new` takes `shape`: square as before, or lying as A4 (every A size) or Letter paper or a 4:3, 16:9 or 21:9 screen does (#789, from the owner's test UT6). The longer side is the square map's, so the scales stay. The start screen's step Sizes offers them and its picture has the map's shape; `fantasymapcraft-cli new --shape` takes them too.
- Crates: `engine`, `ui-egui`, `fantasymapcraft-cli`. A map's extent was always a rectangle, so the file format is the same.
