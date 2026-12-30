# The merge gate runs the boxes beside the local tests, and tests one commit only

- `xtask`, what a pass means: the gate refuses to start with `FMC_KILL_SEED` or `FMCRAFT_BLESS` set, and takes both from the tests it starts. With or without `--auto` it refuses a dirty tree, and fails if a tracked file was written to during the run, even when the edit was taken back.
- `xtask`, time: with `--remote`, what the boxes need is built and packed first, then they run beside the Linux tests, the checks after them and the Linux durability tests; `--sequential`, or less than 4 GiB of memory free, gives the old order. The report says when each step ran and beside which others. Not yet measured in a true run.
- `xtask`, no wait without an end: a command of tests is stopped after four hours, with the processes it started.
- `marks`: the test that tiles and pages are inverses builds each set once (427 s to 8 s), with the same assertions on the same pitches, tiles and pages.
- `packtool`: tests that read the same default candidates or the same reference sheet share them (35 tests, 47 s to 37 s); the test that a seed gives the same bytes again still makes them twice.
- `ui-egui`: four tests no longer race a 20 ms timer against the editor's wait for the disk: the held write is let go when the wait begins, or after the refusal.
- `testkit`: a test run in a process of its own is stopped after 30 minutes, with what it had said. `marks`, `ui-egui`: two loops in tests that could go on for ever have an end.

No roadmap item moves.
