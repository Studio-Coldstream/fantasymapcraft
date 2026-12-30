# realm.split names a hole crossing at a pinched lake (#204)

`tools` now recognizes the clockwise inner loop at a repeated boundary vertex when a
lake touches the realm's outer edge at a point. Previously its surrounding face was
one positive-area cycle on both sides of the cut, so it missed the separate hole-cycle
diagnostic and fell through to the corner advice. Such a refused crossing now uses the
existing hole-crossing message. Face assignment and acceptance decisions are unchanged;
inconsistent sub-edge sides from near-corner rounding still name the corner.

A command regression creates the pinch by merging two valid realms, checks crossings
including one starting at the pinch, and checks that refusal leaves the map unchanged.
It failed with the corner message before the fix. A second test moves two hooks across
the lake by a quantum or two in seeded directions and checks that each still names the
hole, never a corner, and leaves the map unchanged; it too fails before the fix. A
one-off seeded 5,000-cut sweep against the old implementation found 2,708 accepted,
2,292 refused and zero changed decisions; it is not kept as a test.

Crates: `tools`; R5 LI2 exact realm cuts. No roadmap checkbox changes.
