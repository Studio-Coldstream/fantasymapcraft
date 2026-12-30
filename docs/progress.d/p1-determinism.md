# `cargo xtask determinism`: the corpus replayed through the engine, hashed and compared

- `cargo xtask determinism` (P1-D1, architecture §4.3, criterion 9 of P1): the geometry crates' `clippy.toml` carry the
  canonical-arithmetic bans; a scan of the non-test code of L0–L7 for clocks, randomness and hash maps, each hit allowed
  only with a reason (`xtask/src/determinism.rs`); then `testkit`'s `fmc-determinism` replays the conformance corpus
  through the engine's strokes and scheduler, its samples split at the recorded frames, every 5 samples and at seeded
  random points, on 1 and 4 workers, and fails on any difference, naming the case, the run and the first output.
- Burst cases keep several strokes in flight (sealed strokes, an open land tail and looks in one scheduler call: up to 2
  jobs on 2 threads); the recording's land is measured four strokes at a time over the strokes before it, preloaded; a deep
  stack of 12 with erasers. `compare` fails on a failed run or missing outputs; the scan lexes literals across lines.
- It writes `target/determinism/<target>.json` (target triple, commit, dirty flag, per-case hashes);
  `cargo xtask determinism compare A B` names the first differing case of two targets' files (D45: at P1 exit).
- CPU only, about 3½ minutes; not in `ci` or the gate yet.
- Crates: `testkit` (the `determinism` module and binary), `xtask`. Roadmap R3.8: P1-D1.
