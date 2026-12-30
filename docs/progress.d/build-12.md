# The map file is final, and the version is 0.2.0-rc.1

`bundle::DRAFT` is false (D388): release builds save and open maps, and every later version has to open them as they are. The maps kept for that are in
`crates/testkit/testdata/golden/v1`, written once by `cargo xtask freeze --write`; `cargo xtask freeze --check` holds them to what they were. The words about a draft
are gone from docs/map-format.md, whose §6 went with them, and from the manual. A map or a recovery file saved by a trial from before is refused by a release build, in words
that say so; a development build reads it, and `update --folder` brings a folder of them up. Moves R8 (F1) in the roadmap.

The Pan button has a hand beside its word, as Select has an arrow (D390), our own drawing.

On a busy computer, how to go on without a refused name stays said, and Escape also stops an index that waits to begin (found by the gate on the Windows box).
