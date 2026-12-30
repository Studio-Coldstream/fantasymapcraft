# The conformance harness builds a stack before the replayed land stroke and writes E13's two reports (R3.9, P1b-C0)

- `testkit`: `conformance::stack` builds the stack a land stroke is painted onto, step by step through hooks: appends
  and a synthetic coast (a ring of strokes) are built by today's `region::apply_ribbon`; a deep edit of an entry
  (P1b-O5) and settling (P1b-O6) are hooks that report "not yet", so such a case paints nothing and never passes. Each
  land case records the hash of the stack its stroke was painted onto. The corpus's strokes before a land stroke go
  through the same append hook, and its cases judge as before.
- `testkit`: new coverage (E13) is one JSON file per case in `crates/testkit/testdata/conformance/cases/` (no shared
  list); `conformance::coverage` reads them and judges each at every handoff by C5 with no waiver, B.3a on its water
  line and `T_min`. No case yet: O3–O6 add theirs.
- `testkit`: regression against P1-X: `testdata/conformance/baseline-p1x.json` holds P1-X's hardware verdicts per case
  and D76 A's waivers; `conformance::regression` reports every corpus case as passing, fixed, waived, failing at P1-X,
  a regression, new or not run. P1-X's hardware baseline stays authoritative: a run on another adapter (llvmpipe) is
  reported incomparable, its cases that passed at P1-X and fail there leads, not regressions, and it does not fail.
- `cargo xtask conformance` writes `coverage.md` and `regression.md` (with JSON) beside `report.md`, which keeps the
  corpus's cases only, and also fails on a regression or a new-coverage case that does not pass.
- Roadmap R3.9 stays `[~]`.
