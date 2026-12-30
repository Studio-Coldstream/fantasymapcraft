# A tile pays for the realms and coast near it, not the whole map (#337)

- `derive`: a build works out a realm's area only when its intent comes within the land's margin of the region,
  against the land around the realm (`land::around`: the coast cut far enough out that every edge near the realm is
  whole, checked; the same bits as the whole land), and a region's water line only when an edge of its coast comes
  within twice the line's reach of the region. Nothing drawn changes; a tile's list at 250k stored coast vertices
  falls from about 4.4 s to about 70 ms (`examples/v2b1_hits.rs --tile-only 1`).
- `render`: a test that every tile draws what the whole map draws there.
- `fantasymapcraft-cli`: `v2b1_hits --tile-only 1`.
