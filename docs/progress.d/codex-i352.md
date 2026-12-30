# F6 leaves trays with no layer tools

Fixed #352 in `ui-egui`: the focused All commands button records the tray region,
so F6 advances to the canvas and Shift F6 returns through the tray to the tab.
Extended the existing brush-picker focus test with City Ground, whose tray has
no layer tools, checking real focus in both directions. World trays now all have
tools; City Ground, Water, Streets, Walls, Buildings and Finish and all Battle
layers still use the fallback. Advances R5 editor keyboard accessibility; no
roadmap checkbox changes.
