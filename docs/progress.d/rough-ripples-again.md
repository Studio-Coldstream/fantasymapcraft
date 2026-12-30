# A large coast is finished in half the time after a wide stroke

- After a stroke the ripples of the rough coast are worked out again only near the stroke and joined to those before it, as those of the
  smooth coast already were (`derive::GivenSet::again_within`, `ui-egui`'s `canvas/edges.rs`). The result is the same to the bit.
- The water line round a coast is worked out on several threads, in the canvas and in the engine (`region::water_line_beside`).
- On a map of 64,500 coast vertices the picture on screen is finished 1.5 s after a wide stroke ends, where it took 3.0 s (medians of twelve
  strokes, on a Ryzen 9 5900X with other work running); the navigator's small picture follows about half a second later. At 18,000 vertices
  there is no difference.
- `canvas_budgets` no longer tells strokes past the sixteenth as refused; the scorecard says what the speed runs of 19 December measured.

Crates: region, derive, engine, ui-egui. Roadmap: none.
