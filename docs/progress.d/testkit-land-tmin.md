# Conformance: land tiles get the marks' T_min hold (B.3 item 4)

- The harness's land tile model (`conformance::consequence::LandTiles`) now holds a tile wet for `T_min` after it
  changes state, as the marks' swap model has since #96 (decision D85): a tile the zone near the pen leaves less than
  `T_min` after its last change stays wet, and after seal the held tiles dry in frames of their own as their holds
  pass. Marks and land share the hold (`Holds`). This removes the land-rough B.3 item 4 flips on owner strokes #4 and
  #20 found by the C1 practice run.
- Crates: `testkit` (card updated). Roadmap: C1's land-rough B.3 item 4.
