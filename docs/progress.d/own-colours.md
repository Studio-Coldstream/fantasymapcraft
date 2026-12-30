# Colours of your own, kept with the map, and the balanced mix

`look.keep_colour`, `look.drop_colour` and `look.palette` keep named colours of the user's own
with the map (at most 64; stored in `MapSettings::colours`, hashed under tag 9), change them with
or without what is painted in them following, and offer a balanced mix of twelve colours beside
them. The editor's Palette sheet lists the map's colours, yours and the mix, asks each time whether
painted things follow a change, and every colour picker offers yours and the mix (#787, decision
D251, part 2). Crates: doc, derive, tools, format (spec), ui-egui, testkit (the reference map).
