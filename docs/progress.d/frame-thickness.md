# The frame's thickness is a setting

- `finish.frame` takes `thickness`: 1 as the style is made, 0.25 to 8, its lines, spaces and boxes alike, growing inwards from the outer edge (#788, from the owner's test UT6). The sheet "Scale bar and frame" has a field for it, and the command's result says it.
- `doc`: `Frame::thickness` is stored only when it is not 1, under a decoration tag of its own in the semantic hash, so maps made before keep their files' meaning and their hashes. `derive` draws it.
