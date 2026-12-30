# Any edit in one journal group: patches past one record cross several records; deletion and restore past one record

- `format`: `parts` (new): a patch past one journal record is written as ordered parts of its group (`FMPP`, version
  0: index, count, total, part length and the BLAKE3 of the patch's bytes in every part), for any patch kind, and
  assembled again before it is decoded once, every part checked before its body is kept. Patches that fit one record
  keep their bytes (`PATCH_VERSION` 0); a frozen fixture of the patches before parts, the records patch included,
  replays from its bytes. Parts are in the hostile sweep. `restore_patches` gives what undoing a deletion writes, from
  the map alone (tested equal to the undo's `diff`).
- `engine`: the durable writer puts a patch past `DurableOptions::part_bytes` in parts of its transaction's one group;
  recovery assembles them and refuses a group that ends inside a patch. An edit past `EDIT_LIMIT` (a group's payload,
  less its header) or the session's lower `Session::with_edit_limit`, or a group's record count, is refused with the
  reason before anything is submitted, with a recovery folder or without one; `EditCost` is the one count (a header
  allowance and each patch's records) for every commit and the checks before staging. Strokes are checked when staged
  (inline and the worker's count, every object a stroke writes together), no longer at one record. Rotation also after
  `rotate_bytes` of groups. Checkpoints stay at whole groups. Durability tests in `tests/it/durability/outline.rs`: a
  coast past one record commits, undoes and redoes through the journal; a torn multi-record group recovers to the
  group before it; the kill test with every patch in parts.
- `tools`: `object.delete` checks the deletion and its undo (a batch's restores together, one undo group, with the
  locks around them) against the session's edit limit, counted as the write counts them; `RESTORE_LIMIT` is gone. A
  coast past one record is deleted, undone, redone and recovered through multi-record groups (R5-TL1's prerequisite).
- #153: the engine's durability harness fails at once in a build that refuses format 0 and on a fault-free first
  `map.new` failure; the `release-checked` profile runs the tests optimised with debug assertions.
- Roadmap: R3.9 P1b-D3a (plan P1b §3.5, E11's commit, undo, redo and torn-group tests; P1b-D3b's chunk patch to come).
