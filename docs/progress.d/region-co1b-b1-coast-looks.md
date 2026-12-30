# Coast treatments in the pack format and drawn in exports (CO1b part B1, D187)

- `pack`: pack format 2 (`PACK_FORMAT`; formats 1 and 2 are read). A look's land style (`world.land`,
  `city.ground`) may carry an optional `coast` table: smoothing; ripples (count, first, spacing, growth, fade, pen);
  shallows (distance, bands, opacity, colour); hatching (near, far, spacing, jitter, pen); the pen (width, swell,
  wobble, breaks). A format-1 pack with one is refused at load by name, so format-1 packs read and draw as before;
  every value the treatment would refuse is refused at load with its field. The test pack is format 2 (its
  Parchment look three ripples, its Print look a hatched shore); the hostile sweep covers coast tables and manifests.
- `brush-model`: `coast`, the treatment's and water line's bounds and checked parameters, moved unchanged from
  `region` so `pack` (L3) and `region` (44) check with one source; `region`'s `Pen`, `Ripples`, `Shallows`,
  `Hatching`, `CoastTreatment` and `WaterLine` wrap it, their refusals and tests unchanged.
- `derive`: `coast_treatment` makes a look's table into `region`'s treatment (seeded with the map's seed); a painted
  region in a layer whose style has one gets its treatment as a consequence group under its water line, in flat and
  painted lists, so exports (PNG, SVG) draw it; tiles cull it by its reach. The canvas does not draw it until part
  B2: its lists and hit index are built with `LeaveOut::CANVAS` (the GPU wet pass draws a stroke's ink but not its
  consequences, so ripples would lag the pen), and while the look has a table the status line and the canvas's name
  say so. Lists of looks
  without a table are unchanged (the render goldens pass unchanged). The treatment is worked out on the derivation's
  own budget: `region::treat_metered` charges a `Meter` (derive's `Work`, with its cancel) as it goes, always before
  what it pays for (each grow, union and region from loops reserving `geom`'s new vertex estimate,
  `grow_vertex_estimate` / `BooleanBound::vertex_estimate`, and settling after; the hatch indexes their
  entries), so a nearly spent budget stops it before the operation it cannot pay for; one `geom` operation may
  pass what is left by at most what `geom`'s own budget, checked before its engine runs, allows it, and a tile that works it out without
  drawing it pays too. Its items are charged once.
- `packs/world-parchment` version 5 (format 2): the Parchment look draws *Inked, three ripples*, so World maps in
  every host export with them (not on the canvas yet); `ui-egui`'s river-mouth test finds the water line's group by
  its stroke, the treatment's group being filled.
- Roadmap: R5 CO1b part B1 done; part B2 (the engine's consequence sets under the pen, the GPU canvas's run,
  conformance cases `coast-ripples` and `coast-shallows`) next.
