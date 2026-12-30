# `remote mac` keeps the macOS box's `target/` bounded (#521)

- `xtask`: every cargo command on the macOS box (tests, durability tests, `determinism --on mac`) builds with
  `CARGO_INCREMENTAL=0` beside `CARGO_PROFILE_DEV_DEBUG=line-tables-only`. Before the build, under the run lock and
  after the commit check, the clone's `target/` is measured (`du -sk`) and removed when over `MAC_TARGET_CAP_KB`
  (12 GiB: one build plus a margin); the removal, or a size that could not be measured (kept), is said in the run's
  output and in the box's report section. The section ends with the box's free disk and `target/` size (best
  effort), warning below `MAC_FREE_FLOOR_KB` (20 GiB) free without failing the run. Windows is unchanged: its run
  folders are removed per run.
- AGENTS.md's merge-gate paragraph says what is kept on the macOS box, the cap and why.
- Roadmap: no item moved.
