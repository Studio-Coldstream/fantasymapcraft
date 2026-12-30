# Land can be generated inside an area only

- `world.generate` and `world.preview` take an area: `polygon`, `lasso`, or an `object` such as a realm. The land keeps to it with a coast of its own, its share is of the area's ground, and what is there stays.
- Generate asks where: the whole map, an area you draw, or inside the realm, colour or land that was selected.
- Without an area the generated land is what it was (the recorded digest is unchanged).
- A sheet closed by one of its own controls now gives the keyboard to the map; it was lost.

Crates: `worldgen`, `tools`, `ui-egui`. Requirement N-W-17.
