# Your maps remembers files opened or saved anywhere

D179 (#432), R5 V8 start screen: platform keeps `recent.json` in the app's data folder beside `recovery/` and `maps/`,
written atomically. ui-egui records each map opened from a file or saved, keeps the newest 50 by canonical path with
their titles and when they were last seen (`jiff` timestamps, D35), and lists them first in Your maps, then the maps
folder's other files, without duplicates. A missing map shows as not found and can be removed from the list. A damaged
list starts empty with a notice. The CLI and MCP do not use it. No roadmap checkbox changes.
