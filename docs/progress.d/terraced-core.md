# A town's walled core is terraced by default (D262)

- `tools`: a new quarter made with `houses.quarter` whose `terraced` is left out is terraced when at least half of it lies inside a closed town wall that does not cross itself, measured exactly and within one work allowance per command, and not elsewhere (such a quarter reads the whole map, so a pending wall withdrawn beneath it works it out again); told either way, it does as told; quarters already made keep their own, so older maps keep their bytes and drawing.
- `fantasymapcraft-cli`: `agent_town` leaves `terraced` to the default.
- Roadmap: no item flips; D262 is applied.
