# A map by hand begins at sizes that fit, and a crowded one takes less patience

- New World maps start with symbols at 70 % and names at 40 % of the sizes they had, both stored in the map; the Forests brush, the Hills brush and
  tree fills begin at 65 % and 75 % beside them, a compass at the size it had. Names a decoration writes and a new title box fit them. Maps made
  before, City and Battle maps are drawn and begin as they did.
- An Eraser stands in the tool row of every layer symbols are placed in, and on `X`, which goes back to the tool before when it is pressed again. It
  rubs out the symbols of the active layer it passes over, all of them or one kind (the kind of the brush it was taken from), with a size of its
  own. Locked and hidden ones stay, and so do roads, rivers and names; what goes is marked while the pen is down, and one drag is one undo step.
  `object.erase` does it for the CLI and agents, `object.erase_preview` says what would go.
- Delete, Ctrl+D, Ctrl+C and the arrows wait for a click that is still being answered and then go for what it selected, once; another click or
  Escape calls them off.
- What is shown is what is acted on: the eraser takes what it marked and nothing another program put or moved there meanwhile
  (`object.erase` takes `only`), a key that waits for a click is for what that click takes and does nothing after one that is refused, an
  undo or another program's edit calls both off, and a menu acts on what it names and closes once that changes. The status line says so.
- A click takes the symbol drawn under the pointer, the front one first, and one whose box alone is there only when nothing else is; there again it
  goes to the one behind. The outline under the resting pointer is the symbol's own, not its box, and a ring round one drawn small. `object.at` lists in the same order.
- A right-click opens the actions of what is under the pointer, whatever tool is in hand, the likeliest first: a road's points and width, a name's
  text, another picture of a symbol; by keyboard with the context-menu key or Shift F10 on the object that has it. On empty ground it opens the brushes, or the layer's tools; where there is nothing to offer it opens nothing.
- The start screen's picture shows a mountain, a village and a name as large as they will be, and changes them as a scale is moved. A new name's
  first size follows the symbol scale upwards too. A brush's settings lead to the map's symbol scale.
- The kinds of mountains, hills and trees, and the classes of road, have a small picture beside their names.
- In a small window the start screen's picture is in sight, and its steps plainly go on above Start.
- A river that another joins says nothing when that one still meets it, and names it when it no longer does.
- "Select all like this" keeps lakes and land apart, and the compass, the scale bar, the frame and the title box.
- A colour chosen for one brush stays with it; the bar names it.
- Messages in the window name no command and no number of an object; the sizes of a title box, of one thing and of several say what the number does. A new frame
  says at once that the map is cut at it.

Crates: `derive`, `doc`, `engine`, `tools`, `ui-egui`; the reference World map has a stroke of the eraser. No roadmap item moves.
