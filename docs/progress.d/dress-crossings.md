# Where a world road crosses a river, a bridge or a ford; names keep off roads

- `lines`: `bridge::crossings` works out a road's crossings of rivers: a bridge where the river is at least a set width across, a ford (the road's gap, the river in it, stepping stones) where it is narrower; a run that only brushes a bank at a shallow angle, or ends in the water, is none, and two arms close together are one.
- `derive`: a World map's roads and trails draw their crossings after their band, derived from the road and the rivers as they are (the map's, not the tile's), so a road moved or drawn by hand has them too and every tile draws the same.
- `worldgen`: the dress pass's road search pays a cost per river crossing and more where the river is wide, so roads cross where it is narrow and not twice for nothing; the notice that a road crosses a river with no bridge is gone.
- `tools`: `label.arrange` counts roads as obstacles, weaker than symbols, so a name sits off a road when it can; roads never make a name crowded.
- The close-ups: a ford shows the water across the whole road, both its edges cut by the same river, a thin brook widened there as far as its stones need, every stone in the water; a bridge's deck ends square to the way it runs and its wings follow a straight road or are left out where it turns.
- `tools`: a fill keeps its symbols' drawings off roads and trails, not only their footprints: the roads it keeps off are swept by how far its symbols are drawn (a tree's crown above its foot), for dressed forests and any fill or spray, roads drawn by hand included, through re-derivation. Settled fills derive whole once, the first time they adapt.
- Review of #894: the crossing search is charged to the build's work and stops with it; a road's flattened curve may hold more points than a line's steps; the thinnest road crosses.
- Roadmap: R5.4's roads and R5.7 (already [x]) gain their crossings; no line is edited here.
- Review of #894, second look: a crossing is charged for the road along its whole reach and a ford for the water it reads, only the water near it; a fill whose last kept-off road is deleted derives whole, so the road's swept strip fills again.
- Review of #894, third look: a bridge's shadow is charged the deck and the water near it before its boolean, and a build out of work or cancelled there stops with its error.
