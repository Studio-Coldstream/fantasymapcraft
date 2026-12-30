# Mountains and hills melt into the ground they stand on, and six answers of the tools say more

- `derive`: the foot of a symbol with ground of its own takes the colour of the ground below and around it, so a mountain across the edge of a
  biome, or in a colour of its own, no longer ends in a hard straight line. Its body still hides what stands behind it. The canvas, PNG, SVG
  and PDF draw the same. A symbol on ground of one colour is drawn as before.
- `derive`: the bridge a map draws where a road finer than a usual one crosses a river is as large as a small road's, so it is seen as a bridge.
  Two that would lie over each other are one (`lines`: `CrossingStyle::join`).
- `render`: a symbol's melting ground is clipped as one in SVG and PDF, by a mask, so its outline is painted once in every viewer.
- `tools`: `look.list` and `look.text_styles` say what a look's drawings and lettering are like. `scatter.link` refuses a layer of names,
  which it used to accept without effect. `colour` of `symbol.place` and `scatter.spray` colours a mountain's ground and shaded side together.
  A name along a curve can be `centred` however long it is, and the answer tells its length and the curve's.
- `engine`, `tools`: a path given by command (`brush.stroke`, `biome.paint`, `scatter.spray` and the others that take samples) needs no times.

Stored maps: mountains across a colour edge or with a colour of their own, and bridges of fine roads, are drawn anew in this way.

No roadmap item moves.
