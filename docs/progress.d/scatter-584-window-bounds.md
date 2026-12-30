# Bound every window scan by the instances, keep `near` unclipped, drop the scan probe (#584)

- `scatter`: `rederive_within`'s scans walk their indexes of the fill's instances instead of every row of a
  rectangle, skipping to the next row's left edge past an entry right of it, so a scan costs no more than the
  instances however tall a rectangle grown or merged in the closure is (F1). Only `Dirty::mask` rectangles are
  clipped to the fill grown by a cell; `Dirty::near` is not, so an instance changed far outside the fill (an orphan
  whose override was reset) has its slot decided as the whole fill decides it (F2, invariant 8). The thread-local
  scan probe and its hidden exports are gone; `Counters::scanned` counts the scans' steps instead.
- Tests: `scatter/it::hostile::far_off_pinned_instances_bound_the_window_scans_by_the_instances`,
  `scatter/it::rederive::an_orphan_far_outside_the_fill_with_its_override_reset_is_removed_as_the_whole_fill_removes_it`;
  `scatter/it::hostile::a_tall_dirty_rectangle_is_clipped_to_the_fill_before_scanning` reads `Counters::scanned` and
  the window instead of the probe.
- Crates: `scatter` (R5 AD1c; no roadmap item changed).
