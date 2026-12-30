# Packaging regressions run in CI and the local gate

`xtask` now provides `cargo xtask packaging`, running the shell and macOS Python suites in `ci`
and therefore the local gate, including full `gate --auto` selections. Neither suite runs under
Wine or on remote boxes. Both parts run even after a failure, reporting their names and last output lines.

`packaging/tests.sh` supplies its own temporary synthetic font directory and fails by name on
missing required tools, including dpkg instead of skipping version ordering. Python bytecode is
disabled by the check. No earlier package, font checkout or network is needed.

This supersedes `pkg-fix.md`'s statement that “nothing runs by itself”: both suites now run through
the registered CI check. A regression test exercises that dispatch with failing fixtures and checks
both diagnostics and full-gate selection. AGENTS.md, packaging/README.md and docs/releasing.md
describe the check. No application crate or roadmap item moves.

Validation: `cargo xtask fmt`, all 195 `xtask` tests, `cargo xtask lists` and both packaging
suites passed offline. The suites took 3.43 s and 4.73 s initially (8.16 s total), then
3.15 s together on a repeat; below a minute, so they remain sequential. Missing bash,
python3 and dpkg each failed with the tool named. A clean local sparse snapshot ran the
updated shell harness through stdin and the Python suite without previous packages,
a target directory or fonts; it remained clean. The full gate and clippy were not run here.
