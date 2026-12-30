# R4 L1 palettes of Parchment (Colour; Print derived), Market Town and Stone and Timber; `check palette`

The three v1 looks' palettes are numbers now: `pipelines/themes/{parchment,market-town,stone-and-timber}/theme.toml`
author every role of their mode in Oklab, with a print mapping and the reasoning per role in comments; Parchment's Print
palette is derived from its colours by `palette.print`. `packtool check palette THEME` holds each palette to E7, against
floors stated in code: labels 4.5:1 without and with their halo on the land, forests, mountain shade, paper and sea and
on every realm's area and band over them (as derive draws them: area at 30 %, band at 60 % over it); marks a reader must
find 3:1, towns on the land, forests and shade under realms' washes included, each held where it clears and otherwise
listed; the tints of each group (realm bands and biomes, a town's areas and roofs, a battle map's floors) Oklab ΔE 0.05
apart in normal vision and under protanopia, deuteranopia and tritanopia (Machado et al. 2009); and print greys or
patterns distinct, with the labels and marks keeping their contrast in grey. Each relation has a fixture that breaks only it; exit 1 names
each break. `packtool sheet palette THEME` draws the owner's review sheet (swatches, labels, marks, the tints under the
three simulations, the print version, and each colour moved from its description with what the described colour
breaks). Colours moved: Parchment's ink (darker) and realm_1 (with realm_2–8, light atlas washes so names read over
them), Market Town's quay (paler), Stone and Timber's planks (lighter). Shown, not held, with their numbers on the sheet
and in the CLI: names on a crown's shade side (bare or under a realm's area) and towns over terrain or under a band, split by whether
black would clear them, the realms' 30 % areas
apart from one another, and the Print palette drawn grey (derive draws patterns as stand-ins, issue #216). Only Battle's
grid may have an alpha.

Advances R4.1 (L1; E7). No roadmap checkbox changes. Crates: `fantasymapcraft-packtool`; `ATTRIBUTION.md` covers
`pipelines/themes/`.
