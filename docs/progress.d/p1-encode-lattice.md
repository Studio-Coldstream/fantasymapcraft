# gpu: a refused wet update leaves the overlay as it was

- `WetOverlay::encode_lattice` keeps a fresh overlay's lattice only once its mirror has taken the update's pages, so a
  refused first update no longer turns the overlay into a lattice stroke (decision D76 E, the P1-X finding).
- `PageMirror::sync` makes its page table before it writes a page or changes its layers; `encode_land` replaces the kept
  factor table only once the frame is accepted.
- Crates: `gpu` (card invariant 3). Roadmap: R3.8 (P1-X follow-up); no item flips.
