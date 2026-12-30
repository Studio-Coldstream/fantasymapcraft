# P1b O3: the outline in shared cell chunks (R3.9)

`brush-model`: an `Outline` holds each ring as shared chunks, runs of its vertices keyed by cell (cut where the ring
settles into another cell of 256 map units, and in every window of 256 vertices at the smallest hash) with the spans of
the edges that start in them, under shared content-keyed trees over each ring's chunks and over the rings, below an index
that is all a version owns alone
(D71's narrowed F1). It is read through views (`polygons`, `rings`, `spans`, `owners`, `edge_spans`, `bounds`);
`to_region` copies for what needs a `geom` region; `new_sharing` makes a version that shares every chunk, tree node and
ring an edit left. The serialized form (format 0 bundles and journal patches), equality, `Debug` and the semantic hash
are unchanged, byte for byte on a corpus (`engine/it::outline`). Readers adapted in `doc` (hash, memory walk over the
outline's nodes, skipping what it has seen, owner re-keying), `derive` (scan by chunks; a flat fill draws a copy), `region`
(`stack_apply` shares chunks; the edge, the tail's coast and the speculative outline read views), `engine` (re-keying,
the scheduler's holdings, reservations and edge comparison), `tools` (hit testing), `testkit` and the M0 harness.
On M0's 1,000 strokes the outline retained per step drops from about 2.3 MiB to under 20 KiB on the 15k coast; the
stack's entries, copied with every version, are now most of what a step keeps. E12's tests stay ignored for D3 and M1.
Goldens and `ALGORITHM_VERSION` unchanged. R3.9 stays `[~]`.
