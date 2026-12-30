# Battle spike S2: walls that keep their ids (model A)

- New crate `battle` (L4): rooms, walls and openings on the grid as a planar arrangement (HP-10 model A). Walls
  are edges with ids that follow stated rules through splits and joins; rooms are faces; crossings off the grid are
  snap-rounded to 1/16-cell sub-cells, each wall staying within half a sub-cell of the line it was drawn along however
  often it is crossed; openings stay on their walls, clamped or removed with a report. Draw, freestanding wall,
  merge, cut, split, move a corner, restyle, place and slide an opening, delete a room: pure functions, undo is the
  plan before.
- HP-10 §5 tests 1 to 4 pass on a 500-operation seeded corpus (12 rooms, 40 openings, 10 styles); test 7: a merge
  or a cut on the large Battle workload takes about a millisecond (`examples/s2_budget.rs`). Every operation charges
  one work allowance and a plan holds at most 4096 walls, so hard layouts end, done or refused.
- Roadmap: R7 (Battle mode), spike S2 of the R7 plan; R3.3's HP-10 has its model. The R7 questions (D-g, D-a, D-h
  and the rest) use the plan's proposals as defaults, each in one place.
