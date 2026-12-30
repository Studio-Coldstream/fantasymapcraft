# A new map names its look and every pack it is drawn from

A World or City map named no look, so it was drawn in whatever the program drew by default, and a kind of symbol or a text
style its look's pack lacks came from the first loaded pack that had it. Another pack, or another order, could have changed an
old map. Now every new map names its look, the packs its brushes come from, and, in order, the packs that fill what the look
has not (`map_look.filled_from`); nothing else is asked. `look.apply` gives an older map the same. Maps made before draw as
they did. A kind of symbol or a text style that only a pack outside that list has is refused by name.
Fills, the colours a symbol offers, and the previews of placing, spraying and resizing ask the same packs the map is drawn
from.

The format's description also says how a Battle map's cells scale its names and symbols, and that a change to how anything is
drawn has to be a new field, never a new meaning for old maps.

Crates: `doc`, `derive`, `engine`, `tools`, `ui-egui`. Roadmap: R8 F1; issue #524.
