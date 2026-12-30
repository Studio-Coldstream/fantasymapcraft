# Fill with symbols: a preview not answered at once refuses; its refusal test no longer depends on the map's seed (#443)

- `ui-egui`: the Fill tool's commit (`submit_fill`) no longer falls through to an unchecked, unstamped `scatter.fill`
  when its `scatter.preview` check comes back pending; it refuses with an assertive message and keeps the points.
  (`scatter.preview` is read-only and answered at once, so this arm was not what failed.)
- The flaky `ui-egui/it::fill::too_small_area_or_no_slot_chosen_is_refused_leaving_document_unchanged` failed because
  a fill's seed follows the map's, fresh at each Start: the 0.1 map-unit triangle holds one tree for about 1.5 % of
  seeds (3 map seeds in 200 here; 46 fill seeds in 3,000 in `tools`), and `scatter.preview` and `scatter.fill` agree on
  every seed. The test now starts its map with a fixed seed.
- Crates: `ui-egui`. Roadmap: none.
