# Conformance judges coast treatments under B.3a: the coast-ripples and coast-shallows cases (R5 CO1b part B2 step 4)

- `testkit`: a new-coverage case file may carry a look's `coast` table (optional; the existing cases are unchanged
  and judge the water line alone). B.3a's consequence layer (`conformance::consequence::Layer`) derives its sets in
  the case's `region::SetStyle` (`derive_styled` / `next_styled`, the treatment seeded and detailed as `derive`
  does it) and draws each tile and the untiled reference by `derive::coast_items` under the water line
  (`draw_set`, `set_tiles`); its no-spontaneous-change check allows the style's change reach
  (`LayerStyle::change_reach_over`: the treatment's `change_reach_over` the sets' longest slanted edge, or the
  line's reach) and a pixel; the settled frame is held against the painted builder's consequences in the case's look.
  A case asking for a treatment whose layer drew none fails B.3a. Two new cases: `coast-ripples` (World
  Parchment's three ripples; a bay between a cape and the stroke closing into a lake on a tile corner) and
  `coast-shallows` (four translucent bands and a hatched shore; an opaque cape and an eraser's inlet across both
  tile borders). `coverage::coast_cases` (and so `fmc-conformance`) refuses a corpus without them or with one
  whose table is missing or lacks the part it exercises. The tolerances are B.3a's, unchanged. The spontaneous
  radius is region's proven bound, `change_reach_over` (364 map units for the ripples, 346 for the shallows case):
  about 65 times the distance these cases' edit really reaches, and no known edit reaches more than about a fifth of
  it (0.22, region's slanted-coast cases). So the conformance cases check it only from below (at the water line's
  reach they find spontaneous tiles in both cases, which is why the radius had to widen), and a mistaken widening
  would be caught only in review or by a tighter bound in region.
- Roadmap: R5.2 stays `[~]` (CO1b part B: the conformance cases are in; the live GPU canvas's run is step 5).
