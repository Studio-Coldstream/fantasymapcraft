# Ripples come back sooner after a stroke, and large maps get theirs

- The lines of a coast's ripples are worked out side by side (`region`). On a desktop computer, a map of 18,000 coast vertices shows its first
  whole picture in 1.2 s instead of 5.8 s, and is drawn again 1.5 s after a stroke instead of 2.7 s (the slowest of eight: 2.5 s instead of 8.9 s).
- A map of 64,500 coast vertices gets its ripples. They were left out, and said to be: the steps a treatment may take counted what each
  operation might have made, not what it made (`region::Meter::settle`, `derive`). They take about 10 s there after a wide stroke.
- Not yet: a single land of 250,000 vertices is still drawn without ripples, and says so: they need more memory than one coast may hold.

Crates: region, derive, ui-egui. Roadmap: none.
