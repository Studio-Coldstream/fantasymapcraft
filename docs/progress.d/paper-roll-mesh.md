# paper: the rolled sheet as a mesh (D239 RP2a)

- `paper`: `roll::mesh` makes the rolled sheet a grid mesh, as the spike's Blender check did: each vertex carried onto the first roll whose zone it lies in, its flat place kept as where its picture comes from, and two triangles for each cell inside the trimmed outline. It is bounded (`MAX_MESH_VERTICES`, a coarser grid past it) and built on the `Parallel`. The rolled view (RP2b) and the 3D export (X3D) are drawn from it.
- Roadmap: D239 RP2 (the map on the roll) begins.
