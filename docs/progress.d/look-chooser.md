# The editor has a Look sheet

- The Paper tab has a Look tool. Its sheet lists the looks the map can be drawn in, each with a few of its own drawings, and marks the map's own. Choosing one is `look.apply`: one undo step.
- It says what stays as it was: symbols picked by hand and objects' own colours; and which kinds of symbol the look has no drawing for.
- The canvas draws the view it shows in that view's own look.
- An MCP session that opened a map with a look of its own keeps the app's look for when that is undone.
- Crates: `ui-egui`, `mcp`. Roadmap R4.2 (K3).
