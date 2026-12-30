# The map file has a written specification

`docs/map-format.md` (R5.1, D90) says what a map file holds, field by field, and the rules that versions follow from version 1
on: every older map opens, a newer one is shown only as far as it can be shown right, and neither is ever damaged. A test asks
the reader for every field and kind it knows and fails when the document does not name one. The format stays at version 0.

An unknown field in a map's `limits` is now refused, as it was everywhere else; it was dropped without a word.

Crates: `base`, `format`.
