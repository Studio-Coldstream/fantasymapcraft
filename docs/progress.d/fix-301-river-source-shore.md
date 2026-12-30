# A river that leaves a lake breaks the lake's line at its source (#301)

- `derive` (`src/build/mouths.rs`): a river whose source end is at water (a lake it `Joins`, or the sea) now cuts
  that water's coast line where it crosses it, as its mouth does: its centreline walked down from the source,
  looking only for the coasts of the water the source names (that lake alone, or any land's for the sea), capped
  along the river and as wide as it is at the crossing (interpolated; a source exactly on the shore is masked by
  its outline alone). A source that falls short of its water cuts nothing and is reported as a source, with the new
  notice `SourcesUnbroken`, never as a mouth. Mouths are cut as before. Every theme draws the shore through
  derive, so none draws a shore line across a river leaving a lake.
- Crates: `derive`. Roadmap: none flipped (R5 LI3 follow-up).
