# Coast treatments in a window: an edit's change reach, `treat_in`, metered styled sets (R5 CO1b part B2 step 1)

- `region`: `CoastTreatment::change_reach` (how far an edit's change to the treatment reaches,
  derived stage by stage in `src/treatment/mod.rs`; about 364 map units for World Parchment's
  ripples) and `ink_reach`; `treat_in` works a window's treatment out from the land cut to the
  window grown by the change reach (checked, falling back to the whole coast when the check or
  the long-edge guard fails), the same bits inside the window as the whole coast's, its work flat
  on 15k and 250k-vertex combs; a coast at the map's edge is cut there in a window instead of
  refused. A consequence set grows each edit's area by the change reach and has metered forms
  (`derive_styled_metered`, `next_styled_metered`); it still derives the whole treatment.
- `derive`: a build treats each region's land with `treat_in` over its region, so a tile pays
  for the coast near it; whole-map builds are unchanged. `LeaveOut::CANVAS` is unchanged.
- Roadmap: R5.2 (CO1b part B) moves; nothing flips.
- Review round (#503): a vertex on a grid line is an anchor, so a smoothed piece never leaves its
  cell (the rough-coast corpus hash moved); the change reach follows a treatment's longest slanted
  copy edge (`Treated::long_edge`, `change_reach_over`), since pieces that line up exactly merge
  into one edge; `treat_in` keeps only the window after a fallback, draws nothing for a window
  meeting the map along its edge, meters its reads of the coast and draws a coast at the map's
  edge to the edge under wider limits; a set groups by `changed_in` areas and reports an axis
  edge cut short only where its end moved.
- Review round 2 (#503): `Treated::long_edge` measures every region the treatment reads or makes
  (offsets that line up exactly merge into long edges too), and a window falls back when one is
  long; `treat_in` charges its read of the land before taking its bounds.
