# The Mountains, Hills, Forests and Scatter spray brushes, with ghosts while the stroke runs (R5 V5b1, E3.3)

- `ui-egui`: Terrain's tray gains four spray brushes before Symbols and Fill with symbols. Mountains, Hills and
  Forests spray the area slots of their kind from one loaded pack (told by the Library's group, the slot's tags and
  the words of its id; a range's left, middle and right pieces are left out). Scatter sprays the symbols chosen in
  the Symbols sheet, which it opens when none are chosen; the sheet calls them the scatter mix. A brush no pack
  serves is greyed out in the tray, and its hover text and accessible description say why (rule 15).
- `ui-egui`: while the pen is down the stroke runs the read-only `scatter.preview` (with a seed chosen at pen-down;
  again only when its input changed, and at most every 60 ms or three times as long as the last preview and its
  ghosts took) and draws what it would place as ghosts at 60 % opacity; the canvas's name says how many. A preview
  that fails, or whose ghosts cannot be drawn, clears the ghosts and says so once. At pen-up one `scatter.spray`
  (one undo step) commits the request, stamp and seed of the newest preview whose ghosts the canvas drew (each
  preview has a generation; the canvas says which it drew), so it places exactly the ghosts on screen; samples
  drawn after that preview are left out (a spray does not grow by additions only: each new sample moves the
  instances near the old end), which is said only when they reach farther than the brush's radius from where the
  placed part ended. A stamp refused as `base_changed` is said as a warning and nothing is
  kept. The result is said politely ("Placed 9 mountains."); a stroke too short, off land or under a locked layer
  is said as a warning. A stroke keeps at most `scatter.spray`'s `MAX_SAMPLES` samples and says when it stops
  growing. The brushes work by keyboard as the Land brush does (Space, the arrows, Space; `[` and `]`); Alt+4
  focuses the tray's first brush that can be taken (its first tool when none can). Which slots each brush sprays
  is found once per set of packs.
- `ui-egui`: the context bar for a spray brush: its mix (Scatter's opens Symbols), the size, the density slider
  (F6 reaches it first; each change said) and Keep on land (on by default: off roads, rivers, lakes and the sea).
- `derive`: `instances_list` draws several placed symbols on one display list, each as `instance_list` draws it
  alone: the spray's ghosts. More than a list holds is refused, and each symbol is charged to the work budget (and
  checked for a cancel) before anything is allocated for it.
- Roadmap: R5.3 moves on and stays `[~]` until V5b2 (handles on placed symbols).
- Tests: `ui-egui/it::spray::*` (the E3.3 editor-equals-MCP test among them),
  `ui-egui/lib::canvas::spray::tests::a_spray_brush_takes_its_kinds_slots_or_says_why_none`,
  `ui-egui/lib::panels::tests::alt_4_enters_at_the_first_takeable_entry` and
  `derive/it::instances::instances_list_*`.
