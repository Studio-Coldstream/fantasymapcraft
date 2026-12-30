# A map file says what it uses, and an older one is never replaced unasked

The last change to the map file before version 1 is made final (D303, D304); it stays a draft here, and every map keeps its bytes.

- **What a file uses** (`format`): `meta.json` has an optional list, `uses`, of the features newer than version 1's first release that
  the map uses, each with a name a person understands and the program that brought it. None exists yet, so no map has the list.
- **A later program's map** is not opened and not changed, by the window, the command line or an agent: "“Isles” was made with a newer
  FantasyMapCraft (1.3 or later; it uses upright maps). Update the program to open it. The file has not been changed." Opening one to look at
  only is gone, with `Session::newer`, `NewerFile`, the lenient reader and the title bar's Save a copy. No export goes over a
  map file any more either.
- **An older program's map** opens as any, with nothing written to its file. The first save that would keep older programs from opening it
  asks: a new file beside it ("Isles (updated)"), or the old file replaced (`ui-egui`, `app/older.rs`). `run` and `batch` take `--out`
  and `--replace-older`, `map.save` takes `replace_older`, and without one of them are refused.
- **A JSON Schema** of `meta.json` and `document.json`, `docs/map-format.schema.json`, made from the types that read them (`base`,
  `brush-model`, `doc`, `format`) and tried against the reader both ways.
- **One number** (`version`): `min_reader` is gone. Files of development that have it are read past it.
- **A place for what is only made from the map**, `extra/`, of which a reader passes over what it does not know: a preview picture can come
  later without shutting an older program out. Nothing is written there yet.
- **`fantasymapcraft-cli update --folder`** brings the older maps of a folder up in new files beside them (`docs/releasing.md`).
- **An export goes over what was there when it was asked for** and nothing else (`base::io::write_durable_over_with`): a map that comes there
  while the picture is drawn stays, for every format and the command line's `render`.
- `docs/map-format.md` §5 is rewritten: what a file says of itself, what a later version may change, what a writer does with an older
  file, and what the schema cannot say.
- §4.6 says when a room's number stands on a disc and how large it is, and which way a label's `offset_mu` goes.
- **Where a system swaps no files** (Windows above all; `base`, `platform`) a file another program puts in the way is no longer written over
  between a look and a rename: a new name is taken only in a way that replaces nothing, or claimed with an empty file where a drive has none (FAT, exFAT on a Mac), and an old file is kept by a second name while
  it is replaced. One moment of a few system calls is left, which `docs/map-format.md` §5.4 names. `platform` uses `tempfile` on Windows.
- **A save that a newer program's file stops** asks for another name, and the questions about such files name the map first. Open Map
  does nothing for a map this program does not open (`ui-egui`). A kept arrangement is removed only as it was when that was asked.
- **The order a map is drawn in and which symbol a slot shows** are in `docs/map-format.md` (§4.10, §4.6), tested from its text alone, and
  §4.11 names what is not in it (`derive`).
