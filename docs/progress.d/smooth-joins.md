# Smooth roads draw faster, and snapping to them looks only nearby

- The edges of a smooth road are joined piece to piece along the curve instead of with a disc at every point. A long road is worked out many times faster, with fewer points. Its edge moves by at most a twentieth of a map unit.
- Snapping a road's end and joining two roads work out only the part of each road near the pointer.
- A junction put on a smooth road still shifts the curve a little beside it; the cards now say how little.
- Joining two roads with too many points close together now says to give a smaller reach.
- Crates: `lines`, `derive`, `tools`. Roadmap: R5.4 (road networks), done before; a follow-up to it. Issue #449.
