# With rough coasts on, a stroke's land waits for its rough edge and its ripples follow it (#328, still off)

- `ui-egui`: a new view's tiles wait, at most `EDGE_WAIT_MS`, for the rough edges and ripples it changed, the old picture and the wet stroke staying meanwhile, so a land is never drawn smooth between the stroke and its rough coast. The edge worker also makes each rough land's water line and ripples from its edge, so the canvas at rest equals the export.
- `derive`: a host's list draws a rough land's treatment from the set given for its edge; `GivenSet::{work_out_within, retained_bytes}`, `SetKey::reach`.
- Roadmap: #328 stays `[~]`: off in the editor until the look at pen-up is accepted.
