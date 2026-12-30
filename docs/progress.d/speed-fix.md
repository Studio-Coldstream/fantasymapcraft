# Undo of a large wood, and moving many symbols, no longer make a person wait

What a person notices, on a World map with 10,000 symbols:

- Undoing the deletion of 5,000 trees took three to six seconds, in which the window stood still. It takes about a hundredth of a second.
- Letting go of 100 dragged symbols took about a tenth of a second; it takes some milliseconds.
- A road moved beside 60 woods that make way for it is about a fifth quicker. It still takes some tenths of a second.

What changed:

- `doc`, `format`, `engine`: an undo or redo puts back, or takes away, all of a layer's objects at once. The map, its hash, the ids, the
  first refusal and what is written to the journal are what they were one by one; a journal is read back one by one, as before.
- `doc`: replacing an object that owns no ids (a symbol) does not collect every id of the map.
- `engine`, `tools`: the woods beside a changed road share one table of which symbol belongs to which wood, instead of a walk of the map
  each. Which woods are arranged when the step's allowance ends is unchanged.
- `testkit`, `ui-egui`: the budget programs measure these (`r5_budgets --parts history`, `speed`, `roads`; `canvas_budgets --scenarios
  edits`, `symbols`).
- `xtask`: the static determinism check knows why `platform` reads a file's time of writing.

Tried and left out: a list of symbols by layer for panning, which gave nothing that could be measured. Deleting 5,000 things is as it was,
about a tenth of a second.

Milliseconds until the step is admitted (undo, move) or committed (roads), `release-checked`, three runs each in turn, the same hashes before and after.
The computer was busy with other builds, so the road row is rough; measured with less beside it, by the writer of the change, it was 254 before and 211 after:

| | Before | After |
|---|---|---|
| Undo of 5,000 trees among 10,000 | 6518, 3448, 3753 | 6.0, 6.2, 6.2 |
| Move of 100 among 10,000 | 177, 84, 108 | 1.2, 5.5, 1.3 |
| A road beside 60 woods | 672, 332, 390 | 285, 257, 625 |

Crates: `doc`, `format`, `engine`, `tools`, `testkit`, `ui-egui`; `xtask`. No roadmap item moves.
