# A town's streets cross water on bridges, and piers run out into its harbour

R6 C8 (N-C-11, D256's examples), part one: bridges and piers; the numbered key of places and a name with a pointer line are still to come.

- `lines`: `bridge`: where a line crosses water (wet runs by arc length, how steeply), a street's bridges (deck, parapets turned out as wings, shadow on the water), and `strip` for a pier's band.
- `derive`: a main street, street or alley over the town's water is drawn as a bridge, worked out from the street and the water each build, so it moves with them and every tile draws the same one; one that runs along the water, ends in it or crosses more than 200 m is said (`Notice::NoBridge`).
- `tools`: `surface.pier` builds a pier from the shore into the water, a quay named Pier, with an optional head; refused with a reason when it misses the water, starts out in it or comes ashore again. Rows and quarters keep off bridges.
- `ui-egui`: a Pier tool on the Water tab, its width and head on the context bar.
- The review of #863: `lines::bridge::Water` indexes the water's edges in a grid, so a street reads only the edges near it (a street edit on a capital of 1,512 street pieces and 2,096 houses with a river: the bridges' share fell from about 46 ms to about 15 ms); a street from the bank is bridged, one along it is dry, one of a point has none; `town_bridges` is charged to a `Work`, stops when cancelled, skips streets that miss the water, and refuses rather than leaving out, so houses stay as they were and say why; `Notice::NoBridge` says each reason in a sentence of its own (`NoBridgeWhy`); a pier checks for cancel before its booleans, and its head slider reaches the command's 200 m.
- Roadmap: R6 City mode stays `[~]`; C8 is part done (bridges and piers; the numbered key and pointer names wait).
