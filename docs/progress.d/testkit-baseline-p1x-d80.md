# Conformance: the regression baseline re-recorded as "P1-X + D80"

- `testdata/conformance/baseline-p1x.json` holds the hardware verdicts at #94 (`510d4b6`), P1-X with D80's brush ends,
  instead of P1-X's (`6b87acf`, kept in the history). Decision D152. It is reduced from that commit's `report.json` the
  same way C0 (#120) reduced P1-X's, and D76 A's waivers are carried unchanged. 39 of the 266 rows change: 37 land-rough
  (D80's full-width round land ends) and Dry #1 and #29 at 4× (D80's Dry end taper: a flush overshoot that D76 A
  waives).
- The C1 practice run's 7 land-rough regressions are now failing at the baseline. The pen-end jump at seal stays on
  record as #309.
- Crates: `testkit` (card updated). Roadmap: C1's regression report.
