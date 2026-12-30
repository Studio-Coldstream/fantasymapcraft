# A group's layers stay together, and what a final map file will be remembered by is made

- A layer added to a group goes on top of what is in it, also when other layers lie over the group; a group is moved with all that is in it, and no layer
  goes between those of a group it is not in (#175). A faded group is therefore always faded as one, and the note that one was faded in parts is gone.
- `format`: this is a rule of the map file now. A map from development where a group's layers lay apart opens with them together, where the fewest things
  change places, and says so if anything drawn does. In a file of a final version it would be damage.
- `testkit`, `xtask`: the golden maps of a final version are 19 now, and two recovery folders with them. Between them they have every field of the file, there and
  left out, every choice, recipe version and brush, and every kind of patch, which tests hold them to; beside each stands what it must read as, as plain
  JSON. `cargo xtask freeze` rehearses making the format final on a copy; `--write` writes the files once it is; `--check`, part of `ci`, lets none change.
  The format is still a draft.
- The specification says that dry ink takes the grain of the paper under it, also when that is changed (#166), names nothing any more that nothing uses.
- `format`, `doc`: taken out of the draft: a grain in every map's settings, the frame and the wear of the sheet of paper, the compass that was no placed symbol, and
  five of the six channels of a settled run. Maps of before open as they did and look the same; a map saved by this version is refused by builds before
  0.1.3 with the words to get a newer one.

Crates: `brush-model`, `region`, `doc`, `format`, `engine`, `tools`, `derive`, `testkit`, `ui-egui`, the CLI. No roadmap item moves.
