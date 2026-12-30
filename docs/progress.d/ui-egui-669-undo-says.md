# Undo and Redo say the step they moved (#669)

- Crate: `ui-egui` (`src/app/mod.rs`, `src/canvas/select.rs`, `src/panels/mod.rs`). No roadmap item moved.
- The status line, a live region, says "Undone: Transform objects." or "Redone: …", with the step's name as the History
  list has it, whatever asked for it (keys, title bar, History sheet, All commands). Before, an undo said nothing and the
  undone edit's message stayed.
- It is said once the undo has committed, from the commit's own result, so an undo that waits or fails is never said as
  done. An undo that withdraws an edit still pending has happened at once, and is said at once by that edit's name.
- Notices of the command follow the name in the same message, and so does what the undo took out of the selection, said
  once. An undo the recovery folder did not record (#647) is a warning, read out at once and in the warning colour.
- An undo that fails or is withdrawn gives back what it took out of the selection, unless the user changed the selection
  since. While the disk leaves it in doubt, the map shown is the undone one, so what left the selection is said with the
  refusal, without "Undone"; Retry then decides it.
- With nothing to undo or redo, the refusal is said as before.
- The History list has no way to jump several steps at once; each Undo or Redo moves one step.
- Guards: `ui-egui/it::undo::undo_and_redo_say_the_step_whatever_asked_for_them`,
  `ui-egui/it::undo::an_undo_is_said_when_it_has_happened_with_its_notice`,
  `ui-egui/it::undo::an_undo_withdrawn_gives_the_selection_back`,
  `ui-egui/it::undo::an_undo_that_fails_gives_the_selection_back_unless_it_changed_since`,
  `ui-egui/it::undo::two_quick_undos_each_say_once_what_left_the_selection`,
  `ui-egui/it::undo::an_undo_the_disk_did_not_record_is_said_as_a_warning` (the warning half acts once #647 is in),
  `ui-egui/it::undo::withdrawing_a_duplicate_says_the_step_and_what_left_the_selection` and, with its two messages
  now led by the step's name,
  `ui-egui/it::the_selection_is_pruned_after_undoing_an_insertion_or_redoing_a_deletion_and_says_so`.
