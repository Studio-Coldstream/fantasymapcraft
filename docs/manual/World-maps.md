# World maps

Choose **World** for a continent, island, kingdom or region. A region with no sea can start with **Land all over**. To draw every coast yourself, start with **Empty sea**.

## Find the tools

| Tab | What it holds |
|---|---|
| **Paper** | Paper, looks, colours and a reference picture |
| **Land** | Land, coasts, ground colours, **Generate** and **Decorate** |
| **Water** | Rivers; lakes are made with the **Eraser** in **Land** |
| **Terrain** | Mountains, hills, woods and symbol fills |
| **Places** | Settlements, other symbols and roads |
| **Realms** | Coloured territories |
| **Names** | Names and **Tidy names** |
| **Finish** | Title, scale bar, frame, compass symbols and travel grid |

These tabs are layers of the map. See [Working with layers](Working-with-layers.md) if a tool seems to be missing.

## Paint a coast

1. Choose **Land → Land brush** (`B`).
2. Choose **Beach**, **Ragged** or **Rocky** beside **Shore:**. Raise **Roughness** if you want to see more of it: at 100 % the three look much alike until you zoom in.
3. Drag on the map to add land. Let go to finish the stroke.
4. Use `[` and `]` for a smaller or bigger brush.
5. Take **Eraser** (`X`) in **Land** and paint into the land to make sea, bays or lakes.

**Rubs out**, on the Eraser's bar, says whether it takes away land or only its colour.

With **Keep size on screen**, the brush stays as large on your screen when you zoom, so you can zoom in for fine work.

![One long coast: smooth where Beach was chosen, finely torn in the Ragged stretch and with crags in the Rocky stretch. Above it the bars of the Land brush and the Eraser, with Shore and Rubs out.](images/world-coasts.png)

## Draw an island by its outline

Choose **Outline to land** (`O`). Sketch the outline, or place points around it. Dragging gives a more natural shape than a few points. The program draws a coast along your line. On the bar above the map, choose the **Shore:** and how far the coast may **Wander** from your line, or press **Try another**. Then press **Keep**, or `Escape` to drop it.

**Land by points** makes land that follows the points you click. Click round the shape and press `Enter`. `Backspace` removes the last point.

## Generate more land

1. Choose **Generate** (`G`).
2. Under **Where to make land**, choose **The whole map** or **An area you draw**. For the latter, draw the area on the map.
3. A selected realm, ground colour or piece of land can also be the area: choose **Inside** followed by its name.
4. Set the land choices. Changing a slider keeps the same **Seed**; **Try another** changes it.
5. Wait for the proposed land, then press **Keep** or **Discard**.

**Replace the generated land** decides what happens to the land you generated before: ticked, it goes; not ticked, the new land is added to it. The box is ticked by itself only while you have changed nothing on that land, so look at it before you press **Keep**. After you open a saved map again, it is never ticked by itself.

![Three pieces of land proposed for the whole map, beside Generate land with Replace the generated land ticked.](images/world-generate.png)

## Colour the ground

Take **Ground colour brush** in **Land**. Choose a ground kind offered on its bar and paint over land. This changes the ground's colour; it does not add mountains or tree symbols. Use the tools in **Terrain** for those.

## Decorate the land

**Decorate** proposes rivers, terrain, settlements, names and roads. The settings say how much to add. The summary counts **Rivers**, **Symbols**, **Settlements**, **Names** and **Roads**. Point at a row to read more about it. Press **Keep** when you like what the map shows. If you press it early, the bar says **Keeping…** until the map is ready; `Escape` still drops it then.

When you decorate again, look at **Replace the last decoration** first. Ticked, the earlier decoration goes, with everything you changed in it; the panel says how many changes that is. Not ticked, it stays and more is added.

## Lock the land when it is done

On the **Land** tab, a click beside a small thing picks the land under it, and a drag then moves all of it. When your coast is finished, press the lock beside **Land** in **Layers ›**. Unlock it before you paint a river to the sea, because the river cuts into the coast.

## Finish a region

Add [roads, rivers and realms](Roads-rivers-and-realms.md), then [names](Names-and-text.md). In **Finish**, use **Travel grid** for hexes or squares to count journeys. Set distances with **Scale bar and frame**.

[Export](Export-and-print.md) makes the picture. [Save](Saving-and-getting-work-back.md) keeps the editable map.
