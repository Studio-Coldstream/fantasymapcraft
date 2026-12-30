# A reference picture under the map, for tracing (commands)

A PNG or JPEG can be laid under the map to trace: `paper.place_reference`, `paper.adjust_reference` (move, size, turn, fade, hide, lock in place) and `paper.remove_reference`, each one undo step. The file is kept in the map's file (at most 16 MiB) and is in no export or preview. The editor does not show it yet: its Paper tab is the next change.

Crates: `doc` (`Map::reference`), `format` (two patches), `render` (`picture::decode`), `engine`, `tools`, `ui-egui` (a connected agent cannot unlock it). Roadmap R5.1.
