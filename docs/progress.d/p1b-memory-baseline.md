# P1b M0: the memory baseline, plan §5's harness on today's storage

- `engine`: `examples/undo_memory.rs` runs §5's memory sessions on today's snapshot storage: (a) land strokes appended,
  70 % `Add` and 30 % `Remove`, on 15k, 60k and 250k comb coasts; (b) restyles and reshapes of a stroke under 200 later
  ones; (c) deleting one under 200; (d) settling, reported as not yet (no settling before O6); (e) 500 mark strokes with
  erasers. Per step: the ledger's accounts, the newest step's retained bytes by category against §5's model (flagged
  above 1.2× or where the model has nothing), the walk's visits against `max_visits`, the measurement's time, steps kept
  and dropped; a Markdown table with §5's protocol header and CSV under `target/p1b-m0/`. Deep edits go through a
  harness command until T3 adds them.
- `engine/tests/memory`: the shared harness (`m0.rs`), a passing test that every byte the ledger charges History has a
  model category, and E12's two tests, ignored until O3/D3: today every land or mark step keeps its object whole
  (outline, spans and every entry), which is what E12 fails on.
- Roadmap: R3.9 (P1b) M0.
