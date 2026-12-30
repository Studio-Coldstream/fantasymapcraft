# Battle maps

Rooms, walls and doors on a grid, or a clearing in the woods.

## A small dungeon, step by step

1. On the start screen, choose **Battle** and **Rock**, and press **Start**. You see solid stone with a grid on it. A cell is the space one token stands on.
2. Choose **Floors → Room**. Drag from corner to corner. Drag a second room against the first: they share the wall between them.
3. Choose **Walls → Door or window** and click the wall between the rooms.
4. Choose **Ground → Cave** and drag round the shape of a cave, some way off. Then choose **Tunnel** on the bar above the map and drag from the cave to a room.
5. The room's wall is still there. Choose **Walls → Door or window**, then **Arch**, and click where the tunnel meets it.
6. Choose **Props → Table** and click in a room. For beds, chests and barrels, choose **Props → Symbols**.
7. Choose **Notes → Number rooms**.
8. Save with `Ctrl+S`. For a picture, press **Export**; for playing online, see [Take it to a game](#take-it-to-a-game).

The rest of this page says more about each of these.

![A finished battle map: a bedroom, a hall with a long table and a store room, all numbered, and a tunnel to a cave with a pool.](images/battle-finished.png)

## Start

Under **Start from**, choose **Rock**, solid stone to cut rooms and caves from, or **Outdoors**, grass for woods, streams and huts. **Cells wide** and **Cells high** set how large the map is. To change the ground later, choose **Ground → Properties ›** with nothing selected, and look for **Lies on**.

## Rooms

1. Choose **Floors → Room**.
2. Drag from one corner to the opposite corner. Hold `Shift` for a square. You can also click the two corners.
3. For another shape, choose **Corners** on the room tool's bar. Click its corners and press `Enter`.
4. Draw another room against the first. They share the wall where they meet.

Choose the floor and wall materials on the tool's bar before drawing. **Walls** also offers **Room**.

![Three rooms that share the walls where they meet, one of them drawn with Corners. The bar above shows Rectangle, Corners, the floors and what the walls are built of.](images/battle-rooms.png)

## Doors and windows

1. Choose **Walls → Door or window**.
2. Choose the kind offered on its bar.
3. Point at the wall where it should go. An arrow shows which way it will face; move to the other side of the wall to change it. Then click. **Turn round** on the bar turns the one you just put.
4. Press `Escape` when done.

**Wall** draws a wall that stands on its own. With **Select** (`V`), click a door or window to slide it along its wall or change its **Kind** and **State** (**Shut**, **Open** or **Locked**) in **Properties ›**. **Faces** says which way it faces, and the outline round it has its point on that side. **Turn round** makes it face the other way, and so does `Alt` with an arrow key across the wall. An open door swings to the side it faces, and a secret door has its mark there; a window has its sill on the other side. A shut door looks the same from both.

From the keyboard, `Space` puts one in the wall at the cursor; `Alt` with an arrow then slides or turns it.

## Move or change a room

Take **Select** (`V`) and click inside a room. Drag it to move it. Its contents go along when **Goes along when it is moved or copied** is on in Properties. Locked contents stay where they are.

Drag a square handle to resize the room. `Alt` with an arrow moves the selection. `Ctrl+D` duplicates it and `Delete` removes it.

Open **Properties ›** for **Floor and walls**, and a rectangular room's **Width** and **Height** in cells. Room actions include **Join with another room…**, **Cut a shape out…** and **Split in two…**. Joining needs rooms that share a wall.

Click a wall of the selected room to select that wall. `Escape` returns to the room. Its Properties lets you change **Built of** or **Put in a door or window**.

## Dig caves or paint outdoors

In **Ground**, choose **Cave** and drag round the shape. For a passage, choose **Tunnel** on its bar and drag along the way; it joins the caves it meets. Where a tunnel reaches a room, the wall stays until you put a door or an **Arch** in it.

For outdoor ground:

- **Ground brush**, in **Ground**, paints grass, earth, bog or stone.
- **Water brush** and **Pool**, in **Water**, make streams and pools.
- **Cliff brush** and **Rocks brush**, in **Terrain**, add cliffs and rocks.
- **Forests brush**, in **Trees**, adds trees.

A path painted across a stream makes a ford: the water runs on over it. To fill in a stream, take **Eraser** on the **Water** tab.

## Furnish and number rooms

**Props → Symbols** has furniture and other things. **Table** places a table with its chairs; you can move each of them afterwards.

In **Notes**, **Number rooms** numbers the rooms that have no number yet, from the top left on. With **Note** you click and type a note or a number of your own; `Enter` adds it, and **Size** on its bar makes the letters larger or smaller. See [Names and text](Names-and-text.md).

## Grid and snapping

**Grid**, at the end of the row of tabs, shows or hides the lines. **Snap to grid** (`Shift+G`) beside it makes rooms, walls and props keep to the grid, usually to half cells; the choice next to it changes that. Hold `Ctrl` while you place or drag to have it the other way for once.

## Take it to a game

For a virtual tabletop, choose **Export → Virtual tabletop**. It makes a `.uvtt` file: the picture, with the walls and doors that block sight. Blue lines on the map show what the tabletop will see. See [Export and print](Export-and-print.md#virtual-tabletops).
