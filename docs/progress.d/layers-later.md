# The map format says how a later layer comes into a map

Before the format is final. docs/map-format.md 4.5 and 5.2: a map is made with version 1's core layers for ever; a layer that a later version adds
stands in a map's list only once an edit needed it, comes with that edit and goes with its undo; one that is not in the list is empty. The text
before said that a later program adds it when it opens a map, which would have changed the ids that a recovery journal names. 4.6: what keeping a
fill off `battle.floors` means (its areas, not the rooms), and what `keep_on_land` means on each kind of map. No code changed; `format` and `tools`
have a test each that holds it.
