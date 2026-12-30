# ui-egui: the brush keeps its size on the map when zooming (#331)

ui-egui keeps Land, Sea and spray widths in map units (D213), starting at the opening Fit size. Zoom changes the screen footprint, not the readout or the next stroke. Land, Sea and spray sample scale is fixed at pen-down, including the Hand smoothing and chain/overlay lengths. Typed Size and brackets use expanded map-unit limits; River and stored strokes and formats are unchanged. Regression tests cover Land, spray, typed size and an open stroke. The card's editor-scope history moved to STATUS.md. No roadmap item changed.

ui-egui captures the default from the map's opening Fit and snap before wheel input,
requiring both canvas dimensions; supplied opening views use the hypothetical Fit.
Land, Sea and spray reset to each new map's default; River keeps its setting.
Brackets before sizing refuse and announce why; density changes cannot reverse a
bracket step. The cursor follows the open stroke until pen-up, while size changes
are announced for the next stroke. Regression guards cover these relations and
spray Hand scale at density two. No roadmap item changed.

The live coast under the pen no longer starves: a set being put in the atlas is shown
before a newer update is taken (the sealed one, the stroke's last, still replaces it).
Frequent updates could replace each other before any was shown, on main too with an
equally wide brush. The steady-batches test now forces that order by holding uploads,
and still checks the patience and the sealed cancellation.
