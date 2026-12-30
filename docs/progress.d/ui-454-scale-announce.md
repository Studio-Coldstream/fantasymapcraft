# The editor says the new map scale and the fills held, together (#454)

- A Map scale change, or a layer's or group's Size multiplier, that holds locked symbol fills is announced as one
  live-region message that says both ("Map scale changed to ×20. 1 symbol fill was held because it is locked."),
  instead of the held notice replacing the change. `Editor::say_edit` records what was said at admission on the
  pending edit, and the commit's notices are said after it.
- Crates: `ui-egui`. Roadmap: none moved (a fix from the verify of #452).
