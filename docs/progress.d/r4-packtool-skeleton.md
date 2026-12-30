# The pack pipeline tool's skeleton: `gen` and `sheet` with a reference generator (R4.1, R4 P0)

- `pipelines/packtool` (`fantasymapcraft-packtool`): a new workspace member, the unshipped pack pipeline tool (a tool
  in the layer map; nothing depends on it). `gen` runs a theme's generators for a list of seeds and writes each
  candidate as a `pack` symbol file under `target/pipeline/`; `sheet` lays the candidates out on a numbered sheet at
  4× and map size, with box, footprint and anchor, and writes it as SVG and PNG through `render`, with an index of
  which candidate each number shows.
- The reference generator `reference.hill` (one World hill: ground, shade and ink fills from integer booleans,
  curves through `geom`, a seeded stream keyed by the generator's id) is the shape later generators take; the only
  theme is the built-in `reference` until theme files exist (L1).
- E1 on it: one expected digest of its candidates for seeds 1 to 12 on every target the gate runs; the same seed
  gives the same bytes; every candidate reads back through `pack` as written (canonical, inside its box).
- Not yet: the hand kit (P1), `check` (P2), receipts, ledgers, `accept` and `build` (P3), `cargo xtask assets` (X1).
  `cargo xtask cards` checks cards in `crates/` and `apps/` only, so the new card is not checked yet.
- Roadmap R4.1 stays `[~]`.
