# Kill tests with strokes on the real document, and two durability fixes they found (R3.9, P1b-D2)

- `engine` tests (`tests/it/durability/strokes.rs`): HP-11's kill test with strokes, in memory
  (`kill_test_with_strokes`: a random stroke workload with edits, saves, closes and resolves, killed at random kill
  points under both reboot models) and as a real process (`kill_test_real_process_with_strokes`); every fault at every
  step between seal and commit (`kill_test_at_every_step_between_seal_and_commit`); invariant C with strokes
  (`invariant_c_exactly_once_with_strokes`); the close barrier with a stroke being drawn and sealed work behind it,
  with every fault at every step (`close_barrier_terminates_with_an_open_stroke`), and a cancelled close resuming
  editing and admission (`close_barrier_cancelled_resumes_editing_and_admission`). After every recovery each stroke is
  recovered, offered or gone, never two of them, and never kept and lost.
- `engine` fixes (#130, #131): a stroke restored after later commits or a rotation took ids past its reserved ones
  is restored with new ids, so the next recovery replays the folder instead of refusing it; its new ids and the alias
  from the object it was drawn to make are journalled at the restore itself, before any stroke can be sealed onto it,
  and carried by checkpoints (envelope version 2) while a waiting stroke needs them, so every offered stroke stays
  restorable after any later crash (`a_stroke_sealed_onto_a_pending_restored_stroke_given_new_ids_is_restored_after_a_crash`,
  `every_offered_stroke_is_restorable_after_random_restores_seals_commits_and_crashes`,
  `a_stroke_restored_after_later_commits_is_recovered_again`,
  `a_stroke_restored_after_a_rotation_through_edits_that_take_no_ids_is_recovered_again`,
  `a_stroke_painting_on_a_restored_stroke_given_new_ids_is_restored_after_another_crash`); a close restarts a fenced
  writer, so `HEAD` is durable, before it clears the folder, and otherwise keeps the folder and says so, instead of
  reporting a clean close that left a `HEAD` naming a removed checkpoint.
- Not testable yet: §4 row 8's admission stopped and progress while a close waits (the close has no in-progress
  state).
- Roadmap R3.9 stays `[~]`.
