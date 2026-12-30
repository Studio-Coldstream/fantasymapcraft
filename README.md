<p align="center"><img src="crates/ui-egui/assets/logo/sextant.svg" width="112" height="112" alt="FantasyMapCraft: a sextant"></p>

<h1 align="center">FantasyMapCraft</h1>

<p align="center"><b>Draw the maps of your own worlds, towns and dungeons.</b><br>
A free, open-source map maker for Linux, Windows and Mac. It works offline, and your maps are yours forever - to share and enjoy.</p>

<p align="center">
<a href="../../releases"><b>Download</b></a> ·
<a href="../../wiki"><b>Manual</b></a> ·
<a href="docs/manual/Your-first-map.md">Your first map</a> ·
<a href="../../issues">Report a problem</a>
</p>

> **This project is very much in a pre-alpha version.** Development is currently unfunded and might be slow at times.

The idea is to have a modern fantasy map crafting system, with a proper vector drawing engine and built-in MCP capabilities.

![Orravey, a world map on old paper: a large land with mountain ranges, forests, rivers, a lake, roads and named towns, islands about it, a compass and a sea serpent](docs/images/world-orravey.webp)

*Orravey, in the Parchment look. An AI agent drew it with the program's own tools, over MCP. Everything on it can be moved, redrawn or taken away.*

## Install

The first version is out as a **candidate**: good enough to use, and not yet tried by many. The files are under [Releases](../../releases):

| System | File | What to do |
|---|---|---|
| Windows 10 or 11 <!-- to be tried --> | `.msi` | Open it. If Windows says "protected your PC", press **More info**, then **Run anyway** |
| Windows, without installing | `.zip` | **Extract All**, then open `fantasymapcraft.exe` |
| Mac with Apple silicon <!-- to be tried --> | `.dmg` | Drag it to Applications and open it there. The first time, allow it under **System Settings → Privacy & Security → Open Anyway** ([step by step](docs/manual/Install-on-a-Mac.md)) |
| Ubuntu 22.04, Debian 12 or newer | `.deb` | Open it with your software installer, or `sudo apt install ./` and the file's name |
| Other Linux | `.tar.gz` | Unpack it and start `bin/fantasymapcraft` |

Windows and the Mac ask because we have not paid for their certificates. Go on only if you got the file from this page.
`SHA256SUMS.txt`, beside the files, lets you check that a download arrived whole.

The program is free and open: [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), as you choose. More under [Licence](#licence).

## Three kinds of map

- **World**: paint land and sea with coasts that look drawn, brush on mountains and forests, run rivers and roads through them, and name it all.
  Or start from generated land and make it yours.
- **City**: choose a village, town or large city. Draw the streets and let houses line them. Put a wall round the town, with towers and gates.
- **Battle**: rooms, walls and doors on a grid, or a clearing outdoors with trees, cliffs and water. Export for a virtual tabletop, with walls and
  doors in place.

| Pencil | Marker | Battle |
|---|---|---|
| ![A world in thin pencil lines](docs/images/world-pencil.png) | ![The same world in bold black and white](docs/images/world-marker.png) | ![A river crossing with woods, a cliff, a bog and a hut, seen from above](docs/images/battle-river.png) |

![A small walled town: houses along three streets, a guildhall, a church, a market square, a river and a key of places](docs/manual/images/city-finished.png)

![The window: a World map in the middle with proposed mountains, forests, rivers and towns, and the Decorate panel on the right](docs/manual/images/first-map-decorate.png)

## Why you may like it

- **It looks drawn.** Coasts, mountains and paper have the unevenness of a hand. Change the look, and the whole map is drawn again in it.
- **Things make way for each other.** Lay a road through a forest and the trees step aside. Move a town and they come back.
- **Your work is safe.** Undo takes back step after step. If the program or the computer stops, the next start offers you your map with its edits.
- **Pictures for play and print.** PNG, SVG and PDF, for the screen, for paper, and for a virtual tabletop.
- **Your maps are yours.** We claim nothing in the maps you make. The symbols and looks that come with it are free
  for everybody (CC0).
- **It can grow.** Add packages of symbols, papers, looks and title borders that others made, or [make one yourself](docs/manual/Make-a-package.md)
  and [offer it to everybody](CONTRIBUTING.md#offer-an-asset-package).
- **An assistant can help, if you let it.** Turn automation on, and an AI assistant of your choice can draw on the map you have open. What it did for one
  request is one step to undo. Without it, nothing of the kind runs.

## Learn it

The [manual](docs/manual/Home.md) starts with [your first map](docs/manual/Your-first-map.md), a [town](docs/manual/City-maps.md#a-small-town-step-by-step) and a [dungeon](docs/manual/Battle-maps.md#a-small-dungeon-step-by-step), and goes on to every tool. Short answers are in the [FAQ](docs/manual/FAQ.md). In the program, **Search** (`Ctrl K`) finds any tool by name, and `F1` lists the keys.

## For the command line, and for agents

What the tools do, commands do too, in `fantasymapcraft-cli` and over MCP:

```sh
fantasymapcraft-cli new --kind world --title "Hallowmere" --out hallowmere.fmap
fantasymapcraft-cli run world.generate --map hallowmere.fmap --params '{"kind":"one_land","seed":23}'
fantasymapcraft-cli run world.dress    --map hallowmere.fmap --params '{"seed":23}'
fantasymapcraft-cli export --map hallowmere.fmap --format png --size 3000 --out hallowmere.png
```

**Agent Generated Example**: six maps an AI assistant made from nothing, with these commands only.

![Six maps on one page: the island Orravey on parchment, the Vale of Skarrow in pencil on a scroll, Kazhur in black marker, the walled town Eddlewater, the rooms under Varrow Priory, and a broken bridge at Tolwick.](docs/images/agent-generated-example.webp)

An assistant reads and writes only in the folders you name. [Every command](docs/tools.md) · [the map file](docs/map-format.md)

## Build it, or help

It is written in Rust, all of it. With a current stable Rust:

```sh
cargo run --profile release-checked -p fantasymapcraft
```

Ideas and faults are welcome in [Issues](../../issues), and asset packages as pull requests: [CONTRIBUTING.md](CONTRIBUTING.md) says how.
[AGENTS.md](AGENTS.md) tells how the code is laid out and what a change must pass, for people and agents alike;
[docs/scorecard.md](docs/scorecard.md) says plainly what is checked and what is not.

## AI declaration

This software was inspired by [ArtCraft](https://github.com/storytold/artcraft)'s initiative on building apps in Rust, but instead of doing any kind of reimplementation,
we ended up with our very own take and design. We followed the [Craft Anything](https://github.com/storytold/craft-anything) outline, using agentic engineering for all the coding.

All map art is generated by our built tools and under [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/).

## Licence

The program is [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), as you choose. The symbols, looks and papers that come with it are CC0. Fonts, some
icons and libraries by others keep their own licences: [ATTRIBUTION.md](ATTRIBUTION.md), and in the program under **Help**, **Licences…**.

[♥ If you enjoy this, please buy the developer a coffee!](https://buymeacoffee.com/coldstream)
