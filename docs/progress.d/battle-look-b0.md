# Battle maps read as maps: thick mitred walls, flagstones and planks, shadows, doors in their state

- `battle`: walls are 5 sixteenths of a cell thick, centred on their lines (`stored::WALL_SUBS`). A new `mitre` module joins each wall's piece of the band cleanly at corners, T-junctions and slanted joins, bevelling very sharp ones. A `Gap` carries its ends and its stored state.
- `derive`: in a look whose palette has the Battle roles (Stone and Timber), everything is drawn by code from the palette, seeded per room so tiles and the whole map agree:
  - flagstones on the cell lattice over `joint`, and quarter-cell planks along the room's long side with staggered ends;
  - a soft inner shadow in `shadow`;
  - stone walls with a light top towards the light, and timber walls with plank ends;
  - doors, double doors and secret doors in their stored state: shut, open (swung into the room) or locked (a metal plate). A secret door reads as its wall, with an S on its room's side.
  - Each gap is a stone threshold in the Openings layer.

  The plain-drawing notice says what is still simple. Every union and boolean of a plan is bounded before it runs; past the budget, walls are drawn plain, piece by piece, and the new `PlanSimplified` notice says so. Plank joints stand on the map's lattice, so growing a room moves none.
- `battle`: a free wall end is squared off with no notch.
- `tools`: the Stone and Timber door test finds the leaf by its shape. New tests check which way an opening's drawing faces and that growing a plank room moves no board.
- `fantasymapcraft-cli`: `battle_room_sheet` draws a second picture: an L-shaped room and one with slanted walls.
- Roadmap: R7 B0 moves; it is not done (textures, window, arch and portcullis states, and picking one opening with Select remain).
