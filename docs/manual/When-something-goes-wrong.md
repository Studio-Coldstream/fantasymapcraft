# When something goes wrong

Three things help with nearly everything: read the line below the map, which says why something was refused; press `Ctrl+Z` to take a change back; press `Escape` to stop what you are doing.

## I cannot find a tool

Press **Search** (`Ctrl+K`) and type what you want to do. It finds every tool, and things on your map too.

Each tab has its own tools, and each kind of map its own tabs: **Road** is in **Places** on a World map, and **Street** in **Streets** on a City map. The start screen has no map tools; open a map first.

## The side panel shows the wrong thing

**Properties** shows what you have selected, or, with nothing selected, the tool in your hand. Click the thing you mean with **Select** (`V`), or press `Shift+A` to select nothing.

**Properties** and **Layers** share one panel; the switch at its top goes from one to the other.

## All my land moved

Press `Ctrl+Z`. On the **Land** tab, a click beside a small thing picks the land under it, and a drag moves all of it. Look at the blue label before you drag. When your land is finished, press the lock beside **Land** in **Layers ›**.

## Keep says Keeping…

The map is still being drawn. Your proposal is kept as soon as you see it. `Escape` drops it.

## It says there are warnings

Click **warnings** at the bottom right to read them. **Show it** takes you to the thing that is meant.

## My changes to a wood do not appear

After you change the mix under **The whole wood**, press **Apply to the wood** (**Apply to the fill** for other fills). A tree you coloured by hand keeps its colour. See [Symbols, woods and ranges](Symbols-woods-and-ranges.md#change-a-wood-you-already-made).

## I cannot select, move or erase something

- **Is a brush in your hand?** Take **Select** (`V`).
- **Is it locked or hidden?** Look for the lock and the eye beside it in **Layers ›**.
- **Is it land?** Land is picked by a click only on the **Land** tab, on City and Battle maps on **Ground**. On any tab you can draw a box round it, or choose it in **Layers ›**.
- **Is it in another layer?** Turn off **Only the active layer (Alt)** above the map.
- **Does the Eraser take the wrong thing, or nothing?** It works on the open tab. **Rubs out**, above the map, says what it takes.
- **Is it under a paper roll?** Turn on **View → Look under the rolled paper**.

## What I saw on the map is gone

**Generate**, **Decorate** and **Outline to land** show you a proposal first. Press **Keep** to have it on your map. **Discard**, `Escape` or another tool drops it.

## A stroke appears only after I let go

**Paint river** and some other tools show a dashed line while you drag, and draw the real thing when you let go.

## A stream runs over my path

That is meant: a path painted across a stream makes a ford. To fill in the stream, take **Eraser** on the **Water** tab.

## Names cover things, or have a band behind them

**Tidy names** moves names to clearer places; you can also drag them yourself. For the band, select the name and choose **Outline → None** in **Properties ›**.

## The exported picture is not what I see

- **Names, a title or notes are missing**: tick **Include names**, **Include decorations** or, on a Battle map, **Include room numbers and notes**.
- **Something else is missing**: look in **Layers ›** whether it is hidden. A reference picture is never exported.
- **Only a part is there**: choose **Whole map** under **Area**.
- **The settings are those of last time**: **Export again** uses the old ones. Press **Export to a file…**.

## Light leaks through a wall in a tabletop

In **Export → Virtual tabletop**, turn on **Show on the map what the tabletop will see**. A ring marks a wall's end that light can go round; two rings mark a small gap before the next wall. Close the gaps you did not mean.

## Export failed

Open **Export** and read what it says near the buttons. Is there room on the disk, and may you write in that folder? If memory ran out, choose a smaller size.

## My map will not save or open

Read the message: it says why.

- **It will not save**: the disk may be full, or another program may be using the file. Keep the map open and save it somewhere else with **Save as…**.
- **It will not open**: the map may need a newer FantasyMapCraft; the message names the version. See [older and newer versions](Saving-and-getting-work-back.md#older-and-newer-versions).

## The program stopped

Start it again. At **Recover a map?**, press **Recover**, then save the map. See [Get lost work back](Saving-and-getting-work-back.md#get-lost-work-back).

## The program does not start

- **Windows**: did you choose **Extract All** for the `.zip`? The program does not run from inside it. If Windows warns you, see [Install and update](Install-and-update.md#windows).
- **Mac**: see [The first time](Install-on-a-Mac.md#the-first-time).
- **Linux**, from a `.tar.gz`: start `bin/fantasymapcraft` in a terminal. It says what is missing. If the program runs but no window opens for choosing a file, install `zenity`.

## Text is too small

Choose **View → Text size**. **View** also has high-contrast colours and **Less motion**.

## There are boxes where symbols should be

The map uses a package you do not have. See [Asset packages](Asset-packages.md#a-map-needs-a-package-you-do-not-have).

## None of this helps

Choose **Help → Report a problem…**. Say what you did, what you expected and what you saw, with the exact message. You see everything before it is sent; see [Help and updates](Help-and-updates.md).
