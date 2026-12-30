# Make a package

A package holds drawings you made: symbols, papers, looks, or borders for title boxes. It is a few text files packed into one file that ends in `.fmpack`. You can write those files yourself, or have a language model write them for you.

**What you need**

- A text editor.
- `fantasymapcraft-cli`, the command-line program that comes with FantasyMapCraft. An ordinary ZIP program cannot make a package.
- If you like, a language model of your choice. FantasyMapCraft does not come with one.

There is no way yet to turn a picture (PNG or SVG) into a symbol. Drawings are written as lists of points.

![Two title boxes: on the left a border with a winding vine, on the right the border with diamonds that is made below.](images/title-borders.png)

## Your first package in nine steps

You will make the border on the right.

1. Make a folder called `studs`, and in it a folder called `borders`.

2. In `studs`, save this as `pack.toml`. Put your own name in place of `robin`: small letters, then a point, then the name of the package.

   ```toml
   format = 3
   id = "robin.studs"
   version = 1
   name = "Studded border"
   authors = ["Robin"]
   licence = "CC0-1.0"
   made = "hand"
   modes = ["world", "city"]
   ```

   `made` says how it was drawn: `hand`, or `llm` for a language model. `CC0-1.0` lets everybody use it for anything.

3. In `borders`, save this as `studs.toml`:

   ```toml
   id = "studs"
   name = "Studs"

   [corner]
   size = [384, 384]
   parts = [
     { role = "ink", fill = [{ outer = [[0, 0], [384, 0], [384, 64], [64, 64], [64, 384], [0, 384]] }] },
     { role = "ink", fill = [{ outer = [[128, 224], [224, 128], [320, 224], [224, 320]] }] },
   ]

   [top]
   size = [1024, 256]
   parts = [
     { role = "ink", fill = [{ outer = [[0, 0], [1024, 0], [1024, 64], [0, 64]] }] },
     { role = "ink", fill = [{ outer = [[448, 160], [512, 96], [576, 160], [512, 224]] }] },
   ]

   [side]
   size = [256, 1024]
   parts = [
     { role = "ink", fill = [{ outer = [[0, 0], [64, 0], [64, 1024], [0, 1024]] }] },
     { role = "ink", fill = [{ outer = [[96, 512], [160, 448], [224, 512], [160, 576]] }] },
   ]
   ```

   A border is drawn in pieces. The program mirrors the corner for the other three, and repeats the top and the side until they are long enough. Each pair of numbers is a point, across and down from the outer corner. 1,024 is as much as the height of the title's letters.

4. Open a terminal in the folder that holds `studs`, and type this:

   ```sh
   fantasymapcraft-cli pack make studs --out robin.studs-1.fmpack
   ```

   If something is wrong in your files, it names the file and the line, and makes nothing. It never writes over a file that is there.

5. In FantasyMapCraft, open a World or City map. Choose **File → Asset packages…**, press **Add a package…** and choose `robin.studs-1.fmpack`.

6. Look at the little picture, and press **Add**.

7. Choose **Finish → Title box**, type a title and press **Add a title box**.

8. Under **Box**, choose **Studs (Studded border)**.

9. Change something: a larger diamond, a thicker line. Write `version = 2` in `pack.toml`, make `robin.studs-2.fmpack` and add it. **Every change needs a new version number**: two different packages with the same number are kept apart, and you would not know which is which. Then remove version 1.

## Let a language model draw it

Give it the page [The pack file](../pack-format.md), which says exactly what may be in a package, and the two files above as an example. Then ask for one thing at a time:

> Write `borders/vine.toml` for a FantasyMapCraft package, following section 5.5 of the page. A band runs round the box, and a vine winds along it with small leaves. The vine must leave each piece at the height where it enters the next one, and meet the corner there too. In the middle of the top edge there is a small shield. Answer with the file only.

The vine border in the picture was made by a language model. When the program refuses the file, copy its message to the model and ask it to mend that. When something looks wrong, say what you see: "the vine jumps where two pieces meet".

Look at your border with a short title and a long one, with and without a line under it, and in more than one look.

## Symbols, papers and looks

They work the same way, each in its own folder. The page on [the pack file](../pack-format.md) has them all:

- **Symbols**: section 4. Section 7.6 has a whole small package with one symbol, a sand dune, that you can copy.
- **Looks, colours and papers**: section 5.

## Give it to others

First make sure that you may. Everything in it has to be your own work, or something whose licence lets you pass it on. Write the licence into `pack.toml`.

- **To a friend**: send the `.fmpack` file.
- **On GitHub**: make a release in a repository of yours, and attach the `.fmpack` to it. Copy the link of the attached file and give people that. They paste it under **To download** ([how](Asset-packages.md#get-packages-from-a-link-or-a-folder)).
- **Several packages, one link**: put a list called `packages.toml` into your repository, and give people `https://raw.githubusercontent.com/NAME/REPOSITORY/main`. Section 11 of [the pack file](../pack-format.md#11-a-list-of-packages) shows such a list.

Never put a changed file under an old version number: other people's maps name that very version.

## Have it listed in the program

The project keeps a list of its own, which everybody sees under **To download → From FantasyMapCraft**. There is nothing in it yet. To offer your package for it, send the `.fmpack` file in a pull request on the project's GitHub page (**Help → Project page on GitHub**). [Contributing](../../CONTRIBUTING.md#offer-an-asset-package) says how, step by step. It may be drawn by hand or generated with AI, but it has to be 100 % your own original work, and it is released under `CC0-1.0`. Somebody looks at each package before it is listed.
