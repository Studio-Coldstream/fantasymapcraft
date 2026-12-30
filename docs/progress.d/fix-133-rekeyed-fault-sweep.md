# engine, tests only: a fault sweep through a restore's REKEYED write and sync (#133)

- `engine`: a durability test faults each disk operation of a restore that takes new ids (the `REKEYED` group's write
  and its sync) with a full disk, a short write, a failed sync, a torn write and a power cut, each power cut rebooted
  losing what was not synced and under four seeded outcomes. A refused restore left nothing pending and changed nothing,
  and the stroke stays offered; after `resolve`, or after the crash, a retry restores it, alone pending. A restore that returned had its
  new ids and alias synced: after a crash it and a stroke sealed onto what it made restore together, with the same ids,
  and so do they after rotations and another crash; once committed, a recovery offers neither. The comment of the
  regression for a stroke painting on a restored stroke now says the redirect is synced at the restore, not with its
  commit. No `src` change.
- Crates: `engine` (tests). No roadmap item moves.
