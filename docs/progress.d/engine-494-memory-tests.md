# The engine's memory binary: the thousand-strokes test computes its models at the end, on every core (#494)

- `engine/memory::a_thousand_strokes_undo_to_the_start_within_the_history_cap`, the binary's critical path, no
  longer works out §5's model of each step right after the stroke: `m0::Run::model_later` leaves the models to the end
  of `Run::appended`, which computes them on every core from the steps History still holds. A step's model depends
  only on its two map versions, which History keeps unchanged, so the figures and what the test asserts are the same;
  the harness refuses to compute later if History dropped one of the session's steps. Inputs are unchanged (1,000
  strokes on the 60k coast, 1,000 undos).
- Crates: `engine` (tests only). Roadmap: none.
