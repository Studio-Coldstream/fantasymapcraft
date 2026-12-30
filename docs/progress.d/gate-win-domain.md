# The Windows test box runs tests as a person's login would

Over SSH, Windows gives a session its workgroup as the account's domain, so a test that gives a file to its user alone could not find that user. The box's supervisor now sets the account's real domain.

Crates: none (`xtask`).
