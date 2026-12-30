# A deep edit makes only the bodies it replays; its checkpoints are keyed by content (D146, PR 3 of 4)

- `engine`: a stack entry is keyed by what its body is a pure function of: its content, its brush recipe, the map's smallest feature and limits, and `brush::ALGORITHM_VERSION`. The keys live in memory only, with the checkpoints (D138); no format change. Stale checkpoints are dropped and the replay's start is chosen from the keys alone, with no body made.
- `engine`: a deep edit makes only the bodies its replay applies: those of the entries from its start up and the replacement's. A restyle that keeps the body makes two, the entry's old body and its new one, where it made every body of the stack (F9, #299; #281 closes without a body cache). A settle makes the bodies of the prefix it folds, none above it. Appends key their checkpoint by the committed entry.
- `engine`: `hold::deep` and `hold::settle` reserve only the bodies and unions the edit makes.
- `region`: `deep_edit_keyed` and `settle_keyed` take a host's keys (`OpKey`) and the operations from the start only; `Checkpoints::key_of` knows the base by the outline it holds (`Arc::ptr_eq` on a held strong reference) and hashes any other; a restyle that keeps the body keys the checkpoints above it by the restyled stack. `deep_edit` and `settle` key by body, as before.
- Roadmap: R3.9 stays `[~]`.
