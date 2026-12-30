# The §3.6 transaction clauses with strokes: Committing held, one gesture over several objects, locks, semantic reads, pending over MCP

- `engine`: `Session::begin_commit` takes the oldest pending transaction into `Committing` (its stored result final,
  its command assigned, not withdrawable) until the next commit writes it. If the journal took records in between, its
  command moves to the next `Seq`. Undo of a `Committing` stroke waits for its outcome, then reverts it.
- `engine`: one stroke can write several objects (HP-13 F4). `StrokeEvaluator::also` names the other objects and
  `paint_also` paints them, each under an entry id derived from the stroke's. The stroke's tags, its rebase and the
  scheduler's waiting set cover every object it paints; a choice of objects made from the map reads the whole map, so
  any change beneath the stroke makes it choose again. Its other objects are refused at seal when locked. No brush
  uses this yet. A transaction held in `Committing` has its re-keyed map counted by the memory walk.
- `engine`: a stroke on a locked object or layer (D54) is refused at pen-down and whenever it is staged.
- `engine`: `brush.stroke` on an existing object reads that object alone, not its core layer, so an agent's stroke is
  not computed again when new land comes into that layer. A pending transaction's writes count as its reads on a rebase.
- `engine`: `Session::with_workers` bounds how many scheduler jobs run at once (the host gives its core count); results
  are unchanged.
- `mcp`: a call admitted behind a stroke still being drawn in the same session is answered `pending`, not refused and
  not saved, and commits after the stroke. Its notice names its transaction, says the outcome will be in the map's
  history under it and that calling again admits a new edit (retrieving the outcome through MCP is issue #124).
- Tests for the P1b plan's §4 rows 1–7, 9, 12 and 14 are in `engine/it::txn`, `engine/it::schedule` and `mcp/it`. They
  include a durability case for a stroke sealed while another is `Committing`.
- Roadmap: R3.9 P1b-T1.
