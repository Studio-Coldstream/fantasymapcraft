# Drag roads, rivers and realms without losing placed points

`ui-egui` #658 extends R5 V6a's point tools through Fill's canvas lasso lane.
Road, River by points and Realm accept primary drags. Captured pointer moves
are sampled into bounded storage and simplified at release, retaining the
press and release endpoints. Release uses the same registered command as clicked points, including
road endpoint snapping and realm closure, with one undo step. A drag after
clicked points extends placement and leaves Enter/double-click to finish.
The context bar states how to finish. Escape cancels placement.

Leaving these tools through a tab, layer or tool finishes sufficient points;
too few points are dropped with an announcement. Rejected shapes are reported
as dropped rather than called finished. Announcements survive the next tool's
hint. Close, New and Open finish placement before checking unsaved edits,
using the existing save prompt and engine waits; Cancel keeps the finished
shape on the original map. Explicit Don't save still discards unsaved edits.
Fill and land polygon retain their existing exit behavior. No roadmap boxes
flip. No dependencies or serialized formats change.

The drag path samples at 1.5 screen points and thins at the lasso input limit.
Command point limits still apply after thinning. A gesture staying within 12
screen points of its press places one point there, regardless of hold time.
Drags skip points near the clicked prefix; Space at release cannot strand them.
Refused fresh drags clear their points and retain the reason. Realm loops trim
a small closing overshoot; other crossings remain refused.
Tests cover dragged roads and realms, a dragged extension of clicked points,
one-step undo, interrupted placements, and saving a finished shape on close.
The new road-drag regression fails on unchanged main (no road is created).

Folded `a_drag_extends_clicks_without_finishing` and
`a_dragged_realm_closes_on_release` into
`dragged_steps_finish_or_extend_clicked_points`: prefix stays open until Enter,
realm release closes, and one undo removes the result.
