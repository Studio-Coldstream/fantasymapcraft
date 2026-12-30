# Quarters stored in a town, and a command that fills them

- `doc` (R6 C7): a quarter (`Payload::Quarter`) is an object of a City map's Buildings layer: its ground, the style of its houses, how full the yards behind them are and how many trees stand in it. Maps without one keep their bytes and hash. A street may keep the numbers of its steps with no row of its own.
- `city`: trees in what houses and back buildings leave of a quarter's blocks, keyed by the quarter and a cell, so they stay put through edits.
- `tools`: `houses.quarter` draws or changes a quarter; its houses, back buildings and trees follow every edit in the same undo step, as rows' houses do, keeping what was done by hand. A quarter's roof colour goes to its houses. `houses.row` and `houses.clear` still mean a street's own rows.
- Not there yet: an editor tool for quarters.
