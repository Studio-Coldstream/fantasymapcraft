# A street edit lays a town's houses out again only about it

R6 City mode, its exit's performance (a capital takes a street edit in 100 ms typically and 250 ms at worst). R6 stays `[~]`; no roadmap item flips.

- `city`: `rederive_near` and `fill_near` give, for what stands within the reach of where an edit changed what they read, the plan `rederive` and `fill` give, and keep the rest (`Filled::laid_out`); they work out only the streets and obstacles within twice the reach, the blocks still on the whole town. Seeded tests compare them with the whole plan; `edit_timing` times both.
- `tools`: the houses' adapter gives the town's plan where the edit changed what the houses stand by, and lays the whole town out when it cannot tell (other sizes, a quarter that changed, a wall that changed in the step, keys of streets elsewhere, discovery past its work) or when the town is not settled (a step that left the houses as they were, let one go, or in which a lock held a house it laid out); a test compares, outcome and map hash, with the whole town laid out over 26 edits of a town wider than what an edit lays out again, locks, undo and redo among them.
- `doc`: `MapSettings::houses_settled`, the town's settled mark, bookkeeping outside the semantic hash.
- `city`: a deleted house whose key moved no longer keeps trees off (a second look after a plan that let nothing go changes nothing; the near tests check it).
- `derive`: `BRIDGE_REACH_PAST_MU`, how far a bridge's ground reaches past its street and water.
- `testkit`: the `r6_street_edits` example builds a capital of 1,512 street pieces and 8,170 buildings and trees with the commands and times 50 street edits (80 ms median, 110 ms at worst, from 156 and 168 ms) and the display list of a tile (9.6 ms) and a view (29 ms).
