# A close finishes past a deep edit cancelled through its progress (#686)

- `engine`: a close that withdraws a deep edit cancelled through its progress (as it would commit,
  with no settlement to report) now counts it ended for its close barrier, so the close no longer
  fails with "The close barrier did not finish." Inline, with writes apart and with writes halted;
  what is stored is unchanged. Guarded by
  `engine/it::durability::writing::a_close_withdraws_a_deep_edit_cancelled_through_its_progress`.
- Roadmap: #328 3c-2c's open finding closed; no item flips.
