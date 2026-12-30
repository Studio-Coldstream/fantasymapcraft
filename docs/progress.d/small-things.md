# Small things: the question about a changed file, colours with their shade, frame corners by picture

- **The question about a map file changed elsewhere** (`ui-egui`, `engine`, `format`) tells when each version was last changed and that yours replaces
  the file; the line that tells of a change asks at once; after a choice the other version is one button away. It says that both versions are
  kept, gives the time of day and tells a time of a clock that is ahead; the top bar says "Changed elsewhere" until it is settled.
- **A colour takes the shaded side along** (`derive`, `tools`, `ui-egui`): leaves or rock painted in a mix, in "+ Colour" or in Properties get the shade
  that belongs to the colour, unless the shade was given one by itself. By command `object.restyle` has `with_shade` and a mix's symbol `colour`.
- **Which ornament a frame's corners have** (`ui-egui`, `tools`) is chosen by pictures of where the drawings there are differ, the chosen one ticked.
- **The navigator** (`ui-egui`) covers no part of a map that is wholly in view; examples in empty fields say "e.g." and are fainter; "Saved to" goes
  from the message line at the next edit.
- **A test that fails on one map in many says which** (`ui-egui`): `FMC_TEST_SEED` makes the same maps again. With it #1003 is explained and its test
  mended: the pixel followed the map, not the load, and lay beside an outline just outside the picture.
- **Finding what is under the pointer, and the Biome brush's rough edge** (`engine`, `ui-egui`) reserve their memory before they start and give it back
  when they have ended (#344, #1002).

No roadmap item moves.
