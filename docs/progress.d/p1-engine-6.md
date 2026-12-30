# Strokes through the engine paint real marks, land and its water line; the bounded scheduler (R3.8, P1-8)

- `engine`: `brush.stroke` is `Ready` for the three development brushes. Marks are stored with their dry body checked;
  land goes through the region stack (the entry applied to the stored outline with its owners, dispatched on the
  entry's kind, its dirty area from that application). A land object written whole past the journal's 16 MiB record
  limit is refused with its reason (no outline patch yet). Previews and exports draw with the brushes: land with its
  rough edge and water line, marks with their dry ink; the development look has inks and a water line.
- `engine`: the scheduler, `Session::work` on the host's `base::Parallel`: the open land stroke's worker tail first,
  then sealed strokes' stored results in admission order (a seal no longer waits for it; `commit_ready` commits what
  is ready, `settle` computes what it must), then each painted object's derived look (land edge derived
  from the outline difference, its water line kept or derived whole; mark ink). Results are tagged per object and
  revision and merged in job order, so one worker or many give the same session; an open tail over a changed outline
  is dropped and recomputed. The overload ladder says "simplified" (erasers kept) and recovers; `WorkTrace` counts the
  work. Memory: the looks, the open tail (at most two results) and the pending strokes are charged to
  `Accounts::derived` (shared objects once, with the maps); jobs are admitted against `MemoryLimits::derived_cap` and
  the budget's room by reservations estimated from the geometry read, looks are evicted oldest first and say so
  (`look_state`), coming back on demand (`request_looks`), sealed strokes without room wait, and an open tail without
  room pauses with the "simplified" notice and resumes.
- `derive`: `mark_group_ink`, one mark group's composed dry ink as the painted builder draws it.
- Decided, not done here: Solid-rough's end-taper stub is fixed in the recipe (end taper 0, no `ALGORITHM_VERSION`
  bump), in a follow-up together with the conformance corpus that recorded the old recipe.
- Roadmap R3.8 stays `[~]` (P1-G3 and P1-D1 remain).
