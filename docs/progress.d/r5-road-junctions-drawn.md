# R5 LI5b road junctions drawn clean, across layers too

Roads that meet at a junction now read as one surface wherever they are drawn (D110, D112; HP-06 §5.4). Within one
composed group LI3's order already joined them; across user layers and groups at different opacities, `derive` now
draws a patch in the road fill colour: the other layers' road fills under the topmost road's casing, within a reach of
32 casings along each road's steps from the junction, placed right after that casing so it takes its layer's opacity.
The patch never paints over anything drawn between the roads' layers (a town's symbol on the crossroads): there the
roads stay unjoined, and that is said. Dashes of trails and highways are cut by the other roads' fills at a junction,
at any angle, in one layer or across. A hidden road, or one at 0 %, leaves no stub and no gap. What is not drawn clean
is said so: a merge shallower than the reach allows, a patch left out for something drawn between, a lower layer's
casing over another lower layer's fill at a junction across three or more composed groups, a junction drawn unjoined
(its roads not on it, more than 16 arms, past the vertex budget, or refused), and, once per build, joins across layers
or groups that are not fully opaque (a faint seam can show). A map without junctions draws exactly what it drew
before; patches are ordinary fills, so the CPU, SVG and canvas back ends draw them unchanged.

Advances R5.1 (LI5b of r5-plan row 47; LI5 is complete with it). No roadmap checkbox changes: the road tool's snapping
by default and its handles are the editor lane's. Crates: `derive`; `render` (a golden of a T across two layers, CPU
and SVG); `lines` (its card).
