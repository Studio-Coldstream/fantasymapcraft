# P1b-O4a: brush-model and geom — splice into the chunk trees, a carried cell index (R3.9)

- `brush-model`: `Outline::splice` makes a new outline version from the one before and what an edit replaced (rings
  as runs of old vertices and new vertices; rings made, lost, split, joined and turned to a new canonical start;
  holes made, filled and moved; owner spans), reading only near the change: chunks are cut again within a window of
  where pieces meet, trees are rebuilt along the paths to them (`src/outline/seq.rs`), rings are placed by binary
  search. It is the outline `Outline::new` makes, node for node, on the outline corpus (format 0 bytes and semantic
  hash unchanged) and seeded edits. Trees keep sums per node (vertex counts, smallest vertex, area, outer rings).
- `brush-model`: `OutlineCells`, a `geom::CellIndex` carried with the outline version it describes (a cache keyed by
  version, never stored) to any other version by what differs, equal to a fresh index after edits, undo and redo.
  Splice and carry work stays flat across 15k, 60k and 250k-vertex coasts (counters, not timings).
- `geom`: `CellIndex::replace` (the index changed by the edges that went and stretches of new boundary) and a
  constant-time `CellIndex::heap_bytes`; `GeomError::Mismatch`.
- Nothing in `region` calls them yet: P1b-O4b moves the stack, the speculative frame and the tail onto them. Roadmap
  R3.9 stays `[~]`.
