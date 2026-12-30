# A Battle map is drawn in Stone and Timber, and its tabs have trays (R7 B0, step one)

- `packs/battle-stone-and-timber`: version 3, with the look `stone-and-timber` (05-themes 4.3, accepted in D46), painted by the pack's palette.
- `engine`: a host may register the look `map.new` gives a new map of a kind (`looks::NewLook`, `Registry::register_new_look`), stored with the map.
- `tools`: hosts load Stone and Timber (`host_packs`, after Market Town); a new Battle map is given its look (`packs::new_look`), while `host_look(Battle)` stays the development look, so older Battle maps are drawn as they were.
- `ui-egui`: every Battle tab but the Grid has a tray (`symbol.place`, and `scatter.fill` on Props, which fills Props); Start offers Stone and Timber first for Battle.
- `fantasymapcraft-cli`: loads the pack with the other host packs.
- Roadmap: R7 stays `[ ]`. B0's theme, grid and `map.set_grid` are still to come.
