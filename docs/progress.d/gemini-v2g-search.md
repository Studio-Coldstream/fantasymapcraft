# Ctrl K finds tools, places on the map, commands and symbols

- `ui-egui` (R5.1, V2g): Ctrl K and the title bar's Search button open a floating command search popup under that button (`src/panels/search.rs`), replacing the direct jump to the All commands sheet while keeping "All commands" as the last command so nothing is lost.
- Results are grouped in order (Tools, On this map, Commands, Library) with case-insensitive word-prefix matching in any order, whole-text prefixes first, at most 8 results per group, and "and N more: type more to narrow".
- Keyboard navigation uses real egui focus on the search field with Up/Down across results, Tab/Shift+Tab between groups, Enter to run (sharing `commands.rs`'s dispatch), and Escape or an outside click to close and restore focus; unselected object results preview via the existing hover outline and "shown, not selected" on the status line.
- Map object and layer names are indexed once per view while the popup is open and dropped when closed, with unit and integration tests in `tests/it/search.rs`.
