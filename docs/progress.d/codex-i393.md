# Reserve bundle working buffers in the session ledger

Engine saves reserve two uncompressed buffers (document JSON and ZIP); attach and checkpoint
rotation reserve three (also the checkpoint envelope). Per copy the estimate is the last encoded
size known for the map plus 100% growth and 64 KiB overhead, capped at the existing archive limit;
without a known encoding it falls back to that limit. This is a working estimate, not a hard
allocation bound after arbitrary map growth. Opened bundles, successful saves and encoded
checkpoints update the estimate. Snapshots carry their reservation to the writer thread and
refuse overlapping writes.

Save, close and attach admit and count buffers even when the memory walk is incomplete. A memory
refusal requires a complete measurement showing that the reservation does not fit after the
ledger evicts derived looks then history. Rotation may refuse an incomplete measurement; it
stays due and retries, announcing a refusal only once until success or a changed reason.
Refused attach touches no recovery files or lock. Refused saves leave the file unchanged.
Recovery takes no after-the-fact reservation: format and journal limits bound its input before
the session exists. from_bundle borrows caller-owned bytes and retains no encoded buffer.
No format bytes or limits change. Advances R5.1 save/load and its memory-ledger/durability work;
no roadmap checkbox changes.
