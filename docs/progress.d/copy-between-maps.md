# Things can be copied from one map and pasted into another

- `object.copy` gives objects as an arrangement: data that holds them whole and names nothing of the map they came from. `object.paste` places it in any map of the same kind, in one undo step, or refuses it whole and says which thing and why.
- In the editor, Ctrl C and Ctrl V now work between maps, and in a map closed and opened again.
- A copy of several things leaves out what cannot be copied (painted land, whole fills, the frame) and says so, instead of the paste being refused.

Crates: `tools`, `ui-egui`, `testkit`. Requirement N-S-35; the first part of N-B-08.
