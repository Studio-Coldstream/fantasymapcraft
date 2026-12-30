# Easier for an agent: it saves its map, sizes are one number, and answers say what they are about

An agent that made a map through MCP alone could not save it, and lost time where tools answered too little. Its findings, each checked
in the code:

- **`map.save`** (new; `engine`, `mcp`, `cli`): the map to a map file, by the path the window's Save takes (`Session::save_to`). The CLI
  and MCP run it, an agent beneath its write roots; the greeting names it. Nothing recorded that it was left out on purpose. A file is
  written over when it is as this session last wrote it, or with `replace`; never one that is not a map, is a newer version's, or holds a map
  open elsewhere (its lock is held meanwhile), and never one that came there after it was looked at. A client of an open editor is refused: that map is the person's to save.
- **Saving over a file** (`base`, `platform`, `engine`, `ui-egui`): the window's Save, Save as and Save a copy had the same holes and go the
  same way now (`engine::destination`): what is replaced is what was looked at, the lock of the map there is held, and a kill leaves no empty
  file. The window's Save looks at the map's own file first: another map or no map there is left, and said.
  It stops when the map's lock cannot be taken, and an editor with no data folder writes over its file only while that is what it last read or wrote there. A file another program put there
  at the very moment is put back for good before a save is refused; if it cannot be, the answer says what is where (`in_doubt`).
- **Sizes** (`tools`): `label.edit` takes `size` in map units as `label.add` does, and every label command and `object.describe` tell it.
  `finish.title` tells the width and height of its box as drawn, and at size 1, says when the box reaches past the page, and when its
  text style paints the panel in another colour than the paper's.
- **One name for one thing** (`tools`, `engine`): `offset` and `move_by`, a river's `mouth_width` and `width`, are each taken by either
  name. A parameter that is not there is answered with those there are, the likest first.
- **Answers** (`tools`, `derive`, `mcp`): `bounds` was given of painted regions only; now of every object, round what a symbol, a name or a
  title draws, worked out within the memory the session has free; where that could not be done, the answer says so and why. The notices of names drawn with a problem or plainer name them, with their ids. Each answer in `run-steps` has its step's
  number and the text, name or symbol it was given.
- **Another look's symbols** (`tools`): `symbol.list` takes a `pack`, and says which slots give that pack's drawings on this map; all it lists is
  placed by `item` and `pack`.

Not done: a colour of its own for one symbol of a fill's mix needs a new field in the map file. No roadmap item moves.
