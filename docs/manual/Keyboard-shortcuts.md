# Keyboard shortcuts

You can make a whole map without a mouse. **Help → Keyboard shortcuts…** (`F1`) shows this list in the program.

The ones to start with:

| Keys | What they do |
|---|---|
| `Ctrl+Z`, `Ctrl+S` | Undo, save |
| `Ctrl+K` | Search for any tool or thing |
| `V`, `B`, `X` | Select, Land brush, Eraser |
| `[`, `]` | Smaller or bigger brush |
| `Space` held, and drag | Move the view |
| `Ctrl+0` | See the whole map |
| `F6` | Go to the next part of the window |

On a Mac, press `Cmd` where this page says `Ctrl`, and `Option` for `Alt`. Only `Ctrl+Space` on a thing on the map is the Control key there too.

While you type in a field, letters are letters: they do not take a tool, and `Ctrl+C` or `Delete` works on the text, not on the map.

## All keys

### File

| Keys | Action |
|---|---|
| `Ctrl+N` | New map |
| `Ctrl+O` | Open map |
| `Ctrl+W` | Close map |
| `Ctrl+S` | Save |
| `Ctrl+Shift+S` | Save as |
| `Ctrl+E` | Export |

### Edit and selection

| Keys | Action |
|---|---|
| `Ctrl+Z` | Undo |
| `Ctrl+Shift+Z` | Redo |
| `Ctrl+K` | Search |
| `Ctrl+A` | Select all in the layer |
| `A` | Select all like this |
| `Shift+A` | Select none |
| `Ctrl+C` | Copy |
| `Ctrl+V` | Paste |
| `Ctrl+D` | Duplicate |
| `Delete` | Delete |
| `F2` | Rename |
| `Ctrl+G` | Group |
| `Ctrl+Shift+A` | Arrangements |
| `E` | Edit points |

`Ctrl+Y` also runs **Redo**. `Ctrl+K` (and **Edit → Search…**) opens **Search**. **Edit → All commands…** opens the full list directly and has no default key. The Select-all menu names the current layer, such as **Select all in Names**.

### View

| Keys | Action |
|---|---|
| `Ctrl+H` | History |
| `Ctrl+=` | Zoom in |
| `Ctrl+-` | Zoom out |
| `Ctrl+0` | Fit the map |
| `Ctrl+.` | Hide panels |
| `Ctrl+Shift+D` | Dim other layers |
| `Ctrl+Shift+L` | Look under the rolled paper |
| `Shift+G` | Snap to grid |
| `F1` | Keyboard shortcuts |

### Layers

| Keys | Action |
|---|---|
| `Ctrl+Shift+Up` | Move layer up |
| `Ctrl+Shift+Down` | Move layer down |
| `Ctrl+PageDown` | Next layer |
| `Ctrl+PageUp` | Previous layer |
| `Alt+1` | Layer 1 |
| `Alt+2` | Layer 2 |
| `Alt+3` | Layer 3 |
| `Alt+4` | Layer 4 |
| `Alt+5` | Layer 5 |
| `Alt+6` | Layer 6 |
| `Alt+7` | Layer 7 |
| `Alt+8` | Layer 8 (Notes on Battle maps) |
| `Alt+0` | Focus the Grid box, on Battle maps only |

`Alt+1` through `Alt+8` choose the first eight tabs in their order. They do not address every tab on maps with more than eight. Use **Next layer** and **Previous layer** for the others. Move-layer keys work on a focused layer or group row, among its siblings.

### Move between parts of the window

| Keys | Action |
|---|---|
| `F10` | Menus |
| `F6` | Next region |
| `Shift+F6` | Previous region |

### Tools and brushes

| Keys | Action |
|---|---|
| `V` | Select |
| `B` | Land brush |
| `X` | Eraser |
| `G` | Generate |
| `O` | Outline to land |
| `[` | Smaller brush |
| `]` | Bigger brush |
| `Shift+F10` | Brushes, or the menu at the cursor |

A tool key only works where that tool is available. `X` takes the Eraser for the active layer. `Shift+F10` and the keyboard context-menu key open the menu for the object at the cursor (or the focused object), or the brush picker on empty ground when the active layer has brushes.

### Move, turn and resize the selection

| Keys | Action |
|---|---|
| `Alt+Left` | Move selection left |
| `Alt+Shift+Left` | Move selection left farther |
| `Alt+Right` | Move selection right |
| `Alt+Shift+Right` | Move selection right farther |
| `Alt+Up` | Move selection up |
| `Alt+Shift+Up` | Move selection up farther |
| `Alt+Down` | Move selection down |
| `Alt+Shift+Down` | Move selection down farther |
| `R` | Turn selection clockwise |
| `Shift+R` | Turn selection anticlockwise |
| `+` | Make selection bigger |
| `-` | Make selection smaller |

These keys act on the map selection while the canvas or a Layers tree row has focus. They do not act while a text field has focus. Hold `Shift` with an `Alt` arrow for a larger move. Turning and resizing apply only to supported selections; read a refusal if something cannot be carried along.

## Menus and panels

| Keys | Where and what happens |
|---|---|
| `F10`, then `Down` | Focus the menu bar, then open the menu. |
| `Left`, `Right` | Move between open menus; within a submenu, its own navigation applies. |
| `Tab`, `Shift+Tab` | Move between controls. On the canvas, Tab instead enters the visible map objects. |
| Arrows | Move between choices where the focused control offers choices. |
| `Enter`, `Space` | Activate a focused button or choice, as supported by that control. |
| `Escape` | Close or cancel the current popup or unfinished action where offered. |
| Arrows, `PageUp`, `PageDown` | Scroll the focused Keyboard shortcuts list. |

`F6` and `Shift+F6` move between the main parts of the editor. Use them to reach the map, the tool settings and the side panel without walking through every control. **Paint river** settings can be reached with `Shift+F6`. While typing a name or note, `F6` reaches its bar and `Shift+F6` returns to the field. The text stays.

## On the map

These keys need the map itself to have focus, rather than a text field or panel control.

| Keys | What happens |
|---|---|
| Arrows | Move the keyboard cursor. |
| `Shift` with arrows | Move the cursor farther. |
| `Space` | Do what a click does: place a point or symbol, select at the cursor, or put a brush down and lift it. |
| `Backspace` | Remove the last point of unfinished drawing. |
| `Enter` | Finish drawing; with Select in **Polygon** mode, place a selection boundary point. |
| `Ctrl+Enter` | In Select's **Polygon** mode, close the selection boundary and select what is inside. |
| `Escape` | Cancel unfinished drawing or put the tool away. With Select, clear the selection. |
| `Tab` | Go through the active layer's objects that are in view. |

### When a map object has focus

After Tab reaches a map object:

| Keys | What happens |
|---|---|
| `Space` | Select only this object (on a Battle room or opening, `Enter` does the same). |
| `Shift+Space` | Add it to the selection, or remove it. |
| `Ctrl+Space` | Also add or remove it; use the literal Control key even on macOS. |
| `Enter` | On a fill, open or close its symbols for Tab; on a road or river with Select, enter point editing. |
| Arrows | On a focused Battle door or window, slide it along its wall. |
| `Escape` | Return to the canvas (or from a fill's symbol back to the fill, closing it). |

### Draw with a brush

Press `Space` to put the brush down. Move with the arrows to paint. Press `Space` again or `Enter` to lift it. `Escape` cancels the stroke. When there is no stroke in progress, `Escape` puts the brush away and takes Select.

### Draw a polygon or line

Place points with `Space`. `Backspace` takes the last point back. `Enter` finishes; `Escape` cancels. Some tools need a minimum number of points before finishing is possible. Outline to land shows a proposal that must then be kept.

### Write a name along a line

With Name in hand, use `Enter` to place points of its line at the cursor, `Backspace` to remove one, and `Space` to end the line and start typing. In the text field, `Enter` adds the name and `Escape` cancels it. These differ from the polygon keys because Enter is used to shape the name's line first.

## In the Layers tree

| Keys | What happens |
|---|---|
| `Up`, `Down` | Move between rows. |
| `Left`, `Right` | Close or open a branch, or move to its parent or child. |
| `Home`, `End` | Go to the first or last row. |
| `Enter`, `Space` | Activate the row. |
| `F2` | Rename the focused row in place, where allowed. |
| `Delete` | Delete that row's object or eligible layer, rather than the whole map selection. |
| `Ctrl+Shift+Up`, `Ctrl+Shift+Down` | Move a layer or group among its siblings. |
| `Alt` with arrows; `R`, `Shift+R`, `+`, `-` | Move, turn or resize the current map selection. Plain arrows still navigate the tree. |

While renaming, `Enter` keeps the name and `Escape` puts the old one back. The map's main layers cannot be renamed or deleted.

## Mouse and key combinations

The wheel zooms. The middle mouse button, or `Space` held while dragging, moves the view. A brush's `Space` action above is for the keyboard cursor when you are not panning with a drag.

On a Battle map, `Ctrl` held while placing or dragging reverses **Snap to grid** for that action. With Room, `Shift` makes a dragged rectangle square.

![Three marks for where the keyboard is: a blue cross for the cursor on the map, a blue ring on a map object, and a blue box round a row in Layers.](images/keyboard-focus.png)

Back to [Home](Home.md).
