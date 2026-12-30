# An old landscape's drawings in the packs, a green for grass on Battle maps, and loose props that fill an area (D313 to D315, D327)

- `packs/world-parchment` version 12 and `packs/world-pencil` version 13: 36 more drawings each, accepted with owner receipts. Fine low
  mountains and pines can fill an area.
- `packs/battle-stone-and-timber` version 6: the deep muted green its grass was drawn in, as a stand-in, is its own now (D327); barrels, boulders, crates and sacks can
  fill an area as rubble does. Its record of earlier versions begins, so a map that names a prop by its drawing keeps it.

- `tools`: names, and other words to look for one by, for `settlement.village.close` and `.town.close`, `terrain.mountain.low.fine`, `tree.pine`,
  `landmark.dam`, `.arches` and `.keep`, `ornament.compass.star`, and `ornament.corner.stepped` with `.stepped.double`. `finish.frame` has
  `corner_kind`: leaves, or stepped lines that go with the frame's own and follow it when its style changes. A map's present frame stays as it is.
- `ui-egui`: Fine beside Low and Hatched on the Mountains brush's bar, Pine beside Branching (Open before) and Slender on the Forests brush's. The kinds are
  one choice now, named Kind, the usual one among them and marked at the start; their small pictures are of drawings that tell them apart. The Scale bar and frame sheet asks for the
  kind of corners first, None, Leaves or Stepped, and shows only the drawings that go with the frame.
- `pack`: a Battle palette may paint `green`, for its grass, and `packtool` holds it as it holds the floors: apart from flagstones, water and a prop's
  wood in every view of colour and in print. To who sees no red or no green it may be the timber's colour, told by the tufts and the boards, while each
  has a print pattern of its own. That, stone props on grass and a pool's bank on it are shown with their numbers, not held.
- `derive`: the tufts on grass are darker and lighter, so they tell it from boards at ordinary zooms.
- `tools`: on a Battle map a prop placed by hand takes its room before every fill, one of its own kind too; only rubble lies on rubble.
- `tools`: barrels, boulders, crates and sacks have a spacing of their own when none is given, as mountains have: 100 % is a full store,
  and a lower density thins it out from there. Rubble is as before, and fills already made keep their spacing.
- `packtool`: the stepped corners for a double frame are a slot of their own, `ornament.corner.stepped.double`; the drawings are the same.

No roadmap item moves.
