# River mouths cut the coast treatment's ink, not its shallows (R5 CO1b part B2 step 2, D189)

- `derive`: a river mouth (or source) at water cuts a region's ripples and hatching as it cuts its
  water line, through the same clip, with or without a water line in the look (the mouth's reach
  now covers the outer ripple and the hatching's far edge, unless `LeaveOut` leaves treatments
  out). Where a mouth cuts the coast, the treatment is drawn as two groups in the same order: the
  shallows unclipped (their tint runs on into the mouth), then the marks and ripples clipped.
  Past the water line's reach the cap flares by `MOUTH_FLARE`, and it stops short of another
  shore of the same coast ahead of it, so a narrow bay or lake keeps its far shore's lines
  (islands were already safe: each coast has its own masks): lines at a distance where the two
  shores are equally near (weighted by their angles), less a margin for the ink's reach and the
  near coast's stray; hatch marks, which run out past a bay's middle, the hatching's reach from
  the far shore. The far shore is looked for in the coast's whole region, so a tile cuts as the
  whole map does. A cap stopped short is reported (`MouthsUnbroken`). This shortens a
  water-line-only look's caps into narrow bays too (before: half way), and mouths are now looked
  for on looks with only a coast table (no new notice without a river at water). The coasts are
  indexed near the rivers' paths and the caps' lines, not their bounding box; a long edge's test
  against them is charged, at most the lesser of its length in coarse cells and their count.
  The far shore's direction and stray are taken over a stretch, not from the one edge struck, so
  a jagged far shore does not stop the cap at once. `drawn_whole` reads and charges the whole
  crossed region on every tile a cap crosses; a cap's lines run to `2·out − near`, so a far shore
  beyond that is not seen. Lists without a
  mouth, and caps of looks whose reach is the water line's with no far shore within it, are
  unchanged; the goldens hold.
- `render`: no code change; an export test shows the gap in PNG pixels and the SVG's clip.
- Roadmap: R5.2 (CO1b part B) moves; nothing flips.
