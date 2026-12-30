# Retry a failed Wine test listing once

`xtask` retries a Wine `--list` that exits with a failure once (#157) with a fresh output file. The Wine skips report names retried binaries and the first failure; a second failure reports both attempts. Test runs are not retried. No roadmap status changes.
