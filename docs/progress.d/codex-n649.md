# ui-egui: keep coast ripples after River strokes (#649)

The canvas's cap on the coast work of one land counted temporary geometry
reservations, which are refunded: at 2M steps a detailed land was refused once a
river had cut its coast, and the most detailed start-screen lands from the start
(they need up to 6 to 8M). The refusal was kept for the outline, so zoom and pan
did not bring the ripples back. The cap is now 16M: about 1.3 s on the worker and
6 MiB kept for the most detailed land.

A cancelled worker can be deep in one geometry step (up to half a second on the
largest start-screen map), so the land's next treatment now waits until it has
ended: edits quickly after each other never have two at work. Working memory is not
bounded by the cap; measured on those lands it peaks at 5 to 95 MB, little less
under the old cap.

The treatment still keeps to half the canvas cache allowance; the geometry's
vertex and stage limits, cancellation, omission notices and retry when memory
returns are unchanged. Brushes still use the same D135 admission path. The
canvas's rough edge remains off (#328).

The headless editor regression generates its own land, saves and reopens it,
cuts it with the River brush, then checks the retained treatment and visible
coast ink against the flat reference through zoom and pan, undo, a
Sea stroke and another reopen. At the old cap it fails as soon as the land is opened:
the land's treatment is absent. No user map or derived fixture is kept.

Crate: ui-egui. Roadmap: R5.2 styled coastlines (CO1b B2); no checkbox changes.
