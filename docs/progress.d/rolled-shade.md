# The rolled sheet casts its shadows and darkens inside the roll

- `render`: `rolled::draw` (D239 RP2c) lights each point by the sun's and the sky's shares from shadow maps of the mesh. The sun's map is at the view's resolution; its penumbra widens with the distance to the occluder, and its samples are bilinear-weighted. The sky's share comes from nine maps, straight up and eight at 45°, each weighted by its cosine. Where no face is, the table gets the sheet's cast shadow as translucent black. One new test (invariant 18).
- Roadmap R5.8 stays `[~]`: the cut edge's rim, the engine and exports (RP2d), controls (RP3) and the 3D export follow.
