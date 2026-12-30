# Close drain retains a failure whose tombstone cannot be recorded

Added engine durability coverage for issue #111 (P1b D1, R3.9): a sealed
stroke first fails evaluation while close drains, and the existing MemFs
fault injection refuses its tombstone write or sync. Close names the
unrecorded stroke and retains its failure across another close; resolving
the writer records the decision, permits close, and recovery never offers
the failed stroke again. No engine behaviour or stated card rule changes;
no roadmap status flips.
