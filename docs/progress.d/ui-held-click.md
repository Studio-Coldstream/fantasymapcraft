# A click made while the map is searched anew after an edit selects once the search is ready

- `ui-egui` (R5.1): selecting by pointer reads an index of the map that a worker builds again after every edit. A drag
  made meanwhile was kept and done when the index was ready (#533); a click was thrown away with "Finding objects on the
  map…" and had to be made again. Clicks are kept now too, in order, with their Shift and Alt, whatever edit lands
  meanwhile (the click that closes the colour picker is an edit itself). A newer gesture, another tool or Escape drops them.
- Found by `a_picked_colour_shows_on_the_map_at_once_is_kept_on_closing_and_put_back_by_escape`, which failed once on the
  Windows computer; it now holds the index build, so that it meets this case on every run.
