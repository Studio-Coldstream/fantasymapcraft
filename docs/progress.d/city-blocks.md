# Quarters of a town that fill themselves with houses, yards and back buildings

- `city` gains `blocks`: the ground that streets enclose, with the town wall, water and landmarks where those close it, and the sides of streets
  round each block.
- `city` gains `fill`: a quarter is an area and a style. Every side of a street that faces its blocks gets a row of houses, and behind
  them stand workshops and barns, each with a yard before and behind it; how full the inside is, is a setting that only adds. A quarter ends where it is drawn and need not touch
  its streets, and rows the town already has stay as they are.
- Back buildings are known by the house lot they stand behind, so nothing hangs on a block: one that is split or joined keeps what stands along the streets it
  still has, and an edit of a street changes only the blocks on either side of it, near the street. What was pinned, moved, deleted or given another kind by hand stays
  or is reported.
- Landmarks of any shape are kept clear, and the rows close up beside them; `fill` says how many houses each quarter has.
- `packtool`'s `town_sheet` example draws three quarters inside the wall, each with its own houses and roofs (small ones close together, burghers' houses, large ones in gardens), with
  trees, a church in its yard, a hall and a round building, at three densities and after a street has moved.
- `reach` is larger for towns with houses much wider than their style's narrowest or than they are deep: an edit could change a house farther off than it said.
- Crates: `city`, `packtool` (an example). Roadmap: R6, HP-09; no item is ticked. No storage, commands or UI yet.
