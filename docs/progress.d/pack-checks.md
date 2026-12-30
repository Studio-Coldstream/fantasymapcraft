# What a pack is judged by, in a crate of its own: `pack-build` (D328)

- `pack-build`, new, at rank 65: the relations of art (`check`) and of palettes (`palette`), moved out of packtool with nothing changed in what they
  find, so that packs made by others are judged by the same code as ours. The slots judged by the place they fill (`SCATTERED`, `SPREAD`) come with
  them; their numbers and the thresholds were measured on our own drawings and are looked at again with the first packs from outside.
- `packtool` uses them from there. Reading candidates and theme files, authoring in Oklab, records and receipts stay in it, and so do the tests that
  need its generators and our themes; the test of the colour arithmetic moved.
- No pack, ledger or receipt changes. Receipts made from now on record another digest of packtool's drawing code, because a table left `src/gen/`;
  that digest is a record, and nothing compares it.

No roadmap item moves.
