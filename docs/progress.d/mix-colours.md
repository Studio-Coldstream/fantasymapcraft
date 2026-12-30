# Colours of their own for the symbols of a fill's mix

- **Map file** (`doc`, version 1, still a draft): an item of a fill's mix may have a `style`, colours by role, and a symbol in such a fill says when
  its colours are by hand (`coloured`). Both are left out when unused: maps without them are written byte for byte as before.
- **Commands** (`tools`): `scatter.fill`, `scatter.update` and `scatter.spray` take `colours` for each symbol of a mix. Symbols coloured by hand keep
  their colours when the mix changes or the fill arranges itself again, the others follow it; `scatter.release` gives them the mix's again.
- Changing a colour of the palette for all it paints repaints the mixes too.

- **`scatter.update`** also changes the mix a fill has by place: `symbols` (one named twice stands twice), `weights` and `colours`.
- **The window** (`ui-egui`): where a mix is chosen (Fill with symbols, the Scatter brush) and in a fill's Properties, each symbol has a swatch that
  opens its colours, and "+ Colour" puts it in the mix again in another: a wood of green trees with one in eight pale. Properties heads the
  whole wood apart from the one tree selected, says how many symbols keep colours given by hand, and applies all changes in one step.
- **Words** (`ui-egui`, `derive`): the parts of a symbol are called what they are of that symbol (leaves, roofs, rock), not by the map's roles.

A Scatter stroke shows its symbols in the look's colours until the pen is lifted. No roadmap item moves.
