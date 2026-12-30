# The gate's Wine steps are advisory when the Windows box passed (D107)

- `cargo xtask gate --remote`: when the Windows test box passed at the run's commit (its durability tests too, with
  `--durability`), a failure of the tests or durability tests under Wine is shown on the report's Result line and in its
  step's row, with its log, and does not fail the gate. When the box did not run, was skipped or cancelled, or failed,
  Wine blocks as before. The verdict is a pure function, `verdict` in `xtask/src/gate.rs`, with its table tested.
- Crates: `xtask`. AGENTS.md's gate section.
