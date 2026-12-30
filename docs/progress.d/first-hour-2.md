# A town's size, a Keep that waits, and other things of the first hour

- A new City map asks how large the place is: a village, a town or a city, 250, 500 or 1,000 m wide, or the width typed. `map.new` takes `settlement`; without it nothing changes.
- Keep pressed in Generate or Decorate while the map is still being worked out keeps what is shown last. Replace is ticked of itself only while it is certain that nothing made last was changed by hand or put into another layer; after a map is opened again it is not, and Generate says why.
- A new frame starts inside the paper's torn edge, a new title, scale bar and key inside the frame; the title, the bar and the key's panel go along when the frame's lines are moved.
- Over a street the style of its name is shown before the click, and a size set for the next name stays.
- Search shows every tool and brush first, then commands, then the map; things of one name are one line with their number, and what is called just what was typed comes first.
- What is refused because it is locked says where it is unlocked.
- Houses along a part of a street end where the drag ended: `houses.row` and `houses.clear` take `exact`, and no house elsewhere on the street moves; `rebuild` brings back those taken away.
- A click with Select takes no land outside the Land tab (a City's gardens and fields, a Battle map's ground), and nothing under a locked thing that is seen; the line says how to pick or unlock it.
- Escape puts Outline to land away after its Keep button; the Reference picture tool's bar speaks of the picture; "an arch".

Crates: `doc`, `engine`, `tools`, `ui-egui`.
