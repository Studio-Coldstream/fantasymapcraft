# The map file is at version 1, a draft, and packs its map

`format` writes version 1 of the map file (R8 F1b): the same three entries as version 0, with the map itself deflated, so a
large map's file is about a fifth of the size. The largest World map still opens and saves in about 0.3 s, so geometry stays in
the JSON document and no binary form is kept. Checkpoints in the recovery folder stay unpacked. An entry that does not
unpack to exactly the size the archive declares is refused, and the declared sizes are checked against the limits first.

Version 0 maps, such as those saved during testing, still open, and are saved as version 1. The version stays marked as a draft,
which release builds refuse, until the owner freezes it. `docs/map-format.md` says what version 1 holds.
