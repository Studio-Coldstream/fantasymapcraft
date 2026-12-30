# Properties and the selection's actions: rename, lock, duplicate, delete, copy and paste in the editor (R5 V2f)

- The Properties sheet (U3, mockups 04 and 12), opened by "Properties ›" on the context bar or F2: with nothing
  selected, the tool's settings (a brush's size; Select's shape and active-layer tick, which V2d's context bar
  changes; "This tool has no settings yet" for the rest); one object's name,
  typed (F2 lands there, Enter renames), its kind and layer, and a symbol's position, typed; several objects with what
  they share and "Mixed" where they differ, and the list of what is selected. The edit commands of the objects' kind
  open their sheets with the ids filled in, and Duplicate, Copy, Paste, Lock and Delete act on the selection.
- Keys: F2, Ctrl C, Ctrl V, Ctrl D and Delete; none of them runs while a text field has the keyboard, which keeps
  them. Ctrl C takes the keys only with objects selected and no label text selected; Ctrl V only pastes what this
  editor's Ctrl C wrote. Each action is one registered command (`object.rename`, `object.set_locked`,
  `object.duplicate`, `object.delete`, `object.transform`), so one undo step and the same as the CLI and MCP do, and
  each is said in the status line's live region.
- The clipboard keeps the map's id with the copied ids (C8): a paste duplicates each object as it is now into its own
  layer, a small offset further each time, selects the copies (Ctrl D too) and skips and names what was deleted or locked since; a paste
  into another map is refused and said; replacing the map drops the ids. A copy also puts the names on the system
  clipboard, so the desktop's Ctrl V reaches the editor.
- The context bar names what is selected. Invariant 2's keyboard-only test now selects the land by Space at the cursor
  and renames it by F2.
- Crates: `ui-egui` (card updated; V2c's Status prose moved into `src/lib.rs`'s docs). Roadmap: R5.1's Properties and
  copy and paste (V2f of V2a–V2g).
