# Battle maps can have two more layers, Terrain and Trees, which come when they are first needed

D338, the first piece of the outdoors. `doc`, `format`: `battle.terrain` lies above the ground and beneath the floors, `battle.trees` above the props and beneath
the notes. No map is made with them; each comes with the edit that first needs it and goes with its undo, so every other map keeps its bytes, hash
and ids, and one that is not there is empty (docs/map-format.md 4.5). `engine`, `tools`: placing, filling, spraying, pasting, hiding, locking and adding a layer
bring it. For agents and commands so far: the window has no tab for them yet, but its All layers sheet lists them where a map has them.
