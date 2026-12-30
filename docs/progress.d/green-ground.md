# A new town stands on grass

- `doc`, `derive` (R6 C10, D256): a City map may have its open ground covered in grass, a pale green over the paper and under everything drawn in the Ground layer. Maps without it are stored, hashed and drawn as before.
- `tools`, `engine`: `map.set_ground` puts the grass there or bares the paper; a new City map starts with it.
- `ui-egui`: the Paper sheet of a City map has a box, "Grass on the open ground".
