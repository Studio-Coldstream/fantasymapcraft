# Run macOS ordinary and durability tests together

- `xtask`: after the native listing builds every binary, run ordinary and nightly-seed durability tests at once on the locked checkout and shared target. Both commands keep their commit checks, deadlines, cancellation and separate logs; both results are checked and their wall times reported.
- Keep two build jobs: the box is a shared 16 GB laptop. No roadmap status changes.
- Stand-in tests guard overlap, both results, failures, timeouts and cancellation without contacting a box.
