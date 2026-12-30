# Paper, looks and frames

A **Look** chooses how a map is drawn: its colours, symbols, lines and lettering. **Paper** is the sheet underneath it. You can change either and keep the other.

## Choose another look

On a World or City map, choose **Paper → Look**. Click one of the offered looks. The same map is drawn another way. World maps offer four looks; City maps currently come with one (**Market Town**). Battle maps do not have a **Paper** tab or **Palette** panel.

Your paper stays, and so do symbols you picked by hand and colours you gave to things. **Undo** takes the change back.

**Paper → Palette** changes the colours of the whole map. To colour one thing only, pick it and use **Properties ›**. Look at the heading there first: **All land** or **The sea and all lakes** changes more than the thing you clicked.

![The same World map twice, in the look Parchment and in the look Marker. The land, the names and the paper stay; colours, symbols and lettering change.](images/two-looks.png)

## Change paper

Choose **Paper → Set paper** and pick a sheet. **Wear**, **Roll** and **Marks** change it, and the map shows it at once.

**Show the paper's marks** is for grain, stains and dark edges. They lie **Under the map** or **Over the map**.

For rolled paper, choose **Rolled sheet**, or tick the edges to roll under **Roll**.

![A World map on a sheet rolled at the top and bottom, beside the Set paper panel with its Wear and Roll controls.](images/rolled-paper.png)

With **The map runs into the rolls**, the map goes on under the rolls. **Look under the rolled paper** (`Ctrl+Shift+L`) then shows you what they hide while you draw. An export has the rolls all the same.

Battle maps lie on rock or grass and have no paper.

## Draw over a sketch

1. On a World or City map, choose **Paper → Reference picture**.
2. Press **Choose a picture…**. Use a PNG or JPEG no larger than 16 MiB, at most 8,192 pixels a side and 24 million pixels in all.
3. Adjust **Opacity** so you can see your map and sketch together.
4. While this tool is active, drag the picture to move it. Use a corner to resize it and the round handle to turn it. You can also set its placement by number.
5. Use **Lock it in place**, then choose your drawing tool.

The picture is kept in the `.fmap`. It is never in an export. **Show it** hides or shows it in the editor. Uncheck **Lock it in place** first if you want to move, resize, turn, replace or remove the picture; **Remove picture** removes it from the map.

### Before sharing a map with a picture

A picture file may hold private details that you cannot see: where and when it was taken, its camera, its author or a small copy of the picture. Whoever gets the `.fmap` gets those details too.

**Remove private data**, beside **Replace picture…**, removes those details without changing how the picture looks. It is offered when the picture has them, even if the picture is locked. Undo and the recovery copy still hold them until you save and close the map. Save and close before sharing it.

Only use a picture you have permission to use.

## Add a title

1. Choose **Finish → Title box**.
2. Type a **Title** and, if you like, a **Line under it**. Press **Add a title box**.
3. Under **Box**, choose a **Border** and a colour. Under **Letters**, change the lettering.
4. For another text or size, change it and press **Apply to the title box**.

To move it, take **Select** and drag it.

![The Title box panel: under Box, the borders One line, Double line, Cut corners, Banner and, chosen, Vine from a package; the map's title has that border.](images/title-border.png)

**More borders** come in packages. Add one with **Asset packages…**, just below the borders, and its border stands among the others with the package's name behind it. You can also [make a border yourself](Make-a-package.md). When you give the map to somebody, send the package's file too: without it they see one of the program's own borders.

## Set distances and a scale bar

1. In **Finish**, choose **Scale bar and frame**. On a City map, it is **Scale bar, frame and key**.
2. Under **What the map measures**, type **The map's width** and **Unit**, such as `500` and `miles`.
3. Press **Apply both**.
4. Under **Scale bar**, press **Add a scale bar**.
5. Set its length and **Boxes**, then **Apply to the scale bar**. Use **Select** to drag it into place. With a frame, the bar starts inside it.

This is what **Measure** and the scale bar go by. It does not change the size of a printed page.

## Add a frame or compass

In the same panel, open **Frame** and choose a **Style** other than **None** to add the frame. Once a frame is on the map, set **Distance from the edge, in map units** and **Thickness**, then **Apply to the frame**. **Corners** adds an ornament to each corner.

The frame keeps clear of torn paper, and the title, scale bar and key go inside it.

Under **Outside the frame**, **Paper only** hides what lies beyond the frame, and **The map goes on** shows it up to the edge of the page. Nothing is deleted.

For a compass, use **Symbols** in **Finish** and place one of the offered drawings.

A World map's **Travel grid** adds hexes or squares for counting journeys. A City map's **Key of places** numbers standalone buildings and squares. See [City maps](City-maps.md).

[Export and print](Export-and-print.md) explains how paper rolls and frames appear in files.
