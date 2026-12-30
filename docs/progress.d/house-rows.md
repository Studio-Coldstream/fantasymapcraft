# Rows of houses along a town's streets

- `doc` (R6 C4): a street may keep rows of houses: a side, the whole street or a part of it, and a style (the mix of houses, how dense, how varied, gaps, how far back, how many front yards and how deep). Maps without rows are stored and hashed as before.
- `tools`: `houses.row` lines a street with houses that face it, and `houses.clear` takes them off. The houses follow in the same undo step when a street is moved, joined or deleted, or when water, a square or a building is put in their way; those farther off stay exactly as they were, and so does a house changed by hand.
- `engine`: the area `houses`; a dependent is told the map when it words why it was not re-arranged.
- Not there yet: the editor's tool, and front yards drawn as gardens.
