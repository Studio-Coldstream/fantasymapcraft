# The gate runs the release-only tests in a release build (#242)

`cargo xtask gate` has a `release tests` step: the tests whose path only a release build reaches, named in `RELEASE_TESTS` (`xtask/src/gate.rs`, sorted, starting with `tools/it::object::an_unattached_session_deletes_in_a_release_build_too` from #203/#238), are built with `cargo test --release` (LTO off, 16 codegen units) and run by name on Linux. Each entry must name exactly one test its binary lists. AGENTS.md's gate section describes it.

Crates: `xtask`. No roadmap checkbox changes.
