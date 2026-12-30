# Map scale and symbol scale as two numbers (D217, #660)

- `doc`: `MapSettings` gains two additive optional fields, `map_scale` and `symbol_scale`
  (hashed under tags 3 and 4, after the anchor). A map with neither reads map scale 1 and
  symbol scale 1; a map with only D181's `content_scale = S` reads map scale 1 and symbol
  scale S, with names still S/24 through the calibration; a new map keeps writing the
  extent anchor (`scale_for_extent`, 40 at 2048 units) with both fields absent, so it
  reads map scale 1 and that anchor as its symbol scale — the default that gives today's
  size until the target test sets the symbol scale's final default. Symbols size by
  map × symbol × layer/group × own; names by map × calibration (S/24, or 1) × layer/group
  × own. Old bytes and hashes are untouched until a number is edited.
- `engine`/`tools`: new `map.set_scale` (either number or both, 0.25–64, live, one undo
  step, fills re-spaced, sizes past the drawing limits refused before staging);
  `map.set_content_scale` keeps its meaning (anchor at S, both numbers cleared onto it).
  `map.new` takes `map_scale`/`symbol_scale`; `map.describe` and the `map.new` outcome
  report both numbers. `derive` stamps and the tools preview digest include the two
  numbers, in step with `doc` and `format`.
- `ui-egui`: the two controls (Map scale, Symbol scale, each with one help sentence) sit at
  the head of the Symbols sheet and on the start screen's Sizes step for every kind.
  While a number is dragged or stepped, the canvas draws its own tiles from the map with
  the candidate numbers, on its tile lane (no ghosts over old tiles): symbols and names
  resize live in their own colours, opacity and stacking, only the newest candidate is
  drawn, the shown tiles stay until the next are there, and fills keep their places until
  the release re-spaces them. The release keeps both by one `map.set_scale`; Escape, Undo,
  the window losing focus and opening or closing a map drop the change unstored. Typed
  text is read when the field lets go; a number outside 0.25–64 is refused in words and
  the old number stays, on the Symbols sheet and the start screen.
- Review round (#682): the ghost preview of the scales is gone; `map.set_scale`'s summary
  no longer claims the older command's drawing; a compatibility test pins both legacy
  forms to recorded bytes and hashes (the no-scale goldens already in `doc`, the
  `content_scale` form's printed by the code before this branch). Properties' old field and Apply button are gone; with nothing selected
  Properties points to the Symbols sheet instead of offering a third way.
- Crates: `doc`, `format` (unchanged stamps, old settings patches replay), `derive`,
  `engine`, `tools`, `ui-egui`. Roadmap: no `[~]`/`[x]` flips; this extends the D181
  map-scale items of R5.1 and R5.3.
