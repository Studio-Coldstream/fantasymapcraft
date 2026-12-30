# Clustered settlements, ten low mountains, dry and bare trees, a compass with letters and a corner ornament in the packs (D288, D289), and frames with corners (D290)

- `packs/world-parchment` version 10 and `packs/world-pencil` version 11: 34 more symbols each, accepted with owner receipts that cite the
  sheets the owner approved, redrawn byte for byte. Dry and bare trees can fill an area; the Forests brush draws only what it drew.
- Low mountains are one kind with ten drawings: each pack's theme gives `terrain.mountain.low` the six new shapes beside its four. A map
  with low mountains placed by kind shows them drawn from all ten; symbols picked by exact drawing keep theirs.
- `pack`: a pack asked for a slot in another pack's look gives what its own themes give that slot too, so a Marker map's low mountains are
  drawn from all ten as well.
- `ui-egui`: words for every part the new symbols paint, their places on the Symbols sheet; `tools`: their names.
- Frames can have an ornament at their corners: `doc` stores it (`FrameCorners`, only when chosen, so other maps keep their bytes and
  hashes), `derive` draws the look's drawing at each corner, turned, as large as the frame asks, the frame's lines stopping short of it, `finish.frame`
  takes `corners` and `corner_seed`, and the sheet "Scale bar and frame" offers None and Ornament. Marker borrows Parchment's, and says so; a
  City map has none to offer yet, and says so.

No roadmap item moves.
