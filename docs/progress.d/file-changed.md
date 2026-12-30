# A map file changed by another program or computer is not written over unasked

Issue #1001, the ordinary case being a sync program that brings in a copy edited elsewhere.

- **The window** (`ui-egui`): when the map's own file is no longer what this editor last read or wrote, by its content, Save asks, and no answer loses
  anything. "Save as…" leaves the file. "Open the changed file" keeps this session's edits in a map file of their own, "<name> (my edits)", and offers to
  open that. "Save mine here" keeps the version there as "<name> (changed elsewhere)" before it writes over it. When the window gets the focus back the
  file is looked at beside the frames, and a change is said.
- **Every question of the editor's** is an alert dialog with its name and text for a screen reader; Escape puts off the one to recover maps.
- **A map opened after another** no longer shows the other's count of symbols "In this map" when both were at the same step.
- **`map.save`** (`engine`) says that the file it wrote was changed since, and that `replace` writes over it.
- **The command line** (`cli`): an edit of a `--map` file, `new --force` and `recover --out` write over what they read or found and nothing else. A
  file changed meanwhile stays, and the edits stay in the recovery folder, with how to write them out.
- **For it** (`base`, `platform`): `Authority::stat` tells a file's length and time without reading it; `ReplaceTarget::find` what is there.

No roadmap item moves.
