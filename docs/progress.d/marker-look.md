# Marker, a black and white look for World maps (D279)

A third World look beside Parchment and Pencil, in a pack of its own, `packs/world-marker` (its look `black`,
"Marker"): one thick black pen, one flat grey and the paper. Its style is that of the owner's own hand-drawn map, which they gave for
use; every drawing is made by code (`marker.draw` v1, `pipelines/themes/marker`). The owner approved all 112 drawings on their two
sheets, and the name (D280). It replaces nothing: a new map is still drawn in Parchment.

The look draws the coast with one heavy line and a broken one outside it. A look may now give its inland water a line
(`world.water`'s `water_line`, which already drew lakes' shores): rivers' banks are drawn as wide, so a river reads on white paper as
the owner drew it. No other look sets one, and their rivers are drawn as before.

Crates: `packtool`, `tools`, `derive`, `pack` (docs). Roadmap: R4.2.
