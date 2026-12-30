# Crates that build C are checked and built for Windows and macOS from Linux

- The gate's clippy for Windows and macOS, `cargo xtask windows` and the Windows tests give cargo a C compiler for the other system: zig's, which links
  the Windows builds already. Nothing builds C for them yet; `ring`, which https needs, will.
- `cargo xtask clippy-others [-p <crate>…]` runs those two clippy steps by hand.

Crates: `xtask`. No roadmap item moves.
