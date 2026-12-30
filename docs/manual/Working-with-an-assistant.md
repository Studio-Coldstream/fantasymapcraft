# Working with an assistant

An AI assistant can draw on your map while you watch, if you let it. FantasyMapCraft does not come with one: you need an assistant program that can use MCP, the usual way for assistants to work with other programs.

## Let it work on your open map

1. Open a map in the desktop app. Save a copy if you want a separate starting point.
2. Choose **File → Let automation connect**.
3. Open the **Automation on** indicator. Press **Copy this for your assistant**.
4. Add the copied settings to your assistant's MCP server settings.
5. Replace each `FOLDER` with a folder it may read or write. Start the connection in your assistant.
6. The indicator changes to **Automation connected** when a program connects. Open it to see the program and its allowed folders.

**Copy the command** offers the same connection as a terminal or PowerShell command. A terminal example is:

```sh
fantasymapcraft-cli mcp --connect --automation-read-root maps --automation-write-root maps
```

Here `maps` must be a folder you want to give it. Write the folder's whole path, such as `/home/robin/maps`. `fantasymapcraft-cli` came with the program; if the terminal does not find it, write its whole path too.

![Automation on, opened: the steps Copy this for your assistant, add it as an MCP server and put your own folder where it says FOLDER, then Copy the command, Lock what is on the map now and Stop automation.](images/automation.png)

## Ask for a small change first

For example:

> Look at this World map. Add a name beside the northern town. Leave the land and existing names alone. Tell me what you changed.

Or on a Battle map:

> Add a table and chairs in the larger room. Keep the doors clear. Do not move the walls.

Look at the result on the map: assistants make mistakes.

## What the connection allows

A connected program can change the open map and how the window looks. It cannot open, save or close maps, undo your work or unlock it. You save the open map yourself.

Its file access is limited to the read and write folders it was started with. Both kinds of folder must be given. This restriction applies to the FantasyMapCraft connection; it does not change permissions of other tools your assistant may have.

**Lock what is on the map now** protects existing things from automation changes. It can still add things over them and change the whole map's look. Locked woods do not move aside for new roads. **Unlock it again** removes the locks added by this control.

Use **History** to review work. Automation steps for a request can appear together. **Undo** can take them back. **Stop automation** disconnects programs and cancels an active automation job; completed edits stay until you undo them. Automation starts off each time you launch the app.

## Make a map from the command line

These commands make an island map, decorate it, then export a picture. Run them in a writable folder. The JSON quoting below is for a POSIX shell, such as Bash.

```sh
fantasymapcraft-cli new --kind world --out isles.fmap
fantasymapcraft-cli run world.generate --map isles.fmap --params '{"kind":"islands"}'
fantasymapcraft-cli run world.dress --map isles.fmap
fantasymapcraft-cli export --map isles.fmap --format png --out isles.png
```

Each editing command writes the map file. If it refuses to replace an older version's map, use `--out another-name.fmap` to keep that original. `--replace-older` explicitly allows replacing it.

To inspect commands without guessing their arguments:

```sh
fantasymapcraft-cli tools
fantasymapcraft-cli run world.generate --help
fantasymapcraft-cli export --help
```

The [command reference](../tools.md) gives all command names, parameters and their supported status.

## An assistant without the editor

An MCP server without `--connect` works on its own map:

```sh
fantasymapcraft-cli mcp --automation-read-root maps --automation-write-root maps
```

Both folders are still required. Ask the assistant to create the map, then use `map-save` with an `out` path beneath its write folder. Open that `.fmap` in the editor. Unlike a connected editor session, this separate session can create and save its own map.

## Recover command-line work

```sh
fantasymapcraft-cli recover --list
fantasymapcraft-cli recover --map-id ID --out recovered.fmap
```

Replace `ID` with an ID from the list. If interrupted strokes remain, `run brush.recovered --map-id ID` lists them; `brush.restore` and `brush.discard` handle them. Read their help for required parameters.

For scripts, `--json` gives a structured result. Exit status `0` means done, `1` means refused or failed, `2` means incorrect usage, and `3` means edits were kept for recovery but the map file was not written. Do not treat status `3` as a completed save.
