# The program can update itself

- **Help, Update Software** (D352): looks for a newer version, shows what is new and, where the copy can replace itself, fetches, checks and installs it and starts it with the map that was open, after the usual
  questions about unsaved work; what else there is to recover is asked over it. Later, or never again for that version; how far it is; what went wrong in plain words with the page to open. By itself it looks once a day at most, says so in a note that
  stays until it was seen, and a line in Help turns it off (`updates.at_start`).
- **Only what is signed is installed** (D353): the release's list of checksums by an Ed25519 key the program knows, and the file by that list. There is no key yet, so nothing is installed so far. `packaging/sign.sh`
  makes a key and signs a release, with OpenSSL.
- `.deb` and `.tar.gz` replace themselves, by craft-libs' `craft-update`; copies on Windows, from another package manager or built by hand show the page. The `.deb` asks for `ca-certificates`.
- The command line, the automation server, tests and builds by hand ask nobody anything.

Crates: `fantasymapcraft`, `ui-egui`, `engine` (two settings), `xtask` (only the desktop app may depend on `craft-update`). No roadmap item moves.
