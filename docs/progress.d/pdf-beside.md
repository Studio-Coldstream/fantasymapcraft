# A coast painted while a large export runs has its ripples and rough edge once the export has ended

- While an export holds most of the memory, the canvas has little left to work a coast's ripples and rough edge out in. A coast
  painted or drawn again in that time was left without them, and stayed so after the export had given the memory back, until
  the land was changed. Now what lacked memory is worked out again as soon as there is a good deal more of it. The canvas said
  the coast was too large, sometimes just after the export had ended and in place of "written to …"; where the memory is back
  by then, the coast is worked out at once and nothing is said.
- That was why the test `a_brush_paints_beside_a_pdf_that_holds_the_memory_left` failed now and then.
- Crates: `ui-egui` (`src/canvas/coasts.rs`, `src/canvas/edges.rs`), `derive` (`memory_lacked`). No roadmap item moves.
