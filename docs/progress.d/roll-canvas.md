# The rolled paper is drawn on the canvas

- `render`: `rolled::draw_over` draws what a roll changes over the flat sheet's own picture (the moved paper, the table where it was, the shadow), so the flat part and its torn edge stay as they were; `over_area` and `front_area` say how much that takes. What is too far from the roll to be darkened is not lit, and rows are shaded on several workers.
- `derive`: `RolledPaper` says where each roll starts; `rolled::mesh_bytes` bounds a page's mesh.
- `ui-egui`: the canvas lays the roll over its tiles (D239 RP2e), made off the frame, on the GPU and the CPU path. Where there is too little memory it is drawn coarser or left out, and the canvas says so.
- `tools`: `paper.roll` says where the roll shows: the canvas and an export of the whole map, not a preview or an export of a part.
- `ui-egui`: where the roll hides the map, a press or a tap of Space changes nothing and says how to reach it; *Look under the rolled paper* (Ctrl Shift L, the View menu, the Paper sheet) shows the flat sheet to work on (D26).
- Roadmap R5.8 stays `[~]`: the 3D export is left.
