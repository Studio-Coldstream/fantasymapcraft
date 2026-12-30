# A map can have a frame: one line, a double line, or dark and light boxes

- `doc`: `FrameStyle` names the three frames the app draws itself, stored as a map's frame always was.
- `derive`: draws them round the page in the look's ink and paper, the same on all four sides at any map size. A frame
  from a later version, or with no room inside the page, is reported.
- `tools` (R5.6, EX3 part 3 of 3): `finish.frame` puts the map's one frame on its Finish layer, or changes it.
- Still to come: both in the editor's Finish tab.
