# Battle: the D263 gaps closed (size in cells on stone, lattice choices, the locked plate)

`doc`, `derive`, `engine`, `tools`, `ui-egui`: the two Battle lines meet (battle-pick and battle-grid merged). A new Battle map is 30 × 20 cells (`map.new`'s `cells`; Start's Sizes step asks them) on the look's stone (`GroundCover::Stone`, which `map.set_ground` can bare); older maps keep their ground. The editor's lattice is Cells, Halves, Quarters or Eighths, and props snap to the same (`snap` `quarter`, `eighth`). A test guards the locked door's plate. A player-facing PNG still shows a secret door's "S" (5c, with B9).

R7: no roadmap item changes state.
