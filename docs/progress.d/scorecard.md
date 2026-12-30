# The scorecard: what is checked, and what nobody has checked

`docs/scorecard.md` lists what the app promises, the tests and commands that check each promise, and what they leave out;
`docs/accessibility.md` now has the same columns. `cargo xtask scorecard` fails when a test named there is gone, or when a promise names
nothing that checks it and does not say what is missing. It is in `ci`, the gate and the gate's steps for documents.

The README says what can be done today.

Crates: none. Roadmap: R8 S1.
