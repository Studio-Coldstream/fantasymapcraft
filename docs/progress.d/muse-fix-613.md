# ui-egui: keyboard edits out of view are refused and said (#613)

- Crates: `ui-egui`. The selection nudge (Alt+arrows), the transform keys (R, Shift R, +, −) and
  point Insert now refuse to start when what they would change is wholly outside the visible
  canvas, as #332 already refuses keyboard painting and placement: nothing is previewed, sent or
  added to undo, and the refusal is said once per press (once per hold for Insert) in the status
  line and the polite live region, telling the user to pan back or use Fit. Bounds are only
  known once the hit index serving the view accounts for every selected object: without them a
  nudge is allowed and a transform press is held until the index is ready. Point arrows,
  Backspace and Delete act on the focused point, which the view recentres on first, so they are
  not gated. A held nudge that began in view still ends normally, and a refusal latch clears
  whenever its key is let go, focused or not. Focus moves between points, selecting, Escape and
  undo still work out of view, and pointer edits are unchanged. No roadmap item changed.
