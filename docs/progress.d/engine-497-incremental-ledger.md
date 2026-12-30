# Incremental History memory ledger without whole-history walks (#497)

- Replaced the per-commit and per-undo whole-history walk in `Session::measure` (`crates/engine/src/session/budget.rs`)
  with an incremental `HistoryLedger` (`crates/engine/src/memory.rs`) owned by `History`
  (`crates/engine/src/history.rs`).
- `HistoryLedger` tracks distinct `Arc` nodes reachable from all steps currently in `History` by lazy DAG reference
  counting (`retain` descends only on `0 -> 1`, skipping shared subtrees; `release` descends only on `1 -> 0`;
  `undo`/`redo` leaves the step set unchanged in O(1); `clear` empties the table; `push` retains the new step before
  releasing cleared redo steps). Measurements walk only the foreground (`committed`, pending, pinned) and scheduler
  shared allocations, subtracting foreground overlap from `HistoryLedger`, and cap drops release steps in drop order
  counting freed nodes outside the foreground. The full walk (`memory::measure`) remains for empty-history queries and
  test verification.
- Added randomized property-style and visit-bound tests comparing the incremental ledger against the full walk
  (`engine/lib::session::budget::tests::incremental_ledger_equals_full_walk_across_random_history_lifecycles` and
  `engine/lib::session::budget::tests::incremental_measurement_does_not_walk_history`).
- `MemoryLimits::max_visits` now bounds only the foreground and scheduler walk: a long History no longer makes a
  measurement incomplete. `a_thousand_strokes_undo_to_the_start_within_the_history_cap` (debug, one 8-core Linux box):
  386 s before, 263 s after.
- Crates: `engine`. Roadmap: none.
