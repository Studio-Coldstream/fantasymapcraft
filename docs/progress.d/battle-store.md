# A Battle map's rooms, walls and openings are stored in the map, drawn plainly and edited by four commands (R7 §3)

- `doc`: `Payload::WallPlan` (tag 13 in the hash), in `battle.walls` only: walls with ids, supports, material, `blocks`
  and the rooms on either side, rooms with floors, openings with host, offset, width, kind and state; its shape is
  checked on every route. A grid may now carry units (`{amount, unit}`, feet or metres); a grid without them keeps its
  bytes and hash. `docs/map-format.md` names every field.
- `battle`: `stored` (read, write, what a plan is drawn as), opening states, walls that block or not, `delete_wall`,
  `delete_opening`, `set_opening_state`; now depends on `doc`.
- `format`: every wall plan read or written by a patch goes through `battle`'s own check too (`FormatError::Plan`).
- `derive`: floors in the Floors fill, walls as bands in the Walls ink, openings as gaps; the list says it is plain
  (`Notice::PlainPlan`). `engine`: `Area::Battle`; the development Battle look gives the walls an ink.
- `tools`: `battle.room`, `battle.wall`, `battle.opening`, `battle.delete`, one undo step each; a kill test holds
  HP-10 rule 9 (undo restores ids and attachments bit for bit). No tray yet.
- Roadmap: R7 moves on (§3 storage and first commands); R7 stays `[ ]`.
