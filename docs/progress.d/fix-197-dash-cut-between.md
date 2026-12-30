# Road junctions: a trail's dash cut no longer opens a gap over what is drawn between (#197)

At a junction a trail's dashes are cut by the other roads' fills so that they never run across them. The cut is now
made once the road layer is composed, not during its walk, so what is drawn between the roads is known. Where
something drawn after a road's fill and before the trail's dashes (a town's symbol on the crossroads) lies over what
that road would cut, its shape (a symbol's box) is taken out of the cut: the trail's dashes run on over the town and
stay off the road where it shows, and nothing is reported. A patch left out for something drawn between is now
reported only where the upper casing then crosses the lower road beside it, not for a town covering the whole join.
A trail whose dashes are all cut away draws no empty group. Design note road-networks v2.2 §6 (Dashes).

Follows up R5.1 (LI5b). No roadmap checkbox changes. Crates: `derive`.
