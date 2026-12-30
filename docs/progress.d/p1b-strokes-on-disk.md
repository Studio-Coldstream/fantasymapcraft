# Sealed strokes on disk: recovery offers strokes a crash caught; save keeps an open stroke, close waits for pen-up

- `format`: `StrokeRecovery` (version 1), a sealed stroke's recovery envelope in the patch codec: its transaction, target
  and reserved ids, mode, brush, device, resolved seed, recipe and pack hashes, the Hand's and `brush`'s versions, default
  and draw scale, and its samples; binary, bounded before it allocates, in the hostile sweep.
- `engine`: at seal a stroke's envelope is journalled as its sealed input (off the pen's path); its commit, withdrawal or
  failure settles it. After a crash `Session::recovered_strokes` offers exactly the unfinished strokes (D66: Restore or
  Discard); `restore_stroke` re-applies one through `brush.stroke`'s route with its own ids and seed, committing as the
  transaction it was sealed as; a mismatched envelope is kept and refused. A save no longer cancels an open stroke; a
  close waits for pen-up (refused while one is open) or `close_anyway`. Whole `brush.stroke` requests are journalled at
  admission; tombstones the disk refused are retried; a close keeps the folder while recovered strokes wait.
- Roadmap: R3.9 P1b-D1 (the P1b plan's §4 rows 8 and 11, with D2's kill tests still to come).
