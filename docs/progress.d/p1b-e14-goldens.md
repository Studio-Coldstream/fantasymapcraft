# P1b E14 goldens for deep edits and settles

The `region` integration corpus records BLAKE3 hashes after early, middle and late deletes,
restyles and reshapes of a 30-stroke coast, settles keeping different suffixes, and a legacy
sliver prefix refused in favour of a smaller one. Coordinates, ownership, entries and settled
base runs are pinned; deliberate updates require an algorithm-version reason.

`testkit` adds deep-edit commands and painted.settle followed by undo and redo to the CPU
determinism replay, hashing each rest across batch splits and worker counts in the existing
per-target JSON. This advances P1b exit requirement E14; no roadmap checkbox is changed and
cross-target gate evidence is still required.
