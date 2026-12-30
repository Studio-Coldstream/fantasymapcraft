# The `shores` pack and its three land tips (R5 CO2a PR a2)

- `engine`: a built-in pack `shores` version 1 (`looks::shores_pack`), beside the development pack, whose files and
  content hash are unchanged. It holds three land recipes (format 1): `land-beach` (Beach shore), `land-ragged`
  (Ragged shore) and `land-rocky` (Rocky shore). Each is `land-rough`'s hand and body, so one gesture stores the same
  outline whatever its tip; they differ only in the one rough edge term:
  - Beach: smooth, 3 px over a 64 px first cell, three octaves (long low swells);
  - Ragged: ragged, 4 px over 24 px, four octaves (finely notched, close to the body);
  - Rocky: `land-rough`'s term unchanged (ridged, 4 px over 28 px, four octaves).
- `tools`: `host_packs()` loads `shores` after `dev-world`, so the editor, the CLI and MCP can stroke with any tip by
  id (`brush.stroke` with `land-beach` resolves through the one brush resolver). Frozen per version like the
  development pack: its content hash is recorded in `tools/it::packs::built_in_packs_keep_their_content_hash`.
- Nothing changes in the editor: the Land and Sea brushes still use `land-rough`; the Shore choice is a5.
- Cost guard (CO2 plan §7): a Beach or Ragged stroke's rough edge takes at most 1.25 times `land-rough`'s samples
  (a test on the count). Measured in release (median of 7, this machine): on a 4,000-sample stroke, the look's work
  Beach 0.27×, Ragged 1.18×, Rocky 1.00× of `land-rough`'s; the edge alone on a generated 64k-vertex coast Beach
  0.25×, Ragged 1.07×, and on a 250k-vertex coast Beach 0.28×, Ragged 1.07×.
- Roadmap: R5.2 shore character (CO2) moves on; its tips exist, not yet on polygon entries (a3), outline to land
  (a4) or in the editor (a5).
