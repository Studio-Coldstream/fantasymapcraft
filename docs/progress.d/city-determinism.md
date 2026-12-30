# The determinism replay makes a town, and compares its ids and footprints (#870)

- `testkit`: a second session of commands, the reference town (`crates/testkit/testdata/reference/town.json`): a canal with a bridge, three streets, a row of houses, a quarter with its back buildings and trees, a wall with gates, landmarks, and street edits. `cargo xtask determinism` runs it beside the reference World map. Its outputs begin with every object's id and footprint, so `cargo xtask determinism compare` names the first object that differs between two targets (HP-09 §5 test 6).
- Roadmap: no item moves; the Windows and macOS boxes run it with the gate's `--on win` and `--on mac`.
