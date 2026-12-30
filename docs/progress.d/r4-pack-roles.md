# pack: colour roles per mode, palettes with a print mapping, and role-tagged symbol parts (R4 S1)

- `pack`: the fixed colour-role vocabulary per mode (World, City, Battle; a new role is a schema change); palettes
  (`palettes/<id>.toml`: role → sRGB colour or pattern id, a print mapping role → grey and pattern) and the fallback
  from the colours look's palette to the symbols look's; looks name a palette of their mode. Symbol parts are
  `{ role, kind, geometry }` (kind: ink, fill, shade, accent), and symbols carry mode, slot, variant group, weight,
  view, default size and a canonical footprint that holds the anchor. Roles outside the mode are refused; the hostile
  sweep covers palettes and the new symbol fields.
- The test pack gains a print look and two palettes (its `ATTRIBUTION.md` row updated). `derive`'s use of `Symbol` and
  the engine's development looks are unchanged.
- Roadmap: R4.1 stays `[~]` (first of the R4 PR sequence).
