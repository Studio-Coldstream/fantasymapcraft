# A rolled sheet is exported rolled in a PNG of the whole map

- `derive`: `rolled_paper` (D239 RP2d) makes the mesh of a map's rolled sheet, with bounds on the bytes making it holds.
- `render`: `rolled::write_rolled_png_within` draws the flat picture whole, a part at a time, then the rolled view, within its allowance.
- `engine`: `export.png` of a whole map on rolled paper draws it rolled, says so in its result (`rolled`) and drops the roll's "not drawn yet" notice. A part of the map, a picture larger than the rolled view takes, or a roll that cannot be made is drawn flat, with the notice. Such a PNG is admitted for the rolled sheet's bytes. The memory test gains a rolled case.
- Roadmap R5.8 stays `[~]`: the canvas preview, SVG and PDF (N165), controls (RP3) and the 3D export follow.
