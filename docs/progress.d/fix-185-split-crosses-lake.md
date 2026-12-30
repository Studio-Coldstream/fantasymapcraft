# realm.split: a lake crossing leaving opposite pockets names the cause (#185)

`tools`' exact cut (`src/realm/cut.rs`) now distinguishes a lake-to-lake cut crossing the lake
and leaving pockets on opposite sides from rounding near a corner. Its surrounding face's hole
cycle runs along both directions of the cut, without a bridge between rings; the old refusal
therefore fell through to the corner advice. It now says the cut crosses a hole in the realm and
advises ending the cut at the hole's edge or drawing around it ("hole", like the sibling message:
a realm's hole may be a lake or an enclave).
Inconsistent sub-edge sides after rounding still get the corner message.

A command regression covers ends on the shore and ends inside continued to it, checks the advice,
and checks that refusal leaves the map unchanged. Existing realm and near-corner tests are unchanged.

Fixes #185. No roadmap checkbox changes. Crates: `tools`; R5 LI2 exact realm cuts.
