# `geom::grow` counts the engine's long way round a nearly straight convex corner (#488)

- `geom`: at a nearly straight convex corner the outline engine's rounded offset points can pass each other, and its
  round join then goes the long way, nearly a full circle (about 1,026 points at the finest step), where `grow`
  counted about three. `prepare` now repeats the engine's integer steps on the contours it will give it (the same
  replica as #481's notches) and measures each convex join's sweep as the engine does, so `grow`'s vertex count, its
  refusal over budget and `grow_bound` count those corners before the engine runs, and the pair budget counts such a
  round as its segments. Output is unchanged; only the counts at those corners rise, and refusals can be new there.
  Relation tests that every join the engine makes, with its own arc builder, is within the count, and that a pair
  budget below such a round's own pairs refuses it (both fail without the fix); the convex corner seeded into the
  hostile sweep, checked to reach the long way.
- Roadmap: no item moves (a fix under R5 CO1b and TE1).
