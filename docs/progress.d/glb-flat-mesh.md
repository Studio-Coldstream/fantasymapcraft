# The 3D export of rolled paper is less than half the size

- `export.glb` merges the mesh's cells where the paper lies flat on the table into larger squares (#809): the same surface and pictures, a third of the faces; a test map's file went from 25.9 to 10.8 MB. The roll keeps its fine cells, and the rolled PNG, SVG and PDF are drawn from the same faces as before.
- Crates: `paper` (`RolledMesh::merged`), `engine`.
