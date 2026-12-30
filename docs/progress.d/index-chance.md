# The canvas and the hit index no longer take the same memory

- A tile list's memory was counted from the moment its thread began to make it. Where the hit index's build started just before that, on a busy
  machine, it reserved the same memory, and for a while the two took more than the map's budget. The list's room is now set aside from its
  batch's start, and between two lists of a batch, until no more are made.
- `a_hit_index_near_the_whole_allowance_gives_way_and_the_map_is_drawn`, which failed by chance, told of it now and then, and more often of
  nothing: it held this frame's caches against what the session held when it was last measured, a build that had ended since among it. It
  and four tests that compare the same now measure at the moment they look (`Editor::memory_now`).

Crates: `ui-egui`. No roadmap item moves.
