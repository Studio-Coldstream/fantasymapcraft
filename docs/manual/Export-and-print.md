# Export and print

**Save** keeps an editable `.fmap`. **Export** makes a file to show, print or use elsewhere. Export uses the map as it is now, even before you save. A stroke still being drawn is left out: finish it first.

## Make an export

1. Press **Export** at the top, or `Ctrl+E`.
2. Choose **Format**, **Size** and **Area**.
3. On World and City maps, choose whether to **Include names** and **Include decorations**. On Battle maps, use **Include room numbers and notes**.
4. Press **Export to a file…** and choose a destination.
5. Wait for the result. **Cancel export** stops an export in progress.

**Export again** writes the map as it is now over the same file, with the settings of the last time. If you changed the settings, use **Export to a file…**.

![The Export panel beside the map: Export to a file… at the top, then Format, Size with the paper sizes, Area with Crop and its four numbers, and Include names and decorations.](images/export-panel.png)

## Choose a format

| Format | Use it for |
|---|---|
| **PNG** | Sharing a picture, printing, or a tabletop background |
| **SVG** | A drawing file for another drawing program or printing |
| **PDF** | A page to print or send to someone |
| **Virtual tabletop** | A Battle map picture with walls and openings, in `.uvtt` |
| **3D model** | The map on a sheet in a `.glb` file |

SVG and PDF stay sharp at any size, but for rolled paper, which is a picture inside them.

## Choose a size

For PNG, **Width in pixels** sets the width; height follows the exported area's shape. The allowed width is 1 to 16,384 pixels, though a very large picture can still exceed available memory.

The presets fit the map inside these sizes:

| Preset | Size |
|---|---|
| **Screen HD** | 1,920 × 1,080 pixels |
| **Screen 4K** | 3,840 × 2,160 pixels |
| **A4** | 210 × 297 mm |
| **A3** | 297 × 420 mm |
| **Letter** | 8.5 × 11 inches |

The map keeps its shape and is never stretched: a square map in **Screen HD** becomes 1,080 × 1,080 pixels. A wide map lies across the page.

In a PNG, the space outside torn or rolled paper is see-through. It takes the colour of whatever the picture lies on.

For a PNG print preset, **Dots per inch** sets detail at that paper size. A value of `300` is a useful starting point for printing. Higher values make larger files and need more memory.

SVG and PDF also offer paper presets. For printing, choose the paper you have: after a PNG, **Screen HD** may still be chosen.

**To print**, export a PDF, open it in your PDF reader and print from there. FantasyMapCraft does not print by itself.

## Export only part

Choose **Crop** under **Area** (or press **Use the current view**, which switches to **Crop** and fills the fields from the view you are looking at). Set **X (map units)**, **Y (map units)**, **Width (map units)** and **Height (map units)** as needed.

Export cropping leaves the editable map untouched. It is different from **Edit → Crop to the map…**, which removes off-page content.

A reference picture is never exported. Hidden layers are left out. Rolled paper and frame settings still affect the picture. **Look under the rolled paper** changes only the editor view.

For a player copy, turn **Include names** off on World and City maps. On Battle maps, turn **Include room numbers and notes** off to omit the **Notes** layer. On World and City maps, turn **Include decorations** off to omit the Finish layer, including the title and frame. Save a separate export file name to keep your full version too.

## Virtual tabletops

On a Battle map, choose **Virtual tabletop**. The file includes the picture, sight-blocking walls, and doors and windows.

1. Set **Pixels per cell**. The quick choices are `70`, `100` and `140`; the allowed range is 8 to 1,024.
2. Leave **Include the grid** off if your tabletop draws its own grid.
3. Leave **Include room numbers and notes** off for a player copy.
4. Leave **Show secret doors** off to write secret doors as wall. Turn it on for their door marks.
5. Leave **Show on the map what the tabletop will see** on. Read the counts and warnings. The format has no windows, for one: a window is written as an open door, so tokens may pass it.
6. Export to a file ending in `.uvtt`, then import it in your tabletop using its own controls.

The overlay uses solid lines for sight blockers, thick bars for shut doors and dashes for openings that can be seen through. Rings mark wall ends that light can go round; two rings mark an end just short of another wall. Check unintended gaps.

![A battle map with blue lines on its walls and round its cave, thick bars at shut doors and dashes at an arch and a window, beside the Export panel for a virtual tabletop.](images/export-tabletop.png)

Trees and painted rock do not block sight; walls and doors do. A crop is widened to whole cells.

For a picture sized to the grid instead of a `.uvtt` file, choose **PNG**, **SVG** or **PDF** and select **Pixels per cell**.

## 3D

**3D model** makes a `.glb`: the map's picture on its sheet of paper, including its roll. It does not turn houses, trees or rooms into standing 3D models. A cropped export is a flat sheet.

Set **Width of the map's picture in pixels**, then export. Open the file in a 3D program or game engine that reads glTF.

What you may do with your maps: [FAQ](FAQ.md#may-i-sell-a-map-i-made).
