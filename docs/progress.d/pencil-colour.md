# A colour given to a symbol fills its body in every look, and the tiles' lists are counted while they are made

In Pencil a colour chosen for an animal, a castle, a boulder or a village tinted only its eyes and doors, because `derive`
took the first role that was no line for the main one. It now takes a filled part (#1017): the hide, the walls, the
canvas, as in Parchment. The same in the other packs, where a bed's pillows, a door's posts, a quay's water or a town
wall's shadow were coloured: now the bed clothes, the leaf, the quay and the wall. A camel or a llama is coloured and its
cloth is not. A mix's colour goes by what the map's look draws the symbol with, and by no other look's drawings. Colours a
map already has are stored by role and drawn where they were. The window's names for the parts follow: Houses and Building
where the roofs are of one colour with the walls, Posts, Wall, Rope, Tower top.

What a long river or a rough biome takes while the canvas's tile lists are made is counted, as the hit index counts it
(#1013). Where the memory budget does not leave as much, that object is left out and the status bar says so, and it is
drawn once there is room. With the default budget nothing changes.

Crates: derive, engine (the layer of the new notice), tools, ui-egui.
