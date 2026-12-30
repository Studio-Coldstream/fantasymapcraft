# Junction patches reach under the fill they continue: no hairline seam across it (#234)

A road junction's patch across composed groups (the lower roads' fill under a group's casing) now has, over opaque lower fills, a strip past the group's casings: the casings grown by their border (how far a casing shows past its fill), intersected with the lower arm fills narrowed by a quarter of that border, less the lower roads' dashes grown by as much. In the fill's colour, it covers the casing's anti-aliased edge, where the patch's own edge left a hairline seam of casing, and leaves the lower fill's edges and dashes as drawn. The seam stays only within the inset of the lower fill's edge. Over a faded lower fill there is no strip. The junctions golden changes; render tests sample along a patch edge and compare the lower road beside it with that road drawn alone.

Crates: `derive` (`build/junctions.rs`), `render` (tests and golden). No roadmap checkbox changes.
