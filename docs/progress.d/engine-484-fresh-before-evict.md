# A look tries a fresh derivation's need before evicting (#484)

- `engine`: when mandatory memory plus twice the previous look alone exceeded the room, the scheduler evicted the look
  and marked it `Evicted` even when a fresh derivation (`hold::look(o, None)`) would fit. That branch in
  `src/session/schedule/pick.rs` now checks the fresh need first: when it fits beside what cannot be evicted and the
  reservations admitted, `reserve_afresh` gives up the stale look inside the call that publishes the fresh one (so
  `look_of` always has a look between calls and nothing holds the old one); when fresh fits mandatory memory alone but
  not earlier look reservations in the same call, it waits for the next call; when neither fits, it evicts as before.
  Guard: `engine/it::schedule::a_look_whose_incremental_need_exceeds_the_room_tries_afresh_before_evicting`.
- Crates: `engine`. Roadmap: R5.2 (follow-up to #473/#483); no roadmap flip.
