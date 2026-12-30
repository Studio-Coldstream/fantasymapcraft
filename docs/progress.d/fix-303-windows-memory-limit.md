# The engine's `memory` test binary gets 30 min on the Windows box (#303)

- `cargo xtask remote win` (and so `gate --remote`): the Windows supervisor gives each binary its own limit,
  passed on its line of `run.ps1`. The engine's `memory` binary now has 30 min; every other binary keeps the
  general 20 min, which catches a hung test, and the tests' whole run keeps its 45 min. The binary took 470–577 s
  in its seven logged passes (gate trains 9–13) and passed 20 min twice (trains 5 and 8); 30 min is three times its
  slowest pass, and a compile-time check keeps it within the whole run with room for the other binaries' 530–870 s.
  The listing, the durability run, the determinism replay and the macOS box are unchanged.
- Crates: `xtask` (`xtask/src/remote.rs`).
