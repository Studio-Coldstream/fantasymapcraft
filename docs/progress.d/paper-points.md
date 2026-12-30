# The CPU renderer spends a fifth less on a tile of aged paper

- `render`: points are brought to pixels by way of `i64` where they fit, a ring nowhere near the target is left out by its bounds, and a clipping pass that would change nothing is not walked. The picture is the same to the byte. A 256 × 256 tile of the "old and ragged" paper takes about 20 % less at every zoom (#800).
- Roadmap: no item moves; #800 stays open for the rest of the paper's cost.
