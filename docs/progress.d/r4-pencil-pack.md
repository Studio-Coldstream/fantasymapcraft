# R4 pencil pack: packs/world-pencil/, both looks' palettes and the 60 symbols the owner approved

`accept --palettes` now derives each of a theme's other looks (`[looks.*]`, Pencil's Ink) by `palette.srgb` from a
palette snapshot of its own (`palette::look_snapshots`: the theme's `mode` and that look's table), exactly as it
derives the main palette; no new transform or record rule. The Pencil theme's default seeds are now 1 to 4, and its
pack sheet (`sheet pencil`, 60 cells, Graphite paint) is kept in `pipelines/approvals/sheets/`. The owner approved
it (N93, D146), and the first Pencil pack, `packs/world-pencil/` (World), ships its 60 symbols (four variants of
each of the fifteen slots), its hand-written manifest and the Graphite and Ink Colour palettes, each with its
receipt in `pipelines/approvals/world-pencil.toml`, its ledger, and its ATTRIBUTION.md row.

Advances R4 (pencil, D141, D145, D146; E8 for World). No roadmap checkbox changes. Crates: `fantasymapcraft-packtool`.
