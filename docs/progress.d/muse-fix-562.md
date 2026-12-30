# lines: card corrections and the tests the audit asked for (#562)

- Crate: `fantasymapcraft-lines`. The card now names `route_spans`, `MAX_SPAN_SEGMENTS` and
  `curved_route`, scopes invariant 2's hole-freedom to version 2 and the seeded sweep, invariant 3
  to the outline staying canonical, invariant 5's casing claim to a casing at least as wide as its
  fill, and invariant 6's step-limit claim to lines needing no extra samples; `src/curve.rs` and
  `tests/it/junction.rs` join Read first. One river module-doc sentence drops its no-gap claim,
  which version 1 does not keep. New tests guard the `CurveSamples` refusal by variant, smooth
  dashes' arc-length spacing and butt ends, `curved_route` without smooth equalling the straight
  route, and smooth spans and routes in the hostile sweep. No roadmap item changed.
