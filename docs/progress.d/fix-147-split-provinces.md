# realm.split moves provinces wholly in the cut-off part

`tools` (R5 LI2) re-parents direct provinces whose drawn intent lies wholly in the
new realm's part, using integer polygon difference; shared boundary contact is
allowed. Straddling provinces remain unsplit with the kept realm. Locks are checked
before staging, and the split and province moves undo together. The result includes
`provinces_moved`. Regression coverage checks both sides, boundary contact,
straddling and out-of-realm intent, undo/redo and refusal without changes.

Only issue #147's province bullet is addressed. The issue stays open for the owner's
default-name decision. No roadmap checkbox changes.
