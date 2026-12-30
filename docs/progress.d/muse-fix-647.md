# engine: an undo says when its record is not saved (#647)

Crates: `engine` (an undo that withdraws a sealed stroke answers `"saved": false` with the
`UNDO_NOT_SAVED` notice while the tombstone recording the withdrawal is still owed to the disk,
instead of saved from the recovery folder's attachment alone; a named retry repeats that
original answer from the ledger, unchanged).

No roadmap item changed.
