# scatter: a dirty rectangle is clipped to the fill before the window scans it (#560)
`fantasymapcraft-scatter` (#560): `rederive_within` clips each dirty rectangle to the whole fill grown by one cell before the window scans, so scan work follows the fill, not the caller's rectangle; guarded by `scatter/it::hostile::a_tall_dirty_rectangle_is_clipped_to_the_fill_before_scanning`.
