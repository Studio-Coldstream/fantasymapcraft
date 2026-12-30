# A City map has tools on its tabs

- The editor's City tabs said "No tools on this layer yet". Now Ground has Symbols and Fill with symbols, Water has River and Symbols, Streets has Road and Symbols, Walls and Buildings have Symbols, and Finish has Symbols and the scale bar. Search finds the same tools.
- A new City map opens on Streets, where a town starts.
- Market Town's pieces have names and groups of their own in the sheet (Buildings, Trees, Landmarks, Walls, Waterside), and each goes to its own layer whichever tab is active, so a house never lies under the next street.
- A fill on a City map, told nothing to keep off, keeps off the streets, rivers and areas of its other layers (`scatter.fill`, `scatter.preview`; not single placed houses), as a World map's keeps off roads and rivers; `avoid: []` keeps off nothing, as before. Fills made before this keep what they were made with.
- Crates: `ui-egui`, `tools`. Roadmap R6.
