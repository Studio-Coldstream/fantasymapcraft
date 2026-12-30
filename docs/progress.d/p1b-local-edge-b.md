# P1b O4c-b1: a region's edge state in trees that mirror the stored outline's (part 2a of O4c)

R3.9 (P1b-O4c, part 2a of O4c: O4c-b1; O4c-b2 makes the edge derivation's passes local, O4c-c hands the committed
edge to the tail worker and measures §5's budget, #75). `brush-model`: `Outline::compare` and `Comparison` (two
versions compared through the nodes they share, by address, never below a shared node; its cost charged per node
looked at), the comparison `OutlineCells::carry` used privately, now public and its first user; with the tree reads
under it (`Outline::ring_tree`, `RingNode::chunk_tree`, `Tree::children`, `Tree::key`; `Tree::height` kept with each
node); `runs` of a ring both versions hold is one shared run, read no further. What a derivation's comparison read
is `EdgeStats::compared_nodes`. `region`: the rough edge's
state is a tree per ring that mirrors the stored ring's chunk tree, one derived chunk per stored chunk (its samples'
displacements before validation and its detailed points), in place of O4c-a's chunks cut on the detailed points and
the cache's map of displacements by piece. A derivation finds the derivation before's chunks through the comparison
and keeps every chunk and node that came out the same as the same allocation; `DetailedRing` is a view of that state
(the canonical start from the chunks' sums, from whole rotations when the smallest point occurs twice; rings given
back as stored read the stored ring). The passes still run over the whole outline. `engine`'s scheduler counts the
edge state's allocations once each, and the stored outline it was derived from. No change to format bytes, the
semantic hash, goldens or `ALGORITHM_VERSION`. Crates: `brush-model`, `region`, `engine`.
