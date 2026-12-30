# Continuous saving and the honest title: every map gets a file in your maps folder, written when the editor is idle (R5 V3c)

- A new map gets a file in your maps folder (D161: `maps` in the app's data folder) with no dialog and no question:
  `Untitled map.fmap`, then `Untitled map 2.fmap` and on (a titled map takes its title), each name claimed with
  `create_new`, so no window or earlier session's file is ever taken; a recovered map gets a new
  `<title> (recovered).fmap` (then `(recovered 2)`), and the files from before are left as they were. A map with a
  file is closed or replaced with no question; close never deletes a file.
- The file is written once at creation, after 2 s without a commit (on the host's monotonic clock, no stroke open), on
  Ctrl S, before the map is replaced and at close; never per commit, one write at a time, on the frame. A failed
  write is tried again after the next commit, or by Retry.
- The title bar says what is true, first match wins: the journal failing ("Editing is paused"), no data folder, the
  file's last write failed (with Retry and Save elsewhere…, kept through later commits), "Saving…" while the file is
  behind the committed map (the editor keeps the revision the file holds), "Saved in your maps folder" with Name it…,
  then "Saved". A live region (assertive for a failure), the file's path as its tooltip; the window title is
  "*title* — FantasyMapCraft". Name it… asks for a name in the title bar, runs `map.set_title`, writes the map under
  the new name and removes the old one only after a durable write (kept, and said, when the disk cannot confirm it).
- The Open and Save as dialogs start in the maps folder. `RecoveryFolders` gains `maps` and `lock` (the recovery
  folder's lock, for V3d's destination check); `Dialogs` gains the folder a map dialog starts in.
- C4 measured (`v2b1_hits --save 1`): a save on the frame takes about 28 ms (p95) at a 15k-vertex coast with 20k
  symbols and 44 ms at 60k; past about 80k it is over 50 ms, and the 250k map cannot be saved at all (its
  `document.json` is past the bundle's 32 MiB entry limit).
- Crates: `ui-egui`, `fantasymapcraft`, `fantasymapcraft-cli` (the measurement program). Roadmap: R5 row 16 (V3c of
  V3a–V3h), E1.9.
