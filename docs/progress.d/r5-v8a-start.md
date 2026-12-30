# Start makes a map from one recipe and sets it up before its first file write (R5 V8a)

- `ui-egui`: `Editor::start_map` makes a map from one resolved `StartRecipe` (kind, extent, map seed, paper with its
  pack, preset and seed or none for Battle, empty or generated land with its seed): `map.new`, then `paper.set`, then
  `world.generate`, every seed sent. One Start is one replacement: its steps run only on the map it made, bound to the
  editor's adoption number and the map's id, and a cancelled, refused or superseded Start runs none. Setup is one
  state: the steps are admitted one at a time from `settle()`, the map is not editable and the title says "Making your
  map…" until the last has settled, New map, Open and recover are refused, and a quit waits. The map is attached at
  once, so every setup commit is durable, but its file is claimed and first written only when setup ends; a failed or
  in-doubt step keeps what committed and is said as "Made the map, but …". Without a recovery folder setup runs in
  memory only, the warning said first. The New map sheet and `map.new` from All commands start an empty, paperless
  recipe, so they behave as before.
- Roadmap: R5.1 (the start screen, U1) moves on: the Start flow the screen (V8b) and its picture (V8c) will use.
