# A sealed land stroke's final revision on the tail lane, with wet tails on (#328 PR 3b1)

- `engine`: with wet tails on (`Session::set_wet_tails`, off by default), each sealed land stroke gets a final
  revision: its tail worked out over the whole chain on the tail lane after pen-up, local where it can be, whole
  otherwise (`src/session/schedule/finals.rs`). States per transaction: Due, AwaitsOpen, Out, Retry, Published,
  Unmade (Room, Lost) and Refused (edge budget, other). A final's job comes home through `final_home`, the open
  revision awaited at seal through `awaited_home`, and a lost or stale worker has one reset (`Final::worker_lost`); a
  final over a rebased base is not published and a published one is rebuilt; claims last through the stroke's own
  commit and re-key until the next commit on its object, and only under the brush inputs they were computed under; a
  final hands its cell index to its stored result, a new object's too; a clone keeps published finals servable; a sweep drops finals whose stroke went, at take, finish, commit and
  withdrawal; a due final is dropped at its commit, so close and settle finish. Finals are charged once whatever
  their state. Wet tails off keeps 3a's path and retains nothing. `LaneCounts` counts finals published, unmade and
  refused.
- `brush`: `BrushError::is_edge_budget`.
- `ui-egui`: wet tails stay off in the editor on every route until the canvas's handoff frame is fixed (#552); a
  hidden hook (`Editor::set_wet_tails_override`) turns them on for the tests and the budgets program that ask. With
  them on, the editor takes the tail lane while a final is due as well as while the pen is down. The canvas still
  draws flat (D196): nothing reads a final yet. The budgets program measures finals by kind (warm, short, cold look,
  first rough), with wet tails off (3a) and on through the override (`--scenarios finals`).
- `testkit`: the determinism replay also runs every split with wet tails on (`Config::wet_tails`, on in
  `fmc-determinism`), whose document and looks must equal the reference, and records the finals they published.
- Not yet: the completion account and chunk sizes (3b2), the canvas reading finals (PR 5).
- Roadmap: R5.2 coast treatments in the editor (CO1b part B) and shore character (CO2) move on through #328.
