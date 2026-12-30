# Land draws at its set width to both ends; Dry ends without a stub (R3.8, D60, D74, D80)

- `engine`: the development pack's Land-rough has no pressure → size dynamics. With them, the mouse's 24 px tapers
  took the radius from 20 px down to 8 px at both ends, a small round bead on a neck at the start and end of every
  mouse land stroke, in the dried body too (the knob the owner saw on "3", D74). Land now keeps its set width to both
  ends, with a full-width round cap. Recipe data only: `ALGORITHM_VERSION`, `HAND_VERSION`, the goldens and the
  conformance corpus are unchanged.
- `engine`: the development pack's Dry has no end taper (D80). On top of the mouse's 24 px out-taper, its 20 px end
  taper took the last pixels below the out-taper's round end, to the smallest size: a narrower stub, the "shoelace
  tip" the owner saw on "2". Dry now ends in the out-taper's round end at half its width. Solid-rough keeps its end
  taper (its ends draw as fine points). The mouse tapers are unchanged, and the conformance corpus still reads (it
  never painted Dry).
- `fantasymapcraft-feelrig`: the land end test also checks that a land stroke's start and end are at least as wide as
  its middle; a new test checks that a mouse Dry stroke's end never drops below the out-taper's floor.
- `testkit`: the rim pinch guard (a piece touching the rest at a point at the zone's rim is a pinch, not a part) drew
  its pinch from the owner's stroke #7 with land's old narrowing ends, which no longer pinches; it now draws a scripted
  scene that pinches at land's set width (a looping mouse stroke across a coast, at 4×).
- Roadmap R3.8 stays `[~]`.
