# R5 AD1c adaptive fills re-arrange locally: a window around what changed, and forests that keep off each other

Moves R5.3 (symbols and scatter brushes) and R5.4 (rivers, roads, regions); no roadmap item flips.

`scatter` gains `rederive_within`: the whole fill's plan worked out in a window around where an edit changed the mask
or the instances, closed by two rules over the instances kept by hand (by the cell they stand in and by their slot's),
growing by a radius around what stands near its edge, falling back to the whole fill after four growths or past the
whole fill's cells; and `Clip`, a shape read for a window, exact inside it. `engine`'s dependents carry where an edit
changed what each reads (`Candidate::dirty`), and mark one an unlock left stale (`Dependents::unsettle`). `tools`
bounds that change by a painted region's chunks (anything else whole, a route by design: how far its band's boolean
carries a change is not bounded yet), reads the sources for each window only (a painted region by its chunks), and keeps
every adapting fill what deriving it whole gives: hand edits of its instances now re-arrange their neighbourhood in
their own undo step, on an adapting fill only (D129). `doc` gains `FillArea::settled` (bookkeeping, not hashed): a
window works only on a fill marked settled against its footprints; an unlock clears the mark, and an unmarked fill
derives whole on its next adapting edit, or at once when what it reads changed in the same edit. A cycle of fills whose areas are their own (two forests keeping off each other) keeps adapting
(#224); other cycles are refused and switched off, saying why. A coast edit's window work is the same at 15,000 and
250,000 coast vertices. #225 is not met by locality alone: staging each fill's patches dominates large cases.
