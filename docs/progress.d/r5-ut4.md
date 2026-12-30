# Files change only when you save; File › Close; Open from the File menu (UT4, D170, N114, N115)

- `engine`: `Session::close_discard` closes a session without writing any `.fmap` file and durably clears its recovery
  folder (releasing its lock and keeping the 24-hour invocation ledger only when every committed edit was already
  saved), guarded by `engine/it::durability::close_discard_clears_the_recovery_folder_without_writing_any_file`.
- `ui-egui`:
  - Explicit saving (D170): removed D161's idle `.fmap` writes, auto-claiming files at Start and recovery, and Name it….
    Edits go only to the recovery folder (journal); Ctrl S writes the map's file (asking for a name defaulting to the
    title in the maps folder when it has none yet); Save as… writes a new file and continues in it without ever writing
    the earlier file again. The title bar shows "Saved" or "Edited, not saved" (with a tooltip explaining recovery), and
    "Saving…" while an explicit Ctrl S write runs on its worker.
  - Close, New, Open and Quit with unsaved edits ask Save, Don't save, or Cancel; Don't save and clean closes clear the
    recovery folder without touching any `.fmap` file, leaving nothing to recover. Crash recovery restores unsaved edits
    without writing any earlier `.fmap` file until the owner saves.
  - Added File › Close (`file.close`, `Cmd+W`, also "Close map" in Ctrl K All commands), returning to the start screen
    with no map open.
  - Fixed Open when reopening a different file sharing the open map's `MapId` (e.g. Save A, edit, Save as B, reopen A
    from File › Open map…), which previously hit "That map is already open here.", and returning from the start screen
    when opening the open map's own file over it.
  - Guarded by `ui-egui/it::saving::save_edit_save_as_b_and_reopen_a_gives_the_first_save`,
    `ui-egui/it::saving::edits_after_a_save_do_not_change_the_files_bytes`,
    `ui-egui/it::saving::a_kill_after_unsaved_edits_leaves_the_file_unchanged_and_recovery_offers_the_edits`,
    `ui-egui/it::saving::close_returns_to_the_start_screen_prompting_only_when_edited`,
    `ui-egui/it::saving::open_works_with_no_map_open_and_from_the_file_menu`, and
    `ui-egui/it::saving::dont_save_leaves_no_recovery_offer`.
