# The Windows box runs its durability tests beside its ordinary tests, its durability binaries at once

- `cargo xtask remote win --durability` (and so `gate --remote` with durability): after the one upload, the tests
  and the durability tests (with their listing) start together, each through an SSH call of its own, so each is a
  logon session of its own with its own `subst` drive, under its own PowerShell supervisor, deadlines and log
  (`remote-win.log`, `remote-win-list.log`, `remote-win-durability.log`). The run ends when both have ended; a
  failure or timeout in either fails it while the other still reports, a cancel kills both, and the run's folder
  is removed after both. The durability supervisor starts its binaries (journal, engine, tools) at once and passes
  each on as it ends. Each binary's output files are named by its supervisor and number, so two supervisors on
  one upload never share them. The report's Windows section adds an "At once" line with each run's wall time and
  the time until both had ended; counts, failures and the rest of the format are unchanged. macOS is unchanged.
- The Windows supervisor starts each binary with .NET's `Process.Start` through `cmd /c` (output to its files), which
  holds the process handle from the start: `Start-Process -PassThru` lost the exit code of a binary that ended
  before its handle was taken (a listing, on a busy box), which failed the run with no message. A nonzero exit
  code is now said. Measured on the box: 1334 s before, 875 s after.
- Crates: `xtask` (`xtask/src/remote.rs`). AGENTS.md's gate section.

A binary whose selected durability tests would pass cmd.exe's command-line limit is run in chunks, each under 7,500 characters; the supervisor starts cmd with `/v:off`, so a `!` in a path stays literal.
