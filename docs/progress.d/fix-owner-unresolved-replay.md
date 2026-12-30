# region: the kept piece of a cut edge split beyond the dirty area keeps its owner

`region` (R3.9, P1b): `stack_apply` refused an edit (`OwnerUnresolved`) when the kept piece of an edge the body cut
was split beyond the dirty area, where its slightly changed slope now crosses its own ring at a vertex less than a
quantum away. That part is now resolved from the sources like the rest of the piece. Found replaying a deep edit
(P1b-O5's experiment); test `region/it::ownership::a_cut_edge_split_beyond_the_dirty_area_keeps_its_owner`. The same
input shows P1b-O1's restricted boolean holding another region than the whole-ring one (an E2 counterexample), left
to its own issue. No golden, format or `ALGORITHM_VERSION` change.
