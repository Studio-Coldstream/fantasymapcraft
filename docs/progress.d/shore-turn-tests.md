# Two canvas tests of the rough shore check what they say (#737, #738)

- `ui-egui`: the test that a stroke's tiles wait for its rough edge now lets a tile be drawn if one is asked for; it passed with the wait taken out. The test that the shore turns rough once compares whole pictures pixel by pixel, not a count of pixels near one colour, which varied from run to run.
