# A spray's path budget covers every stroke its parameters admit (#477)

- `tools`: `scatter.spray` (and `scatter.preview` of a spray) accepted 16,384 samples but ran `scatter` with its
  default spine budget of 4,096 points, so a stroke whose path had more points failed late, at the spray. The
  commands now run with `MAX_SPINE` = `MAX_SAMPLES` + 1 = 16,385 spine points (the Hand writes at most one knot per
  sample plus one at the flush; within `scatter`'s ceiling of 65,536, checked at build time), so every stroke within
  the bound fits. The bound is unchanged for users: 16,384 samples, now also advertised as the schema's `maxItems`
  and named by the parameter check. The editor's spray cap (`MAX_SAMPLES`) is unchanged.
- Roadmap: R5 SC4 and V5b1 (spray brushes) unchanged in state; a fix.
