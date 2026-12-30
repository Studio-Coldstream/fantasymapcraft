# A rolled map's SVG and PDF hold the rolled view as a picture (D242)

- `render`: `rolled::write_rolled_document_within` draws the rolled view as the PNG export does, and writes it as one picture:
  - in an SVG, as an `<image>` over the flat document's `viewBox` and size, its PNG streamed into the file as base64;
  - in a PDF, on the flat document's page.
- `engine`: `export.svg` and `export.pdf` of a whole map on rolled paper write that picture.
  - `dpi` (1 to 2400, 300 by default) sets its resolution over the declared size. It is scaled down to what a rolled view can be drawn at.
  - The result reports `rolled`, `dpi` and the picture's size, and no longer says the roll is not drawn.
  - A part of the map stays in vectors, with the notice, and a `dpi` given for it is said to be unused.
  - `job_bytes` admits the roll for both.
- Roadmap: D239 RP2d-2 done.
