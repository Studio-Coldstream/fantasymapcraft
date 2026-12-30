# scatter: the window's adding rounds are bounded; tools charges its scans (#586)
Crates: `scatter`, `tools` (R5 AD1c; no roadmap item changed).

- `scatter`: `rederive_within`'s closing loop falls back (the new `Fallback::Scans`, said as
  `locality.fallback: "scans"` in tools) once its scans from the loop's start pass `MAX_RECTS` passes over the
  instances, so a pinned, moved chain adding a slot a round cannot rescan the window
  quadratically; falling back sooner never changes the plan.
- `tools`: a windowed fill charges `Counters::scanned` beside `matched` and `merging`. No
  existing `tools` test isolates that charge (the allowance tests mix it with discovery and
  read charges, and an overflow falls back to the whole fill within the same allowance), so
  none was added or stretched to cover it.
- Test: `scatter/it::hostile::a_pinned_moved_chain_adding_a_slot_a_round_has_bounded_scans`
  (fails without the loop's scan budget, verified by disabling it).
