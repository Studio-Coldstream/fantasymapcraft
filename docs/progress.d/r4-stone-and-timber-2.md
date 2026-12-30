# R4 B2: Stone and Timber's other props, the six openings, and the joint, wall cap and shadow presets; sheet

`packtool` (R4 plan row 14; E6, E8). Stone and Timber's set is filled out, drawn by code from the theme file's
`[symbols]`, in `pipelines/packtool/src/gen/prop/`, all at version 1, in B1's hand and with its helpers:

- ten more props: `prop.stairs`, `prop.ladder`, `prop.trapdoor`, `prop.counter`, `prop.rack` (`fittings`);
  `prop.rug`, `prop.sacks` (`cloth`); `prop.statue`, `prop.sarcophagus`, `prop.fire` (`stone`). With B1's fourteen,
  24 props;
- the six openings (`opening`): door and double door, secret door, window, arch and portcullis, each set in a wall
  that runs through its anchor. They differ by shape, not colour alone (N-S-30): a test puts all six in one frame,
  takes the colours away and finds no two alike;
- the room presets, data in the theme file (`[symbols.presets]`, as Market Town's roof preset): flagstone joints laid
  by the grid, the wall's light top edge and the soft shadow inside a wall, in the palette's `joint`, `wall_cap` and
  translucent `shadow`;
- the sheet's vignette (`[symbols.vignette]`): a room built from the presets, the six openings cutting its walls and a
  few props on its floor, at 4× map size.

A sheet PNG whose side would pass 16,384 pixels is drawn at fewer pixels per map unit (the SVG is unchanged).

The owner ticked the sheet but for the rugs (D149): a rug now folds rarely, and where it does, its field, border and
fringe end at the fold and the flap shows its plain back. With the rugs' re-tick (D151) the sheet is approved: its 64
symbols join `packs/battle-stone-and-timber/` with the owner's receipts. The room presets stay in the theme file. Roadmap R4.2's Battle basic pack: its symbols
are drawn and approved.
