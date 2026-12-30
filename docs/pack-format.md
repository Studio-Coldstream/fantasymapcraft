# The FantasyMapCraft pack file

This is the written specification of a pack (`.fmpack`): a file of symbols, looks, colours and lettering that maps draw from, made by anybody. It says
what is in the file, what each part means and every bound it is held to (§1 to §6), how a pack is made from a drawing (§7), and what a program does
with a pack and with one it is too old for (§8, §9), and how packs are offered for download (§11). It is for programs; how a person makes a pack is told elsewhere.

**Where it stands.** This describes **pack format 3**, for packs that others make; our own are in formats 1 and 2 (§10). The program reads and writes the
file (§1 to §6, §8's limits) but for a drawing's own colours (§4.3), which it refuses by their name; it does not make packs from drawings yet (§7). Until the
first release format 3 may change without migration. From then on packs that others made depend on it, and a change is a new format (§9). The
limits of a pack (§8) are measured and settled. Those marked *proposed* are of the build from a drawing (§7.4): they are measured when it is written.

The words MUST, MUST NOT, SHOULD and MAY are used as in RFC 2119. *The app's own packs* are those the project makes; their ids have no point.

## 1. The file

To make a package from a folder containing `pack.toml` and the files below, run
`fantasymapcraft-cli pack make FOLDER --out FILE.fmpack`. Without `--out`, the file
is named after the folder, beside it, with `.fmpack` as its extension. The command
checks the same rules as adding a package, reports faults by file (and line for
a TOML error), and writes the canonical archive described here. It refuses to
replace an existing file: choose another output name. An ordinary ZIP renamed
to `.fmpack` does not have this layout; use `pack make` instead.


A pack is a ZIP archive laid out as a map file is ([map-format.md](map-format.md) §2: the records' fields, no gaps, no two names alike, every date
1980-01-01), but that a name has up to 80 characters, with these entries and no other:

| Entry | Holds | |
|---|---|---|
| `mimetype` | `application/vnd.coldstream.fantasymapcraft.pack+zip`, nothing else | first, stored |
| `pack.toml` | what the pack is (§3) | second, stored |
| `history.toml` | optional: what is the same in earlier versions of the pack (§6) | |
| `looks/<id>.toml` | a look (§5.1) | |
| `palettes/<id>.toml` | what each colour role is painted with (§5.2) | |
| `papers/<id>.toml` | a sheet of paper (§5.4) | |
| `borders/<id>.toml` | a border for title boxes (§5.5) | |
| `symbols/<id>.toml` | a drawing (§4) | |
| `themes/<id>.toml` | lettering, and which drawings stand for a kind of thing (§5.3) | |

After the first two the entries follow by path, byte by byte, each deflated or stored. Every entry but `mimetype` is TOML 1.0 in UTF-8. `<id>` is the
`id` inside the file. A pack holds no program, no picture, no font and no address that anything is fetched from.

**What is refused.** A file, a field, a role or a kind that this document does not name, a field given twice, a number out of its bounds, a reference
to something the pack does not have, and an outline in another form than §4.2's are refused with the file and the reason: never left out, never
repaired. "Optional" fields MAY be left out; every other field MUST be there.

### 1.1 The first bytes

A program finds out what it has been given from the start of the file, before it looks at the archive's directory or the file's size. For all time, in
every format:

- `mimetype` and then `pack.toml` come first, stored, each with its local header as map-format §2 lays it out, and `pack.toml` is TOML 1.0 of at most
  64 KiB.
- At the top level of `pack.toml` these five keep their meaning: `format`, a whole number; `needs`, a program's version, numbers with points between
  them, at most 16 characters; `id`; `version`; `name`.

A reader MUST look at these five first, passing over whatever else `pack.toml` has. `format` alone decides whether it can read the pack: where the
number is higher than it knows it reads no further and says so (§9). `needs` is only for the words of that message; a writer MUST give it for a format
later than 3, and leaves it out for 3, which every released program reads.

### 1.2 The hash

A map names a pack by its id, its version and its **content hash**: BLAKE3 over the paths and the bytes of all entries but `mimetype`, in path order
(`pack.toml` in its place among them), as map-format §4.4 says it. It names the content, not the file: packing the same files again does not change
it.

## 2. Values

- **Ids** of what is in a pack: 1 to 64 characters of `a-z`, `0-9`, `_`, `-`, in parts with a point between them; no part is empty or begins with `-`.
- **A pack's id** is its maker's name, a point and the pack's own (`anna.desert`): an id as above of at least two parts and at most 40 characters,
  whose first part is none of `con`, `prn`, `aux`, `nul`, `com0` to `com9` and `lpt0` to `lpt9`, which some systems take for a device in a folder's
  name. An id without a point is the app's (§8).
- **Names**, and every other text a person reads: on one line, not blank, with no control character, no line or paragraph separator and none that
  turns the direction of text. Lengths are in characters. A name is in English where the pack is to be translated, else in any language.
- **Numbers** that are not said to be whole MAY have a fraction and MAY be written without one; they are read as 64-bit floats. TOML's `inf` and `nan`
  are refused everywhere.
- **Hashes** are 64 hexadecimal digits, small letters.
- **The grey of a colour** is `(2126 × red + 7152 × green + 722 × blue + 5000) ÷ 10000`, rounded down, in whole numbers from the colour's three
  channels.
- **Colours** are `"#rrggbb"`, or `"#rrggbbaa"` where this document allows one that is see-through: sRGB, 8 bits a channel, straight alpha.
- **Positions and lengths in a drawing** are whole numbers in its own box (§4), `x` to the right and `y` down.
- **A unit** is a map unit in World and City, and a cell of the grid in Battle. Lengths in a look, a theme or a paper are in map units and may have a
  fraction.
- **Kinds of map** are `world`, `city` and `battle`, always in this order where several stand in a list.

## 3. `pack.toml`

| Field | Value |
|---|---|
| `format` | 3 |
| `needs` | §1.1; left out in format 3 |
| `id` | the pack's id (§2) |
| `version` | the pack's own, a whole number from 1 to 4,294,967,295. **What is given out under a version never changes**: any change to any file is a higher one |
| `name` | 1 to 64 characters |
| `authors` | 1 to 16 names, each 1 to 64 characters. What the pack says of itself; nobody has checked it |
| `licence` | an SPDX licence expression, at most 256 characters, such as `CC0-1.0`. For all of the pack |
| `made` | how the drawings came about: `hand`, `code` (a program a person wrote), `llm` (a language model wrote the drawing or the program), `image-model` (made by an image model, or traced from its picture), `mixed` |
| `note` | optional: 1 to 200 characters on how it was made |
| `modes` | the kinds of map it is for, 1 to 3 |
| `symbol_palettes` | a table from a kind of map to one of the pack's palettes, for each kind the pack has symbols of (§5.2) |
| `kept_slots` | optional: a table from a slot of the pack to another of its slots, at most 1,024. The pack keeps the first one's drawings only for the maps that have them: they are drawn as ever and offered for nothing new, and whoever would take one takes the second. The second has a drawing for every kind of map the first has; no slot stands on both sides, and one that is kept is not in `area_slots` |
| `area_slots` | optional: the slots (§4.4) whose drawings can fill an area, sorted, each once, at most 1,024. The pack has a symbol of each |
| `sizes` | optional: a table from a slot of the pack to 10 to 1000: in percent of the size its drawings give (§4.1) they are placed |
| `slot_names` | optional: a table from a slot of the pack to `{name, words}`, at most 1,024: what a person calls this kind of thing, 1 to 64 characters, and `words` (optional), up to 16 of 1 to 32 characters by which it is found too. A program uses its own name for a slot it has one for |

A look, a palette or a symbol for a kind of map that is not in `modes` is refused.

## 4. Symbols

A symbol is one drawing: `symbols/<id>.toml`, at most 2 MiB.

### 4.1 The fields

| Field | Value |
|---|---|
| `id` | its id, as the file is named |
| `mode` | the kind of map it is drawn for |
| `slot` | what kind of thing it is (§4.4) |
| `variant_group` | optional: an id shared by drawings of a slot that join one another, as the pieces of a range do |
| `weight` | 1 to 65,536: how often it is picked among the drawings of its slot, relative to the others |
| `view` | `oblique` (seen from the side and above: it stands, and what stands lower on the map is drawn over it) or `top_down` |
| `size` | `[width, height]` of its box, each 1 to 4,194,304. Every point lies in the box, from `[0, 0]` to `size` |
| `anchor` | the point of the box that is put where the symbol is placed; it lies in the footprint or on its edge |
| `default_size` | how wide the box is placed at a map's symbol size 1, in 1,024ths of a unit, 1 to 4,194,304. The height follows |
| `footprint` | the ground it stands on: a polygon (§4.2), not empty. Other symbols keep off it |
| `own` | *not read yet, and refused.* Optional: 1 to 6 colours of the drawing's own (§4.3), opaque, no two alike |
| `parts` | 1 to 1,024 parts, in the order they are drawn |

A **part** is `{role, kind, fill}`: the colour role it is painted in (§4.3), its kind, and `fill`, a region (§4.2) that is not empty.

| `kind` | A part that is |
|---|---|
| `fill` | the body of the thing. A colour a person gives the whole symbol goes to its body, by the slot (§4.4) and else by the role of the filled parts |
| `ink` | line work |
| `shade` | a side in shade. A palette MAY draw it as dots (§5.2) |
| `accent` | a small thing on it: a door, a flag, a band |

What stands on the ground is every part, but for those in City's `shade` and Battle's `shadow`, which lie over what is beside the thing.

At most 65,536 points in a symbol, with its footprint; at most 1,024 polygons in a region and holes in a polygon.

### 4.2 Outlines

A polygon is `{outer, holes}`, a region a list of polygons, inside by the non-zero rule, in the one form that map-format §4.1 gives for a map's
regions. There is no line without a body: a stroke is stored as the outline of its ink (§7.4).

### 4.3 Colour roles

A drawing has no colours but roles: a map's look paints them, so one drawing suits every look. A role belongs to its kind of map, and another is
refused.

| World | Paints |
|---|---|
| `paper` | the sheet; what is left white: walls, hides, crowns |
| `ground` | land, the body of a hill or a mountain |
| `sea`, `water_ink` | water, and lines in and round it |
| `shade` | a side in shade |
| `forest`, `forest_shade` | crowns, and their side in shade |
| `ink` | lines |
| `settlement` | roofs and doors |
| `realm_1` to `realm_8` | the colours of realms |
| `biome_grass`, `biome_forest`, `biome_farmland`, `biome_marsh`, `biome_desert`, `biome_highland`, `biome_tundra`, `biome_waste` | the colours of ground |

| City | Paints |
|---|---|
| `ground`, `green`, `water`, `street`, `quay` | open ground, gardens and trees, water, roadways, quays and timber |
| `roof_tile`, `roof_slate` | roofs of houses |
| `landmark` | churches, halls, walls: what stands out |
| `shade` | shadow and hatching, over whatever it falls on |
| `ink`, `window` | lines; glass and dark openings |

| Battle | Paints |
|---|---|
| `surround`, `floor`, `joint`, `planks`, `green` | the rock outside, flagstones, their joints, boards, grass |
| `wall`, `wall_cap`, `door` | a wall, its light top, a door |
| `water`, `water_edge` | water and its edge |
| `wood`, `stone`, `metal`, `accent` | what props are made of, and the one colour that stands out |
| `ink`, `grid` | lines; the grid |
| `shadow` | a cast shadow, over whatever it falls on |

**A role is painted** by the first of these that has a colour for it: the object's own colours on the map, the map's own colours, the palette of the
map's look, the palette the pack names for the symbol (`symbol_palettes`).

**A drawing's own colours** *(not read yet: a symbol with `own` is refused by that name)***.** `own_1` to `own_6` are the first to the sixth colour of the symbol's own list, `own`. They stay as drawn in every look:

- A part MAY name one that the list has, and each colour of the list is used by a part.
- No palette and no look has them, and a map's own colours do not touch them. The colours of one object on the map do, by the same names.
- They are the drawing's alone: `own_1` of another drawing, or of another pack, is another colour.
- In print without colour each is its grey (§2).
- They are part of the drawing: two that differ in one are not the same drawing (§6).

### 4.4 Slots

A **slot** is a kind of thing: `terrain.hill`. A map stores the slot and a number that picks one of its drawings, so each look draws the thing in its
own way; a person MAY also place one exact drawing. A slot's id has at least two parts. Its **first word** decides what a program does with it, so it
is one of these:

| First word | Kind of map | A thing that | Beyond its group in the list |
|---|---|---|---|
| `terrain` | World | is the land itself | its foot takes the colour of the ground it stands on; a colour given to it goes to `ground`, darker in the shaded side. A later word `mountain`, `range` or `hill` says which of these the eraser takes it for |
| `tree` | World | grows | its group is the one the eraser and the brushes take for trees |
| `settlement` | World | people live in | |
| `landmark` | World | stands alone | `landmark.bridge` and what begins with it and a point lie among the places, over the roads |
| `ornament` | World, City | is no part of the land: a compass, a corner, an animal | a colour goes to `paper`. `ornament.corner` is offered for a frame's corners; `ornament.sea` lies over the sea, above the land's symbols |
| `town` | City | is built, planted or laid in a town | the program itself asks for `town.house.small`, `town.house.medium` and `town.house.large` along streets, `town.tower` and `town.gate` on walls, `town.tree` in quarters, and the landmarks of a quarter by name, `town.church` for one |
| `prop` | Battle | stands in a room | `prop.set-` begins the pieces of a table with its chairs, which one tool places together |
| `opening` | Battle | stands in a wall | `opening.door`, `opening.double`, `opening.secret`, `opening.window`, `opening.arch` and `opening.portcullis` are drawn for the doors and windows of a map; open and shut look alike |

Any other first word is refused, and so is one for another kind of map than the symbol's. **What follows the first word is free**: `terrain.dune` is a
new kind of thing that every program lists under its group. Two packs that both have `terrain.dune` mean the same thing: a slot is a word, not a
possession.

## 5. Looks

### 5.1 `looks/<id>.toml`

A look is how a whole map of one kind is drawn.

| Field | Value |
|---|---|
| `id`, `name` | the name 1 to 64 characters |
| `mode` | the one kind of map it is for |
| `palette` | optional: a palette of this pack, of the same kind |
| `theme` | optional: a theme of this pack that is for this kind |
| `filled_by` | optional: the id of one of the app's own packs. A new map in this look takes what this pack has no drawing for from that one first |
| `styles` | a table from a layer of that kind of map (`world.land`; map-format §4.5 names them) to its style, at most 64 |

A **style** has at least one of these:

| Field | Value |
|---|---|
| `fill`, `ink` | optional: the layer's colour, and that of its lines |
| `water_line` | optional: `{distance, width}`, a line in the water along the coast: `distance` more than 0, at most 64; `width` more than 0, at most 16. On `world.water` it is drawn round lakes, and `width` is also that of the rivers' banks |
| `coast` | optional, on `world.land` and `city.ground` only: `{smoothing, ripples, shallows, hatching}`, `smoothing` 0 to 4, the others optional and at least one of them |

| Of `coast` | Fields |
|---|---|
| `ripples` | lines stepping out to sea: `count`, whole, 1 to 10; `first` and `spacing`, each more than 0, at most 64; `growth` 1 to 2; `fade` 0 to 1; `pen` |
| `shallows` | bands of colour: `distance` more than 0, at most 64; `bands`, whole, 1 to 24; `opacity` more than 0, at most 1; `colour` |
| `hatching` | strokes across the shore: `near`, `far` and `spacing`, each more than 0, at most 64; `jitter` 0 to 1; `pen` |
| a `pen` | `width` 1/1,024 to 4; `swell` 0 to 1; `wobble` 0 to 4; `breaks` 0 to 0.6 |

Lengths are in map units. A pen's **reach** is how far its ink can lie from the line it follows: `reach = wobble + width × (1 + swell) ÷ 2`. No two
lines may touch, and none the shore, so all of these hold:

| | |
|---|---|
| `ripples` | `spacing > 2 × reach + 0.05` |
| | `first > reach + smoothing + width + 1/128` |
| | the last line is at most 64 from the shore: `first`, and `count − 1` gaps, the first of them `spacing` and each `growth` times the one before |
| `hatching` | `far > near + 3 × width` |
| | `spacing > 2 × reach` |
| | `near > reach + smoothing + width + 1/128` |
| `shallows` | `distance ÷ bands > smoothing + 1/128 + b`, where `b` is the greater of 1/64 and `distance ÷ (16 × bands)` |

They are worked out in 64-bit floats, from left to right, each step rounded to the nearest; nothing else is rounded, and a value that is just equal is
refused.

### 5.2 `palettes/<id>.toml`

| Field | Value |
|---|---|
| `id`, `name`, `mode` | as a look's |
| `roles` | a table from a role of that kind of map to its paint, at least one: a colour, or `"stipple"` |
| `print` | a table with exactly the same roles: `{grey, pattern}`, `grey` 0 (black) to 255 (white) for print without colour, `pattern` optional and `"stipple"` |

`"stipple"` is dots of the palette's `ink` where a drawing has parts of kind `shade` in that role; it MAY stand for `shade` alone, in `roles` and in
`print`, and only in a palette with a colour for `ink`. In a Battle palette only `grid` and `shadow` MAY be see-through.

**The palette of a pack's symbols.** `symbol_palettes` in `pack.toml` names one for each kind of map that the pack has symbols of. It MUST paint every
role those symbols use, but for the drawings' own colours. It is asked last, so what a look does not know of is never left undrawn.

### 5.3 `themes/<id>.toml`

| Field | Value |
|---|---|
| `id`, `name` | the name 1 to 64 characters |
| `modes` | the kinds of map it is for |
| `slots` | optional: a table from a slot to `{variants}`, 1 to 256 symbols of this pack that stand for it in this look, in place of those filed under it. A drawing filed under one slot MAY so stand for another |
| `texts` | optional: a table from an id to a text style |
| `label_classes` | optional: a table from a kind of name to one of `texts`: `sea`, `realm`, `region`, `range`, `river`, `settlement` (World), `district`, `street` (City), `landmark` (World, City), `room_number` (Battle), `note` (all) |
| `aliases` | optional: a table from an id to another of the theme, so that a style keeps an earlier name |

At most 256 of each. An alias is the id of neither a style nor a symbol, and ends at a style.

A **text style**:

| Field | Value |
|---|---|
| `fonts` | 1 to 16 font references; each letter is drawn from the first of them that is there and has it |
| `size` | in map units, more than 0, at most 4,096 |
| `case` | `preserve`, `upper`, `lower` or `title` |
| `spacing` | between letters, in map units, −1,024 to 1,024 |
| `weight` | optional: how much thicker than the font's the strokes are, 0 to 0.2 ems; 0 when left out |
| `fill` | the role the letters are painted in |
| `halo`, `halo_width` | `halo` optional: the role of the line round them; `halo_width` in map units, 0 to 256, and 0 without a `halo` |

A style is for every kind of map in its theme's `modes`: `fill` and `halo` MUST be roles of each of them, and not `own_1` to `own_6`. A pack whose
lettering for two kinds needs roles that only one has makes two themes.

A **font reference** names a font and never carries it:

| Field | Value |
|---|---|
| `sha256` | the SHA-256 of the font's file (§2). **It alone decides** which font is meant: a program has the font when it has a file with this hash |
| `family` | what a person knows it by, with its weight, such as `Source Serif 4 Regular`: a text of 1 to 64 characters |
| `version` | which edition: an id (§2), such as `sha256.e5a4ee6a3d87bb9024796be390c6771e` |

`family` and `version` are for the message when a font is not there, and are matched with nothing. A program that lacks a font draws the letters from
the next in the list, and says so. A maker writes no hash: a look based on one of ours (§7.5) has its text styles from there.

### 5.4 `papers/<id>.toml`

| Field | Value |
|---|---|
| `id`, `name` | the name 1 to 64 characters |
| `recipe_version` | **10**. Which of the program's ways of making a sheet draws it; format 3 has this one, and another number is refused by name. A map stores it with its sheet, so a later way changes no sheet there is |
| `params` | below |
| `roll` | optional: a sheet with rolled edges |

| Of `params`, each 0 (none) to 1 (the most) | Recipe 10 draws |
|---|---|
| `age` | a mottle, and an edge darker towards the rim; and it raises `tint`, and `edge_jaggedness` and `edge_wear` where they are not 0 |
| `edge_jaggedness`, `edge_wear`, `burn` | an uneven edge; nicks, tears and lost corners; a charred edge. With all three at 0 the edge is straight, however old the sheet |
| `stains`, `foxing` | rings and spills; small rust-brown spots |
| `grain` | the tooth of the sheet and its fibres |
| `tint` | the look's paper colour, from as it is to an old brown |
| `folds` | `{cols, rows}`: creases across and down, whole, each 0 to 16 |

| Of `roll` | |
|---|---|
| `turns` | how far it is wound up, 0.4 to 1.6 |
| `looseness`, `waviness`, `corner_curl` | each 0 to 1 |
| `taper`, `skew` | each −1 to 1 |
| `end_flare` | two numbers, 0 to 1: how far each free end opens |
| `edges` | `{top, bottom, left, right}`: which are rolled, `true` or `false`, `false` when left out; at least one is `true` |

What each does to the pixel is the program's (map-format §4.11), held by map-format §5.3: a sheet of recipe 10 looks as the first release drew it, for
ever. The recipe's own contract is the documentation of `crates/paper`.

### 5.5 `borders/<id>.toml`

The border of a map's title box: a panel with the title on it, and a second, smaller line where there is one. World and City maps have such a box. A border is
drawn in pieces, so that one drawing goes round a box of any length:

```text
corner  top  top  middle  top  top  corner
side                                  side       the text stands here, on the panel
side                                  side
corner  top  top   top    top  top  corner
```

| Field | Value |
|---|---|
| `id`, `name` | the name 1 to 64 characters |
| `corner` | a piece: the upper left corner. The other three are it, mirrored |
| `top` | a piece that is repeated along the top edge, from corner to corner; its box is at least 256 wide |
| `side` | a piece that is repeated down the left edge, and mirrored on the right one; its box is at least 256 high |
| `bottom` | optional: a piece for the bottom edge, at least 256 wide. It is drawn as a top one is, with its outer edge upwards, and mirrored. Left out, it is `top` |
| `middle` | optional: a piece put once in the middle of the top edge, over what is repeated there |
| `middle_bottom` | optional, `false` when left out: `middle` is on the bottom edge instead, mirrored as `bottom` is |
| `cut` | optional, 0 when left out: how much of each corner of the panel is cut off, straight across; at most the shorter side of `corner` |

**A piece** is `{size, parts}`: `size` is `[width, height]` of its box, each 1 to 8,192, and `parts` 1 to 32 parts, in the order they are drawn. **All
measures are in 1,024ths of the title's size**, the height of its letters' line: a corner of 1,024 by 1,024 is as large as a capital letter with the room
round it, and a line 50 wide is about as broad as the app's own. The box of a corner begins at the corner of the panel, that of a `top` at its
upper edge, that of a `side` at its left edge, so `[0, 0]` is always the outer corner, and nothing can be drawn outside the panel.

**A part** is `{role, fill}` or `{role, line}`:

| `role` | Paints in |
|---|---|
| `ink` | the colour the title's text style has for its letters |
| `shade` | the same, thin, over what lies under it |
| `panel` | the colour of the panel: to leave a shape out of what was drawn before, or to clear the ground for `middle` |

- `fill` is a list of polygons `{outer, holes}`, `holes` optional: each a list of at least three points `[x, y]`, whole numbers in the piece's box, one after
  another round the outline. It may begin at any point and go either way round. A curve is written as many short straight pieces.
- `line` is `{points, closed}`, `closed` optional: a line 1/20 of the title's size wide with straight ends, its corners cut off. It lies half on
  either side of its points. Its width stays where a piece is stretched.

A border has no other colours, no gradients and no text, and at most 4,096 points in all its pieces. They count among the pack's (§8).

**How it is put together**

- `top`, `bottom` and `side` are repeated a whole number of times, as many as come nearest to their own length and at least once, and are then
  stretched or squeezed a little to end where the corner begins, to no less than half and no more than one and a half times their length. Draw their two ends so
  that they join: what leaves one end is met at the same height at the other, and in the corner where it meets them.
- The first parts of all pieces but `middle` are drawn, then the second parts of all, and so on; at each step `panel` first, then `shade`, then `ink`. So no
  seam shows between pieces: put what goes on from piece to piece, such as a band along the edge, in the same place of each piece's list. The
  parts of `middle` come last.
- The panel is as large as its text needs: about 3/4 of the title's size free at either end, and 2/5 above and below. Where `side`, `top`, `bottom` or `middle` is deeper
  than that, the text keeps a tenth of the title's size clear of it. **It does not keep clear of the corners**, so draw a corner deeper than that along its two outer
  edges, and leave its inner part free.
- The panel is never smaller than two corners with half a repeat, or `middle`, between them, in either direction; the room that gives is shared above and below the text.
- A title box MAY ask for more than a program puts round one: this one stops at 4,096 pieces or 262,144 points, and at a line that crosses itself thousands of times. The map's own
  usual border (map-format §4.6) is drawn then, and the program says so. A repeated piece at least 1,024 long and of at most 100 points never comes near that.

For example, a band with a second, thin line inside it, and a diamond in the middle:

```toml
id = "ruled"
name = "Ruled"

[corner]
size = [512, 512]
parts = [
  { role = "ink", fill = [{ outer = [[0, 0], [512, 0], [512, 96], [96, 96], [96, 512], [0, 512]] }] },
  { role = "ink", fill = [{ outer = [[160, 160], [512, 160], [512, 192], [192, 192], [192, 512], [160, 512]] }] },
]

[top]
size = [1024, 192]
parts = [
  { role = "ink", fill = [{ outer = [[0, 0], [1024, 0], [1024, 96], [0, 96]] }] },
  { role = "ink", fill = [{ outer = [[0, 160], [1024, 160], [1024, 192], [0, 192]] }] },
]

[side]
size = [192, 1024]
parts = [
  { role = "ink", fill = [{ outer = [[0, 0], [96, 0], [96, 1024], [0, 1024]] }] },
  { role = "ink", fill = [{ outer = [[160, 0], [192, 0], [192, 1024], [160, 1024]] }] },
]

[middle]
size = [768, 384]
parts = [
  { role = "panel", fill = [{ outer = [[0, 192], [384, 0], [768, 192], [384, 384]] }] },
  { role = "ink", fill = [{ outer = [[96, 192], [384, 48], [672, 192], [384, 336]] }] },
]
```

A map names a border as it names a symbol, by the pack and the `id` (map-format §4.6).

### 5.6 Not in format 3

Brushes, line styles, frames, patterns other than `stipple`, floors, and a theme that inherits from another: a pack that has one is refused by its
name, so that nobody believes in something that is not drawn: `brushes/`, a style's `brush`, a look's `paper`, a theme's `extends`, `lines`, `line_classes`,
`ornaments`, `treatments` and `fills`, the `dependencies` of `pack.toml`, a symbol's `line`, and `ledger.toml`, which is the project's own. Each MAY come in a later format, on the day it is drawn (§9).

One rule for **brushes** holds from now on, as maps name a brush without its pack: the id of a brush in a pack that is not the app's MUST be the
pack's id, a point and the brush's own (`anna.desert.reed`), 64 characters in all.

## 6. `history.toml`: earlier versions

A map names one exact content. Where that is not here but another version of the pack is, this file tells which of its drawings are the same. It is
written by the tool that builds the pack, from the earlier files it is given, and MAY be left out: nothing is then known to be the same.

`earlier` is a list of at most 256, by version and then hash, each lower than the pack's own version:

| Field | Value |
|---|---|
| `version`, `content_hash` | an earlier content of this pack |
| `same` | optional: the symbols of this pack that are the same drawing there; sorted, each once |
| `in_place_of` | optional: the symbols of this pack that were drawn anew and are meant to take the place of the one of their id there; sorted, each once, none of them in `same` |

Two symbols are **the same drawing** when their files say the same but for the words of a comment, they are placed as large (`sizes`), and the
palettes the two packs name for them paint their roles alike. A symbol in neither list is another drawing, and one there without a word on it stands
in for nothing. At most 1 MiB.

A later version of a pack MUST have every look, slot, text style, paper and border that an earlier one had (map-format §4.4). It MAY leave out a drawing. The
tool that builds a pack holds it to the versions it is given.

## 7. From a drawing

A **source** is what a person or a language model makes; the **build** makes the pack of it. The least a source can be is one SVG file: everything
else has a usual value, and what has none is asked for (name, authors, licence, `made`). The same build runs in the program's window and in its
commands. **From the same source, with its `pack.lock` where it has a look (§7.5), one release of the build gives the same bytes on every system.** A
later release MAY give others.

### 7.1 The source

A folder holds `pack.toml`, `symbols/*.svg` and, written by the build, `pack.lock`; one SVG MAY hold one symbol or all of them. A source's `pack.toml`
has the fields `id`, `version`, `name`, `authors`, `licence`, `made`, `note` and `sizes` of §3, and

| Field | Value |
|---|---|
| `kind` | the one kind of map the drawings are for |
| `slots` | optional: a table from a slot to `{name, words, area}`: §3's `slot_names`, and whether it can fill an area. Left out, `area` is true for `terrain` and `tree` |
| `symbols` | optional: a table from a symbol's id to `{weight, view}`, where they are not the usual |
| `look` | optional (§7.5) |

**One symbol is one named group.** Each outermost group of the SVG, or layer of Inkscape, is one symbol; its name is the slot, a point and a number,
`terrain.dune.1`, and is the symbol's id. The name is `inkscape:label` or `id`, the first of them that has this form. In the window a group with
another name is a question; for the commands it is an error.

### 7.2 Scale and place

50 pixels of the SVG are a unit in World and City, 100 are one in Battle: the thing is placed as large as it is drawn. A pixel is SVG's `px`, 96 to an
inch: where the outermost `svg` gives `width` and `height` as lengths, they and `viewBox` say how large the drawing is; where it gives neither, or per
cents, a unit of its coordinates is a pixel. The build puts the drawing in a box whose grid is four times as fine as the one it is placed on (`size`
is four times `default_size`), and works out:

| | Usual | Otherwise |
|---|---|---|
| the box | the drawing with 1/16 unit free on every side | – |
| `anchor` | World: the middle of the drawing's lower edge. City and Battle: its middle | the middle of an element named `<symbol>.anchor` |
| `footprint` | World: as wide as the drawing, from its lower edge up an eighth of its height. City and Battle: the drawing's bounds | a closed path named `<symbol>.footprint` |
| `weight`, `view` | 1; `oblique` in World, `top_down` in City and Battle | in `pack.toml` |

The two named elements are not drawn.

### 7.3 Colour is the role

A shape painted in a colour of the **key** is in that role:

| Kind of map | The key |
|---|---|
| World | `paper` `#efe3c6`, `ground` `#d8c49a`, `shade` `#b99c6a`, `forest` `#7f8f5b`, `forest_shade` `#61723e`, `ink` `#1f1508`, `settlement` `#64281b`, `sea` `#bfd0c6`, `water_ink` `#3d5862` |
| City | `ground` `#e6dcc4`, `street` `#f6f0e2`, `roof_tile` `#b4583e`, `roof_slate` `#64707a`, `landmark` `#d7b98a`, `water` `#7fa3b1`, `quay` `#c5baa4`, `green` `#a1ae78`, `window` `#3f4b55`, `shade` `#6b5a4e`, `ink` `#2e2a26` |
| Battle | `wood` `#8b5c3d`, `stone` `#8c867b`, `metal` `#4d5358`, `accent` `#5e1c14`, `door` `#6e4a1f`, `wall` `#3b3430`, `wall_cap` `#d9d2c4`, `joint` `#6f675c`, `water` `#4f7f8c`, `green` `#7c8858`, `shadow` `#7a7090`, `ink` `#1d1a17` |

The key says which role is meant, not how it will look: `shadow` is a plain colour in the drawing and falls see-through on the floor of the map. Roles
that are not in the key are for looks, not for drawings.

- **A colour that is nearly one of the key**, no more than 8 from it in each of red, green and blue, is an error that names the one meant.
- **Any other colour is the drawing's own** (§4.3), at most six in a symbol, in the order in which they are first used.
- A stroke is of kind `ink`, and so is a shape filled in `ink` or `water_ink`. A shape filled in `shade`, `forest_shade` or `shadow` is of kind
  `shade`. Any other is of kind `fill`.
- A shape that says nothing of its fill is black, as SVG has it, and black is not in the key.
- The palette of the pack's symbols (§5.2) is written by the build, with the id `symbols`: the roles they use, each in its colour of the key but for
  these, and each with its grey: City's `shade` `#3a2f2a`; Battle's `door` and `wall` `#2b2724`, `joint` `#7d756a`, `shadow` `#110c0759`.

### 7.4 What is taken of SVG

**Taken:** `svg`, `g`, `path` with every command, `rect`, `circle`, `ellipse`, `line`, `polyline`, `polygon`; `fill` and `fill-rule`; `stroke`,
`stroke-width`, `stroke-linecap`, `stroke-linejoin`, `stroke-miterlimit`; `transform`; `viewBox`; these as attributes or in `style`, colours in any of
SVG's notations. What is hidden (`display: none`) is not drawn. `title`, `desc`, `metadata`, what is in Inkscape's own names and what lies in `defs`,
where nothing can refer to it, are passed over.

**Refused, with the element and what to do instead; never dropped:** text, images, gradients, patterns, filters, masks, clips, `use`, style sheets,
dashes, an opacity between 0 and 1, links, scripts, an entity or a document type, and a stroke under a transform that stretches it more in one
direction than in another ("in Inkscape: Path, Stroke to Path").

**A stroke becomes the outline of its ink:**

1. The path is transformed, and its curves are made of straight pieces that lie within 1/256 unit of them. The points are rounded to the grid of the
   box; from here on all is in whole numbers.
2. The width is rounded to the grid, at least two steps.
3. Caps are butt, square or round, joins bevel, miter or round, as SVG means them, but for one thing: past its limit a miter is cut off there, where
   SVG would make a bevel. It shows at very sharp corners only.
4. A path without length is a dot with a round cap, and nothing with another.
5. The outline is brought to the form of §4.2. A shape that is filled and stroked is two parts, the fill first.

Fills are treated alike: steps 1 and 5, with their own rule for what is inside. This is an approximation within the bound of step 1, not the exact
curve.

**Limits of a source.** An SVG is a stranger's file as a pack is, and a small one can ask for much work. These are checked in this order, each before
what it bounds is made, and past one the build stops and names the limit and the element:

| When | Limit |
|---|---|
| before a file is read | 8 MiB an SVG *(proposed)*, 64 KiB `pack.toml` and `pack.lock`, 1,024 files, 64 MiB together |
| while it is parsed | 64 elements inside one another, 50,000 elements an SVG *(proposed)*; 200,000 path commands and points an SVG *(proposed)*, a command repeated without its letter counted each time |
| each number | finite; after all transforms, no point further than 4,096 units from the drawing's origin, and no stroke wider than 64 units. A transform that squeezes a shape to a line is an error |
| while curves are made straight | 250,000 points a symbol *(proposed)*, counted before each curve is divided, from how many pieces it needs |
| while strokes are outlined and outlines are brought to their form | 1,000,000 points a symbol *(proposed)*, held at once in what is being made; and a budget of 2²⁶ steps a symbol and 2³⁰ a source *(proposed)*, a step for each point taken in and each pair of edges compared |
| the symbol | §4.1's bounds |

The work is done beside the window. It can be stopped at any time, between two symbols and inside one, wherever a step is counted; a build that was
stopped, or refused, leaves no pack.

### 7.5 A look based on one of ours

```toml
[look]
based_on = "world-parchment/parchment"
coast = "ripples"
[look.colours]
ground = "#e3c58f"
```

`based_on` is a pack's id and a look's: one of the app's own packs, for the same kind of map; no other look MAY be a base, so no licences mix. `coast`
is optional: `plain`, `ripples`, `shallows` or `hatched`, each with the app's own measures; left out, it is the base's. `colours` is a table from a
role to its colour.

**The base is pinned.** The first build takes the base from the pack the program has and writes `pack.lock` beside the source: `[base]` with the
pack's `id`, its `version` and its `content_hash`. Every later build takes that very content; where the program does not have it, it says so and
builds nothing. A maker who wants today's base deletes the file. The window keeps it with the drawing.

The build copies the base's **settings**: the layers' styles, the palette, the text styles and the coast. It lays the given colours over the palette,
with the grey of each for print, and over the layers:

| Kind of map | A given role paints of the layers |
|---|---|
| World | `paper`: `world.paper` and `world.places`, their fills. `ground`: the fill of `world.land`. `sea`: the fill of `world.water`; `water_ink`: its ink. `shade`: the fill of `world.terrain`. `ink`: every other ink |
| City | `ground`: the fills of `city.paper` and `city.ground`. `water`, `street`, `landmark`, `roof_tile`: the fills of `city.water`, `city.streets`, `city.walls`, `city.buildings`. `ink`: every ink |
| Battle | `floor`: the fill of `battle.floors`. `surround`: the fill of `battle.ground`. `wall`: the fill of `battle.walls`. `door`: the fill of `battle.openings`. `ink`: every ink |

It copies **no drawing and no list of drawings**: the theme it writes has the base's text styles, and `slots` with none but this pack's symbols.
`filled_by` is the base's pack. So "Parchment with my mountains" is this look and drawings of `terrain.mountain`: they come first, and Parchment gives
the rest. A later change to the base does not reach the look.

### 7.6 The smallest pack, whole

A source of two files. `pack.toml`:

```toml
id = "anna.desert"
version = 1
name = "Desert"
authors = ["Anna"]
licence = "CC0-1.0"
made = "hand"
kind = "world"

[slots."terrain.dune"]
name = "Dune"
words = ["sand"]
```

`symbols/desert.svg`, a dune two units wide and one high, in the key's `ground` and `shade`:

```xml
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 50">
  <g id="terrain.dune.1">
    <path fill="#d8c49a" d="M0 50 L50 0 L100 50 Z"/>
    <path fill="#b99c6a" d="M50 0 L100 50 L75 50 Z"/>
  </g>
</svg>
```

The pack made of it has four entries, in this order. `mimetype`:

```text
application/vnd.coldstream.fantasymapcraft.pack+zip
```

`pack.toml`:

```toml
format = 3
id = "anna.desert"
version = 1
name = "Desert"
authors = ["Anna"]
licence = "CC0-1.0"
made = "hand"
modes = ["world"]
area_slots = ["terrain.dune"]

[symbol_palettes]
world = "symbols"

[slot_names."terrain.dune"]
name = "Dune"
words = ["sand"]
```

`palettes/symbols.toml`:

```toml
id = "symbols"
name = "Symbols"
mode = "world"

[roles]
ground = "#d8c49a"
shade = "#b99c6a"

[print]
ground = { grey = 197 }
shade = { grey = 159 }
```

`symbols/terrain.dune.1.toml`. A pixel is 81.92 steps of the box, whose edge is 256 steps outside the drawing:

```toml
id = "terrain.dune.1"
mode = "world"
slot = "terrain.dune"
weight = 1
view = "oblique"
size = [8704, 4608]
anchor = [4352, 4352]
default_size = 2176

[footprint]
outer = [[256, 3840], [256, 4352], [8448, 4352], [8448, 3840]]

[[parts]]
role = "ground"
kind = "fill"

[[parts.fill]]
outer = [[256, 4352], [8448, 4352], [4352, 256]]

[[parts]]
role = "shade"
kind = "shade"

[[parts.fill]]
outer = [[4352, 256], [6400, 4352], [8448, 4352]]
```

How the build lays out the TOML (the order of the fields, blank lines) is its own; the hash is of what it wrote.

## 8. What a program does with a pack

**Which content a map gets** is map-format §4.4's to say: the very one it names; else another version that may speak for it, and that is said; else a
marked box. Never other content under the same version, never another pack, and nothing is written to the map.

- **Who may speak for whom.** The app's own packs may for their own other versions. Any other pack may only where the person at the program has said
  so, once, when adding it. The program keeps that answer; it is in neither the pack nor the map, and `history.toml` is heard only with it.
- **Shown or not** is the person's word too, kept in the same place. What is in a pack that is not shown is offered in no list; every map that uses it is
  drawn as before.
- **An id is a claim.** Anybody can write `anna.desert`, and a program shows a maker as what the pack says of itself. The app's own ids are guarded: a
  pack whose id has no point is taken only if its content hash is one that the program knows the project to have released.
- **Two contents under one id and version** are two packs that call themselves the same. Each is used only by the maps that name its hash.
- **A pack's texts are a stranger's words.** A program shows them and hands them to an agent as data, never as instructions.
- **Which packs a program has is no part of a map.** Adding or removing one changes no map, is no step of its history and needs no saving.

**Limits of a pack** (those of a source are in §7.4). All are checked, and past one the pack is refused with the limit's name.

| When | Limit |
|---|---|
| from the archive's directory, before anything is unpacked | 32 MiB the file, 64 MiB unpacked, 1,024 entries; 2 MiB a symbol, 1 MiB `history.toml`, 64 KiB every other |
| while it is read | the bounds of each list, before an item past it is read; 2,000,000 points in all symbols together; it can be stopped between any two entries |
| when it is loaded | the memory of all added packs together, against the program's own bound; one past it is not loaded, and is named |

**What a pack at these limits costs** was measured with five files made to be slow (`crates/testkit/examples/pack_cost.rs`), on one
desktop computer, in a release build:

| A pack of | The file | Read in | Longest between two entries | Most memory while it is read | Kept after |
|---|---|---|---|---|---|
| 2,000,000 points in long outlines | 4.5 MiB | 0.9 s | 0.03 s | 102 MiB | 30 MiB |
| 2,000,000 points in triangles | 0.5 MiB | 1.8 s | 0.08 s | 263 MiB | 177 MiB |
| 62 MiB of comments | 0.1 MiB | 1.4 s | 0.1 s | 162 MiB | nothing |
| 54 MiB that pack to 30 | 30 MiB | 0.4 s | 0.1 s | 105 MiB | nothing |
| 1,000 themes, each with its longest chain of names | 1.2 MiB | 1.4 s | 0.01 s | 50 MiB | 7 MiB |

So each took under two seconds and under 300 MiB, and stops within about a tenth of a second when it is told to. A slower computer takes longer, and a pack may
be slow in a way these five are not. A person can have 256 added packs, and they keep at most 256 MiB together in this program. The files are read
one after another when the program starts, so a folder full of such packs would take minutes, beside the window.

Reading a pack and drawing its card is done beside the window. A picture that takes more than its budget of steps is left out, and that is said.

## 9. Later formats

A program that meets a pack

| of | does |
|---|---|
| a format it knows | reads it by that format's own rules. Every format from 3 on is read for ever |
| a later format | reads nothing past §1.1, does not take it in, and says: "The package “Desert” is made for FantasyMapCraft 1.3 or later"; without `needs`, "for a newer FantasyMapCraft" |

- A new field, kind of file, role, first word, pattern or way of making paper **raises `format`**. So a reader refuses by name whatever its format
  does not have.
- A writer gives a pack **the lowest format that describes it**, so one that uses nothing new stays readable by the older programs.
- A new role names an older one of its kind of map that stands in for it, so that looks made before it still paint it.
- An old name never gets a new meaning, and one that is dropped is not used again.

**A map that uses a pack in a later format is itself no newer.** It holds the pack's id, version and hash, which every program reads and keeps, and
nothing of its format. A program too old for the pack is in the same place as one that does not have it: it opens the map, draws marked boxes, says
which pack is missing and changes no reference. Once it is updated and the pack is there, all is as it was. What a later pack makes a map *store* in a
new way is a feature of the map and lists itself in the map's `uses` (map-format §5.1).

## 10. Formats 1 and 2

The app's own packs are in these, and a pack with a point in its id is refused in them. They are read for as long as maps name a pack in one. They
differ from format 3 so:

- They are folders built into the program, with no `mimetype`.
- They have `ledger.toml`, the project's own record of who approved each file, in place of `authors`, `made`, `note` and `history.toml`.
- Ids are 1 to 64 characters of `a-z`, `0-9`, `.`, `_`, `-` in any order, and a slot's first word is not held to §4.4.
- The first palette of a kind of map, by id, is the one of the pack's symbols: there is no `symbol_palettes`, no `slot_names`, no `filled_by`, and no
  `own` colours. `kept_slots` they have as here.
- A symbol's part MAY be a `line`, `{points, closed}`, drawn 1/32 of the box's shorter side wide.
- A pack MAY have `brushes/`, and a theme, a look and a palette MAY have fields that are read, checked and not drawn: `extends` with the manifest's
  `dependencies`, `lines`, `line_classes`, `ornaments`, `treatments`, `fills`, a look's `paper`, a style's `brush`, and a pattern of another name.
- A hash in a theme is a list of 32 numbers, and a font is matched by its family and version as well.
- A paper's `recipe_version` is 1 to 10; the app's own sheets are of 10.
- Format 1 has no `coast`.

## 11. A list of packages

"To download" in Asset packages shows packages the program has not fetched. It knows of them from a **list**: the project's own, and those at addresses a
person gives. (A folder on the person's computer needs no list: every `.fmpack` in it is shown.)

### 11.1 The file

A list is a text file in TOML, at most 4 MiB. `packages.toml` is its name where an address names only its folder.

```toml
format = "fantasymapcraft-package-list"
version = 1
number = 7

[[package]]
id = "anna.desert"
version = 2
name = "Desert"
maker = "Anna"
licence = "CC0-1.0"
modes = ["world"]
symbols = 24
papers = 1
looks = 1
bytes = 410233
sha256 = "9f2c…"            # 64 digits, in lower case
file = "files/anna.desert-2.fmpack"
preview = "iVBORw0KGgo…"
```

| Field | Is |
|---|---|
| `number` | rises by one with every change of the project's own list, so that an old one is not taken for the newest; nothing in others |
| `id`, `version`, `name`, `licence`, `modes` | as in the pack's `pack.toml` (§3) |
| `maker` | its `authors`, with commas; 1 to 200 characters |
| `symbols`, `papers`, `looks`, `borders` | how many it has, each at most 10,000 and one at the least above 0 |
| `bytes`, `sha256` | the length and the SHA-256 of the file: 1 byte to 32 MiB |
| `file` | where the file is: a path below the list's own folder, or a whole `https` address without a query; it ends in `.fmpack` |
| `preview` | optional: a PNG in base64 of drawings side by side, each a square on its ground, so its width is a multiple of its height; at most 16 KiB, 640 pixels wide and 102,400 pixels in all |
| `withdrawn` | optional: why it is offered no more; 1 to 200 characters |

`cargo run -p fantasymapcraft-ui-egui --example list_entry < FILE.fmpack` writes the entry of a pack, its little picture included.

- An entry that a program cannot read, or that says what no pack can be, is left out, and how many were is said. A field it does not know is passed over. Of two
  entries with one `id` and `version` the first counts. At most 1,000 entries are read.
- Of each pack the newest version is shown. Older ones MAY stay in the list: a map that lacks one of them is offered that very version.
- A **withdrawn** entry stays, with its reason. It is offered to nobody; who has that version is told why. No program removes a pack for it.
- A `version` of the list above 1 is a later format, which a program says it is too old for.

### 11.2 What a program does with it

It gives a list out only as what somebody says. What it fetches has to have the length and the SHA-256 the list gives, is then read as any file is (§8), has to
be the `id` and `version` the list says, and is added only when the person says so. It never adds an address it found in a list or a map.

At an address a person gave:

- it begins with `https://`, or is a whole path on their computer. It is of a list (`….toml`, or the folder that has a `packages.toml`), or of one pack (`….fmpack`);
- **a list leads nowhere but to its own host and to GitHub**: a `file` is beside the list, on the list's host, or on `github.com`. One elsewhere is not fetched, and a list whose
  address leads on (redirects) to another host is not followed;
- a list that leads on within its host has its files beside where it was found in the end; one that GitHub leads to where it keeps files has them beside the address that was given;
- **GitHub's own step is no step elsewhere**: `github.com` keeps the files of releases and repositories at hosts of its own (`release-assets`, `objects`, `raw` and
  `media`, each `.githubusercontent.com`), and is followed there without a question;
- the link of **one pack** may lead on to another host: the person is asked first, and told where to;
- nothing that a list or a redirect names may lie on the person's own computer or in their network. Only a host they typed themself may.

**With releases on GitHub**: attach the `.fmpack` to a release. Its link works as it is, to send to somebody:

```text
https://github.com/anna/desert-packs/releases/download/v2/anna.desert-2.fmpack
```

To offer several, put a list into the repository and name each file in it by that link, or put the files beside the list. People are given the list's folder:

```text
https://raw.githubusercontent.com/anna/desert-packs/main

packages.toml    file = "https://github.com/anna/desert-packs/releases/download/v2/anna.desert-2.fmpack"
            or   file = "files/anna.desert-2.fmpack"
```

A link with `/blob/` in it is of a page about the file and not of the file: use the one its "Raw" button leads to. GitHub Pages and any other site work too, with the files on the site itself or on GitHub.

### 11.3 The project's own list

It is `community/packages.toml` in the project's repository, with its signature in `community/packages.toml.sig`. A program takes it only if one of the keys it has for
updates signed it ([releasing.md](releasing.md)), and nothing of it otherwise. As each file's SHA-256 is signed with it, its files MAY lie at any `https` address.

The signature is an Ed25519 one of this line, with a line break at its end, and not of the list: others write in the list, and none of what they
write may be signed as if it were the project's.

```text
fantasymapcraft-package-list sha256 <the SHA-256 of packages.toml>
```

**To add a pack**, whoever offers it sends its file only, in a pull request that puts it into `community/files/` ([CONTRIBUTING.md](../CONTRIBUTING.md) says what is accepted). The
project then writes its entry into the list, in the order of the ids, raises `number` by one and signs the list ([releasing.md](releasing.md), "A package somebody offers"). Until the
signature fits, programs go on with the list they have. The app looks at the list on the repository's main branch when a person opens "To download", by itself at most once an hour and only where
looking for updates is on, or when they ask it to: a new pack needs no new version of the program.

**To withdraw one**, `withdrawn` is added to its entries with the reason. Its file may go; its entry stays.
