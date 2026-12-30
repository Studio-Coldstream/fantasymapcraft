# The canvas draws coast treatments at rest; a wet stroke covers or erases them (R5 CO1b part B2 step 5a-ii)

- `ui-egui`: a look's coast treatments (ripples, shallows, hatching) are drawn on the canvas. Each visible land's
  whole treatment is worked out on a background worker once per stored outline (`src/canvas/coasts.rs`, one at a time,
  under `COAST_STEPS`, cancelled when its land changes), kept with the canvas's caches and counted there (at most half
  their allowance), and given to the tiles, the navigator and `canvas::draw` (`derive::GivenCoasts::only_given`): no
  frame works one out or waits for one. A new view's tiles wait for a treatment at most `COAST_WAIT_MS` (250 ms),
  keeping the old picture, then draw without it, say so, and redraw when it arrives. A refused treatment is drawn
  without, said in the status line and the canvas's name, and announced once. Under a wet Land or Sea stroke the
  painted layer's consequences (water line, treatment) go into the split's land part, so a Sea stroke erases them and
  a Land stroke covers them; under a translucent layer, or where another layer's items lie between, they stay below as
  before. While a Land or Sea brush is in hand in a look with a coast table, the status line and the canvas's name say
  the ripples are redrawn when the pen lifts. The exports-only notice is gone; derive's notices are shown translated.
  The engine's own treatments stay off in the editor (`ENGINE_COAST_TREATMENTS`). The owner's choices (N132) are open:
  each is one constant.
- `derive`: `GivenCoasts::only_given` (lands without a given treatment are left out, a refused one said by
  `Notice::CoastLeftOut`), `GivenCoasts::refuse` / `refuse_in`, `coast_lands`, `GivenCoast::work_out_flat`,
  `retained_bytes`; `LeaveOut::CANVAS` is renamed `LeaveOut::PICKING` (the hit index keeps leaving treatments out);
  `DeriveError::Brush`.
  Review round 1: lands on screen are worked out first and only they hold the tiles; arrivals are drawn in one redraw;
  a treatment refused for room is tried again once there is room; a land refused again after an edit is said again;
  a treatment given but made otherwise is worked out again (`GivenCoasts::for_land`); where the old ripples can show
  through a wet stroke, the canvas says so.
- `derive`, review round 1: `GivenCoasts::for_land`, `CoastLand::reach`, and `Notice::CoastNearLimits` (translated)
  for land a given treatment cannot draw near the edge of the map's limits.
- `region`: `GivenTreatment::retained_bytes`.
- `tools`: the hit index uses `LeaveOut::PICKING`.
- Roadmap: R5.2 stays `[~]` (CO1b part B: the rough edge under the pen and step 5b are still to come).
