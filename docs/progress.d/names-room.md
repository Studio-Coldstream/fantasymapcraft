# Find room, in the Names tab

- **Find room** in the Names tab's tray moves names that cover another name or a symbol to the nearest clear place, in one undo step: the selected names, or all of them when nothing is selected. The status line says how many moved and how many still cover something. Ctrl K finds it as "Find room for names".
- It runs `label.arrange` (D203). Crate: `ui-egui`. Roadmap: R5.5's automatic label placement.
