# Town walls with towers and gates that stay put when the wall or a street changes

- `city` gains `rewall`: from a line of steps, a thickness and the footprints of a tower and a gate it works out the wall's
  ground, a tower at every step, at both banks of a river and evenly between, and a gate wherever a street crosses,
  as wide as the street needs and square to the wall. Crossings that get no gate, or one too narrow, are
  reported, and so is every street that the wall or a tower stands in.
- Towers and gates have keys as houses do, and the same matching keeps them through edits: what was pinned, moved, deleted or given
  another kind by hand stays, or is reported as an orphan.
- The wall's ground goes to the rows as an obstacle, so houses keep clear of it and only those beside an edit of the wall change.
- What was deleted by hand, houses included, now follows its place when the street or wall moves, so that it stays deleted.
- `packtool`'s `town_sheet` example also draws the town inside a wall, and what moving a street and a step of the wall changes.
- Crates: `city`, `packtool` (an example). Roadmap: R6, HP-09; no item is ticked. No storage, commands or UI yet.
