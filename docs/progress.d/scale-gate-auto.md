# The gate picks its steps from the diff; Wine skips GPU tests by name

- `cargo xtask gate --auto` (decision D59): the steps come from the diff between `origin/main`, fetched in the run, and
  `HEAD` of a clean tree. Durability paths, the shared crates, `engine`, manifests and unknown paths select the full gate
  with durability; other code the full gate; Markdown outside the code the docs gate. An untrustworthy comparison fails.
  The rules are in `xtask/src/select.rs`.
- `gate --remote` runs both test boxes at once, each with a deadline and cancellation, from run folders of its own
  (`target/gate/runs/<run id>/`, `%USERPROFILE%\fmc\<run id>` on Windows); the gate fails if `HEAD` moves.
- Under Wine and on the macOS box, `gpu_` tests are skipped by their name; `WINE_SKIPS` keeps the one other skip, and the
  report counts skips per binary against the previous gate.
- `cargo xtask lists` (in `ci`) keeps the hand-written lists in xtask sorted, one item per line.
- Crates: `xtask`; the `gpu` card's Wine line. Scaling review §3.4 and §3.6 (items 2 and 3 of §4.1).
