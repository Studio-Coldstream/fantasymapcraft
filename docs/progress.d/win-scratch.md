# The agent's file test uses a full Windows path on Windows

The command line's tests are built for Windows on Linux, which names their folder without a drive letter. Windows does not
count that as a full path, so the test that an agent may read a picture by its full path was refused there. The folder is
now made absolute where the test runs.

Crates: `fantasymapcraft-cli` (tests only).
