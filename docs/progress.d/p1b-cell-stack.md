# P1b O4b: the land stack, the speculative frame and the tail work in the cells a stroke touches

R3.9 (P1b-O4b, the second half of O4, D102). `region`'s new `stack_apply_in` applies an entry's body in
the cells it touches on a carried cell index: `geom`'s restricted boolean, its change read back as
stretches of boundary (`restricted_edit`), found in the outline through boxes the trees now keep, owners by
the whole-ring rule over the edges the change touched, the new rings spliced into the chunk trees
(`Outline::splice`, its first caller) and polygons settled near the change. It equals `stack_apply` bit for
bit, owners included, at every grid offset of the K1 gate (E2), keeps the outline outside a stroke's body
as one edit would after a hundred (E3), changes nothing outside the influence bound (E4, the stack's part),
and its work per edit follows the cells, not the coast (E14's counters, with what is read down the
outline's trees growing with their height). The speculative frame and the tail worker use it, the index
built once a stroke or handed on from the object's last stroke and carried. `TailWorker::retained_bytes`
is what the engine charges for the worker (#74), and the index kept between strokes is charged and
gives way first. #161 (uncounted ring skipping in the splice) fixed; #155 (the owner-carry line index built from
the whole outline) fixed on the cell path only (open for the whole path, used at seal). New conformance case `coast-append-across-cells` (E13).
Crates: `geom`, `brush-model`, `region`, `engine` (scheduler), `testkit` (case). No change to format
bytes, the semantic hash, goldens or `ALGORITHM_VERSION`.
