# The crash tests' disk is itself tested on three more points

- The in-memory file system under every crash test: a reboot releases a lock, and what is left of its holder does not release the next one's; a
  fault waits for the operation it was set for; the same seed gives the same disk; a write cut short and then synced is kept (#573, items 2, 4, 6,
  9 and 10).

Crates: testkit (tests and card). Roadmap: R8.
