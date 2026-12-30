# The FantasyMapCraft map file

This is the written specification of a map file (`.fmap`): what is in it, what each part means, and how files of one
version are read by programs of another. It is enough to read a map without our code and to put
what is in it in its place and its order; what our code decides by itself when it draws one is named in §4.11.

**Where it stands.** The format is at **version 1**, final since FantasyMapCraft 0.2.0: people's maps depend on it. What is added to it, and what would
be a new version, §5 says. In this document:

- §1 to §4 describe version 1 exactly as it is written and read today, and say where version 0, the one before it, differs. A test (`crates/format/tests/it/spec.rs`) asks
  the reader for every field and kind it knows and fails when one is not named here.
- [map-format.schema.json](map-format.schema.json) says the same of the two JSON entries as a JSON Schema (2020-12), for programs. It is
  made from the code that reads them; §5.6 lists what it cannot say.
- §5, the rules for changing the format and for reading and writing other versions, is **binding**.

The words MUST, MUST NOT, SHOULD and MAY are used as in RFC 2119.

## 1. Building blocks

The format uses common standards, and nothing of our own where one of them will do:

| Part | Standard |
|---|---|
| The file | a ZIP archive, entries stored, the map itself deflated (RFC 1951) |
| Its type | a first entry named `mimetype`, as EPUB and OpenDocument files have |
| Structure | JSON (RFC 8259), UTF-8, no byte-order mark |
| Pictures | the PNG or JPEG file as the user gave it, in base64 (RFC 4648 §4, with padding) |
| Colours | sRGB, 8 bits a channel, straight alpha |
| Content hashes | BLAKE3, 32 bytes |
| Dates | milliseconds since 1970-01-01T00:00:00Z |

## 2. The archive

A map has these three entries first, in this order, and then up to 8 extras:

| Entry | Holds |
|---|---|
| `mimetype` | the text `application/vnd.coldstream.fantasymapcraft+zip`, nothing else |
| `meta.json` | what the file is, and which programs may read it (§3) |
| `document.json` | the map (§4) |

An **extra** is an entry whose name is `extra/` and 1 to 58 characters of `a-z`, `0-9`, `.`, `_`, `-`; stored or deflated, all together at
most 8 MiB unpacked, in any order. It holds only what can be made again from the map, such as a picture of it. It is no part of the
map: a reader passes over every extra it does not know, whatever is in it, and a writer leaves those out. No program writes one
yet. Version 0 had no place for them.

No two entries have the same name. A file with a name twice, with one of the three missing or out of its place, or with any other entry is
refused; a later program's file may have some (§5.2).

`document.json` is deflated or stored, as the writer likes: a saved map's is deflated, which makes it several times smaller. The
other two are always stored, so a program can tell the file's type and kind from its first bytes. Version 0 stored all three.

The same map with the same `meta.json` gives the same bytes from the same program: every entry's date is 1980-01-01 00:00, entries follow each other without
gaps, and there are no extra fields, comments, data descriptors, directories, encryption or ZIP64 records. Any ZIP tool opens
the file. Our reader accepts only this layout, so a map packed again by another tool is refused. The fields of the archive's
records that do not follow from the entries are:

| Record | Field | Value |
|---|---|---|
| each entry's local and central header | version needed to extract | 10 (1.0) stored, 20 (2.0) deflated |
| | general flags | 0 |
| | compression method | 0 stored, 8 deflated |
| | time, date | 0, 33 (1980-01-01) |
| | compressed and uncompressed size | the same when stored; when deflated, the stream ends with the compressed bytes and gives exactly the uncompressed size |
| | extra field's length | 0 |
| central header | version made by | 20 (2.0, MS-DOS) |
| | comment's length, disk number, internal and external attributes | 0 |
| end record | disk numbers, comment's length | 0 |

Limits, checked from the archive's directory before an entry is read: 128 MiB for the file, for each entry unpacked and
for the entries together unpacked; 128 KiB for `meta.json`. A later version may allow more, but for `meta.json`; a map that
needs it says so (§5.2).

## 3. `meta.json`

| Field | Value |
|---|---|
| `format` | `"fantasymapcraft.map"` |
| `version` | the version of this document that describes the file: 1 |
| `unstable` | `true` in the drafts of version 1 and in all of version 0, files from development (§5.7), which must have it. Left out otherwise |
| `uses` | optional: what the map uses that is newer than version 1's first release (§5.1), 1 to 64 of `{id, name, since}`, sorted by `id`, each once. Left out when there is nothing |
| `app_version` | the program that wrote it, 1 to 64 printable ASCII characters |
| `created`, `modified` | dates |
| `map_id` | the map's own id, as `meta.id` in the document |
| `kind`, `title`, `packs` | the same as in the document, but that no pack has its `name` here, so a program can list maps without reading them whole |
| `seq_high_water` | the last change of the recovery journal that this file includes |
| `id_floor` | 1 to 2⁶³: every counted id in the map, owned or named (including historical `records.outputs`), is below it (not the derived ones, §4.1); the next new object gets this id or a later one |

| `uses` item | Value |
|---|---|
| `id` | the feature's name for programs, 1 to 64 characters of `a-z`, `0-9`, `.`, `-`; never given to another feature |
| `name` | optional: what it puts on the map, in English and in words that say it to a person who does not know it, such as `Upright maps`: 1 to 64 characters on one line, none that turns the direction of text. Left out where there is nothing to see on the map, as when something was taken out of the file |
| `since` | the first version of FantasyMapCraft that reads it, numbers with points between them, such as `1.3`: at most 16 characters |

A reader MUST look at `format`, `version` and `uses` first, before it asks anything else of the file. Fields that stand
in both places MUST be equal; a file where they differ is refused. So is one whose `uses` lacks a feature that its document uses, or lists
one that the reader knows and the document does not use.

## 4. `document.json`

### 4.1 Values

- **Distance and position.** A position is `[x, y]` in **quanta**, whole numbers, 1,024 to a map unit; `x` grows to the right
  and `y` down. A field whose name ends in `_mu` is in map units, a number that may have a fraction.
- **Whole numbers** are exact, up to 64 bits (`seed`, for one). A reader that keeps every number as a 64-bit float loses the
  last digits of a large seed.
- **Other numbers** are finite, and are written with as many digits as give the same 64-bit float back.
- **Ids.** An object, a layer, a brush stroke and the paper sheet have ids from one series, so no two things in a map share
  one. An id is never used again in the map's life, even after its object is gone. Ids from 2⁶³ up are derived from another id
  and not counted from the series.
- **Names from packs** (a brush, a symbol, a style, a colour role): 1 to 64 characters of `a-z`, `0-9`, `.`, `_`, `-`.
- **Turns** are whole numbers, 65,536 to a full turn, clockwise.
- **Scales of a symbol** are whole numbers, 65,536 for its own size, from 1/64 to 64 times it.
- **A field left out** has the meaning this document gives for it. Fields marked *optional* MAY be left out; every other field
  MUST be there. `null` is never written.
- **One of several kinds** is an object with one field named after the kind, `{"slot": {…}}`, or just the kind's name when it
  holds nothing: `"free"`.
- Field order does not matter. A field given twice is refused.

A **polygon** is `{"outer": […], "holes": […]}`: `outer` is a list of positions, `holes` an optional list of such lists. The last
point joins the first and is not repeated. A **region** is a list of polygons.

A point is inside a polygon where its rings wind around it a number of times that is not zero (the non-zero rule), and inside a
region where it is inside one of its polygons. What our programs make is simple: rings that do not cross themselves, and holes
inside their outer ring. A file is not refused for breaking that, so a reader SHOULD use the rule and not count on it.

Regions are stored in one form only: an outer ring runs counter-clockwise as the map is seen, a hole clockwise; a ring has at
least three points and an area; no point repeats the one before it or lies on one line with its neighbours; a ring starts at its
smallest point (by `x`, then `y`), and where that point comes more than once, at the one that gives the smallest list; holes and
polygons are sorted by their lists of points. A region in another form is refused.

### 4.2 The map

| Field | Value |
|---|---|
| `meta` | what the map is (§4.3) |
| `look` | optional: one look for all six groups, `{pack, id}`; see `map_look` |
| `map_look` | optional: a look per group and the map's own changes (§4.4) |
| `packs` | the packs the map uses, each exactly, at most 256, sorted by id (§4.4) |
| `layers` | the layer tree, without its objects (§4.5) |
| `objects` | the objects, layer by layer, from the bottom of each to its top, at most 2²⁰ (§4.6); in what order they are drawn is in §4.10 |
| `paper` | optional: the sheet of paper (§4.8) |
| `reference` | optional: a picture to trace, never part of an export (§4.9) |
| `settings` | (§4.3) |
| `records` | optional: what generators made, at most 1,024 (§4.9) |

### 4.3 `meta` and `settings`

`meta`:

| Field | Value |
|---|---|
| `id` | 32 hexadecimal digits |
| `kind` | `world`, `city` or `battle` |
| `title` | at most 1,024 bytes |
| `extent` | `[left, top, right, bottom]` in quanta: the drawing area, not empty |
| `seed` | the map's seed |
| `grid` | optional: `{"log2": n, "units": {amount, unit}}`, square cells of 2ⁿ quanta, `n` 0 to 62; `units` (optional) is how long a cell's side is in the world: `amount` more than 0 and at most 1,000, `unit` `feet` or `metres` |
| `min_feature_mu` | the smallest detail worth keeping: more than 0, at most `max_extent_mu` |
| `limits` | `{"max_extent_mu": n}`, 1 to 1,048,575: no `x` or `y` is further than this from 0 |

`settings`:

| Field | Value |
|---|---|
| `clip_to_paper` | whether the map ends at the paper's edge |
| `content_scale` | optional: the size `S` that names were given at the start, and symbols too where `symbol_scale` is left out, as on every World map made before it stored both |
| `map_scale` | optional, 1 when left out: sizes symbols and names |
| `symbol_scale` | optional, `content_scale` when left out (1 without one): sizes symbols only |
| `distance` | optional: `{unit, per_mu}`, what a map unit measures, such as 0.5 `"miles"`; `unit` is 1 to 24 characters on one line |
| `paper_marks` | optional: `{over_all, visible}`, the paper's stains, foxing and char drawn over everything (`over_all` true) or just above the paper, and shown or not; above the paper and shown when absent |
| `ground` | optional, `grass` or `stone`: a City map's open ground is covered in grass, over the paper and under everything in the Ground layer; a Battle map's in the look's stone, or in grass as a `surface` of `grass` is drawn (§4.6), under everything in its Ground layer and its floors (D263 6a); bare when absent. |
| `ground_drawn_as` | optional: a pack item (§4.4) that the open ground is drawn as, in place of `ground`: §4.6, *`drawn_as`* |
| `colours` | optional: a list of `{name, rgb}` (`rgb` three bytes), at most 64, in the order they were kept: the user's own colours, kept to paint with again. Names 1 to 32 characters on one line, unique whatever their case. What is painted in one holds its value, not its name |
| `houses_settled` | optional: a whole number, in quanta, the farthest a building's drawing reached when the town's houses were last what laying out all of it gives. Not part of the map's content; a writer that does not understand it leaves it out, and the next edit lays the whole town out |
| `houses_lacking` | optional: a digest of the drawings the town was built from or kept off whose packs were not here when it was so laid out; left out when there were none. Not part of the map's content; a writer that does not understand it leaves it out |
| `cell_sized` | optional, `true`: a Battle map whose symbols are sized in its grid's cells (made since R7 B5), so a stored grid's cell scales them; absent (false) on every map made before, which draws as it did whatever grid it stores. The grid of a Battle map is drawn, in `battle.grid`, only with it: a map without it shows none, whatever `grid` and the layer's `visible` say |
| `raised_rocks` | optional, `true` (a feature, `raised-rocks`, §5.1): a Battle map whose larger outcrops of rock are drawn with height on top; absent (false) on every map made before, which draws all its rocks without, also those painted later. A map of another kind draws the same with it as without |
| `travel_grid` | optional: `{shape, cell_mu, numbers, opacity, offset_mu}`, a World map's cells to count a journey by. `shape` is `square`, `hex_pointed` (hexes standing on a point) or `hex_flat` (lying on a side); `cell_mu` 0.25 to 2,097,152, from one cell's middle to that of one it shares an edge with; `numbers` whether each shows its column and row; `opacity` 1 to 100, in percent. The first cell stands in the page's upper left corner, its outer edges on the page's, or, with the optional `offset_mu`, `[right, down]` in map units from there, and cells cover the page every way. An offset is held within one step of the grid, so that one grid is written one way: both are whole numbers of 1/1,024, at least 0 and not both 0, and `right` with half of 1/1,024 added is less than from one column to the next, `down` with as much less than from one row to the next (that is `cell_mu`, but √3 / 2 of it between the rows of hexes on a point and between the columns of hexes on a side); any other is refused. By a row more, hexes on a point lie half a cell aside; by a column more, hexes on a side half a cell down. A cell has a number where that is whole on the page, or on what a frame that ends the map leaves of it (§4.6): when the cell's middle is a quarter of `cell_mu` or more from the left and right edges, half of it or more from the upper, and above the lower. It counts, in its row and in its column, from the first cell that has one. Of hexes on a point every other row is half a cell to the right, of hexes on a side every other column half a cell down. A grid of more than 99 cells across or down the page is not drawn |

A symbol is drawn at `map_scale` × `symbol_scale`, a name at `map_scale` × `S`/24 (× 1 without `S`), each then multiplied by its
layer's and groups' `size_multiplier`. A Battle map counts in cells, against a cell of 65,536 quanta, which is also the cell of a map
without a grid: its names are drawn at `map_scale` × its cell's side / 65,536, whatever `S`, and with `cell_sized` its symbols at
`map_scale` × `symbol_scale` × the same ratio. `content_scale` and `map_scale` are 0.25 to 64, `symbol_scale` 0.25 to 256; `per_mu` is 10⁻⁶ to 10⁶.

### 4.4 Packs and looks

A **pack reference** is `{id, version, content_hash}`, the hash as 32 numbers. It names exactly one content.

In the document's list `packs`, and there alone, a pack that is not the app's own MAY have a fourth field, `name`: what the pack called itself when a
person's command first named it on this map, 1 to 64 characters, not blank, with no control characters and none that turn the direction of text. An id has only plain letters, so for many makers
only this tells a person which pack a map lacks.

- It is the maker's own word for the pack, which nobody has checked. A reader shows it as text, beside the id and never in its place, and hands it to other
  programs as data.
- It MUST NOT be used to find a pack or to tell two apart. Two references are the same when id, version and hash are.
- It is written with the reference, by a command, and changes only with it: a reader that takes another version in a pack's place (below) changes neither,
  and opening a map adds none.
- It is not part of the map's content: the hash names one content, and that has its name in it. A map with it is the map without.
- It is a feature of the drafts, `pack-names` (§5.7).

*Which content a map gets.* Opening a map MUST NOT change any of its references. For a look, a symbol, a text style, a brush and what `drawn_as` names (§4.6) a reader takes

1. the very content that is named, wherever it has it;
2. else MAY take another version of the same pack, older or newer, that may speak for it, and then MUST say so once for each version so replaced, by the pack's name and
   both versions and hashes (a notice MAY shorten a hash, to its first four bytes at the least). Of several such versions it MUST take the one with the highest number, and of two contents
   with that number the one whose hash is the greater, compared byte by byte: so that two programs with the same packs draw a map alike. The packs of the app itself may speak for their own other versions; any other pack only where the
   person at the program has allowed it. The ids of the app's packs have no dot; every other pack's id SHOULD be its maker's name, a dot
   and the pack's (`anna.desert`), so no other pack is taken for one of the app's;
3. else none. It MUST NOT take other content that has the same id and version, nor another pack, and says once for each pack what is
   missing: a symbol is a marked placeholder, a name in the program's own plain letters (or left out, where it has none), a brush stroke its plain
   shape, what is `drawn_as` something of it the kind that is named beside it, and a map whose look is missing has the program's own plain colours, not another pack's look.

One symbol picked by name (`pinned`, §4.6) is taken from another version only where that is a newer one and its own record says that the drawing
is the same in the version the map names, or declares one of its own in that one's place; of several that say it is the same the highest, and only where none
does of several that declare one of their own. The reader says both, the first as in 2 and the second also as a drawing that is not the one named: that record is
the word of the pack's author, which a reader cannot check. Where those that say it is the same differ in it, or two contents of the
highest that declares one, none is used. A brush is named by its own id and version, without its pack (§4.7): the packs in `packs` that have it are asked first, then the app's own,
which never change a brush under its version, so that needs no saying.

The hash is BLAKE3 in key-derivation mode, context `fantasymapcraft 2026-11 pack content v1`, over each file of the pack in path
order: the path's length, the path, the content's length, the content; lengths are 8 bytes, little-endian.

What a pack is made of is told in [pack-format.md](pack-format.md).

A **pack item** is `{pack, id}`: something that a pack defines. The pack `fantasymapcraft` is the app itself: it draws the frames
`frame.plain`, `frame.double` and `frame.checked`.

`map_look` has an optional pack item for each group, `colours`, `paper_frame`, `edges`, `lines`, `text` and `symbols`, whose packs
MUST be in `packs`, optional `filled_from` and optional `overrides`. A writer MUST name one look in all six groups, or none, but for this:
where the look's pack, in the content the map names, has no symbol for the map's `kind`, it MUST leave out `symbols`, and where that has no
text style for it, `text`. A pack whose group is so left out is not asked for a symbol, or a text style, by its look, whether or not a program has it: so a
program without it knows that nothing of the sort is missing, and draws the map in its own plain colours with all its symbols. A
reader of version 1 draws a map whose groups differ in any other way as one that names no look, and says so. A later version may let them differ. `filled_from` is a list of at most 16 pack ids, each once and in `packs`: a symbol slot or a text style (§4.6)
that the look's own pack has not is taken from the first of these that has it, in this order, and from no other pack. *A gap ends the search:*
where one of these packs, or the look's own where it is asked, is missing, or is there only in an older version than the one named, what no pack
asked before it has (nor that older version) counts as missing with it, also when a pack after it has the slot or style: nobody can know whether
the missing one had it. A newer version of a pack MUST have every look, slot, text style, paper, border and brush that its older ones had.

A map that names no look is drawn in the look `parchment` of `world-parchment` (World), `market-town` of `city-market-town`
(City) or the app's plain look for Battle maps; one with no `filled_from` asks every pack of the app's own that the program has. Only maps
from development (§5.7) are so: a writer of version 1 names the look and the packs of every map it makes. It also
lists in `packs` each pack the map's brushes come from.

| `overrides` field | Value |
|---|---|
| `colours` | optional: a list of `{role, rgba}`, sorted by role, at most 64: the map's own colour for a colour role, drawn wherever the look draws that role (`ground`: the land and the ground of symbols). Alpha counts only for `grid` and `shadow`; a role the map's kind has not is kept and not drawn |
| `grid_opacity` | optional: 0 to 100 percent |
| `outlines` | optional: at most 64 of `{style, width, colour}`, sorted by `style`, each once: the halo of the names in a text style, `width` (optional) thousandths of an em wide, 0 (none) to 500, and in `colour` (optional: four numbers, 0 to 255: red, green, blue, alpha), each in place of what the look gives them; at least one of the two is there; which halo a label has, and when none is drawn, is in §4.6 (*A label's halo*) |

When all six groups have one look, nothing is overridden and there is no `filled_from`, the map is written with `look` instead, and never with both; one
without `symbols` or `text` is always written with `map_look`. The pack
of such a look may be missing from `packs`.

### 4.5 `layers`

The core layers of the map, bottom to top. These are version 1's, and every map has all of them:

| `kind` of map | Core layers |
|---|---|
| `world` | `world.paper`, `world.land`, `world.water`, `world.terrain`, `world.places`, `world.realms`, `world.names`, `world.finish` |
| `city` | `city.paper`, `city.ground`, `city.water`, `city.streets`, `city.walls`, `city.buildings`, `city.names`, `city.finish` |
| `battle` | `battle.ground`, `battle.floors`, `battle.walls`, `battle.openings`, `battle.props`, `battle.notes`, `battle.grid` |

A map is made with these layers and no others, also by every later program, their user layers numbered from bottom to top: a recovery
journal begins with the making of the map, and gives the same ids whatever program plays it again. Other layers stand in the list only in a
map that uses them, each in its place among its kind's:

| `kind` of map | Core layer | Its place |
|---|---|---|
| `battle` | `battle.water` | above `battle.ground`, beneath `battle.terrain` |
| `battle` | `battle.terrain` | above `battle.ground` and `battle.water`, beneath `battle.floors` |
| `battle` | `battle.trees` | above `battle.props`, beneath `battle.notes` |

**A core layer of the kind that is not in the list is empty**, shown and not locked: a reader draws the map as if it were there with nothing in
it, and does not put it in the list when it opens the map. A writer puts it there with the edit that first needs it, as a part of that edit: one
that puts something in it, hides or locks it, or gives it a layer or group; and undoing that edit takes it away again. What a later
version adds comes in the same way (§5.2).

Each is `{kind, visible, locked, nodes, insert_into}`. `nodes` lists its user layers and groups from bottom to top, at most 1,024
(`insert_into` is the user layer that new objects go to). **What is in a group follows it directly**: after a group come the layers and
groups in it, each inner group with its own after it, and nothing else before the last of them. A writer that adds a layer to a group, or
moves one, keeps it so, and moves a group with all that is in it. A file of a final version where a group's layers lie apart is damaged.
A node of the list has:

| Field | Value |
|---|---|
| `id` | from the map's series |
| `parent` | optional: the group it is in, which stands before it in the list with nothing between but what is in it too; groups nest at most 8 deep |
| `name` | at most 256 bytes |
| `visible`, `locked` | |
| `opacity` | optional, 100 when left out: percent, for the layer or group as a whole |
| `size_multiplier` | optional, 1 when left out: 0.1 to 10 |
| `group` | `true` for a group, `false` for a layer that holds objects |

### 4.6 `objects`

Each is `{id, layer, content}`: `layer` is the user layer it is in, and `content` is:

| Field | Value |
|---|---|
| `name` | at most 256 bytes |
| `locked` | |
| `style` | optional: `{"colours": […]}`, this object's own colours, as in §4.4 |
| `payload` | what it is, one of the kinds below |

| Payload | What it is |
|---|---|
| `painted` | land, water, ground or ink, painted with brushes (§4.7) |
| `instance` | one placed symbol |
| `fill_area` | an area filled with symbols |
| `line` | a river or a route |
| `label` | text |
| `realm` | a realm or a province of one |
| `biome` | an area of ground colour with a soft edge |
| `surface` | a flat area of ground: a town's square, garden, field, water or quay, a Battle map's flagstone, planks, dirt, grass, water, pit, cave, bog, stone, rock or deep water |
| `quarter` | a part of a town that fills itself; not drawn |
| `wall` | a town wall, whose towers and gates follow the streets that cross it |
| `wall_plan` | a Battle map's rooms, walls and openings, one planar arrangement on its grid |
| `decoration` | a scale bar, a frame, a key of places or a title box; a compass is an `instance` in the Finish layer |
| `junction` | where roads meet; not drawn |

What each core layer takes; anything else there is refused:

| Core layer | Takes |
|---|---|
| `world.paper`, `city.paper` | `mark_group` |
| `world.land` | `region`, `mark_group`, `biome` |
| `world.water` | `region`, `mark_group`, `instance`, `fill_area`, `line` |
| `city.water` | `region`, `mark_group`, `instance`, `fill_area`, `line`, `surface` |
| `world.terrain` | `region`, `mark_group`, `instance`, `fill_area` |
| `battle.water` | `surface` |
| `battle.terrain` | `instance`, `fill_area`, `surface` |
| `battle.trees` | `instance`, `fill_area` |
| `battle.ground`, `battle.floors`, `city.ground` | `region`, `mark_group`, `instance`, `fill_area`, `surface` |
| `world.places` | `mark_group`, `instance`, `line`, `junction` |
| `city.streets` | `mark_group`, `instance`, `line`, `junction`, `surface` |
| `world.realms` | `region`, `mark_group`, `realm` |
| `world.names`, `city.names` | `label` |
| `world.finish`, `city.finish` | `mark_group`, `instance`, `decoration` |
| `city.walls` | `mark_group`, `instance`, `wall` |
| `battle.walls` | `mark_group`, `instance`, `wall_plan` |
| `city.buildings` | `mark_group`, `instance`, `fill_area`, `quarter` |
| `battle.props` | `mark_group`, `instance`, `fill_area` |
| `battle.openings` | `instance` |
| `battle.notes` | `mark_group`, `instance`, `label` |
| `battle.grid` | nothing |

`region` and `mark_group` are the two kinds of `painted`.

**Symbol choice**, used below: `{"slot": {slot, variant_seed}}`, a kind of symbol that the map's look draws in its own way, or
`{"pinned": {pack, symbol}}`, one symbol of one exact pack. **Placement**: `xform` is `{x, y, rotation, scale, flip}`: the symbol is
mirrored if `flip`, then scaled and turned about its anchor, and put with its anchor at `x`, `y`.

*Which symbol a slot shows.* The packs of §4.4 are asked in turn, the look's own (unless `symbols` is left out) and then those of `filled_from` in their order; the first
that has a symbol for the slot gives it, and where none has, or a missing pack ends the search, a marked placeholder stands there. The symbols a pack has for a slot
are those of the map's kind that

- the look's theme lists for the slot, in the look's own pack and where that theme has a list for it; otherwise
- are filed under the slot, or that any theme of the pack lists for it.

They are put in the order of their ids, byte by byte. `variant_seed`, as 8 bytes, little-endian, is hashed with BLAKE3 in key-derivation
mode, context `fantasymapcraft derive symbol variant v1`; the first 8 bytes of the hash, little-endian, are a whole number, and *r* is
its remainder by the sum of the symbols' `weight`s. The symbol shown is the first with which the weights, added up in that order, are
more than *r*.

**`instance`**

| Field | Value |
|---|---|
| `choice` | a symbol choice |
| `xform` | its placement |
| `area` | optional: `[id, {cell, ordinal}]`, the fill area that placed it, the street whose row it is a house of, the quarter it stands in or the wall it is a tower or gate of, and the slot there: in a fill `cell` is `[column, row]`, and what stands in a town is numbered as *City placement keys* below says |
| `placement` | optional: what was changed by hand, each true or false: `pinned`, `tombstone` (deleted, its slot stays empty), `moved`, `scaled`, `variant`, and `coloured` (optional, `false` when left out: in a fill whose `mix` gives colours, those of this object are by hand, also when it has none) |

**City placement keys.** An instance's `area` pairs its owner id with a slot. An explicit row's owner is its street;
a row supplied by a quarter belongs to that quarter. A back building belongs to the quarter it stands in, a tree
to its quarter, and a tower or gate to its wall. A building's slot names a step of a street, not the street.
`cell` is two signed 32-bit integers; `ordinal` is unsigned 32-bit.
Casting an unsigned step key or id half to signed preserves all 32 bits (two's complement), not its numerical sign.
These are identities, not positions: preserve them when moving, pinning or deleting an instance.

- **Step keys:** `step_key` is the number a step has in the `keys` of its street's `houses` (**`line`** below), or, for a tower, of its `wall`.
  On a street of four steps or more whose last lies where its first does, houses count from the first one's key, never the last one's.
  A writer gives a street's step a key below 2147483648 (bit 31 clear). From there on are the keys of steps that have none
  stored: a quarter's houses along a locked street without `houses` count from them, 2147483648 for the first step of the
  first such street by id, and on through its steps and the next one's. They name a step only as long as the same streets
  are locked; a reader that finds one in no `keys` keeps it as it is.
- **Rows:** `cell = [step_key, 2 * back + right]`, where `back` and `right` are 0 or 1. `back` is 0 for a house counted
  from its step towards the street's next step and 1 for one counted towards the step before; `right` is the side of the
  street, walking along its steps in their order, `y` running down. Thus the second number is
  0 for ahead/left, 1 for ahead/right, 2 for back/left, 3 for back/right. `ordinal` counts lots from that step,
  starting at 0, including lots that stay empty, and is below 2147483648: bit 31 marks a tree or a gate and nothing else.
- **Back buildings:** the front lot's slot, with `4 * (rank + 1)` added to `cell[1]`; `rank` is 0 for the first
  building behind the lot and 1 for the second. `ordinal` remains the front lot's.
- **Trees:** `cell = [column, row]` of a square lattice counted from the map origin, its cells a little wider
  than the widest tree of the quarter's `mix`, so another `mix` may move every tree, and
  `ordinal = 2147483648` (bit 31 alone). The quarter id is the owner, not embedded in `cell`.
- **Wall towers:** `cell = [step_key, tag]`. Tag 0 with ordinal 0 is a corner at that step; tag 1 counts banks
  where its outgoing stretch enters or leaves water; tag 2 counts intermediate towers along that stretch.
  Bank and intermediate ordinals start at 0; bit 31 is clear. The outgoing stretch starts at this step.
- **Gates:** `cell = [low_32_bits(street_id), high_32_bits(street_id)]`, both reinterpreted as signed;
  `ordinal = 2147483648 | crossing_number`. Crossings count from 0 along the street, including those without a gate.
  A reader checks bit 31 before interpreting the cell as tower coordinates; its lower 31 bits are the crossing number.
  The street id embedded here is a reference and must be preserved along with the wall owner id.

The high ordinal bit distinguishes trees from buildings within a quarter, and gates from towers within a wall;
these meanings are scoped by the owner kind, not globally interchangeable.

The kinds of place are closed sets: of a street, the rows; of a quarter, the rows, the back buildings of the two ranks and the trees; of a
wall, its corners, banks and intermediate towers, and its gates. A reader refuses a map, and a recovery folder, in which something whose owner is there
has a place of another kind, and says which street, quarter or wall it is; whether a step or a street of that key is there it does not ask. So no map can
have what a later version gives a meaning: a new kind (another rank, tag, or ordinal with bit 31 set) comes as a feature in `uses` (§5.2),
and a program without it says that it takes a newer one. The slots of a `fill_area` are its own, and any is read. Nothing is
placed by an object of any other kind, nor by a river: an `area` that names one is refused too.

These examples are checked by `city/it::the_published_city_keys_decode_and_encode_without_losing_identity`.
Each line is `kind cell[0] cell[1] ordinal`. The row's step is unsigned 2147483655 (the eighth of the
locked streets without keys), going back on the right, lot 5;
the back building is rank 1 behind that lot. The tree belongs to quarter 99. Towers use step 7, and the gate's
street is 6442450946, crossing 4.
<!-- city-key-examples -->
```text
row -2147483641 3 5
back -2147483641 11 5
tree -3 4 2147483648
corner 7 0 0
bank 7 1 2
between 7 2 3
gate -2147483646 1 2147483652
```

**`fill_area`**

| Field | Value |
|---|---|
| `shape` | a region of at most 65,536 points |
| `mix` | 1 to 64 of `{symbol, weight, style}`: a symbol choice, 1 to 2²⁰, and optionally the colours of their own that its symbols are given, as an object's `style` (§4.6). Those are in each instance's own `style` too, which alone is what it is drawn in; the mix says what the fill's next symbols wear, and those whose colours are not by hand when it changes |
| `spacing_mu` | the distance between symbols: more than 0, at most 1,048,576 |
| `density` | the share of places used, 0 to 1 |
| `size` | `[least, most]` scale |
| `rotation` | `[from, to]`, clockwise |
| `flip` | whether symbols are mirrored at random |
| `edge_falloff` | 0 to 1: how much symbols thin out toward the edge |
| `keep_on_land` | on a World map, whether the fill keeps to the painted areas of `world.land` and off those of `world.water`; on a City map, the same of `city.ground` and `city.water`. On a Battle map, whether it keeps off closed ground: the walls of its wall plans with the ways through them, and all ground whose uppermost cover is laid or is none to stand on, a `flagstone` or `planks` floor or surface, `water`, `deep_water`, `rock` or a `pit`. Which is uppermost is as they are drawn (§4.10): the surfaces of `battle.ground`, `battle.water` and `battle.terrain`, the floors of rooms, the surfaces of `battle.floors`. A surface counts by its `kind`, whatever layer it lies in, and as far as its area reaches, not its fade; those not named here (`bog`, `stone`, `dirt`, `grass`, `cave`), and ground with no cover but the map's own (`ground`, §4.3), whichever that is, are open. No Battle map from before this was said has `true`, as a writer had to write `false`; a reader that meets one all the same takes it as said here |
| `seed` | what decides the places, with the fields above |
| `recipe_version` | 1 or 2 (a feature, `fills-by-outline`, §5.1), any other refused. The places are the same in both; what keeps a symbol from one is not. In 1 it is a circle about the symbol's anchor, as wide as its footprint reaches from there, and where whole symbols keep off something, the box about its drawing as well. In 2 it is the outline of its footprint, and where whole symbols keep off, that of its drawing, so a mountain may stand as near a road above or below it as it is high, not as it is wide. It counts only when a fill is arranged again, and a writer keeps what a fill has until a person has its symbols placed anew |
| `sources` | optional, at most 64, each once: `{role, of}`; `role` is `area` (its shape is the fill's; at most one, an object), `bound` (stay on it) or `avoid`; `of` is `{"object": id}`, `{"layer": id}` or `{"core": name}`. Sorted by role in that order, then objects before layers before core layers, then by id, core layers as in §4.5. A layer or core layer kept off stands for the areas in it and for the symbols in it that no fill placed. The areas of the other fills in it are among them with one exception, where fills lie through each other: a whole core layer, kept off by its name (`{"core": name}`), stands for no other fill's area when that core layer is `city.buildings` and the fill itself is in it, or when it is `battle.props`, `battle.terrain` or `battle.trees` and the fill itself is in any of these three. A fill kept off by its own id, or by that of the user layer or group it is in, is kept off with its whole area always, and so is a surface or another area that is no fill, however it is named. The rooms of a wall plan are no areas of `battle.floors`, though their floors are drawn there (§4.10): a fill that keeps off that core layer keeps off its areas and may stand in a room |
| `adapts` | optional, `false` when left out: the fill follows its sources when they change |
| `hidden` | optional, `false` when left out: with it, no instance whose `area` names this fill is drawn, also one that was placed or changed by hand |
| `roads` | optional: how much room the fill leaves the roads it keeps off: `feet` (symbols may overlap a road: only trunks and the bases of mountains stay off it) or `whole` (no part of a symbol reaches one). A road of dashes alone is as wide as its dashes. When left out, as in fills made before it could be said: `whole` for a road with a casing or a fill, and nothing kept off one of dashes alone |
| `water` | optional: the same for the rivers and lakes it keeps off, `feet` or `whole`. When left out, as in fills made before it could be said: `feet` |
| `bank_mu` | optional: how wide the fill takes the line of a bank to be, half of it past the water, where a river gives its banks no width of their own (`bank_mu` of its `preset`), and of a lake: 0 for none, or 0.01 to 1,000. A fill whose `water` is `whole` keeps its symbols off that line too. It is what the look drew when the fill was made, and stays when the look changes, so that no symbol moves for a look. When left out: 0.15; a writer leaves it out for that, and one that is there with 0.15 is read as left out |
| `off_places` | optional, `false` when left out: whether its symbols stand clear of the settlements, landmarks and other single things placed on its world map and of the map's names, in whatever layer: no part of a symbol reaches one. When `false`, as in fills made before it could be said, the fill keeps off such things only in the layers its `sources` name, by their footprints, and off no name |
| `settled` | optional: a digest of the symbol sizes that the whole fill was last worked out with. Not part of the map's content; a writer that does not understand it leaves it out |

The symbols a fill placed are objects of their own. A reader draws those and MUST NOT place them again.

**`line`**

| Field | Value |
|---|---|
| `shape` | `river` or `route`, below |
| `steps` | 2 to 4,096 positions |
| `seed` | |
| `ends` | two, for the first and the last step: `"free"`, `"coast"` or `{"joins": id}` |
| `junctions` | optional: `{step, node}`, a step of a route (counted from 0) that lies on a junction |
| `houses` | optional, a route's only: its rows of houses and what its houses are counted by, below |
| `bridges` | optional, a `road`'s or `trail`'s only: the size of the bridges it makes by itself, below |

`river` is `{preset, mouth, recipe_version}`: `mouth` is `first` or `last`; `recipe_version` is optional, 1 when left out; `preset`
is `amplitude_mu` (0 to 10,000), `wavelength_mu` (1 to 100,000), `mouth_width_mu` (0.01 to 5,000), `taper` (−1 to 1:
below 0 the river starts that share of its mouth's width, at −1 as wide all along), and from 0 to 1 `jaggedness` and `irregularity` (optional, 0 when left out; recipe 1 takes only 0), and `bank_mu` (optional: how wide the river's banks are drawn, 0 for none, or 0.01 to 1,000; as the look has them when left out). From recipe 3 on a river whose `amplitude_mu` is 0 is a smooth curve through its steps, before it straight from one to the next. `route` is `{class, style, curve}`: `class` is `road`, `trail`, `sea_route`, `main_street`, `street` or `alley`; `curve` is optional, `straight` (when left out) or
`smooth`; `style` is `casing_mu`, `fill_mu` (each 0, not drawn, or 0.01 to 1,000) and an optional `dash`, `{width_mu, on_mu, off_mu}`
(`width_mu` 0.01 to 1,000, the others 0.05 to 100,000).

An end that joins a river or a lake of the map lies in its water: at the middle of the river as it is drawn, or inside the lake. A
writer puts the step there, and moves it with the water; a reader draws the steps as they are, and draws no bank of either river
inside the other (§4.11 says what is a reader's own). What an end joins may be gone; it is then as `"free"`.

`bridges` is `{size, over}`. Where a road or trail of a World map crosses a river, a reader draws a bridge or a ford by itself (§4.11). `size`
is how many times as large as it would the bridges are, 0.25 to 8, or 0: neither a bridge nor a ford, the road goes on over the
water; 1 when left out. `over` is optional, at most 1,024 of `{river, size}`: the same for those over one river, in place of `size`;
sorted by `river`, each once. A river that is gone or not crossed says nothing. One of the two is there.

`houses` is `{keys, rows}`. `keys` has a whole number for each step, in their order, each at least 1 and no two the same; a step
keeps its key when the street changes, and a writer gives it to no other street's step (a file where two streets share one opens, but its houses are
not laid again, and an edit says so). `rows` are `{side, between, style}`, none where only a quarter's
houses stand along the street:
`side` is `left` or `right`, walking along the steps; `between` is optional, the keys of the row's first and last step, the
whole street when left out; `style` is `mix` (the kinds of house, as a fill's but without `style`), `set_back_mu` (from the street's edge to the
fronts), `stagger_mu` (how much farther back a front may stand), `gap_mu` (`[least, greatest]` between neighbours), `yards`
(the share of houses behind a front yard), `yard_mu` (`[least, greatest]` depth of one), `density`, `variety`, `seed` and
`terraced` (optional, `false` when left out: whether the houses stand wall to wall, each on ground as wide as its walls, the
fronts on one line). Lengths are 0 to 4,096, shares 0 to 1. The houses are objects of their own, instances whose `area` names the street. A reader
draws those and MUST NOT place them again.

**`label`**: `text` (1 to 1,024 bytes; a line break is its only control character), `style`, `anchor` (`{"point": position}` or `{"curve": positions}`, 2 to 4,096), `align`
(optional: `start`, `centre`, the one when left out, or `end`) and `overrides` (optional): `size_scale` (optional, 1/16 to 16), `rotation` (optional, 0 when left out, for a point),
`letter_spacing` (optional, in ems, −0.5 to 4), `weight` (optional, 0 to 0.2: how much thicker than the font draws them the letters' strokes are, in ems, half on each side of their edge; the style's when left out), `bare` (optional, `false` when left out: with it, the label is drawn without a halo), `halo` (optional, 0.005 to 0.5, not with `bare`: how wide its halo is, in ems; see below), `halo_colour` (optional, not with `bare`: the colour of its halo, as `rgba` in §4.4), `offset_mu` (optional, 0 when left out, ±10,000: how far the text is raised, away from its point before it is turned about it, or above its curve as it reads) and `flip` (optional, `false`
when left out: a label on a curve reads left to right whichever way the curve was drawn; with it, right to left and upside down); `leader` (optional) is the object its pointer line points to, drawn from the text to that object's place when the text
stands away from it.

*A label's halo* is the ground cleared round its letters as they are drawn, everywhere up to its width from them, beneath the letters of
every label of its layer. An em is the height the letters are drawn at: the style's size × `size_scale` (1 when left out) × the scale of
names in its layer (§4.3), held to 0.01 to 10,000 map units. Its width is what the first of these that applies says:

1. `bare` is true: no halo.
2. The label's own `halo`: that many ems.
3. The map's `outlines` (§4.4) has an entry for the label's `style` with a `width`: that ÷ 1,000 ems; 0 is no halo.
4. The style itself, as the look or the pack it is found in has it: a length in map units, meant for letters of the style's own size. It
   is that length ÷ the style's size, in ems, for a label whose letters are no larger than the style's size × the scale of names in its
   layer; for a larger one it is that length × the scale of names in its layer, in map units. More than half an em is drawn as half an em.

Its colour is the label's own `halo_colour`; else the `colour` that the map's `outlines` has for its `style`; else the role the style
names for its halo, as the map's look paints it, the map's own `colours` first; where the look does not
paint that role, as the style's own pack does; a pattern counts as its plain grey. A label for which none of these gives a colour has no
halo, whatever 2 and 3 say. The lines of a `title` box have only the `outline` it says (below); the text of a
`scale_bar` and of a `place_key` has the one 3 and 4 give its style.

*A room's number* stands on a disc instead. That is a label on a **Battle** map whose `anchor` is a `point`, which is not `bare`, and whose
`style` is the one numbers are set in: the theme the style is found in (the look's own, else that of the pack it is taken from, §4.4)
names a style for its label class `room_number`, and both names, their aliases followed, come to the same style. Nothing in the file
says so. A label in that style along a curve is no number and has its halo as above; a `bare` one has neither.

- *When it is drawn:* whatever 2, 3 and 4 say of the halo's width, also where they say none. It takes the halo's place, beneath the
  letters of every label of its layer.
- *Colours:* filled in the colour of the style's halo (not a `halo_colour` or `outlines`' `colour`) and ringed in the colour of its letters, each found as above. With no colour for
  the halo there is no disc, and no halo either; with none for the letters the label is not drawn at all.
- *Size*, in ems of the letters as they are drawn: its middle is that of the smallest upright rectangle round the drawn letters, and its
  radius half that rectangle's diagonal and 0.2 em more, but at least 0.75 em. The ring is 0.06 em wide, inside that radius. Text that draws
  nothing has no disc, and a disc that would pass the map's limits is not drawn: the label has its halo then.

**`realm`**: `colour` (a role), `parent` (optional: the realm it is a province of) and `intent`, the region drawn by the user. It is
shown only where there is land. Its name is the object's.

**`biome`**: `colour` (a role), `softness` (how far past its area the colour fades, in quanta, at most 65,536) and `area` (a region).
It is shown only where there is land; a later one lies over an earlier one.

**`surface`**: `kind` (on a City map `square`, `garden`, `field`, `water` or `quay`; on a Battle map `flagstone`, `planks`, `dirt`,
`grass`, `water`, `pit`, `cave`, `bog`, `stone`, `rock` or `deep_water`; any other is refused. All may lie in `battle.ground`, all but `cave`,
`bog`, `stone`, `rock` and `deep_water` in `battle.floors`, only `water` and `deep_water` in `battle.water` and only `rock` in
`battle.terrain`; a writer puts new water and rock outdoors in those last two), `softness`
(optional, 0 when left out: how far past its area the colour fades, in quanta, at most 65,536; more than 0 only for `dirt`, `grass`, `bog`,
`stone` and `deep_water`), `area` (a region of at most 65,536 points), where the ground is whole: the fade counts for nothing but the
drawing, and `water_through` (optional, `false` when left out, `true` only for `rock`; a feature, `water-through-rock`, §5.1). A later one lies over an earlier one,
but for this: a `rock` of `battle.terrain` with `water_through` is drawn without what the shown areas of `battle.water` cover, and its face goes along
them, so the water is seen there and the rock is whole again where the water is taken away. One without it covers the water that lies under it. `deep_water` is drawn without a bank: it lies over the water it is part of. Squares and water meet streets and rivers of their layer without an edge between them.

**`drawn_as`** (optional: a pack item, §4.4, whose pack MUST be in `packs`) is on a surface, on a room and a wall of a `wall_plan` and on a
`title`; the map's own ground has it in `settings` as `ground_drawn_as` (§4.3), also where `ground` is left out. It says what the thing looks like, and nothing else.

- **What the thing does is what is named beside it** (`kind`, `floor`, `material`, `ground`): what keeps off it, what lies over and under it, which layer takes it, how far it may fade,
  whether water runs through it. Sight, light and movement go by a wall's `blocks`, as ever.
- **Where it cannot be drawn, what is named beside it is drawn**, and the reader says so: the pack is not here, or has no such thing, or the reader does not
  draw things of that sort. Version 1's first release draws a pack's borders of title boxes, and none of the other four.
- A reader MUST keep it through every edit, copy and save, whether it can draw it or not, until a person chooses another kind, or takes it off. What is split keeps it
  in every part. Two walls or two grounds of which one has another `drawn_as` than the other are not joined into one.
- What is copied to a map that does not list the pack brings the pack along where the program has it; where not, the copy is without it, and that is said.

**`quarter`**: `{area, style, backs, trees}`. `area` is a region of at most 65,536 points; `style` is a row's, for the houses along the
streets that have no row of their own there; `backs`, the buildings in the yards behind them, is `mix` (0 to 64 kinds, as a house's),
`yard_mu` (`[least, greatest]` depth of the yard before one, 0 to 4,096) and `full` (how full the insides of the blocks are, 0 to 1);
`trees` is `mix` (the same) and `share` (the share of places that hold a tree, 0 to 1). The object's own `style` is the colours its
buildings have. What stands in it are objects of their own, instances whose `area` names the quarter. A reader draws those and
MUST NOT place them again.

**`wall`**: `{steps, keys, closed, width_mu, spacing_mu, tower, gate, body}`. `steps` are 2 to 4,096 points, at least two of them
distinct (three when `closed`), joined by straight stretches, and on from the last to the first when `closed`; `keys` has a whole
number for each step, in their order, each at least 1 and no two the same, which the step keeps when the wall changes (the wall's own,
apart from the streets'); `width_mu` is its thickness, more than 0 and at most 4,096; `spacing_mu`, more than 0 and at most 8,192, the
most between the middles of two neighbouring towers; `tower` and `gate` are symbol choices, the drawings of its towers and gates. `body`
is a region of at most 262,144 points, the wall's ground cut at the gates and the water, empty until the app works it out: a reader
draws it as it is, in the look's ink. The towers and gates are objects of their own in the same layer, instances whose `area` names the
wall. A reader draws those and MUST NOT place them again.

**`wall_plan`**: `{cell_log2, walls, rooms, openings, next_wall, next_room, next_opening}`, a Battle map's rooms, walls and openings
(one to a map). Points are in sub-cells, sixteenths of a cell of 2^`cell_log2` quanta (`cell_log2` 4 to 30), each coordinate at most
65,536 from 0 and inside the map's limits once scaled. `walls` (at most 4,096), sorted by `id`, are `{id, a, b, support, material, drawn_as,
blocks, left, right, free}`: a straight wall from `a` to `b`; `support` is two distinct points on the line it was drawn along, from
which no corner of it strays by more than half a sub-cell on either axis; `material` is `stone` or `timber`; `blocks`, whether it
blocks sight, light and movement; `left` and `right` (optional) the rooms on either side (`left` where the cross product of `b − a` and
the point is positive), never the same; `free`, a freestanding wall, which a wall with no room must be. `rooms` (at most 4,096),
sorted by `id`, are `{id, floor, drawn_as}`: `floor` is `flagstone`, `planks`, `dirt` or `grass`; a room is the ground its walls enclose, one
piece, and every room a wall names is listed. `openings` (at most 1,024), sorted by `id`, are `{id, host, at, width, kind, state, faces}`:
on wall `host`, `at` sub-cells from its `a` and `width` wide (each at most 131,072, `width` more than 0), wholly on it; `kind` is `door`, `double_door`,
`secret_door`, `window`, `arch` or `portcullis`; `state` is `closed`, `open` or `locked`;
`faces` (optional; a feature, `opening-sides`, §5.1), `left` or `right`, is the side of its wall it faces, to which a door swings and a secret door has its
mark; without it, the left where a room is there, else the right. Ids are 1 or more and below the `next_`
of their list, which no id is given again. Walls meet only at their ends, never cross or overlap; a reader refuses a plan that breaks
any of this.

**`decoration`**: `scale_bar` is `{at, length_mu, divisions, style}`, `at` its left end, `length_mu` more
than 0 and at most 2,097,152, `divisions` 1 to 20; `frame` is `{frame, inset_mu, thickness, corners, outside}`, a pack item, how far inside the page's
edge it lies, 0 to 10,000, (optional: 1, which is never written) how many times as thick as its style is made it is
drawn, 0.25 to 8, and (optional: plain corners when left out) the ornament at its corners, `{slot, variant_seed, size}`, a kind of symbol,
the seed that picks one of its drawings, as in a symbol choice, and (optional: 1, which is never written) how many times as large as the
frame asks, 0.5 to 2: it is drawn for the lower left corner and turned a quarter turn at a
time for the others, as large as the frame asks, and `outside` (optional: `paper`, the frame ends the map, below; the map goes on past
the frame when left out); `place_key` is `{at, style, title, order}`, its upper left corner, a text style, (optional) its heading, 1 to 256
bytes with no control characters, and (optional) the places numbered first, in that order, at most 999, none twice. The numbers are
not stored: a reader works them out, `order`'s places first and then the town's other places as they are read, in rows 128 map units
high from the top of the page, left to right in a row, ties by id, the first 999 numbered. A map has one key: of several, a reader
draws the one with the lowest id. A place is an instance of the buildings layer that no area names and is
not deleted, but for a plain house (its slot `town.house…`) whose name is still its slot; or a square of the streets or ground layer.
`title` is `{at, text, subtitle, style, border, drawn_as, size, weight, colour, outline, panel}`: the middle of its panel's top edge, the title and (optional) the line under it,
each 1 to 256 bytes, not blank, with no control characters and none that turn the direction of text, a text style, `border` one of
`plain`, `double`, `notched` and `banner`, and (optional: 1, which is never written) how many times as large as its style is made it is
drawn, 0.25 to 8. The rest is optional, and as its text style has it when left out: `weight` (0 to 0.2: how much thicker than the font
draws them the letters' strokes are, in ems, as a label's); `colour`, the letters'; `outline`, `{width, colour}`, a line round the letters
of both lines of text everywhere up to `width` from them, 0.005 to 0.5 ems of each, beneath the letters and over the panel (there is none when left
out); and `panel`, the panel's colour, else the colour of the style's halo, else the look's `paper`. The border is in the colour the style has for its letters,
whatever `colour` says. Each colour is as `rgba` in §4.4. Its text is its own, not the map's title. The panel's size is not stored: it is worked out from the text as laid out. `drawn_as`
(optional, above) is a border that a pack has ([pack-format.md](pack-format.md) §5.5, which says how it is laid round the panel), drawn in place of `border`; a writer that sets it writes `plain` beside it.

**A frame that ends the map** (`outside` is `paper`; World and City maps). *Where:* the cut is a rectangle, the page (§4.3's `extent`)
with each side moved in by the sum of two lengths, in quanta: `inset_mu` × 1,024, and half the width of the frame's outer line. That width
is 0.0045 × the page's shorter side × `thickness` (1 when left out), for each of the three styles (a checked frame, which has a band and
no such line, included), and at least 1. Both products are rounded to the nearest whole quantum, one halfway to the even one; the half is
rounded down. Nothing else moves the cut: not the frame's other lines or its corners, nor whether there is room to draw them. A frame that is none of `frame.plain`,
`frame.double` and `frame.checked` is drawn as `frame.plain` by a reader that does not know it, and the map is cut as for that one; the reader says so, and keeps what the map names. *What is cut
there:* the drawing of every core layer but the paper's and the Finish layer (`world.finish`, `city.finish`): land, water, terrain,
places, streets, buildings, realms and names, whatever user layer or group they are in, with their coast lines, shadows and outlines; the
travel grid; and of the paper layer the colour of the sea, which is drawn only inside. *What is not:* the page or its sheet of paper, with
its torn edge, stains, folds and other marks where they are set to lie over everything; and all of the Finish layer: the frame
with its corners, titles, compasses, scale bars and keys, which may lie across the frame or outside it. Where the map is cut to its sheet
too, what is seen is inside both. *What is seen past it:* on a World map the sheet, or the page of a map without one, is there in the
colour of bare land (`ground`, the map's own first), not in the paper's and not darkened by the paper's `age` or `tint`, for land is
not; marks set to lie over everything run on over it, and marks that lie under the map end at the cut. So the tone is the same on both sides of
the frame wherever land meets it. On a City map it is the paper with its age and its marks, as inside. *When it does not:* the map goes on past a frame that is not shown (the Finish layer, its layer or a
group that holds it hidden or at 0 % opacity), and one so
far in that the rectangle has no width or no height left; a look that has no colour to draw the frame in does not change the cut. Of
several frames only the first listed counts, whatever the others say. The objects are stored whole, and nothing in the file says which of
them are cut.

**`junction`**: `{"at": position}`. At least two steps of routes name it, and each lies exactly on it. A route names it once, or at both
its ends; at most 16 arms meet at it, an end step being one and a step in between two; an end that names a junction is `"free"`.

### 4.7 `painted`

`{kind, painted}`: `kind` is `region` (an area: the latest stroke decides what is inside) or `mark_group` (ink: strokes are drawn over
each other). `painted` holds:

| Field | Value |
|---|---|
| `outline` | the area as it is, the result of everything painted; empty for a `mark_group`, which is drawn from its strokes |
| `entries` | optional: the strokes and shapes it was made with, oldest first, at most 4,096 |
| `base` | optional: older strokes folded together, `{outline, runs}` |

A reader that only shows the map can draw a region from `outline` alone: it is the answer, not a copy to check. An **outline** is
`{region, spans}`: the region, and for each of its rings, in order, who each piece of the boundary came from. A span is
`{from, owner, segment, t}`: it starts at `from`, belongs to `{"entry": id}` or `{"base_run": id}`, and is the part `t` (`[start, end]`, 0 to
1) of that owner's edge number `segment`. An outline has at most 2²⁰ points and 2²¹ spans.

An **entry** is one of:

- `ribbon`, a brush stroke: `id`, `brush`, `seed`, `hand_version` (the version of the code that smoothed the hand's movement), `mode`,
  `draw_scale` (map units to a screen pixel when it was drawn), `lattice_pitch` (the grain of its texture, in quanta, 0 for none),
  `device` (`pen`, `mouse`, `touch` or `synthetic`), `parts` and `overrides` (optional).
- `polygon`, a filled shape: `id`, `brush`, `seed`, `mode`, `body` (a region) and `tips` (optional).

`brush` is `{id, version}`; `mode` is `add` or `remove`. `parts` is 1 to 64 of `{"knots": […]}`, at most 2,048 knots each; the parts are
one stroke, split only for storage. A **knot**:

| Field | Value |
|---|---|
| `x`, `y` | where, in quanta |
| `u` | the distance along the stroke when it was drawn, in quanta |
| `dt_ms` | milliseconds since the knot before |
| `pressure` | 0 to 65,535 |
| `tilt_x`, `tilt_y` | from upright, ±16,384 (lying flat) |
| `twist` | a turn about the pen's own axis |
| `speed` | quanta a second |

`overrides` are a stroke's own settings over its brush's, each optional: `size_scale` (1/64 to 64), `roughness` (0 to 4: how strong its
rough edge is, 1 the brush's own; past 1 for land only, whose bays and headlands go deeper and sharper), `softness` (0 to 1), `pressure`
(`{"points": [[x, y], …]}`, a curve from 0 to 1) and `moved` (`[x, y]` in quanta, how far the stroke is from where it was drawn; its
texture is read from there).

*Dry ink takes the grain of the paper it lies on.* Where a brush's ink breaks on the paper's grain, the grain is that of the sheet under it: it
is worked out from the `seed` of `paper` (§4.8), or of `meta` on a map without a sheet, and from the place on the map, not from anything
stored with the stroke. So a map whose sheet is changed for another shows the same strokes with another grain, as the same ink would be on another
paper. A reader draws them so and does not keep the grain they had; the strokes themselves do not change.

`tips` draw a shape's edge with brushes: `draw_scale`, `moved` (optional) and `runs`, 1 to 4,096 of `{first_segment, brush}`, each
from its edge to the next one's: the first from edge 0, the numbers rising, no brush twice in a row.

A **run** of a `base` keeps how a folded entry looks; a base has at most 65,536:

| Field | Value |
|---|---|
| `id`, `brush`, `seed` | the entry's |
| `overrides` | optional, as a stroke's |
| `channels` | optional: a list of `{output, samples}`, at most one for each `output`, of which there is one, `roughness`. `samples` is 1 to 4,096 of `[place along the run, value]`, the places 0 to 1 and rising, a roughness 0 to 4 |
| `settled` | optional: `segments`, how many edges its spans may name, 1 to 2²⁰; with it a stroke has `draw_scale` (more than 0), a shape with tips has `tips`, and a shape without has neither |

### 4.8 `paper`

| Field | Value |
|---|---|
| `id` | from the map's series |
| `preset` | a pack item: where the sheet was taken from, and no more. Nothing is drawn by it, and its pack may be missing from `packs` |
| `recipe_version`, `seed` | what decides the sheet, with the fields below |
| `params` | each 0 to 1: `age`, `edge_jaggedness`, `edge_wear`, `stains`, `foxing`, `burn`, `tint`, `grain`; and `folds`, `{cols, rows}`, each at most 16 |
| `surface` | optional: the sheet rolled up, below |

`surface`: `turns` (0.4 to 1.6), `looseness` (0 to 1), `taper` and `skew` (−1 to 1), `waviness` and `corner_curl` (0 to 1), `end_flare`
(two, 0 to 1), `edges` (`top`, `bottom`, `left`, `right`, at least one true), `seed` and `whole_map` (optional: `true`; `false` is refused,
and is what it is without). Without `whole_map` the sheet is as large as the page and its rolled edges are wound up over the map, which runs
into them. With it the whole page lies flat: beyond each rolled edge the sheet goes on, by the paper the roll takes and as much as the
roll reaches back over the sheet, and that paper, bare, is what is rolled. How a program shapes a roll is its own affair (§4.11), but with
`whole_map` it covers nothing of the page, and what is drawn of the map ends at the page (or at a frame that ends it, §4.6). Where the larger sheet would
pass what a coordinate may be, the sheet is drawn flat, and that is said.

### 4.9 `reference` and `records`

`reference`: `name` (1 to 256 bytes), `size_px` (`[width, height]`, each 1 to 8,192, at most 24,000,000 pixels together), `file` (the
picture, at most 16 MiB before base64) and `place`: `{centre, width_mu, rotation, opacity, visible, locked}`, `width_mu` 1 to 4,194,304 and
`opacity` 0 to 100 percent.

Import removes private PNG/JPEG metadata without re-encoding image data: location, authorship, thumbnails and comments
are discarded, and of a colour profile all but its colours (names, serial numbers, dates); orientation, colours and transparency are kept. Opening and saving old maps preserve their
picture bytes. A person may explicitly clean an existing picture with `paper.adjust_reference` and
`remove_private_data: true`, one undoable edit. This does not change how it is drawn; the current reference renderer
still reads stored pixels as sRGB without applying profiles or orientation tags.

A record says what a generator made: `recipe`, `recipe_version`, `seed`, `params` (optional: at most 256 of `{name, value}`, sorted by
name, each once), `packs` (optional, as the map's) and `outputs` (optional: at most 2²⁰ ids of what it made, rising, some of which may be gone). Opening a map never runs a generator. Every counted output id reserves allocator space even after its output is gone;
derived ids do not. Older writers omitted these historical ids from `id_floor`. A reader raises a floor behind only
these outputs, in memory, and a writer includes them even with fresh bookkeeping. A floor behind a live owned id or
a payload reference is still refused as damage; it is not silently repaired. Opening alone does not rewrite a file.

### 4.10 In what order a map is drawn

Each over all that came before: the core layers in the order of §4.5, in each its user layers in the order of `nodes`, in each of those its
objects in the order of `objects`; but for the following. A core layer, user layer or group that is not `visible` is not drawn, nor a
user layer or group with `opacity` 0, and nothing in one is.

1. **A faded layer is a sheet.** What is in a user layer or group with an `opacity` below 100 is drawn as if by itself, and the whole then
   laid down at that opacity, in the place of what is in it; in a faded group, on that group's sheet. All else of a core layer is one
   sheet. A group's own layers stand together in `nodes` (§4.5), so it is one sheet.
2. **Standing symbols by their foot.** In each user layer the instances of symbols seen at a slant (`view` is `oblique` in their pack) that are
   drawn trade places among themselves: by the `y` of their `xform`, the smallest first, then by `x`, then as listed. All other objects
   keep their place in the list, so a flat symbol stays under what is listed after it. Not drawn are a symbol that is deleted
   (`tombstone`), one of a `hidden` fill, and one of which no part has a colour.
3. **Biomes last.** In each user layer the biomes come after all its other objects, as listed among themselves.
4. **Roads run into each other.** The casings of a sheet's routes and, on a City map, the edges of its rivers, squares and water, as their
   objects come, lie together directly beneath the first of those objects on the sheet, and so beneath the fill of every one.
5. **Halos** and the discs of rooms' numbers (§4.6, `label`) lie together directly beneath the letters of the sheet's first label.
6. **The coast** drawn round painted land or water, its water line and what else the look has there, lies at the very bottom of the core
   layer, beneath all its land, whatever user layer it is of; faded as that is.
   **The shadows of trees** lie so in `battle.trees`: what the parts in the colour role `shadow` of its symbols draw is at the very bottom of
   the core layer, beneath every other part of any of them, and those of one strength in one user layer are one shape, no darker where two meet; the shapes of two user layers lie one over the other, each faded as its layer is.
   In the other core layers of a Battle map the same is true of the trees and bushes alone, the symbols whose slot begins with `tree.`, but that
   each user layer's one shape lies in the layer itself, directly beneath the first of them in the order they are drawn, whether or not that one is drawn: over what comes before it in the layer, and beneath every
   other part of them. Any other symbol there is drawn with its shadow in its place.
7. **A wall plan** is drawn in three core layers: the floors of its rooms at the bottom of `battle.floors`, beneath every object of that layer; its
   walls, with their shadows, at its place in `battle.walls`; its openings at the bottom of `battle.openings`. Each part is shown and
   hidden with the core layer it is drawn in; the user layer and groups that the plan is in hide and fade all three.
8. **The travel grid** lies directly beneath `world.names`, whether or not that is shown, and is shown and hidden with `world.finish`.

### 4.11 What our program decides

These are drawn, and nothing in the file says how, nor does this document. A reader that draws them in a way of its own has read the map
rightly; its picture is another. §5.3 keeps each as version 1's first release drew it.

- What stands in for a colour that a look does not have, or that it paints with a pattern.
- What a key calls a place whose name is still its slot's.
- How a river's banks are drawn (their width but for `bank_mu`), where it ends at the coast, and how its mouth opens the coast's line.
- Bridges and fords, wherever a road or street crosses water, and the patches that join roads across faded layers.
- The curve laid through a label's points, and the case of its letters, which its style gives.
- A label's pointer line: its width, its dot, the gap before the text, how near an object has none, and where in a square it ends.
- A realm's tint, the band inside its border and the border; the steps in which a biome's edge and a surface's fade.
- The edges, furrows and tones of a town's surfaces; the patterns of a Battle map's floors and ground, the thickness of its walls, their
  shadows, and its doors.
- The width and colour of a grid's lines, and which are left out where cells are too small to see.
- The measures of a scale bar, of a frame's lines and corners, and of the panels of a key and a title.
- The colour of the ground under a hill or a mountain, which is that of the ground it stands on.
- The water line and the shallows, the sheet of paper with its edge, age, marks and roll, and the ink of a brush: all worked out from the
  look, the paper's preset and the brush, by the versions the file names.

## 5. Versions

Two promises, from version 1 on: **every map ever saved in version 1 or later opens in every later program**, and **a program that is
too old for a map says so and leaves it alone**: it names what the map uses and the version to get, and never changes the file.

### 5.1 What a file says of itself

`uses` lists each feature newer than version 1's first release that **this map** uses: a field, a kind, a core layer or an archive entry
that an older program does not know. A map that uses none has no list and is what the first release would
have written of it, whatever program saves it, so every program of version 1 opens it. The list says neither less nor more than the map
uses: an older program goes by it alone.

`version` says which version of this document describes the file. It rises only when what every map has is laid out in another
way, so that listing a feature is not enough (§5.2). A writer writes the **lowest** `version` that describes the map.

| A program meets a file | It |
|---|---|
| of its own version or an earlier one, and knows all it lists in `uses` | opens it, an earlier version's brought up to its own in memory, one version at a time |
| of a later version, or with something in `uses` it does not know | **does not open it and does not change it**, by any way in: a window, a command, an agent |

A program that does not open a file says what `uses` names that it does not know and the highest `since` among those: "“Isles” was made
with a newer FantasyMapCraft (1.3 or later; it uses upright maps). Update the program to open it. The file has not been changed." Of a feature without a `name`
it says no more than the version. It
MUST NOT write over such a file, not when it saves another map under that name and a person agrees to replace it, and not with
an export. A recovery journal is held to the same: only the version that wrote it, or a later one, goes on from it.

Nothing of a map is ever left out to open it. A field, a kind or an entry that a program does not know and that `uses` does not list is
damage, and the file is refused as any damaged one; and so is a list that says other than the map (§2). An extra (§2) is no part of the map: one that a program does not know is no damage.

### 5.2 What a later version may change

| Change | In a map that uses it | In every other map |
|---|---|---|
| A new optional field | the field, and its feature in `uses` | as before |
| A new kind (of object, line, decoration, surface, …) | the kind, and its feature in `uses` | as before |
| A new core layer | the layer in `layers`, in its place among the kind's, from the edit on that first needs it (§4.5), and its feature in `uses` | as before, without the layer, which is then empty: opening a map adds none, and no new map begins with one |
| Packs in a new format | their references as ever (§4.4), and nothing in `uses`: a program that cannot read such a pack is where one is that lacks it, and a map holds no more of a pack than what names it | as before |
| A new archive entry that is part of the map, after the three of §2 | the entry, and its feature in `uses` | as before |
| A new extra (§2): what is only made from the map, such as a preview picture | the entry below `extra/`, and **nothing** in `uses` | as before |
| A map past §2's limits | its feature in `uses` | as before |
| Something of every map moved, renamed, removed or required, or packed in another way after the first two entries (ZIP64, another method) | `version` one higher, and in `uses` what made it so | the same: every map is written so from then on |

An extra shuts nobody out: an older program opens the map without it, and saves the map without it. The last row is the only one that raises `version`. It needs a migration that every later program keeps, and shuts every older
program out of every map saved from then on, so it is the last resort. A pack is no feature, be it newer or in a newer
format: a reader that lacks it or cannot read it draws a placeholder and says what is missing (§4.4).

### 5.3 What no version may do

- Change the file's start: `mimetype` and then `meta.json`, stored, each with its local header as §2 lays it out, at most 128 KiB
  of `meta.json`, and what `format`, `version`, `unstable`, `uses` and `app_version` mean, with `uses` a list of objects that have at
  least `id` and `since`, and `name` where there is one. They are how an older program finds out what it has been given and tells it, so a reader looks at
  them first, before the archive's directory and whatever the file's size.
- Give an old name a new meaning. A name that is dropped is not used again, and neither is a feature's `id`.
- Let a left-out field mean something else than it did. New fields are written only when they say something, so a map that does not
  use them keeps its bytes.
- Change how a saved map looks. Everything worked out from a seed names its version (`recipe_version`, `hand_version`, a brush's
  `version`), and a program keeps every version that a released file can name. What names none is drawn as version 1's first release
  drew it: the order of §4.10, which symbol a seed picks for a slot (§4.6), everything that §4.11 names, and how text is shaped and
  joined to its fallback fonts. A change to any of these is a new optional
  field that says which way the map is drawn, and is written only for new maps and those whose user asks for it.
- Put anything below `extra/` that cannot be made again from the map alone, or let what is there, or that it is missing, change what the
  map is or how it is drawn. Nor may it allow more extras, larger ones or other names than §2 does: older programs would refuse them.
- Lose what a map is drawn with. Every exact version of the app's own packs and fonts that a released file can name stays to be had, and
  every later program can draw with it: it is in the program, or it is a download of its own among the project's releases, under its id,
  version and hash, which the program takes in and checks by that hash. None leaves the program before the program can do that.
  Where one may no longer be given out, for its licence say, the program says which it was, and draws no other in silence (§4.4).
- Be read by guessing. A value out of its range, an unknown name, or a file cut short is refused with a reason, and the file is left
  as it is.

### 5.4 What a writer does with an older file

Opening an older file changes nothing in it: no migration, thumbnail or date is written to it. What a save would write **raises the
file's format** when some program that opens the file now could not open it then: when its `version` is higher, when it is no longer
`unstable`, when it loses the second number or the former type of an earlier draft (§5.7), or when `uses` lists what the file does not.

**Whose file it is** decides about `uses`: a file last saved by a version that knows the feature is not an older version's file, and the feature
comes into it without a word. Older programs open it until then, but it was never one of theirs, and nearly every new map would have the
question of its first wood. The version is `app_version`'s, at or past the feature's `since`. A file whose `app_version` is another
program's, or no plain number, is taken for an older one; one with something after the number (`0.1.2-dev`) is older than the number.

When a save raises the format:

- A writer MUST NOT write over the file unless a person has agreed to that very file being replaced, told that older programs can no
  longer open it. An agreement to replace a file, without that, is not enough.
- It offers a new file instead, beside the old one and under a name that is free ("Isles (updated)"), and goes on with that one.
- A command or an agent is refused unless it names a new file or says that the older one may be replaced; the refusal tells both.
- What a writer looked at is all it writes over, whatever is being written, a map, a picture or another export: what another program
  puts there or writes there meanwhile stays, but for the moments told of here. A new name is taken only in a way that cannot replace a file; where a
  drive has none (FAT and exFAT on some systems) the name is claimed with an empty file, made only if none is there, which is then
  written over while it is empty. A file that is there is swapped with the new one in one step and looked at once it is out. **Where the
  system swaps no files** (Windows, many network drives) the old file is taken aside in one step, looked at, and the new one takes the free
  name in a way that cannot replace a file, so what another program puts there stays too; for a few system calls, or for as long as a scanner holds
  the new file, no file has the name, and a program stopped then leaves the old file beside it, as "Isles (replaced)", and the new one. Where a drive has neither way (FAT and
  exFAT on some systems) one moment is left that no program can close: a file that another program gives the very name between the
  writer's last look and its rename, a few system calls, is lost, and so is what is written into the old file, or into a claimed name's, in
  that moment.
- **On every system**, what another program writes into the old file, which it has open, in the moment that file is replaced may be
  lost. A writer cannot see that another has the file open. Our own programs exclude each other by a lock on the map.
- A program stopped between the claim of a name and the rename, or whose rename fails, leaves the empty file: whether it is still its own
  when it goes nobody can tell, so it is not removed. A reader says of an empty map file that saving it
  was interrupted and nothing was in it, not that it is damaged; a writer may write over it.
- Nothing else writes to a map's file: not a recovery after a crash, not a copy kept while the user works.

A save that does not raise the format is written in place. The same holds when a map from development, of version 0 or of a draft of
version 1, is saved in the final version 1.

### 5.5 Proof

Each released version adds maps written by that release to the repository, never changed afterwards, in `crates/testkit/testdata/golden/`: a
World, a City and a Battle map with small companions, which between them have every field, there, left out and written out though it says what is
usual, every name of a choice, every feature of `uses`, every version of a recipe and every brush that the release knows, and the least and the
greatest of every number, text and list but for those a list names, with why (`LEFT_OUT` in `crates/testkit/src/golden/reach.rs`: most are so long that no
map kept in a repository could have them). A test holds them to that, against the schema. It takes each by itself: what may go with what is §5.6's to
say, and in the maps only as far as they happen to have it. The maps at the ends are read and not drawn. Beside each
stand its pictures and, as plain JSON, what it must read as (`world.json`), so that no reader is only compared with itself, and in a list its
hash, its semantic hash, its `id_floor` and the fonts it was drawn with. Recovery folders are kept likewise, with a checkpoint, every kind
of edit after it, and strokes that were not in the map yet: beside each stand the map that comes out of a copy of it and, where strokes wait, the map with all of
them restored, as text and picture, and in the list the hash after each.

Every later program opens and draws them all in its tests, and compares what it reads and what it draws with what was recorded, with
every pack they name, in the version they name. What a later release adds, it adds maps for; `cargo xtask freeze --check` holds every file that was
committed to what it was. Each is made by a session of commands kept in the repository (`crates/testkit/testdata/golden-sessions/`), so what is in
it can be read there.

### 5.6 What the schema cannot say

`map-format.schema.json` gives every field, whether it may be left out, its kinds, and the bounds of each number, text and list. A file
that does not fit it is refused. One that fits may still be, for what follows; all of it is above.

- **The file**: everything of §2, and that a field is given once.
- **Between the two entries**: that `meta.json` and `document.json` agree, that `id_floor` is past every id (§3), that a draft's file has
  `unstable` and no other has.
- **Regions**: that each is in its one form (§4.1), that an outline's spans follow its rings (§4.7), and how many points all rings have together.
- **Ids**: that none is there twice, that an object's layer and a layer's group are in the map, that what `junctions`, `between` and a wall
  plan name is there and is of the right kind, and that the places of a town's things are of the kinds there are (§4.6, *City placement keys*).
- **Packs**: that the pack of every `drawn_as` is in `packs`, as those of `map_look` are.
- **Order**: of lists that are sorted, whose items rise, or that hold each thing once; of the core layers; that what is in a group follows it
  directly (§4.5).
- **What goes with what**: which kinds a core layer takes and a map's kind has, `look` or `map_look`, `halo` or `bare`, the first
  of two bounds below the second, `irregularity` from recipe 2 on, `tombstone` only in a fill, a value that is written only when it is not the
  usual one, one of two that must be there (`size` or `over`, a style's `width` or `colour`), `edges` with one of them true, two distinct points, a picture's size.
- **A pack's `name`** (§4.4): that it stands in the document's own list `packs` alone, and only where the id has a dot. The schema has it in every pack
  reference, so in `meta.json`, in a symbol named by its drawing and in a record too, where a file that has it is refused.
- **Text**: lengths in bytes (the schema counts characters, of which a text has no more), and which characters it may not have.
- **Positions** inside the map's own `limits`, which may be narrower than the widest; the schema has the widest.
- **Sums**: a file's checksums, and that the hash in a pack reference is of the pack; that a look's pack has no symbols, or no text styles, where `map_look` leaves
  out `symbols` or `text` (§4.4).

Two things are read that no writer writes and the schema refuses: `null` for a field left out, and a list of an object's values in
the order of its fields.

### 5.7 Version 0 and the drafts

Version 0 was for development only, and only development builds read it: `version` 0 and `unstable` true. Its document is version 1's, always
stored, and its file has the three entries alone. It, and the earlier drafts of version 1, had a second number in `meta.json`,
`min_reader`, the oldest version whose programs could read the file. It is read past there, no program writes it, and a file that
is not `unstable` does not have it. Until the type of §2 was chosen both had another in `mimetype`,
`application/vnd.storytold.fantasymapcraft+zip`: it too is read only in a file that is `unstable`, and no program writes it. The drafts
of version 1 were held the same way as version 0: a program refuses by name any field, kind or entry it does not know, and there are no
migrations. But for that type both keep §5.3's first two rules, so most maps saved during development still open.

In both, a layer added to a group could stand in `nodes` over others outside the group, so that the group's layers lay apart. A development
build opens such a file with each group's layers together, in the order they had, and saves it so. They go where the fewest layers with something
drawn change places with one outside the group, the highest of such places; where any does, some things may be drawn over others they were
under, and the program says so, by the group's name.

What nothing used was taken out of the draft: `tooth` of `settings`, a grain that every map had and nothing was drawn by; `frame` and `wear` of `paper`;
a `decoration` of the kind `compass`, which nothing drew and no command made; and all `channels` of a run but `roughness`. A development build
opens a draft's file from before without them, and it looks as it did; what else is wrong with such a file is refused as in any. Programs from before that need `tooth`, so every file written since lists
`short-settings` in `uses`, and they answer that it takes a newer one.

What the drafts list in `uses` is of the drafts alone (`drawing-references`, `fills-by-outline`, `opening-sides`, `pack-names`,
`raised-rocks`, `short-settings`, `title-border`, `water-through-rock`): the first release of the
final version knows all of it, so no final file lists them.

### 5.8 For whoever adds the first later feature

Two things are not needed until a feature stands in `uses`, and are to be done with the first one, and the third with the first core layer:

- **The words of the question about an older file** (§5.4). They say "This map was made with an older version", which is right for every
  file that can be asked about today. A map made with the program of the day also raises its file's format when it begins to use the
  feature, and is asked about as well, as older programs could open its file until then. Say what is so, by what the file was
  saved with (`app_version`): "“Isles” now uses upright maps, which FantasyMapCraft before 1.3 cannot open", and offer the same ways on.
- **A map written by that release** that uses the feature, and one that does not, among the golden maps (§5.5).
- **A core layer with its entry in `uses`** (§5.2). `battle.water`, `battle.terrain` and `battle.trees` (§4.5) are of version 1 and have none. One added after the
  freeze is known by a program from before it no more than any other feature: it comes with an entry, written whenever the layer is in a
  map's list, also where it is only hidden there, or older programs call the map damaged and not newer than they are.
