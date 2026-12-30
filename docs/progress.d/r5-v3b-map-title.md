# R5 V3b: the map's title as a journal patch, `map.set_title`, and the maps folder (R5.1)

- `format` (C10): the additive patch `map_title { title }`, the map's title exactly as stored (empty or spaced too,
  never trimmed), read through a visitor bounded by `MAX_TITLE` before the text is copied, applied by
  `Map::with_title`. `diff` compares the whole `MapMeta` with only the title set aside: a title change is one
  `MapTitle` of the target's title, so undo and redo are exact; any other meta change is still refused. No existing
  tag, field or byte changes (the frozen fixtures and digests pass unchanged); the title patch's own bytes are frozen.
  The hostile sweep seeds an empty and a spaced title.
- `engine`: `map.set_title { title }`, one transaction and one undo step, trimmed at the command boundary and refused
  when empty once trimmed or past 1,024 bytes; the map has no lock, so locks never refuse it. The title the map
  already has changes nothing and says so (no empty undo step), as `layer.rename` does. Its patch writes a new
  read/write key, `Key::Title`, so a title change rebases no pending edit that does not read the title and wakes no
  dependent. A title change and its undo and redo recover exactly from the recovery folder, from its records and from
  a checkpoint.
- `platform`: `AppPrivate::maps()`, "your maps folder" (D161, O1 (a)): `<data dir>/maps/`, beside the recovery
  folders, made on first use, out of an automation's roots. Nothing uses it yet (V3c).
- `tools`: the assembled registry's hunt covers `map.set_title`.
- Roadmap: R5.1 stays `[~]` (no flip). No golden, semantic hash or `ALGORITHM_VERSION` change; format 0 gains one tag.
