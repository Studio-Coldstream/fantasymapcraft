# Painted lists take lands given ahead, by key (#328 PR 1)

- `derive`: `build_painted_list_given` takes `GivenLands`: per land object, a rough edge (`GivenEdge`) and a
  consequence set (`GivenSet`: water line and coast treatment), each with its key. A given edge or set is drawn
  exactly as the painted list draws what it works out, shore tips included (a set's treatment cut to the region by
  `region::treated_in`); one whose key is not the build's is not used, and the land is drawn as before. The build
  says per land which it took (`BuiltWithLands::used`).
- Keys (`src/build/given.rs`): `EdgeKey` (object, stored outline, entries' and base runs' content keys, brush
  inputs, resolved edge styles, brushes and tips refused with why, level of detail, limits, edge budget, rough
  switch) and `ConsequenceKey` (the edge key, the look's water line and coast treatment with its seed, set budget,
  a treatment's most steps, limits), worked out by one function, `land_keys`, whose parts the build calls too.
  Values compared by derived equality, so a new field is compared without a change.
- A build's own path works lands out at its `LandSettings`; `build_painted_list` is the same at
  `LandSettings::painted`, so exports, their lists and goldens are unchanged. No caller yet: the canvas passes
  nothing, and nothing user-visible changes.
- Roadmap: R5.2 coast treatments in the editor (CO1b part B) and shore character (CO2) move on through #328, the
  rough coast on the canvas: its first of six PRs.
