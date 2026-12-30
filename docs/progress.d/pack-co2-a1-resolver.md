# One brush resolver for every consumer (R5 CO2a PR a1)

- `pack`: `resolve_brush` (and `resolve_brush_source`, with the pack it came from) is the one way a stroke's brush is
  found. The candidates are the loaded packs the map pins by exact key that hold the brush's id at its version; when
  none does, every loaded pack that does. Byte-equal candidates resolve; differing ones are refused
  (`BrushRefusal::Conflict`, naming the packs), pinned ones too. Load order never decides. The version is checked
  inside the search, so an earlier pack with the id at another version no longer hides a later one with the right
  version (the first-id-then-version bug in the stroke and scheduler lookups).
- Every consumer calls it: `derive::Brushes` (now every loaded pack and the map's pins, `derive::pinned_packs`), the
  engine's export and `render.preview` path (all packs, not the first with brushes), strokes and pen-downs, the
  scheduler's looks and tails (the mark-group "first pack that holds the stack" rule is gone, so a stack may mix
  packs), deep edits and settles, stroke recovery and preview tokens, and `tools`' land rebuild over generated land.
- A refusal is said: an existing stroke whose brush is refused draws plain (land with a smooth edge, marks left out)
  with derive's `Notice::ConflictingBrush` (or `UnknownBrush`); a new stroke with it is refused with the reason in the
  editor, the CLI and MCP.
- Stated limit (pack card): a map whose brush no pinned pack holds, opened beside a pack that defines the same id and
  version differently, draws those strokes plain until that pack is removed. Nothing stored changes. Recording each
  brush's pack waits for format 1.
- The scheduler's looks, open tails and derived jobs carry the brush inputs they were made under (the loaded packs
  and the map's pins): a change of either, pins alone included, derives them again, and a job made under other inputs
  is not published. A look says its refused brushes (`ObjectLook::brushes_refused`, in derive's words); a mark group
  with no brush found is refused with why, as before the resolver.
- Recovery: a stroke's recorded pack need only be one of today's byte-equal candidates, so an equal copy of its brush
  in another pack no longer blocks Restore. Recovered beside a pack that defines its brush differently, a stroke waits,
  offered with the reason, until that pack is removed.
- `ui-egui`: the Land and Sea cursor and size readout find their recipe as a stroke does; refused, the readout says
  why.
- Equality of duplicates is of the brush file's bytes (a copy differing only in formatting is a conflict).
- Built-in packs that hold brushes (`development` 1) are frozen per version: a test records the content hash, and a
  changed pack bumps its version.
- Crates: `pack`, `derive`, `engine`, `tools`, `ui-egui` (and `testkit`, the CLI's look-check example for `Brushes`' new
  fields). Roadmap: R5.2 (CO2a, PR a1 of the CO2 plan); no roadmap flip. Nothing drawn changes for maps of the
  built-in brushes.
