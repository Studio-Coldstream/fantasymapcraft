# Coast ripples move with a wet Land or Sea stroke before the pen lifts (R5 CO1b part B2 step 5b)

- `ui-egui`: the live coast (`src/canvas/live.rs`).
  - While a Land or Sea stroke into a land object is wet, one background worker at a time takes the stroke's chain so
    far. It makes it into the stroke's dry body and applies that to the land's stored outline as the commit will
    (`region::stack_apply`).
  - It updates the stored outline's consequence set (`region::ConsequenceSet::next_styled_metered`) and draws the
    coast groups of the cells on screen that changed.
  - A newer batch cancels the update running (the newest wins); the frame never waits.
  - Those cells are split with the land's coast groups out of the layer's parts. The sets are drawn beneath the land's
    own tiles in its target run (`gpu::TargetRun::with_beneath`), so the wet stroke erases or covers them: nothing
    stored or stale shows inside a stroke's coverage at any frame (N132 Q2). Each set fades in through `gpu::Fade`
    (`T_FORM_MS`, 0 with animations off), its tiles uploaded a few a frame.
  - Under a Sea stroke the bay's own ripples come with the dry tiles, a pop as in 5a-ii.
  - The cells keep the view beneath the stroke until the sealed chain's set is drawn whole; the dry tiles then take
    over, equal to it within `FINAL_TOLERANCE`.
  - An undo before the hand-off ends the live coast; a stroke begun while the last one's treatment is still worked out
    works the stored coast's treatment out itself.
  - A set the atlas cannot hold simplifies the frame, said, never blank.
- The guard: `LIVE_MAX_VERTICES` (4,000 vertices of the stored outline), and only where 5a-ii's treatment fits
  (`COAST_STEPS`): the bound is the smaller of the two.
  - An update takes about 0.3 s (release, 12 cores) on a default generated World (1,488 vertices) and 0.5 s at 3,326;
    a slower machine sees 1 to 2 s. The whole re-treat on large coasts is #513.
  - Past the guard, no live coast: the canvas behaves as in 5a-ii and says "Coast ripples follow when the pen lifts on
    a coast this large.", announced once.
  - 5a-ii's "redrawn when the pen lifts" stays only where no live coast is made (new land, the CPU path).
  - Live sets are counted with the coast treatments, checked before an update starts; a refusal for memory is said.
  - A Sea stroke erases every coast ripple under its coverage while wet, unchanged coast in open water too; they
    come back at the hand-off.
  - An undo, another map or the stored land gone ends the live coast; the canvas then stops asking for frames.
- `ui-egui` tests: fourteen `gpu_` tests in `tests/it/live.rs`. The pen-up replay test runs with the live coast off
  (5a-ii's half pixel) and on (the half pixel and the ripple ink's allowance; STATUS.md says why).
- `gpu`: `TargetRun::with_beneath` (consequence sets in a target's surface beneath its own tiles), in the compositor
  and `reference`.
- `region`: `GivenTreatment::of_treated` indexes a treatment already worked out (`work_out` uses it).
- `derive`: `GivenCoast::of_treated` gives a build a consequence set's treatment for an outline.
- Roadmap: R5.2 stays `[~]` (CO1b part B: the rough edge under the pen (#328) and the whole re-treat on large coasts
  (#513) are still to come).
