# The cards check says when it could not look somewhere

- `xtask`: `cargo xtask cards` fails when a folder of cards, or an entry in one, can't be read, instead of passing over a companion it never saw; only an absent `crates/`, `apps/` or `pipelines/` is passed over (review of #899).
- No roadmap item moves.
