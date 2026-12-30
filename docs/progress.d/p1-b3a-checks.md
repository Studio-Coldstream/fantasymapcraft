# The conformance harness runs B.3a's mechanical checks and B.3's `T_min` on G3's compositor (P1-G4, D76 B)

`crates/testkit`: each land case's water line is taken per worker result as a consequence set, drawn tile by tile by
`render`, published whole and cross-faded on `gpu`'s compositor, every frame read back. B.3a's seam (the line against
the same sets drawn whole, either side of every tile border), no spontaneous change (a tile changes only within the
line's reach of an edge of the land that changed) and final equality (the settled line against the painted builder's
water line of the committed document); B.3 item 4 (a tile's two state changes within 100 ms need new input reaching
it) on marks' and land's ink tiles. The report gains their section and verdicts, and `cargo xtask conformance` fails
on them. Not run, before release with P1-R2/R3: B.3a's lag and forming review, item 4's capture and blind review.
Roadmap R3.8 (P1-G4's B.3a part).
