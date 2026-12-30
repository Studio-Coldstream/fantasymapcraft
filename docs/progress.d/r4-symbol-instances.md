# Symbol instances drawn with a paint per role, in PNG and SVG

`derive` and `render` advance R4.1 (R4-R1a): a display list's `Item::Instance` now carries its
symbol, a transform from the symbol's box to the map, and the paints of its colour roles
(`RolePaints`, resolved from a look's palettes by `RolePaints::from_palettes`); a role without a
paint draws nothing. Pattern paints (tiles of marks over a ground) paint paths and symbol parts.
A symbol a pack cannot find or refuses is drawn as a marked placeholder at the instance's place
and size, and the list reports it (`DisplayList::placeholders`). The list refuses hostile
instances by name before drawing (non-finite transforms, huge scale or reach, roles outside the
mode, paints of another mode, undefined patterns).

`render` draws instances on the CPU through the same fills, strokes and anti-aliasing as paths
(lines stroked in the symbol's box, so they turn, scale and mirror with it), and the SVG writer
defines each symbol and paints once (`<symbol>`) and places every instance with `<use>`. Lists
without instances write the same bytes as before; a second golden scene pins instance output.
No builder emits instances yet: placed symbols become instances with R5-SC3. R4.1 stays in
progress; no roadmap checkbox flips.
