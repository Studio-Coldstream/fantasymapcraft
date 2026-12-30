# `scatter`: cell-keyed seeded placement that stays put, sprays, and re-derivation that keeps slots, pins and tombstones (R5 SC1)

- New crate `scatter` (L4, rank 40, on `base`, `geom` and `doc`): a fill area's instances from darts in lattice cells
  anchored to the map's origin, each placed and dressed by a hash of the seed and its slot key; conflicts settled in a
  fixed number of rounds by hashed priority (no two instances closer than the spacing); density and edge falloff by
  hashed rank (raising the density only adds); weighted mixes, size and rotation ranges, mirroring; footprints kept on
  land and off shapes to avoid. Every instance farther than the stated radius from an area edit keeps its slot, symbol
  and transform. Sprays along a spine, adapting vectorcraft's arc-length frames (`third_party/vendored.toml`). Re-deriving
  matches a fresh fill by slot: pins, tombstones and hand edits kept, stranded overrides reported. Every parameter
  bounded before work; a hostile and limits sweep.
- `packtool`: the `scatter_sheet` example draws the crate's review sheet and prints early timings.
- Roadmap: R5.3 moves (E3.2's placement); commands (SC2, SC4), drawing (SC3) and recolour (SC5) follow. HP-05's
  solution note is in the private plan.
