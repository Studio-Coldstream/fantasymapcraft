# One symbol at many points in one command (D272)

`symbol.place` takes `more`, up to 1023 further points for the same symbol, each with its own turn, size or mirror if wanted: an
agent places a range of mountains or a village in one call and one undo step. Crates: `tools`, and `engine` for an edit that answers with several ids.
