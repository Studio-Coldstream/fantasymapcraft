# Pins, no invalidation for a bulk hold, the waiting final and why a final is unmade (#328 PR 3b2a)

- `engine`: what a land stroke with a local path needs (the open land's edge, its target's look and the kept cell
  index while it has no worker; each due or retried final's look and index; nothing for a lent, paused or broken land) is read from state at each pick and,
  pinned while it fits beside the floor (a pin cut there spares nothing), spared by every eviction but the budgets program's `evict_look` (`src/session/schedule/pins.rs`). Pins count as
  unevictable in every fit, are pinned oldest first while they fit beside the floor, yield youngest first to older
  stored results, deep edits and finals, and end with their state. An open revision short only by the bulk lane's
  batch out (its reservation and lent actuals) is skipped with its worker kept; a current local final so short waits, still due,
  until that batch is home, and is not unmade for it. `LaneCounts` adds unmade for room by why (`UnmadeWhy`),
  waits, skips and finals dropped due; hidden `Session::take_unmade_records` and `Session::pins_now` feed the budgets
  program. Spark's items: a stored result counts its index once on both paths, a final given up keeps nothing of
  its last take, and a hidden `set_tail_local_fail` tests the awaited revision's error arm with a local job. Nothing
  committed changes.
- `ui-egui`: the budgets program's finals scenario reports, with wet tails on, unmade for room by why, waits, skips,
  finals dropped due, pinned bytes and each unmade record (`Editor::take_unmade_records`, hidden).
- Card and STATUS: wet tails stay off in the editor for #579 (was #552).
- Not yet: the completion account (3b2b, decided by 3b2a's sheet), the canvas reading finals (PR 5).
- Roadmap: R5.2 coast treatments in the editor (CO1b part B) and shore character (CO2) move on through #328.
