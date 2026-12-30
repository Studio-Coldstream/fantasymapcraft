# Borders of title boxes can come with packages

- A package may have borders (`borders/<id>.toml`): a corner, pieces repeated along the edges and one in the middle, drawn in the title's own ink, for a box of any size. `docs/pack-format.md` §5.5 is written so that a maker, or their language model, can draw one from it alone.
- The Title box offers them after the program's own four, by the ticks of Asset packages; assistants find them with `finish.borders`. The packages' cards count and show them.
- The map file names one beside its own border (`drawn_as`). Where the package is not here the plain border is drawn, the map says what it lacks, and nothing is lost by editing or saving.
- Floors, walls, grounds and the map's own ground have the same place in the file for later: this version keeps it, says that it cannot draw it, and shows its own. A kind that a person chooses takes its place.
- A frame round the map that this version does not know is drawn, and cuts the map, as the plain one.
- Maps from before keep their bytes, their hash and their looks.

Crates: `doc`, `format`, `pack`, `battle`, `derive`, `tools`, `ui-egui`, `testkit`.
