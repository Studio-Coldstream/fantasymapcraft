# The scheduler's work split into take, run and finish on two lanes, run off the editor's frame (#328 PR 3a)

- `engine`: `Session::take_work(lane, budget)` takes a lane's batch on the frame, `WorkBatch::run` runs it on the
  lane's worker, `Session::finish_work` publishes it on the frame. Two lanes: Tail (the open land stroke's tail) and
  Bulk (sealed strokes' stored results and deep edits, then looks). `Session::work` is take, run and finish of both
  lanes in one call, its jobs picked and run together as before, so the CLI, MCP and the determinism corpus see the
  same results.
- The ownership contract (`src/session/schedule/lanes.rs`), seven points: a session-bound `BatchToken`; reservations
  held from take to finish or recovery and counted by the ledger; lent items (the tail's worker, a cell index, the
  looks a batch derives from) charged to the lane while out and never picked, evicted or used twice; one batch a
  lane, `work` refused meanwhile; `cancel_work` and abandonment (a dropped batch is recovered by the next take);
  batches are `Send + 'static` and hold no journal or ledger; a stroke's stored result waits for its tail's worker
  to come home (the hook for PR 3b's sealed tail). Interleaving tests cover input, seal, withdrawal, undo, a pack
  reload, another stroke, `commit_ready`, memory enforcement and the session replaced.
- `ui-egui`: the editor runs both lanes on threads of its own (`src/app/engine.rs`), the tail lane while the pen is
  down; the frame runs no scheduler job, only takes, finishes and `commit_ready`. The canvas's allowance is measured
  again when the engine gives back room it held. The canvas still draws strokes as capsules.
- `Session::drawn_view` leaves out sealed edits still waiting for their stored result, so the canvas keeps its picture
  until the result comes back instead of building the placeholder's view first.
- `testkit`: the determinism replay also runs every split through the lanes (`Config::lanes`, on in
  `fmc-determinism`), whose document and looks must equal the reference.
- Review fix round 1:
  - A commit never computes inline what a lane has out. `settle` and `commit_next` stop before it, and the editor
    waits for its batches at save and close only.
  - What a batch reads stays charged while withdrawals and rebases drop it from pending.
  - `cancel_work` also stops a running deep replay, and the edit is due again.
  - Work lost three times in a row is given up: a sealed edit fails, a look is refused, a tail stops. The editor says
    so, translated.
  - The canvas's allowances follow the engine's reservations both ways.
  - `take_work` refuses a budget as `work` does.
  - `drawn_view` stops at the first edit still waiting for its result.
  - The determinism replay holds batches across steps.
  - New tests for each, and coverage of bulk abandonment, `closing`, `yield_on_return` and a reload with a stored
    result out.
- Review fix round 2:
  - A lane thread that cannot be started hands its batch back unstarted (`WorkBatch::unstarted`), retried after a
    growing pause; it is never counted as lost work.
  - Lost work is counted per revision and inputs, so a rebased edit is never failed for its earlier work's losses.
  - The tables that keep lent inputs charged are charged too.
  - Save and close say they are finishing the map's work, on a frame of their own, then wait for every batch within
    one 30 s deadline.
- Review fix round 3:
  - Lost-work counts keep what they name alive, so a reused address never inherits an old count.
  - A save asked with a name being typed is dropped if the name is cancelled before it goes on, and a wait for the
    engine goes with the map it was asked on.
  - A lane thread that ends before receiving its batch hands it back unstarted; a lane record's own table is charged.
  - The save-wait tests count wait slices instead of timing; the allowance test asserts the exact relation.
- Review fix round 4: a start-screen test no longer takes its memory baseline while a probe of the recent maps
  is under way; new maps in the editor's tests wait for that probe to end.
- Not yet: the sealed tail and completion reservation (PR 3b), the canvas's edge lanes (PR 4, 5).
- Roadmap: R5.2 coast treatments in the editor (CO1b part B) and shore character (CO2) move on through #328, the
  rough coast on the canvas: its third of six PRs.
