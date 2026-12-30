# `cargo xtask cards` checks pipelines/ cards and refuses generated paths (#144, #136)

- The packtool card (`pipelines/packtool/README.md`) is now checked like the crate and app cards (#144): headings,
  length, dependency line, named tests and paths. Trimmed from 160 to 147 lines by merging lines; no fact dropped.
- A backticked path that git ignores (`git check-ignore`, which never reports a tracked file), such as one under
  `target/`, is refused even when it exists locally, since the gate's clean worktree lacks it (#136).
- Crates: `xtask`, `packtool`'s card. AGENTS.md's crate cards and checks sections.
