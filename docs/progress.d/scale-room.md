# Symbols may be four times as large as a new map's, on every kind of map

`doc`: the symbol scale is 0.25 to 256, where it was to 64 (`MapSettings::SYMBOL_SCALE_MAX`); the map scale and `content_scale` keep 64. A Battle map starts
at 64, so its symbols could not be made larger than usual without its names. What a new map starts with, and what is stored, drawn and hashed, does not
change. `engine`, `tools`: `map.new` and `map.set_scale` take it, and a very large World map is told its first scale was held only when none was given.
`ui-egui`: Symbol scale goes to 400 % on a Battle map and further on the others. `docs/map-format.md` and its schema say so.
The share is told beside what a new map of the kind and size has, on maps of before the two numbers too, so it stays as other numbers change; typing what
stands there keeps the stored number; and the whole percents told as limits are those taken.
