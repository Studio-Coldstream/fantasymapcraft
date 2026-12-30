# New maps name one pack, Basics, for brushes, papers and plain letters

M3, before the map format is made final: what a map names has to be kept for as long as maps are read.

- `packs/basics/`: the brushes of the Beach, Ragged and Rocky shores, the plain, aged and rolled papers, and the plain letters of names whose own
  pack is not here; the same as in the built-in `development` and `shores` packs, so nothing is drawn otherwise. It has a ledger, and packtool's kind table
  has rows for brushes and papers.
- `tools`, `engine`: a new map names `basics` and neither of those two, is offered their papers and brushes no longer, and is refused them by name. Maps that
  name them are as they were, and both stay loaded. The ink brushes `solid-rough` and `dry`, which only agents could use, are so not to be had on new maps.
- `ui-egui`: the Rocky shore paints with `land-rocky`; papers come from `basics`, on older maps from the pack they came from.
- `derive`: the plain letters are those of `basics`.
