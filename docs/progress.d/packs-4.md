# Sea monsters, animals, fantasy creatures, great landmarks, slender conifers, hatched mountains and paper walls in the packs (D294, D300 to D302, D305 to D308)

- `packs/world-parchment` version 11 and `packs/world-pencil` version 12: 98 more drawings each, accepted with owner receipts, and the walls
  of bridges, mills, castles and houses in the paper's colour, so they stay pale on coloured ground. A map drawn in either look shows the new
  walls. Slender conifers and hatched mountains can fill an area.
- `packs/world-marker` version 2, and both packs above: names of water have an outline a third as wide.
- `tools`: names for every new kind of symbol, and other words to look for one by (a sea serpent by Nessie, a watcher by eye or wheel); a sea
  monster placed without a layer goes to Finish, over the sea, as the compass does.
- `ui-egui`: three groups after Ornaments on the Symbols sheet, Sea monsters, Animals and Fantasy creatures; animals and creatures go to
  Terrain among the trees and hills, landmarks to Places. The Mountains brush has Hatched beside Low, the Forests brush Slender beside
  Open; a kind no loaded pack has is greyed and says why. Where the longer bar does not fit its one row, the size goes without its unit
  and then the density without its slider. No older brush, fill, dressed or generated map draws the new kinds.
- `packtool`: its card's history is in a STATUS.md.
- `packtool`: `pencil.settlement` may say `walls = "paper"` too, and the Pencil theme says so for its hamlet, village, town, city, walled
  town and temple: houses, walls and towers are pale on coloured ground, the ground inside a town's wall is not.
- A map that names a building by its exact drawing from before the paper walls shows the building as it is drawn now, said once, instead of a
  placeholder: a pack's ledger can declare that a drawing takes the place of the earlier one (`pack`: `replaces`, `apart`;
  `packtool`: `pipelines/redrawn/`). `tools`: `symbol.renew` has the map name its symbols as they are drawn now; `ui-egui`: the notice offers it.
- The program carries World Marker's ledger, without which every symbol picked by name from Marker 1 was lost, and a test holds every pack
  to every content of it the program has carried.
- `ui-egui`: a long name under a symbol's tile takes two lines.
- `tools`: the packs the program carries are read at once, each on a thread of its own, so the program starts sooner than before they grew.

No roadmap item moves.
