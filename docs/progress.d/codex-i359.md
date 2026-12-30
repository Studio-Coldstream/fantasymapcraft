# Large maps save and recover: format 0's limits are 128 MiB

`format` raises its default per-entry, total and file limits to 128 MiB (from 32/64/64 MiB), twice the 34 MiB
`document.json` of the largest scheduled map (250k coast vertices, 20k symbols) rounded up to a power of two. Hostile-input checks are unchanged and
the new boundary is in the sweep. `engine` gains a durability test: a map over the old limit attaches, saves and recovers.
Fixes #359 (R5, saving and recovery); no roadmap checkbox changes.
