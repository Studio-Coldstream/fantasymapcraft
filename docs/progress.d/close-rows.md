# Terraced rows: houses wall to wall along the street (#871)

R6 City mode, its exit's look (HP-09 §5 test 7, the owner's to judge). R6 stays `[~]`; no roadmap item flips.

- `doc`: `HouseStyle::terraced`, omitted when off and hashed only when on, so stored rows and quarters keep their bytes and hash; `docs/map-format.md` names it.
- `tools`: `houses.row` and `houses.quarter` take `terraced`: each house's ground only as wide as its drawing's walls (its shadow falls on its neighbour), no stagger; houses standing in such a row are read the same way, so they are kept. Off, nothing changes. `agent_town` lays its walled quarter terraced.
- `city`: `row_styles`, the style of each run of the town's own rows.
