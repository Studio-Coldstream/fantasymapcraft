# A kept coast treatment worked out again only near an edit (#513, first step)

- `region`: `treat_again` gives the whole coast's treatment of the land after an edit from the
  `GivenTreatment` kept for the land before, a window round the change worked out with
  `treat_in`, and the kept areas outside it, joined edge by edge and made one region by `geom`'s
  canonical union: the same bits as `GivenTreatment::work_out`, through any number of edits. It
  answers "work it all out" (`Again::WorkItOut`) near the map's edge, where a treatment
  coarsened, where a long edge along an axis crosses the window's seam, and where the window
  covers more than `WORTH` (5 %, measured) of the land's box. Release, World Parchment: 60k
  vertices 8.1–8.8 s whole, 0.54–0.62 s joined; 15k 1.8 s and 0.63–0.76 s. Nothing calls it yet:
  the engine's scheduler and the canvas are later steps of #513.
