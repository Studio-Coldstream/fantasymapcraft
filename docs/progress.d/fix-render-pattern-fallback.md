# A pattern too fine for a raster falls back to its average colour; SVG symbols shared per entry

`render` (#151, from R4-R1a's review): a patterned shape whose copies would pass `MAX_SHAPE_POINTS`
no longer fails the whole render when its tile is finer than the raster shows (both sides at most
two pixels): the shape is filled with the pattern's average colour, and `Raster::notices` reports
it by name (`RenderNotice::PatternAveraged`). Where its tiles show, the pattern is still refused,
and the refusal now names it. SVG keeps writing the pattern itself. `derive`'s `Pattern` can carry
the palette's id (`Pattern::named`) so both can name it. Patterns within the bound draw as before.

`derive`'s `Defs` keep one entry per distinct symbol or placeholder, however a list is made, so the
SVG writer writes one `<symbol>` and the list one placeholder report line per symbol, and only
distinct symbols count to `MAX_DEFS`. The SVG writer tells paint sets apart only by the roles a
symbol uses (and the line width only where it strokes a painted line), so paint sets that differ
elsewhere share one `<symbol>`. No golden changed. R4.1 and R5.1 stay in progress; no roadmap
checkbox flips.
