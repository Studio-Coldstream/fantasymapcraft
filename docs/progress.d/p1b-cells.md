# A region's cell index and a boolean restricted to the cells an edit touches, as a candidate (R3.9, P1b-O1)

- `geom`: `CellIndex` holds a region as linked vertices, keeps the vertices by cell and each edge in the canonical
  blocks of the grid lines it crosses (at most two blocks of each size), in tries whose depth is fixed by the cell
  size, so the edges near a few cells, and a cell corner's winding, are found without reading edges far away, however
  many share a cell or a block, and without probing block sizes used only elsewhere; a window with no edge near it is
  land or not by lookups, and a corner far outside the region is not land.
- `geom`: `restricted_boolean` computes a union, difference or xor in the cells the edit touches (plus up to two rings)
  and splices the result into the index. It never cuts an edge: the edges that cross the window take part whole and are
  closed outside it, and what cannot be closed or joined is refused. The whole-ring `boolean` is unchanged, and
  nothing outside `geom` uses the new path.
- `geom`: where a region's boundary touches itself the index pairs the edges by a rule of that vertex alone; the
  engine pairs them by the contour it traces first, which an edit far away can change, so the two paths are compared
  with the whole-ring result paired the index's way.
- `geom` tests compare the two paths bit for bit (rings, polygons, and the index a fresh build gives) on plan P1b's
  case list at every grid offset, over sequences of edits, on hostile regions, and count the restricted path's work on
  coasts of 15k, 60k and 250k vertices around the same window, on the coast's teeth and on a long edge that grows
  with the coast, beside 10 to 1000 remote long edges that share the long edges' cells and blocks, and beside a
  remote edge that brings block sizes 0 to 28 into use, counting the steps down the index's tries and trees.
- `geom/testdata/brush_corpus_stacks.txt`: the bodies of brush's region corpus, copied (geom cannot depend on brush).
- Roadmap R3.9 stays `[~]`: this is the evidence for risk K1's gate; the coordinator decides it, and owners are checked
  at the brush layer in P1b-O2.
