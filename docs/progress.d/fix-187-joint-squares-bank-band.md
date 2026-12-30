# lines, tests: the river outline test checks version 2's joint squares against the bank band (#187)

- `lines`: `the_outline_stays_within_the_banks_round_a_corner` bounded the outline by the hulls of three bank pairs
  only, so version 2's joint squares lay outside its argument and only the slack covered them. Each river's joint
  round is now found from the fewest joint rounds a budget can allow for it to be drawn, and where it took joints, the
  band adds a disc round each vertex through the corners of a square of the round's least half side,
  `MIN_HALF · 2^round`: what lies outside the banks by design (a larger square's corners lie inside them). The test
  adds version 2's hairpin, which takes joints (round 2) and runs 8.9 quanta past the old band. `river::MIN_HALF` is
  now public for it; no river changes.
- Crates: `lines`. No roadmap item moves.
