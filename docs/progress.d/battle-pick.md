# Battle: one door, window or arch picked with Select; a join keeps the larger floor (R7)

- `tools`:
  - The hit index knows which opening of a Battle plan a pick is on, and `object.at` names it beside the plan.
  - The selection can hold one opening alone: the plan's id and the opening's.
  - New command `battle.set_opening`: it makes an opening another kind, or sets it shut, open or locked, in one undo step.
  - `battle.merge` keeps the floor of the room with more ground, the first named on a tie, or the `floor` asked for. It says which floor it kept.
- `battle`:
  - `ops::merge` takes the floor to keep, and `Report::floor_from` names the room it came from.
  - New: `ops::set_opening_kind`.
- `ui-egui`:
  - With Select in hand, a click on a door selects that door alone, not its plan. Tab reaches each opening as a node on the canvas, named for what and where it is, such as "Door, shut, on room 1's south wall"; Enter or Space selects it.
  - The arrows slide the selected opening along its wall.
  - Properties shows its kind and state, each changed through `battle.set_opening`.
  - Delete takes the opening alone.
  - Each change is said in the live region.
  - A join says which floor it kept.
- `fantasymapcraft-cli`: the room sheet example draws the opened and changed doors, and a join that keeps the larger floor.
- Roadmap: R7 Battle mode moves. No item flips.
