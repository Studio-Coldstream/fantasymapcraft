# A large coast's ripples take half the time and far less memory

- The ink of a coast's ripples and hatching is put together in upright strips, several at once, and is the same to the last point
  (`geom`: `MultiPolygon::from_loops_beside`; `region`, `derive` use it). On a desktop computer with 12 threads, a map of 64,500 coast
  vertices shows its first whole picture in 3.5 s instead of 9.1 s, and is drawn again about 5.5 s after a wide stroke instead of 11 s.
- A land of 100,000 coast vertices gets its ripples, which it did not before. One of 150,000 and more
  is still drawn without them, and says so.

Crates: geom, region, derive, testkit. Roadmap: none.
