# What an agent building a town through MCP could not find (#872)

- `tools`: `look.text_styles` lists the text styles a name may take; `label.add`'s refusal points to it. A wall is no longer re-planned, nor are its problems said again, by an edit that changes only the houses a street keeps (`houses.row`). `houses.row`'s and `houses.clear`'s `side` are described.
- `engine`: `map.describe` gives `drawn_look`, the look that draws the map, from the map or the host; the stored `look` and the map's hash are as they were.
- `derive`: `map_look_pack`, the map's look with the pack it is drawn from, which `drawn_look` names.
- `xtask`: docs/tools.md names a choice's values (`"a4" | "letter" | …`) instead of `string | string`.
- Roadmap: no item moves. #872's items 5 (a title cartouche) and 6 (closed by #868) are not in this change.
