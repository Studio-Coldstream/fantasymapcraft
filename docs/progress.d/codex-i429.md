# Move selected objects by dragging or nudging

D179 (#429), R5 V2/V6: tools registers `object.move` for atomic selection translation,
including fill placements, complete junctions and joined line ends. ui-egui previews whole-selection drags,
commits once on release, cancels with Escape and previews rebindable Alt+arrow nudges
until release. Plain arrows keep the keyboard cursor; area interiors box-select unless
selected and movable, and placing points keeps selection.
Round-two V1: tools limits joined-end move-together checks to existing lines. Painted
region and missing-target joins are preserved: derive resolves shoreline crossings
from translated geometry, so moving away from a lake simply ends the river there.
Regression coverage moves an auto-joined river alone and with another object, renders
it, and undoes to the hash, also with the lake missing.
No roadmap checkbox changes.
