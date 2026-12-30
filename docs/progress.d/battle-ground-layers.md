# Water and rock on Battle maps have layers of their own

- `battle.water` lies above the ground and beneath the rock, and like Terrain and Trees it comes with the edit that first needs it and goes with
  its undo (D338). New water and deep water outdoors go there, rock into `battle.terrain`; grass, earth, bog, stone, pits and caves stay in Ground,
  and a pool inside a room on its floor. So rock stands over water, a stream leaves the grass under it whole, and boards on Floors cross it.
- A map that has its water in Ground keeps it there and looks as before; painted on, it is still one water, and its deep
  part lies there with it: deep water is always in the layer of the water that holds it, so erasing a layer takes both.
- An area of ground drawn by its outline outdoors does what painting the same shape does: the water and rock that would hide it give way. With
  its layer named it stays where it is put, and the result says what covers it.
- `surface.paint` with `erase` takes a `core`, and a `layer`: only what lies in that core layer or user layer goes, and what is beneath shows.

The window has no tab for Water yet. Crates: `doc`, `format`, `tools`, `derive` (a rock's shadow is not picked), `ui-egui`. No roadmap item moves.
