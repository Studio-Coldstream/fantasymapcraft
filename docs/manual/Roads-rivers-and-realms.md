# Roads, rivers and realms

These tools follow points you place. Click along the way, then press `Enter` to finish. `Backspace` removes the last point. `Escape` cancels unfinished work or puts the tool away. The bar above the map has the tool's settings.

## Roads, trails and sea routes

On a World map, choose **Places → Road**. Choose **Road**, **Trail** or **Sea route** on the bar, then click the route's points and press `Enter`.

On a City map, use **Streets → Street** instead. End on an existing street to join it.

You can also drag a route. Releasing finishes a freehand route, or extends points you placed before the drag. Begin with clicks if you want to decide every bend.

## Draw a river

A World map has two river tools in **Water**:

- **Paint river**: drag either way between the sea and land, or inland. The river flows toward the sea and cuts into the coast at its mouth. If the message says that **Land** is locked, unlock it in **Layers ›** first. The path may appear as a dashed line until you let go.
- **River by points**: place points along the river and press `Enter`. The river winds along them. It widens towards the sea.

**River width** is on the bar of both tools. With **One width all along**, the river is as broad at its spring as at its mouth. City maps have **River by points** too; there, a river is widest where you begin.

![Paint river in hand on a World map. Its bar has River width and One width all along.](images/rivers.png)

For a lake on a World map, take the **Eraser** (`X`) in **Land** and take the land away where the water shall be. A river can start or end in it.

Battle maps use **Water brush** and **Pool**; see [Battle maps](Battle-maps.md).

## Change a road or river

1. Take **Select** (`V`) and click the line. Zoom in for a thin one.
2. Open **Properties ›**.
3. A road's **Kind** changes it between the offered route kinds. **Curve** chooses **Smooth** or **Straight** where offered.
4. Use **Edit points** (`E`) to change its points on the map.

For a selected river, **Try another shape…** offers another winding course. To move the whole line, stop editing its points first.

Trees make way for a road. If a wood is locked or [frozen](Symbols-woods-and-ranges.md#change-a-wood-you-already-made), it stays as it is; select it and press **Arrange again** when you want it to fit.

## Draw a realm

On a World map:

1. Choose **Realms → Realm**.
2. Choose one of the eight numbered colours on the bar.
3. Click around the territory. Use at least three boundary points.
4. Press `Enter` to finish.
5. Take **Select**, select the realm and give it a **Name** in Properties if you want to find it by name in lists and Search.

That object name is not printed as a map label. Use **Names → Name** for visible text.

A realm is a territory laid over the map. Its colour shows only on land. It does not create land within its boundary. To generate land there, select the realm, choose **Land → Generate**, and choose **Inside** followed by its name.

## Measure a journey or area

**Measure** is the last tool in the row under the tabs, on every layer (and can also be started from **Search**). Click points along the journey, or drag along a road or river. The length so far is shown above the map; `Enter` finishes. The next point starts a new measurement.

Choose **Round an area** to measure an area. Set the map's distance unit under **What the map measures** in **Finish → Scale bar and frame** (on a City map, **Scale bar, frame and key**). A Battle map measures in cells and feet. For a selected realm's area, open Properties and press **Measure its area**.

Measurements do not draw a new road or boundary.
