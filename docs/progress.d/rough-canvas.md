# The canvas can draw lands rough from edges worked out off the frame (#328 PR 4a, off by default)

- `derive`: `build_host_list`, a host's list that never works an edge or coast treatment out: a land given its edge for its key is drawn rough, one refused flat and said, one given none flat; `LandUse::derived`; `GivenEdge::{is_refused, bounds, retained_bytes}`. Exports are unchanged.
- `ui-egui`: with rough lands on, the canvas builds its lists with `build_host_list` at `LandSettings::painted`, and an edge lane (`src/canvas/edges.rs`) works each visible land's whole edge out on a worker, one at a time, lands on screen first, cancelled when its land changes, counted with the caches within a quarter of their allowance; an edge arriving bumps a lands generation in the kept list's key and redraws only the tiles that meet it. Coast treatments stay on the stored outline. The editor keeps it off (`ROUGH_CANVAS`), drawing the flat lists as before, until #328 PR 5's pen-up hold: with it on, wet-to-dry frame checks and ripple-on-coast checks fail.
- `engine`: a land tail's edge budget comes from `LandSettings::painted`, one place.
- Roadmap: #328 stays `[~]`.
