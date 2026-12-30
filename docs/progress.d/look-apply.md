# A map's whole look can be changed in one step

- `look.apply` draws the map in a look of a loaded pack: its colours, names' styles, coast lines and the art of symbols placed by kind, in one undo step. `look.list` says which there are and which is in use.
- A map keeps the look applied to it. One whose look is not loaded is drawn in the app's own, and every picture of it says so.
- World Parchment is still the only World look the app ships; the Pencil looks and a chooser in the editor come next.
- Crates: `derive` (`map_look`, slots from the look's pack first), `engine` (the session draws a map in its own look), `tools` (the commands), `doc` (its module doc). Roadmap R4.2 (K2).
