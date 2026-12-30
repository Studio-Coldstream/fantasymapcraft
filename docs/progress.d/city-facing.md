# A building placed by a street faces it

- On a City map a house, church or market hall you place turns its front to the nearest street and stands at the street's edge. The preview under the pointer shows it before you click. "Face the nearest street" on the bar above the map turns it off.
- Leave a gap of more than about 2 m and the building stays where you put it, with a front yard, and only turns; more than about 40 m from a street it is placed as it is.
- `symbol.place` takes `face_street`, and says where the symbol was put, how it is turned and which street it faces. It works on World maps' roads too.
- Not yet: keeping clear of other buildings and of a second street at a corner, and following a street that is moved later.
- Crates: `tools`, `ui-egui`. Roadmap R6.
