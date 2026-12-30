# Engine: move-only split of the session, scheduler, durability and stroke files (P1b-0b)

`crates/engine`: `session.rs`, `session/schedule.rs`, `session/durable.rs` and `stroke.rs` split into modules by
concern (commit, staging, strokes, undo, budget and jobs; work, pick, derived and eviction; recovery and save; pen and
staging), each at most 800 lines. No behaviour or public API change. Roadmap R3.9 (P1b-0b); D61 O3 size limits.
