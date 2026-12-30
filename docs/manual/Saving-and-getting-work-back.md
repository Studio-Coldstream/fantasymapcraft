# Saving and getting work back

Your map is a file that ends in `.fmap`. Save it even when you also export a picture: you cannot go on drawing from a picture.

## Save and open

- **File → Save** (`Ctrl+S`) writes the map to its file. The first save asks for a folder and name.
- **File → Save as…** (`Ctrl+Shift+S`) writes it under another name.
- **File → Open map…** (`Ctrl+O`) opens a saved map.
- On the start screen, **Your maps** lists remembered maps. Select one to see its preview, then press **Open map**. **Open a map…** lets you find another file.

Beside the map's name, at the top, you see how things stand: **Saved**, or **Edited, not saved**. In a browser, saving downloads the file.

If you close, open another map or quit with unsaved changes, **Save changes?** offers **Save**, **Don't save** and **Cancel**. **Don't save** throws the changes away for good; they cannot be recovered.

## Get lost work back

**The program or the computer stopped.** Start FantasyMapCraft again. It asks **Recover a map?** and lists the maps that were open.

1. Press **Recover** beside your map. It opens with your edits.
2. Save it with `Ctrl+S`.

![The question Recover a map?, with the map The Lantern Coast, when it was last edited, and the buttons Recover, Skip and Later.](images/recover.png)

**Skip** passes over one map, **Later** over all of them. Neither deletes anything, and you are asked again at the next start, unless the question says that a skipped map is not offered again.

This works because the program keeps every edit aside as you make it. Your `.fmap` file itself changes only when you save.

**You did something you did not want.** Press `Ctrl+Z`, once for each step. **History**, at the top, lists the steps to go back to. It lasts until you close the map.

**You closed the map with Don't save.** Those changes are gone. The file is as you last saved it.

If the program stopped while you were painting, that one stroke may be asked about separately. In **Search** (`Ctrl+K`), **Recovered strokes** lists such strokes, **Restore stroke** keeps one and **Discard stroke** drops one.

If the program says that edits are no longer kept for recovery, for example because the disk is full, save at once.

In a browser, what is kept aside lies in the browser's storage, and the browser may delete it. Save often, and keep the downloaded files.

## If the file changed elsewhere

Another window, or a folder shared between computers, can change the file while you have it open. You then see **Changed elsewhere**, and saving asks what to do:

- **Save as…** keeps your edits in another file.
- **Open the changed file** shows the version saved elsewhere.
- **Save mine here** puts yours in its place, and keeps the other version in a file beside it.
- **Cancel** leaves everything as it is.

The question names each file, so you can find both versions later.

## Older and newer versions

**A map from an older version** opens, and its file stays as it is. When you first save it, the program may ask: **Save as a new file** keeps the old one, which the older program can still open. **Replace the old file** does not.

**A map that needs a newer version** is not opened, and not changed. The message says which version you need.

A map saved with a trial version from before 0.2.0 does not open: the map file was a draft then.

The command line can bring a whole folder up to date. It writes new files beside the old ones:

```sh
fantasymapcraft-cli update --folder maps
```

## Give a map to somebody else

**To look at, print or play on**: send a picture. See [Export and print](Export-and-print.md), also for leaving out names your players should not see.

**To work on**: send the `.fmap` file.

- They need FantasyMapCraft, in your version or a newer one. A map cannot be saved for an older version.
- If you added [asset packages](Asset-packages.md) and the map uses them, send their `.fmpack` files too, if their licences allow it.
- Whoever has the file sees everything in it, hidden layers and secret notes too, and a [reference picture](Paper-looks-and-frames.md#before-sharing-a-map-with-a-picture) if there is one.

## Keep copies

Copy your `.fmap` files to another place from time to time. **Save** first proposes a folder called `maps`, which is here:

- Windows: `%LOCALAPPDATA%\FantasyMapCraft` (type that in the address bar of the file explorer)
- Mac: `~/Library/Application Support/FantasyMapCraft` (in Finder: **Go**, **Go to Folder**)
- Linux: `~/.local/share/fantasymapcraft`
