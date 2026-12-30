# R4 W1 Parchment terrain symbols (mountains with range pieces, hills, broadleaf and conifer trees) and the anchor sheet

Parchment's terrain is drawn by code in its one hand: `pipelines/themes/parchment/theme.toml` gains a `[symbols]`
table (the hand, the seeds, and seven slots with every parameter), and the ink generators in
`pipelines/packtool/src/gen/ink/` draw them: `ink.mountain` (a lone peak with a shoulder or, now and then, a lesser
summit), `ink.range` (left, middle and right pieces of three overlapping peaks that rise, run and fall), `ink.hill` (a
low dome, sometimes with a second behind it), `ink.broadleaf` (a scalloped crown on a short trunk) and `ink.conifer`
(toothed tiers). Every shade is a face of its body on the side away from the light, bounded by a spur or a midline, or
the hand's rounded crown crescents, never a moved copy (N53); every variant draws from seeded ranges and breaks its
pattern now and then (N56). The hill's, crown's and conifer's checks refuse numbers that could cut their drawing at its
box, and `check`'s new relation "not cut by its box" holds every theme's drawings and every committed pack's symbols;
the checks also refuse a back peak's base above its footprint, two slots naming their symbols alike, and a light other
than the upper left. `gen`, `sheet`,
`check` and `accept` read a theme file through the input checks, and a theme file's sheet paints in its palette. The anchor sheet (42 cells, seeds 1 to 6 per slot) is kept in
`pipelines/approvals/sheets/`; the owner approved all of it (N72, D120), and its symbols make the first pack,
`packs/world-parchment/` (42 symbols and `pack.toml`, with their receipts and ledger; no palette until #227). E6's thresholds are calibrated on it
(budget 160 KiB, 16 parts, 10,240 points; copy ceiling 920; family floor 300), and `assets` now refuses a committed
pack whose symbols break an E6 relation.

Advances R4.1 (W1; E6, and E8 for World). No roadmap checkbox changes. Crates: `fantasymapcraft-packtool`;
`ATTRIBUTION.md`'s generated rows cover `packs/world-parchment/`, `pipelines/approvals/` and `pipelines/snapshots/`.
