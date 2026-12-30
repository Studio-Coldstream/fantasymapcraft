# The map's file is written on a worker: a save no longer blocks the frame (R5 V3c2)

- `engine`: `Session::save_to` is split in three, and still runs them in a row: `save_snapshot` (on the session's
  thread, O(1): the committed map shares its parts, tagged with its map's id and last durable `Seq`, counted by the
  memory ledger while it lives), `SaveSnapshot::write` (any thread: the bundle, its durable write, the folder's
  sync) and `mark_saved` (the journal's `Saved` mark, only with a `Written` the write returned; refused for another
  map or another session of it, each session (a clone too) having its own identity, and never taking the last save
  back).
- `ui-egui`: the idle write, Ctrl S, Retry and a new or recovered map's first write take the snapshot on the frame
  and write on a `jobs::Worker`; one in flight, Ctrl S or Retry meanwhile queue the next. Its result is taken on a
  later frame: a write of a map or file since replaced is dropped; `written` moves to its own revision only, never
  back past a newer write's; the `Saved` mark is recorded only then; a failure goes to the same failure state (Retry,
  Save elsewhere…). The title says "Saving…" until the file is durable. A Ctrl S or Retry queued behind a write runs
  once it ends, even when it failed. Save as, Name it… and the close barrier still write on the frame, first waiting
  for the write in flight (at most 10 s) and refused, saying why, past that, so the frame never waits on a worker
  past the bound and no write outlives its session; every write also publishes through one order, so an older
  snapshot never lands after a newer one. A quit past the bound closes the map without writing its file, keeping
  every edit in the recovery folder for the next start, and says so.
- C4 again (`v2b1_hits --save 1`, release with debug assertions, 3 runs × 20 saves): the frame block of a save is
  under 0.1 ms (p95) at 15k, 60k and 200k stored coast vertices with 20k symbols, against 29, 46 and 102 ms for
  the whole save on the frame (`--save 2`, the same machine); the write itself takes 35, 49 and 103 ms (p95) on the
  worker.
- Roadmap: R5.1 (continuous saving) moves on; R1 of the V3 brief is retired.
