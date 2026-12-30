# The river brush: a freehand crack that cuts the coast from the sea (R5 LI4, D55)

- `tools`: `river.brush` takes freehand samples (conditioned by the Hand, as `scatter.spray` does) and
  draws a river as a sharp, jagged crack, widest at its mouth and pointed at its source. When its mouth
  is at the sea it also cuts the land along the crack's mouth reach with a `Remove` entry on each land
  region it crosses, in the same command transaction, so one gesture is one undo step for both objects
  and the coast and its water line follow the mouth in (E4.4). Inland it writes only the river. Locks on
  the land it would cut, a stroke too short, a crack that touches no water when `from_water` asks for
  it, and a crack from the sea that never reaches land are refused with nothing changed. The crack's
  shape is a recipe (`Crack`: mouth width, taper, jaggedness, meanders, reach) with a default, `CRACK`,
  that callers override field by field. No pack carries a river-brush recipe yet, so the look's pack
  does not change it. CLI and MCP get it through the registry; the hostile sweep covers it.
- `ui-egui`: a River brush in the Water tray, beside the River tool, drawn by pointer or by keyboard
  (Space at the cursor, the arrows, Space or Enter) as the Land brush is, its `[` and `]` the mouth
  width, its path dashed until pen-up, when it runs `river.brush` as one edit and says what it did.
- The cut and the river share one command transaction, as `world.generate` writes land with its
  record, not the engine's open stroke gesture (P1b-T1), which writes only painted objects.
- No `region` change.
- Roadmap: R5.4's last listed item (LI4). R5.4 can flip to `[x]` with this: borders are drawn from
  realms (LI3), realms, roads and rivers are drawn and edited by points (V6a, V6b), and the roadmap
  lists nothing else as still to come; no realm lasso exists and none is planned there. The river
  brush's recipe still lives in `tools`, not in a pack.
