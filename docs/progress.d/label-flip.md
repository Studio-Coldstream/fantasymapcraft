# A name along a curve can read the other way

A label's `flip` was stored in the map and reported as not drawn. It is drawn now: the letters run the other way along the
curve, upside down, whichever way the curve was drawn. Saved and ignored, it would have changed old maps the day it was
drawn, so it had to be settled before the map format is frozen (R8 F1).

Crates: `text` (`Anchor::Curve` has `flip`), `derive`. Roadmap: R8.
