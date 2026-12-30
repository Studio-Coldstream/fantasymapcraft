# region: deep edits of a land stack as an exact ordered replay (P1b-O5a)

- `region` (R3.9, P1b-O5a; D124): `deep_edit` deletes the entry at an index of a land stack, or replaces it (a reshape,
  or a restyle that changes the body), by folding the edited stack in order from the highest valid prefix checkpoint
  (`Checkpoints`: bounded, keyed by the prefix, counted by the host) or the base. The result is bit for bit the stack
  folded afresh, shares every unchanged chunk with the outline before, and reports every changed area, far ones
  included (a deep edit can shift far coast by a quantum, D124). It is cancellable between steps, and a refusal or
  cancellation changes nothing. A restyle that keeps the body is not replayed. Coast addresses `(owner, segment, t)`
  through a deep edit: `map_address`, provenance first (preserved, remapped, hidden, deleted, unresolved).
- Tests: E1 through deep edits, E3 with D124's clause, E4 with D124's wording (the append exception for the kept
  pieces of cut edges), E6's region side. The engine's side, E5 and the conformance cases are O5b; the commands T3.
- No golden, format, semantic hash or `ALGORITHM_VERSION` change.
