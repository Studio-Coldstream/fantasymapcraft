# A brush stroke no longer stalls the editor at pen-down and pen-up (UT3, N114)

- `engine`: `Session::drawn_view`, the newest view without the open strokes (which stage nothing until sealed), with
  `engine/it::stroke::an_open_stroke_leaves_the_drawn_view_as_it_was`.
- `ui-egui`: the canvas draws `drawn_view`, so pen-down draws no tile again; the tiles on screen of a view (and the
  navigator when they cover the map) are drawn from one build of its display list instead of one build per tile
  (each build worked out the whole coast's water line). On a generated World map (CPU canvas, 19 tiles,
  `--release`), pen-down went from about 320 ms over three frames to nothing, and pen-up from about 315 ms over three
  frames to about 37 ms (29 ms in its first frame). Guarded by
  `ui-egui/it::a_stroke_redraws_no_tile_at_pen_down_and_builds_its_view_once`.
- The shared list is kept only within the canvas's memory allowance and never in a tile's place (it goes first when
  room is short, on the GPU path too), and on the GPU path the navigator builds the list the tiles then share
  (`ui-egui/it::the_shared_list_leaves_room_for_every_tile_on_screen`, `ui-egui/it::gpu_the_shared_list_gives_way_to_a_job`,
  `ui-egui/it::gpu_the_whole_map_on_screen_builds_a_view_once`).
