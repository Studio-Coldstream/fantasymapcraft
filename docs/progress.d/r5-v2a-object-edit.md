# R5 V2a object edits: rename, lock and duplicate objects (N-S-10)

`tools` gains `object.rename`, `object.set_locked` and `object.duplicate` (`src/object_edit.rs`, registered under
`Area::Object`, so the CLI and MCP reach them by id). Each is one transaction, so one undo step: a rename and a lock
write `ObjectMeta` (name and lock, no payload), a duplicate an `ObjectInsert` per copy, so no format change. A copy goes
into its original's own layer, moved by an offset in map units, with its name, stacked as the originals are: placed
symbols (a fill's symbol copies as placed by hand), rivers and routes (their joins and junctions are not copied, said),
labels, realms (a province stays a province of the same realm, or of the realm's copy when both are copied), the
compass and the scale bar. Painted land, water and marks, fill areas, junctions, tombstones and the frame are refused
by name, before anything is staged. Locks (D54, D94 (a)): a locked object, or one in a locked layer, group or core
layer, refuses a rename and a duplicate for every caller; `object.set_locked` always unlocks a locked object but is
refused inside a locked layer. A tombstone is never renamed or locked (one locked already can be unlocked). The
junction sweep now draws `object.duplicate` too, aims its joins where both roads reach, and redoes after an undo.

Advances R5.1 (V2's headless commands; E1.2's lock test, E1.5's undo step for the new commands). No roadmap checkbox
changes: selection, Properties, copy and paste are V2b–V2f. Crates: `tools` (code, tests, card).
