# P1b M1a: shared, immutable stack entries with content keys, so a history step keeps what a stroke touched (R3.9, #210)

- `brush-model`: a stack's entries and a base's runs are shared, immutable handles (`Entry` over `EntryContent`, `BaseRun` over `BaseRunContent`), made by checked constructors or by reading, each with a `ContentKey` (BLAKE3 over its canonical stream) made once; equality compares keys. A new version of a stack copies the handles, never the bodies. Serialized form, `Debug` and the semantic hash unchanged.
- `format`: a patch's `before` binds new patches by content keys (`painted::fingerprint`, no body read); `painted::binds` falls back to the legacy content hash (`legacy_fingerprint`) so old journals and the frozen fixtures replay. No tag, field or serde form changes.
- `doc`: the memory walk visits each entry and run once, by address, below its object; re-keying keeps an entry shared when its id stays.
- `engine`: E12's two tests run (no longer ignored) and pass: a land stroke's retained history follows the cells it touched (15k against 250k), and 1,000 strokes on the 60k coast stay in History's cap and undo to the start. The memory harness counts entries and runs as their own allocations.
- `region`, `derive`, `tools`, `testkit`, the CLI's `look_check` example: build and read stacks through the new handles.
- Roadmap: R3.9 stays `[~]` (M1b, the measurement, follows). No golden, semantic hash, `ALGORITHM_VERSION` or format byte change.
