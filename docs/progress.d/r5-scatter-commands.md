# R5 SC4 scatter commands: fill, preview, update, rederive and spray, with stamps

`tools` gains `scatter.fill` (symbols from a weighted mix filled into a polygon, a lasso or an object's area, at least a
spacing apart, optionally kept on land and off or on other shapes), `scatter.update` (a fill's area, mix, settings,
sources or seed changed, its symbols placed again), `scatter.rederive` (placed again on what its area object and
sources are now: the manual form of AD1's adaptive fills), `scatter.spray` (symbols in a band along one stroke, its
samples conditioned by the Hand) and `scatter.preview` (any of the four without changing the map: counts, a digest of
what would stand, the instances, and a stamp). Keep with the stamp commits what was shown, or is refused with
`base_changed` when the land, the fill, its instances, its sources or the packs changed. Re-deriving keeps every
instance the change does not reach, pins and hand edits, and `object.delete` of a fill's instance now leaves a
tombstone so its place stays empty; `object.list` and `object.describe` mark it (`tombstone: true`), deleting it
again clears it, and deleting a fill clears its tombstones. Each edit is one undo step; locks refuse by name (D54);
every value is bounded before work, the shapes a fill reads to keep to and off included.

`doc` (D110): `FillArea::sources`, an area's source object and the shapes a fill keeps to or off, stored by reference
(object, layer or core layer ids with a role), additive, so maps written before keep their bytes and hash; re-keyed
ids leave them sorted. The
preview stamp gains an optional digest of bulk reads (`ManyRead`). `doc`'s object insert no longer collects every id
of the map for content that owns none (about nine times faster for large fills).

Advances R5.1 (SC4; E3.2 and E3.3's command half). No roadmap checkbox changes. The editor's symbol brushes, ghosts and
lasso fill are V5's; nothing re-derives on its own until AD1. Crates: `doc`, `tools`, `scatter` (card), `stroke`
(card), and test helpers in `engine`, `format` and `packtool`.
