# `cargo xtask determinism --on <wine|win|mac>`: the replay on D45's other targets

- `xtask`: `cargo xtask determinism --on wine` cross-builds `fmc-determinism` for `x86_64-pc-windows-gnullvm` with the
  gate's linker and runs it under Wine (`target/determinism/x86_64-pc-windows-gnullvm-wine.json`); `--on win` and
  `--on mac` run it on the test boxes the way `cargo xtask remote` runs the tests (the cross-built executable with the
  corpus on the Windows box, `cargo run` in the clone under the run lock on the Mac), at `HEAD` of a clean tree, and
  fetch the box's file into `target/determinism/`, nothing left on the box. Moves R3.8 (P1 criterion 9, D45): the
  manifests `cargo xtask determinism compare` reads, for every target.
