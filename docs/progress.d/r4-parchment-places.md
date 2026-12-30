# R4 W2 Parchment settlements, landmarks and compass roses, and their anchor sheet

Parchment's places are drawn by code in the same hand as its terrain, from new slots in
`pipelines/themes/parchment/theme.toml`. Three new ink generators in `pipelines/packtool/src/gen/ink/` draw them:

- `ink.settlement`: hamlet, village, town, city and walled town, drawn side-on in the landmarks' hand. Each is a
  cluster of houses with pale walls under madder roofs, the side away from the light shaded, in rows that rise
  behind one another, with church spires from the back rows. A walled town has a low front wall with its gate and
  round towers.
- `ink.landmark`: a castle, a tower, a ruin, a temple and a port's anchor, drawn as the terrain is. Each round side
  away from the light is a hatched face, and roofs are in the madder.
- `ink.compass`: a plain eight-point rose and an ornate sixteen-point one with a ticked band, a fleur-de-lis and a madder
  north. Each point is split along its axis with its dark face on its clockwise side, the compass convention, not
  the light (D143), and its sides run in along the lines halfway to its neighbours, so all the points meet at one
  sharp middle (N88).

A slot may give its own `seeds`: the places ship four variants a slot and the roses two. `gen --slot` takes a list.
A theme may name approved symbols to stand its candidates `beside`. Parchment's sheet then gains a band where every
candidate stands after a hill, a peak or a tree, as on a map. Themes that name none draw their sheets as before.

The anchor sheet (44 cells) is kept in `pipelines/approvals/sheets/`. The owner approved it (N86, D143; the revised roses N91, D145), and its 44 symbols join `packs/world-parchment/` with owner receipts 46 to 89 and a rebuilt ledger.

Advances R4.1 (W2; E6, and E8 for World). No roadmap checkbox changes. Crates: `fantasymapcraft-packtool`.
