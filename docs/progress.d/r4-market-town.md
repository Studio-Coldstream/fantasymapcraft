# R4 C1: Market Town's town plan pieces, from one light, with a roof style preset; the anchor sheet

`packtool` (R4 plan row 11; E6, E8). Market Town's first town plan pieces are drawn by code, seen from straight
above, from the theme file's `[symbols]`, in `pipelines/packtool/src/gen/town/`, all at version 1:

- buildings: `town.house` (a cottage, a town house, a merchant's house with its wings, and a row of three or four
  houses built over time, N-C-03), `town.church`, `town.hall` (a market hall);
- the wall (N-C-02): `town.wall` (a length, and a corner), `town.tower`, `town.gate`;
- the waterside: `town.quay`, `town.bridge`;
- greens: `town.tree`, `town.hedge`.

How they are drawn:

- Each piece is a few blocks under roofs of terracotta or slate, hipped or gabled, with their ridge and hip lines;
  landmarks are roofed in sandstone with a heavy outline; the wall is heavy ink with merlons on its field side.
- One light, from the direction the hand states: a roof's faces whose slope runs away from it are in shade, and each
  block casts its outline away from it onto the ground and the lower pieces it crosses (N53).
- Everything in shade is hatched with one set of `shade` strokes, so the roof or ground shows between them.
- Each generator breaks its own pattern now and then (N56): an annex or wings, a spire or transepts, a lantern, an
  open tower, a stair up the wall, a house on a bridge, a gateway in a hedge.
- Each generator's check refuses numbers that could put a piece, its shadow or the pen past its box.

The theme file gains `[symbols.roof]`, the roof style preset (the share of slate, hipped or gabled, the pitch, the
eaves, the ridge line), which every roof here is drawn from and which R6 will roof generated lots with. City sheets
stand the pieces on the open ground and their bands on the street.

The owner approved the anchor sheet (56 cells, N87, D143), and its pieces make the first City pack,
`packs/city-market-town/`: 56 symbols with owner receipts, its hand-written `pack.toml` and its Colour palette.
