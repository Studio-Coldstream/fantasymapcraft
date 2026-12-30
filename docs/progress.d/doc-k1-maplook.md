# The map's look is stored by group, with map and per-object overrides, and journalled (R4 K1)

- `doc`: `MapLook` (one look per group: colours, paper and frame, edges, lines, text, symbols; each a
  `PackItemRef` or the app's default) with `LookOverrides` (role colours, grid opacity) replaces the single
  look reference; every pack a group names must be in the map's packs. `ObjectContent::style`
  (`StyleOverrides`, role colours) on every object, placed symbols included. All of it is content in the
  semantic hash, bounded and refused when out of range, in the hostile sweep. A map from before K1 reads
  as its one look in every group and keeps its bytes and hash.
- `format`: additive journal records `Look` (the whole look and pack list) and `ObjectStyle`; `diff`
  writes them for undo and redo instead of refusing a look change. Older patches and bundles keep their
  bytes.
- `engine`: re-keying and write keys for the new records; `map.describe` reports each look group.
  No command sets a look or a style yet (K2b `look.apply`, SC5 `object.restyle`).
- `tools`: `object.duplicate` (and so the editor's paste and Ctrl D) keeps a copy's style overrides.
- A map written before K1 whose one look names a pack it does not list still opens unchanged.
- Roadmap: R4.2 K1 (the stored form), the prerequisite of R5.3's per-instance recolour (SC5).
