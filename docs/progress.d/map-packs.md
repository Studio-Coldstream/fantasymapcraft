# A map keeps to the packs it names: what is not here is a marked box, told once, never another pack's drawing

D328 (packs made by others), before the map format is made final; docs/map-format.md §4.4 says it for other programs too.

- `pack`, `derive`, `engine`: a map gets the very content it names; else another version of the same pack, older or newer, that may speak
  for it (until a person can say so when adding a pack, only ours: ids without a dot), said with both versions and hashes; else none.
  Other content under the same version is never taken, nor another pack. A pack that is missing, or there only in an older version, ends
  the search for a kind of symbol or a text style. A brush comes from a pack the map names, else from one of ours. A map that names no packs asks ours only.
- What is wanted of a missing pack is told once, over the whole map, in the window, the command line, to agents and by exports; its
  symbols are marked boxes that name it, names are in plain letters, and a map whose look is missing is in the program's plain colours.
- `doc`, `format`: a map names a look whose pack has no symbols, or no text styles, without the group `symbols`, or `text`. Without that pack it
  loses the look's colours only, not its trees. No map of today is so.
- `tools`: new World maps no longer name `dev-world`, our placeholder shapes, and are refused them. Maps that name it are as they were.
