# Crate cards corrected against the code: base, stroke and brush-model (#541, #548, #549)

Card audit D200 corrections to the `base`, `stroke` and `brush-model` cards, each claim
checked against this worktree's code, plus the small tests the issues name: base allocator
and invocation-id bounds, `canon::tolerance` goldens and `Sample::check` boundaries;
stroke `state` and `restore` equivalence; brush-model Hand and Budget refusals, content-key
changes (ribbon device, hand version, lattice pitch, softness; polygon id, seed, mode,
brush) and a duplicate-holding outline opened by a splice. No production behaviour changed
(doc wording in `base` and `stroke` module docs only).

Crates: `base`, `stroke`, `brush-model`. Roadmap: D200 card audit.
