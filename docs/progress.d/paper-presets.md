# The built-in papers are made by paper recipe 6

D239 AP5a. `engine`: the development pack's papers (Plain, Aged and Rolled sheet) move from recipe 1 to recipe 6, so a
new map's Aged sheet draws its stains, foxing, burn, folds and grain; the pack is version 2. `tools`: the pack's content
hash for version 2 is recorded (the engine card notes it), and the not-drawn report is tested on a sheet stored by recipe 1. `ui-egui` tests: the
coast arrival test waits for the tile lane before the clock passes the wait (an aged sheet's marks can outlast a few
frames), and the atlas test holds the picture to its tiles' own drawings, as `against_render` does (#326).
