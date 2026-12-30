# P1b O4c-c: the land's committed edge handed to the stroke's tail worker (part 3 of O4c)

R3.9 (P1b-O4c, part 3 of O4c). `engine`: an open land stroke's worker is made with the edge of its object's look
(`TailWorker::with_edge`), so its first result is derived from it locally instead of through the whole outline, the
same bit for bit. The worker is charged what it holds alone; the edge it keeps for its next derivation is counted by
address with the speculative outline it pins, once beside the results and the look, and released first for room when
that frees anything. `region`: `TailWorker::with_edge`, `edge`, `release_edge`; the nesting ray's cap counts chunks
with nodes, each checked before it is read (#206). `testkit`: the conformance run hands its committed edge over as
the engine does. An edge stays charged while its worker is out in a job. Under §5's protocol (20 + 200 strokes, three runs pooled),
`TailWorker::compute` p95 with one worker is 6.56 / 6.60 / 6.91 ms at 8k, 14.4k and 60k stored vertices (main's
reference 30.2 / 50.7 / 244.0 ms), and 14.08 ms with 24 workers at 8k; 24 workers at 60k is still to be measured, so
#75 stays open. No change to format bytes, the semantic hash, goldens or `ALGORITHM_VERSION`. Crates: `engine`,
`region`, `testkit`.
