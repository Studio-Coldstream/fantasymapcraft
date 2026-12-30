# R5 LI3 rivers, routes, realms and borders drawn: mouths that break the coast's line, realms inside land

`derive` draws the line and realm payloads (one module each, `build/lines.rs` and `build/realms.rs`, with the land they
share in `build/land.rs`; two dispatch arms). Geometry comes from `lines` only: a river by the recipe version it stores
(version 1 bit for bit, version 2 irregular), its outline filled in the water layer's fill and stroked as its banks in
its ink, clipped to land (the stored land regions less the lakes), so it stops at the coast. A river whose mouth meets
the sea or a lake breaks the coast's line across its width: the water line is drawn in a clip that cuts out the river's
outline and a cap past its mouth, a derived cut on the coast's drawing (one seam in `build/regions.rs`), worked out only
when such a river is near the view, so lists without one are byte-identical to before. Routes draw their casing, fill
and dashes as `lines` lays them out by arc length, so dashes outside an edit stay put in the list; every casing is
placed below every route's fill. A realm's area is its intent within the land, one boolean per build, so it stays
inside land after any land edit; it is translucent in its palette colour (`realm_1`–`realm_8`, a stand-in reported when
the look has none), with an inner band along its intent's edges on land. Borders are gathered from every realm's edges,
an edge two realms share counted once, chained the same way whichever realm is drawn first, and drawn once as the band
`lines::route` makes, clipped to land. Every derivation charges its work and checks its budget before it runs; what
`lines` or a boolean refuses is a notice (`Undrawable`, `MouthsUnbroken`, `BordersNotDrawn`, `OverLakes`), as is an
empty realm (`EmptyRealms`). `derive` is now the one place a stored line becomes `lines`' inputs; `tools` uses it, and
the line and realm commands no longer say they are not drawn. A golden of a river with its mouth, a dashed road and two
realms with their border pins the builder's output on every target.

Advances R5.1 and R5.4 (LI3; E4.1–E4.3's drawing). No roadmap checkbox changes: the canvas tools are V6's, the river
brush LI4's, labels TE2's, layer opacity LO1's. Crates: `derive`, `tools`, `render` (golden), `lines`, `brush-model`
(cards).
