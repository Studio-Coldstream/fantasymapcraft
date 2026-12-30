# mcp: card corrections and the tests the audit asked for (#572)

Corrected the `fantasymapcraft-mcp` card against the current implementation and clarified
its durability doc comment. Added integration coverage for empty automation root lists,
the queued-byte limit, second-call cancellation, unknown cancellation ids and pruning
finished calls; strengthened recovery notices to name the saved edit.
No roadmap item changed.

The recovery notice names journal command ids, not tool names; the strengthened test
matches the committed edit's actual id. The optional reboot after stroke restore was
left out. Temporary mutations confirmed failures when either root requirement was
removed, the byte cap was raised, the second cancel was dropped, unknown cancels were
applied to waiting calls, finished tokens were retained, or the reported edit id changed.
All mutations were restored. Existing request-count and first-call cancellation tests
remain unchanged; the new tests cover the audit's missing cases.
