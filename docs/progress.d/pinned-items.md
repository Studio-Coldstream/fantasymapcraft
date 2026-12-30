# Maps outlive a new version of their packs: symbols picked by name, changing look, papers (#992)

A symbol placed, or named in a fill's mix, by its exact drawing is stored with the exact pack it came from. When only a newer version
of that pack is loaded, it is now drawn from there if the newer pack's own record says that the drawing is the same: the same
symbol, placed as large, painted alike by its own pack. Otherwise a marked placeholder stands there as before, and its notice says why. The map's own reference never
changes, no map is written differently, and the order in which packs are loaded decides nothing.

On a map whose pack version is not loaded, the looks of the loaded version are offered, the map's own marked, and one chosen is applied
as on any map: the map then names the loaded version, which is said, and undo brings the old one back. A paper is set and a symbol
picked from the loaded version too. Symbols and names that come from such a version of a pack beside the look's are said once.

- `pack`: `resolve_item`, the one rule; a ledger lists every content its pack's earlier versions had (`[[earlier]]`), for each symbol the
  first version with the same drawing (`since`) and for each content what it had otherwise (`other`). The record is its author's word,
  as invariant 1 says; two that disagree are neither taken.
- `packtool`: `build PACK --base REV` derives the record from everything REV's history holds, and `check` and `assets` with `--base` hold
  the ledger to it, a merged one too. Other content under a version REV has is refused: raise the version. So is a shallow clone.
- `packs/world-pencil` 9 and `packs/world-parchment` 8 record the versions merged before them. Pencil's trees count from version 5,
  which made them smaller. City and Battle packs get the record with their next version.
- `derive`, `tools`: drawing, picking, `symbol.used`, fills, sprays, swaps and landmarks ask the one rule; a placeholder for another
  version has words of its own, and so have two that disagree. `Notice::OtherPackVersion` is the packs' beside `OtherLookVersion`.
- `engine`, `tools`, `ui-egui`: `paper.set`, `paper.list`, `look.list`, `look.apply`, `symbol.place` and the Look sheet, by
  `derive::listed_pack`: the version the map lists while it is loaded, else the newest.

No roadmap item moves.
