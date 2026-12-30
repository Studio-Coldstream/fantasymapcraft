# Houses in rows along streets that stay put when the streets change (the first City spike)

- New crate `city` (L4): `rows` places houses along the sides of streets by a style (kinds and weights, set-back, gaps, density,
  variety, seed), off water, walls, landmarks, other streets and each other; `rederive` works a town out again after an edit
  and keeps every house the edit does not reach bit for bit, and everything pinned, moved, deleted or given
  another kind by hand.
- Some houses stand back behind a front yard: a share of them and a depth, both set by the style and drawn from the house's own key. A yard
  takes only ground nobody has, and is reported so that it can be drawn as a garden.
- A house is known by the street step it is counted from, the way along the street, the side and its number; street ids are not in the key, so
  cutting and joining streets changes nothing by itself.
- What crosses a street, and how wide it is, changes only the houses at that corner. A house changed by hand whose lot is gone
  leaves its row with its key free, as an ordinary building.
- Measured on 40 blocks and about 2,140 houses: one step moved by a lot's depth leaves at least 97 % of them
  unchanged, a crossing moved with both its streets at least 95 %.
- `packtool`'s `town_sheet` example draws a small market town at three densities for review.
- Crates: `city`, `packtool` (an example). Roadmap: R6, the spike before its districts; no item is ticked. No storage, commands or UI yet.
