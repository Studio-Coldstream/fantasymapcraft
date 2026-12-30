# A Houses tool in the editor

- `ui-egui` (R6 C4): on a City map's Buildings and Streets layers, Houses lines the street clicked, or the part dragged along, with houses on both sides or one, and takes them away again. The bar has the size of the houses, their spacing and how many have a front yard; the street under the pointer is marked before the click. Space does the same at the cursor.
- `tools`: `houses.row` says whether it changed anything, and `houses::reach` where it would build.
