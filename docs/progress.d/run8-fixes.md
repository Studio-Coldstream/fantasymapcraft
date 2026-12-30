# The paper past a frame has the land's colour, outlines and titles have colours of their own, and rivers flow into what they join

- Past a frame that ends a World map the sheet has the colour of bare land, with the same marks over it, so there is no step in tone at the
  frame (D309; `derive`). Before, it had the paper's own colour, darkened by the paper's age, which the land never is.
- The outline round names goes with the size of the letters: a look's width is meant at the style's own size, and smaller names have it
  thinner. It may have a colour of its own, for one name (`halo_colour`, Properties) or a whole text style (`look.outline`'s `colour`).
- A title box has a weight, a colour and an outline for its letters and a colour for its panel, in its sheet and by `finish.title`; a new
  one is at most about a quarter of the page wide. `label.restyle` and `object.restyle` say so when they are given a title.
- A fill keeps whole symbols off roads of dashes alone too; before, nothing kept off them. `roads` says whole symbols or that they may overlap a road, by command and
  in Properties. Fills already on maps are arranged as they were.
- A river's end that joins a river or a lake is let into it, follows it when it changes and is free when it is deleted, in the same undo step; where
  two rivers meet no bank crosses. Rivers do not flow into each other in a round. River banks have a width of their own.
- The bridges a road makes by itself have a size, for all or over one river, or are left out.
- The notice about river mouths comes only where something is seen to be wrong, and says what to do; a mouth far out in a lake opens its shore.
- `object.move` takes `dx` and `dy` as well as `offset`.

Crates: `doc`, `derive`, `format` (its text and schema), `tools`, `ui-egui`. No roadmap item moves.
