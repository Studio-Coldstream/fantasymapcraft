# What the showcase maps brought to light: gates, places under roads, room numbers, rivers out of lakes; and the Lake tool put away

- `tools`, `derive`, `city`: a town gate stands with its way in the middle of its street, is as large as the street needs, and draws no piece of
  road of its own.
- `tools`, `ui-egui`: a World map's settlement goes to Places when no layer is named, by `symbol.place` and in the window, so that a road to it is
  drawn behind its houses. A layer given still decides; what is on a map stays where it is.
- `ui-egui`: things of two layers selected together can be given a colour, a size or a width; the control closed as it opened.
- `tools`: a room's number finds the free floor of a small furnished room instead of the rug or the table in the middle, however
  many rooms the map has; where the map is too full to be looked at, that is said.
- `tools`: a river that comes out of a lake starts with width, by `river.draw`, `river.brush` and in the window; one from a spring starts as a
  point. Rivers already drawn are as they were; one of a lake that was made as wide all along gets that width back when it is no longer.
- Gates of towns made before lose their own piece of road as the map is opened. Their size and place follow with the next edit that lays the wall anew (a
  street, water, the wall), in that edit's undo step; gates changed by hand stay. While such a gate is dragged, its piece of road shows until it is let go.
- `object.erase` without a layer takes settlements from Places, where they are put, when its `slots` are all of that home.
- `ui-egui`: the Lake tool is on hold and hidden (D378); lakes are made with the Eraser in Land. The command and the lakes on a map are as before.
- `packtool`: Marker's walled cities are drawn with filled ground, and the third of each kind with a flatter wall, or it would be a copy of the
  first. The pack `world-marker` has the earlier drawings until the new ones are approved.
- Nothing new is stored in a map file.
- Roadmap: no item moved.
