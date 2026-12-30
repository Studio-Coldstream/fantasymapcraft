# A dragged symbol follows the pointer and stays where it is let go (#783)

- `ui-egui`: while Select drags or nudges a selection of up to 7 placed symbols, each is drawn where the move carries it, and the tiles leave it out (the changed-symbol overlays of #651/#676, placed by the move's offset).
  - Once let go, it stays drawn there until tiles that have it are shown.
  - Before, the symbol stayed at its old place until the redraw after the commit, then jumped (UT6, D243).
- Names are still moved as outlines; their copy left behind is #782.
