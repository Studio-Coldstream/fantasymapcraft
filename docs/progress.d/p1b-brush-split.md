# P1b 0a: brush split, move only, into brush, marks and region (R3.9)

`brush` (L4) keeps the stroke geometry (capsule, spine, dynamics, chain, body, the Hand adapter, `BrushError`); the
lattice looks (noise, look, sampler, store, contour, fit, tile, dry, compose, sealed) move unchanged into the new
`marks` (rank 42), and the region target with its consequences (stack, speculative outline, rough edge, tail, water
line) into the new `region` (rank 44), its `edge.rs` split along its seams into `src/edge/`. Paths change only by crate
(`brush::X` to `marks::X` or `region::X`, `brush::region::X` to `region::X`); consumers' imports follow (`derive`,
`engine`, `gpu`, `testkit`, the CLI's example, the feel rig). Tests move with their code; the region vectors move to
`crates/region/testdata/`. Layer map, AGENTS.md tables, the determinism scan's geometry list and three cards updated.
R3.9 stays `[~]`.
