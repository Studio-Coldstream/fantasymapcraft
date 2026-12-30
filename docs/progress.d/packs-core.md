# Packs made by others, through the whole chain

- `doc`, `format`: a map's list of packs has a place for the name a pack gave itself (`PackRef::name`), for packs made by others alone. It is for people, no part of
  the map's content, and left out of the summary; `uses` lists it while version 1 is a draft. docs/map-format.md: a pack's format is no feature of the map
  that names it (§5.1, §5.2), and `preset` says only where a sheet was taken from (§4.8).
- `tools`, `engine`: the commands that name a pack write its name with it. `derive`: the word on a pack that is not here has the name before the id.
- docs/pack-format.md: the pack file's specification, as the code reads it. `pack`: format 3, for packs made by others: told by its first fields, its ids, names, slots and
  palettes held to what the specification says, and what is not drawn refused by name; ours stay in formats 1 and 2. A record of earlier versions of its own
  (`history.toml`).
- `format`: `fmpack`, a pack as one file, written and read; what slow packs cost is measured by `testkit`'s example `pack_cost`, and the limits in the specification rest on it.
- `tools`: the packs a person added are kept as their files (`shelf`), shown in the lists or not, each allowed to stand in for its other versions or not; a map takes a
  kind or a drawing from a pack named for it (`take`). `engine`: what a session does not offer. `platform`: the folder.
- The command line: `pack add, list, show, remove, on, off`; `mcp --packs mine`. The MCP server: `pack-load`, for a session.
- `testkit`: the test pack `community.test-pack` 1 and 2, made by code, and the whole way of it as tests and as a script (`crates/testkit/pack-chain.sh`).
- What a person reads calls a pack a package, in refusals, notices and the guide; commands, and texts for makers and programs, say pack.
