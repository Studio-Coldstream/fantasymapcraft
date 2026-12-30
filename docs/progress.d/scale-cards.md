# Crate cards and progress fragments instead of the AGENTS status sentence

- AGENTS.md's one-sentence status paragraph is replaced by a crate table; each fact moved to the Status section of the
  crate's agent card (`crates/<name>/README.md`, `apps/<name>/README.md`).
- Full cards for `brush`, `engine`, `gpu`, `journal`, `testkit` and the feel rig; stubs for the other crates and apps.
- `cargo xtask cards` (in `ci`) checks the cards' headings, length, dependency lines and the tests and paths they name.
- `docs/progress.d/` holds one fragment per change; `cargo xtask progress` lists them.
- Scaling review §3.2 and §3.3 (decision D59), actions 1 and 4 of §4.1.
