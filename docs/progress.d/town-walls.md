# A town wall with towers and gates, from the document to the editor

- `doc` (R6 C5): a town wall (`Payload::Wall`) is an object of a City map's Walls layer: its steps, each with a key, open or round the town, its width, the most between towers, its tower and gate drawings and its body. Maps without one keep their bytes and hash (payload tag 12).
- `derive`: draws a wall's stored body in its layer's ink.
- `tools`: `walls.draw` draws a wall and `walls.edit` changes its steps and settings; its towers, gates and body follow every edit of the wall, the streets and the water in the same undo step, through `city::rewall`, keeping what was done by hand. Houses of rows and quarters keep off the wall. A wall is no longer laid twice when the town's houses stand only in quarters (and the quarter now makes way for it).
- `engine`: the commands' area, Town walls.
- `ui-egui`: a Wall tool in the Walls tray, by clicks or the keyboard, open or round the town.
- R6 (HP-09): walls are in; districts beyond quarters are not. Not there yet: editing a wall's steps on the canvas.
