# The Library sheet: tags, "In this map" and a ghost before placing (R5 V5a, E3.4)

- `ui-egui`: the Symbols sheet becomes the Library. Its search matches a symbol's name, slot id and tags; tag chips
  filter by one tag and "In this map" by what the map already uses; each change says how many symbols are shown;
  an empty result says why and offers to clear the search and filters. Tiles say in words how often the map uses
  them, and a line under the grid gives the current symbol's tags and use. Packs carry no tags, so tags are derived
  from what they hold: the slot's group, the middle words of its id, its symbols' variant groups, and "Fills areas"
  for an area slot.
- `ui-egui`: an armed symbol shows a translucent ghost in a dashed outline under the pointer, or at the keyboard
  cursor once a key moves it; it hides when the pointer leaves the canvas. The ghost is drawn by
  `derive::instance_list`, the function the map's drawing of a placed symbol goes through, with the layer's size and
  the variant seed the next click gives `symbol.place`, so a click places what the ghost showed. It runs no command.
- `tools`: `symbol.used`, a read-only registered query (so the CLI and MCP have it too): per slot, the placed symbols
  that show it (a fill's included, its emptied places not) and the fills naming it, in byte order of slot id. A slot
  or pinned symbol no loaded pack has counts as unresolved, under no slot. The walk is metered and cancellable, and
  keeps only the first 1024 slots, each with its whole count; `truncated` says when there were more, and the sheet
  then says its "In this map" is partial and calls other slots unknown rather than unused.
- `ui-egui`: no ghost over a locked target layer: arming, the canvas's name and the status line say a click places
  nothing there. The ghost's texture is drawn again only when its size crosses a power of two, and a failed drawing
  is not retried every frame. Variant seeds also mix in the map's object count, so a map opened again does not repeat
  the last session's sequence.
- `derive`: `instance_list`, one placed symbol drawn alone, sharing resolution and the placement matrix with `draw`.
- Roadmap: R5.3 stays [~] until V5b (the Mountains, Hills and Forests spray brushes and transform handles).
