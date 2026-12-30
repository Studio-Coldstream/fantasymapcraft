# A look no longer waits for room held by its own stale look (#473)

- `engine`: after an edit, a look's room was reserved beside the stale look it derives from, which its own eviction
  spares; with room for the reservation but not for both, the look waited until the next edit and the map sat without
  its rough edge, with nothing said. The scheduler now gives up the stale look and derives afresh (fresh and
  incremental derivations agree) when the fresh room fits beside what cannot be evicted and the jobs admitted,
  inside the call that publishes the fresh look, so the object never shows without one between calls.
  `Session::waits_for_room` stays the measure. Guard:
  `engine/it::schedule::a_look_that_does_not_fit_beside_its_stale_one_is_derived_afresh`.
- Crates: `engine`. Roadmap: R5.2 (CO1a's finding #473); no roadmap flip.
