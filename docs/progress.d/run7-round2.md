# The frame's cut and a name's outline are written down whole, and the window says where an outline comes from

- `docs/map-format.md`: where a frame cuts the map is one rectangle, worked out from the page, the frame's distance and its thickness alone
  (`derive`'s `map_end` follows it: a frame whose lines have no room still ends the map); which halo a label has, in the order it is looked
  for, and when none is drawn.
- `tools`: `look.outline` takes `follow`, names that give up an outline of their own, and answers how many names changed and how many keep
  theirs; `finish.frame` answers which names it cuts by where it cuts them. A name put inside the frame and drawn past it counts as outside.
- `ui-egui`: "As the map has it (Thin)" where a name has its outline from the map, "Back to the look's outline", and what each did is counted;
  names that differ say "mixed", and style, letters and outline are chosen for all of them. The choice of what is seen outside the frame
  says what each does; cut names are told with what to do about it. The tag of what is selected keeps off other names, and the box of a name
  being resized has the room its new outline needs. The Label tool's bar has the outline in narrow windows too. In Properties the selection
  comes first, its layer's size multiplier last. A field that is typed in has a ring that shows on light ground.
- `ui-egui`, `tools`: what the frame cuts away is not counted among the objects called alike ("Broadleaf, 3 of 24"), nor listed, wherever the view
  is; `cut_away` judges each object by itself, from `derive`'s new `instance_boxes` and `labels_list`, without drawing its layer.
- `derive`: a list made in a room draws a smooth river whose curve comes near while its steps lie far away.

No roadmap item moves.
