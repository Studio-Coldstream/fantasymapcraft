# ui-egui: the brushes can keep their size on the screen when zooming (#654)

A checkbox, Keep size on screen, on the context bar beside Bigger and in Properties with a brush in hand. It is off
by default, and the brushes then keep their size on the map as before (D213). Switched on, zooming (wheel, keys,
buttons, Fit) keeps the brush's circle as it is on the screen: its size on the map, which the readout still gives,
changes instead. It is one switch for every sized brush: Land and Sea, River's mouth width, and the four sprays.

- The size last chosen and the zoom it was chosen at are kept (`Painting::kept` in `src/canvas/brush.rs`), and the
  size on the map is always worked out from them, so zooming there and back does not drift. `[`, `]`, the buttons and
  a typed size choose a new one at the present zoom. A brush's least and most size hold: the circle stops following
  there, and the size chosen comes back with the zoom.
- A stroke under way keeps its size on the map; the sizes follow once it ends.
- Switching it on or off changes nothing until the next zoom. Like Density and Keep on land, it lasts until another
  map is opened. Brush settings are the editor's own, read or set by no command; a stroke's size still goes with
  each stroke's command.
- The context bar with a brush in hand keeps its controls in view: its texts (what the brush does, how to use it, the
  mix) are cut short to the room left, and the name gives way to the icon alone. In a window under 1000 points
  wide the opacity's label and slider are drawn shorter too. At the app's least width (800 points) every control of
  Land, Sea and River shows, which they did not before; the sprays' Keep on land and Done are still cut off there.
  The bar's controls after those texts have ids of their own, so a text cut or left out never takes the keyboard
  from one of them.
- The circle and the stroke are sized by one calculation, at the same zoom and display density, so a stroke begun in
  the frame of a zoom has the width of the circle drawn.

Guards: `brush_size::kept_on_screen_every_size_follows_the_zoom_and_comes_back`,
`brush_size::a_size_kept_on_screen_comes_back_after_a_limit`,
`brush_size::a_stroke_under_way_keeps_its_size_when_sizes_follow_the_zoom`,
`brush_size::a_stroke_begun_as_the_map_zooms_has_the_size_of_the_circle_drawn`,
`brush_size::a_zoom_to_another_display_keeps_the_circle_and_the_size_alike_at_a_limit`,
`brush_size::the_brushs_controls_fit_the_context_bar_in_the_least_window` and
`brush_size::shortening_the_context_bar_keeps_the_keyboard_on_its_control`. Crate: `ui-egui`; no roadmap item.
