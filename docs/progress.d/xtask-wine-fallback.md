# With `--remote`, the gate runs Wine only when the Windows box did not pass (D119)

- `cargo xtask gate --remote`: the tests and durability tests under Wine now wait for the Windows box's result and
  run only as its stand-in, after the boxes, when the box was skipped, cancelled, failed, did not answer, or lacked
  the durability tests the run has; then they block as before. When the box passed at the run's commit they do not
  run and are reported skipped ("the Windows box passed … (D119)"), never as a pass, which takes the Wine test run,
  the main CPU load of a `--remote` gate, off this machine. The Wine toolchain and skip steps still run before the
  boxes. Without `--remote`, nothing changes. D107's advisory verdict is unchanged. The choice is
  `wine_fallback` in `xtask/src/gate.rs`, with its relations tested (box passed, box not passed, no boxes).
- Crates: `xtask`. AGENTS.md's gate section.
