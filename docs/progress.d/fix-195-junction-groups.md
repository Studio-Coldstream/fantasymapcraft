# Road junctions across three or more composed groups: one patch per group (#195)

At a junction whose roads sit in three or more composed groups (two or more separately faded layers, or faded ones
under an opaque one), every group whose casing is drawn over another group's road fill now gets its own patch in the
road fill colour, right after its casing and at its opacity, not only the topmost road's group. A middle layer's
casing no longer crosses a lower road's fill, and the junction is no longer reported as a seam for it. That is at most
one boolean per group above the lowest (`MAX_ARMS` − 1 = 15 per junction), still a fixed bound. Design note
road-networks v2.2 §6.

Follows up R5.1 (LI5b). No roadmap checkbox changes. Crates: `derive`.
