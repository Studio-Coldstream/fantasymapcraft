# R4 B1: Stone and Timber's props, the first half, with cast shadows from one light; the anchor sheet

`packtool` (R4 plan row 12; E6, E8). Stone and Timber's first fourteen props are drawn by code, seen from above,
from the theme file's `[symbols]`, in `pipelines/packtool/src/gen/prop/`, all at version 1:

- wood: `prop.barrel`, `prop.crate`, `prop.chest`, `prop.table`, `prop.chair`, `prop.bench`, `prop.bed`,
  `prop.bookshelf`;
- stone and iron: `prop.rubble`, `prop.boulder`, `prop.pillar`, `prop.altar`, `prop.well`, `prop.brazier`.

How they are drawn:

- Each prop is a few pieces, each filled in its material's role, edged with the pen and lined with its details.
- Each piece casts its shadow away from the light the hand states. The shadow is the piece's outline swept along the
  light. Pieces at least as tall are cut out of it, so it falls on the floor and on the lower pieces it crosses,
  painted over them.
- The shadow is painted in the new translucent `shadow` role, and wooden props in the new `wood` role, a step darker
  and redder than the timber floor (D125).
- Rounded pieces are shaded on the face away from the light, hatched and cut to the face (N53).
- Each generator breaks its own pattern now and then (N56): an open crate or chest, a lid off a barrel, a broken
  pillar, and so on.
- No two pieces of one kind overlap.
- Each generator's check refuses numbers that could put a piece, its shadow or the pen past its box.

`pack` (L3, D125): Battle's vocabulary gains `wood` and `shadow`. A Battle palette may give an alpha only to the roles drawn
translucent by design, the grid and the shadow (`pack::TRANSLUCENT`); World and City palettes are not held to it. `derive`
holds the palettes it paints with to `pack`'s rules. `check palette` holds the wood apart from the
planks and flagstones, and a shadow from each floor it darkens.

Long tables seat their chairs in pairs facing across them, usually four and up to six, each a little out of true.

`check`'s relation "not cut by its box" now holds a symbol seen from above at its bottom edge too.

E6 is enforced on the anchor sheet's variants, the ones a pack ships. Runs of more seeds are reported, not enforced.

Battle sheets stand the props on the floor. Their bands of flagstone and timber are spaced apart, under the grid.

The anchor sheet (56 cells, seeds 1 to 4) is kept in `pipelines/approvals/sheets/`; the owner approved all of it (N76),
and its props make the first Battle pack, `packs/battle-stone-and-timber/` (56 symbols, `pack.toml` and the Stone and
Timber palette, with their receipts and ledger; no Print palette, as the theme has no Print look). `ATTRIBUTION.md`'s
generated rows cover it. B2 has the other props, the openings and the presets.
