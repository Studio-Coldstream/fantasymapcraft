# The map on its sheet of paper as a 3D model

`export.glb` (D99, the last item of R5.8, now `[x]`): the map on its paper as glTF 2.0 in one `.glb` file, which 3D
programs, game engines and web viewers open. Rolled paper gives the rolled sheet's mesh, flat paper one quad, both cut
out along the paper's torn edge; the map's picture is on the front, the paper's colour on the back, at the size an SVG
of the map declares. Written by our own code (`render::glb`), with no new dependency.

Crates: `paper` (`RolledMesh::rim`, the cells the paper's edge cuts), `render` (`glb`), `derive` (`paper_back`),
`engine` (`export.glb`, its memory admitted), `ui-egui` ("3D model" in the Export sheet). The roadmap's R5.8 is done.
