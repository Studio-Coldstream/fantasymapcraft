# A recovery clearing stopped after HEAD is gone is incomplete, not kept (#365)

Crates: `engine` (`Closed::recovery_kept` becomes the tri-state `Closed::recovery`;
`remove_map` stops at its first failure and reports which side of `HEAD` it fell on), `ui-egui`
(the unused-candidate message promises the next start only when `HEAD` is still there), the cli
app and `mcp` (the same saved-close promise, told apart; their no-file closes needed no change).

No roadmap item changed.
