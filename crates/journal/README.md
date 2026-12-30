# fantasymapcraft-journal

Agent card. `cargo xtask cards` checks its headings, its dependency line and that the tests and paths it names exist, not that what it says is true; a PR that changes an invariant or contract updates this card.

## Purpose

A generic crash-safe log (architecture §3.5): transactions written as groups of checksummed records into append-only
segments of a map's recovery folder, with group commit, `HEAD` publication with epochs, checkpoints, rollover, fencing,
retirement, recovery, and the journal's books (invocation ledger, sealed inputs). It is generic over payload bytes and
knows no document schema: patches and checkpoint content are `format`'s; driving the writer (today inline in the
engine, one transaction per group commit; its disk wait leaves the frame in #328 3c-2), the folder lock and the close procedure are
`engine`'s. It incubates here as a craft-libs candidate (AGENTS.md "Departures from SHOULDs") and depends on no
FantasyMapCraft crate but `base`, so it can move to craft-libs unchanged.

## Layer and dependencies

Layer L1. Depends on: base. Used by: engine, format, testkit.

## Public API

- `Writer` — the single owner of all appends, a plain state machine (not `Clone`, every append takes `&mut`).
- `Writer::create` / `Writer::start` — a new map (first checkpoint, first segment, `HEAD` epoch 1) / continue an `Opened` folder.
- `Writer::submit` — assign a `Group` its contiguous `Seq`s and return its `GroupSpan`; writes nothing.
- `Writer::commit` — the group commit: write every submitted group, sync once, then acknowledge them.
- `Writer::begin` / `JournalWrite::run` / `Writer::finish` — `commit` in three steps; only `run`, which has the open file and may be on another thread, waits for the disk. `Writer::lost` — put a write that will never come back in doubt.
- `Writer::invoke` / `Writer::status` — submit under an `Invocation` with ledger dedup (`Invoked::Known`) / an id's status.
- `Writer::seal` / `Writer::withdraw` / `Writer::fail` — a long edit's sealed input and its tombstones.
- `Writer::rollover` / `Writer::checkpoint` — a new segment / rotation to a checkpoint at a group-end watermark (normally `durable()`), then retirement.
- `Writer::restart` — lift the fence (`Writer::fenced`): seal at the last whole group, resolve the doubt (`Resolved`), new epoch.
- `Group`, `GroupSpan` — a transaction's records as submitted; where they landed (`Seq`s, `TxId`).
- `open` / `Opened` — read a folder back: `HEAD`, its `Checkpoint`, the books and the `Recovery` after the watermark.
- `recover` / `Recovery` / `RecoveredGroup` / `Stop` — whole groups from segments; why recovery stopped;
  `Recovery::unconfirmed`, the last commit's groups, the only ones durable yet possibly unacknowledged.
- `Head`, `Checkpoint`, `SegmentRef`, `segment_name` — the folder's files.
- `Seq`, `TxId`, `TxIds`, `Position` — the contiguous sequence, admission ids that never rewind, the floor carried over.
- `Kind` — record kinds; below `Kind::FIRST_APP` (0x10) reserved for the journal.
- `ledger::Books` / `Ledger` / `Inputs` — the books: `InvocationId`, `Invocation`, `InvocationStatus`, `Outcome`, `SealedInput`.
- `CloseBarrier`, `Closing`, `Ended` — the close barrier state machine.
- `JournalError` — `InDoubt`, `Fenced`, `Superseded`, `Damaged`, `Unrecoverable`, `OtherVersion`, `SealedFor`, …
- Limits: `MAX_PAYLOAD` (16 MiB), `MAX_GROUP_RECORDS`, `MAX_GROUP_BYTES`, `MAX_CHECKPOINT` (1 GiB), `MAX_SEGMENTS`, `SEGMENT_LIMIT`.

## Invariants

1. Submitting writes and acknowledges nothing; a commit writes every submitted group and syncs once before it
   acknowledges any. `journal/it::group_commit::nothing_is_written_or_acknowledged_before_the_commit`,
   `journal/it::group_commit::a_group_commit_syncs_once_however_many_groups_it_holds`
2. A failed write or sync acknowledges nothing, leaves the commit's groups in doubt and fences the writer: it takes and
   commits nothing until `Writer::restart`. `journal/it::group_commit::a_failed_sync_acknowledges_nothing_and_fences_the_writer`,
   `journal/it::faults::a_fault_in_a_group_commit_leaves_recovery_at_the_last_whole_durable_record`
   One write at a time, taken apart or not: while it is out the writer takes and changes nothing (`JournalError::Writing`), its groups are known but acknowledged to nobody until `finish`, which alone rolls over; only that write is finished; it is lost only once nobody has it, and then in doubt; a panic inside `commit` loses it too, and goes on to the caller. `journal/it::writing::a_commit_that_panics_leaves_its_groups_in_doubt`, `journal/it::writing::nothing_is_submitted_while_a_write_is_out`, `journal/it::writing::a_group_being_written_is_known_and_not_acknowledged`, `journal/it::writing::a_full_segment_rolls_over_when_its_write_is_finished`, `journal/it::writing::only_the_write_that_is_out_is_finished`, `journal/it::writing::a_write_is_not_lost_while_somebody_has_it`, `journal/it::writing::a_write_lost_before_or_after_its_sync_is_decided_by_what_the_file_holds`, `journal/lib::write::tests::the_file_goes_before_the_marker`
3. Invariant A: a group is acknowledged only once synced in a segment a durable `HEAD` lists; `HEAD` is published before
   anything in a new segment is (create, start, rollover, rotation) — only while the caller holds the folder lock for the writer's lifetime. `journal/it::invariants::invariant_a_ack_after_registration`,
   `journal/it::publication::a_group_is_never_acknowledged_in_a_segment_no_durable_head_lists`
4. Recovery returns whole groups in order and stops at a torn or corrupt tail, an incomplete group or a gap, never reading
   past one. `journal/it::round_trip::recovery_stops_at_damage_and_never_reads_past_it`,
   `journal/it::faults::a_group_cut_between_its_records_is_dropped_whole`,
   `journal/lib::recover::tests::recovery_reads_nothing_past_an_invalid_header_or_a_sealed_boundary`,
   `journal/lib::recover::tests::a_gap_a_missing_segment_and_a_short_sealed_segment_stop_recovery`
5. Damage is never taken for a record, `HEAD` or checkpoint: every flipped bit and cut is refused, and a damaged folder
   reads whole or is refused as `Damaged`, without panic or hang. `journal/lib::record::tests::every_flipped_bit_and_every_cut_is_refused`,
   `journal/lib::head::tests::every_flipped_bit_and_every_cut_is_refused`,
   `journal/it::hostile::recovery_of_a_damaged_segment_returns_a_prefix_of_its_groups`,
   `journal/it::hostile::opening_a_folder_with_a_damaged_head_or_checkpoint_reads_it_whole_or_refuses_it`
6. Invariant B: `Seq`s are gap-free in the published recoverable prefix, across segments and sessions. A start copies the
   active segment through its last whole group into a new synced file when recovery ended past its first `Seq` (a header-only segment is sealed as it is); a restart copies only when the recovered end is past the already-durable (acknowledged) end, otherwise sealing the segment as it is. Neither builds on bytes it did not make durable. `journal/it::invariants::invariant_b_contiguous_seq`,
   `journal/it::publication::a_new_session_makes_what_it_recovered_durable_before_sealing_it`,
   `journal/it::books::a_new_process_never_builds_on_bytes_a_failed_sync_left_unsaved`
7. `TxId`s never rewind across recoveries for ids seen in whole records, even past a dropped group: a whole record of a dropped group counts, a torn record's id does not, and the session header keeps the floor durable. The caller seeds its counter from the recovered floor (`Recovery::tx_floor`); a pending reply is keyed on the invocation id, not the `TxId`, since an admitted id that was never journalled may be handed out again.
   `journal/it::faults::a_dropped_groups_txid_is_never_admitted_again_across_restarts`,
   `journal/it::round_trip::appended_groups_come_back_whole_and_in_order_across_sessions`
8. `HEAD` epochs fence a stale writer: each publication first checks the epoch it last published; another one means
   `Superseded`, fenced for good. A start from a stale or foreign read copies nothing. Both hold only while the caller holds the folder lock for the writer's lifetime: the epoch check narrows the race between two processes but does not close it.
   `journal/it::publication::two_writers_on_one_folder_are_told_apart_by_the_epoch`,
   `journal/it::startup::a_start_from_a_stale_or_foreign_read_copies_nothing`
9. Invariant D: every `HEAD` names a checkpoint durable before it and lists contiguous segments holding every durable record
   after the watermark, under a fault at every step of create, start, rollover and checkpoint. The watermark is normally a group end (`durable()`): the writer checks only that it lies between the current watermark and `durable()`. One inside a group makes that whole group the checkpoint's, so recovery never replays part of it (`journal/it::rotation::a_checkpoint_inside_a_group_never_replays_half_of_it`). The payload must then hold the whole group, which the journal cannot check (#690).
   `journal/it::invariants::invariant_d_recoverable_without_user_file`,
   `journal/it::rotation::a_checkpoint_behind_the_acknowledged_groups_keeps_the_whole_suffix`, `journal/it::rotation::a_checkpoint_inside_a_group_never_replays_half_of_it`,
   `journal/it::startup::every_fault_at_every_step_of_creating_a_map_leaves_a_recoverable_folder`,
   `journal/it::startup::every_fault_at_every_step_of_starting_a_session_leaves_a_recoverable_folder`
10. Retirement runs only after a durable `HEAD` no longer names a file, and removes exactly the journal's unnamed files and
    leftovers; foreign files stay. `journal/it::rotation::retirement_removes_what_head_no_longer_names_and_nothing_else`
11. In doubt: a restart resolves the groups in doubt by their presence and reports them (`Resolved::invocations`, or
    `Writer::status` in a new process); each resolution survives a crash, also one during it.
    `journal/it::books::in_doubt_outcome`,
    `journal/it::publication::in_doubt_outcome_survives_a_fault_at_every_step_of_the_resolution`,
    `journal/lib::recover::tests::the_unconfirmed_groups_are_those_of_the_last_commit`
12. Invariant C, ledger dedup: a known invocation id is never submitted again (its status and original result come back);
    other parameters are refused; every checkpoint carries the books, so rotation forgets nothing; only the count
    (100,000) expires entries, and a result over 512 bytes is elided, still committed. `journal/it::books::invariant_c_exactly_once`,
    `journal/it::books::a_known_invocation_with_other_parameters_is_refused`,
    `journal/it::dedup::results_at_and_over_the_retained_bound_are_never_applied_again`,
    `journal/lib::ledger::tests::only_the_count_expires_entries`
13. Sealed inputs: a retry of a sealed invocation attaches to its transaction, which commits only as that invocation;
    withdrawn or failed inputs are never offered again, unfinished ones always are.
    `journal/it::dedup::a_retry_of_a_sealed_invocation_attaches_to_its_transaction`,
    `journal/it::dedup::a_sealed_transaction_commits_only_as_its_invocation`
14. A folder corrupt anywhere but a torn tail of the active segment, or of another version, is refused and left as it is;
    no writer starts on it and no map is created over one. `journal/it::publication::no_writer_starts_after_corruption`,
    `journal/it::publication::a_map_is_never_created_over`, `journal/lib::folder::tests::a_head_of_another_version_is_refused_and_kept`,
    `journal/lib::folder::tests::a_segment_of_another_version_is_refused_and_kept`
15. The close barrier reaches `Done` within one step per transaction plus the pen-up, losing nothing the user did not
    abandon. `journal/it::close::close_barrier_terminates`

## Contracts

- **engine** (`engine/it::durability::kill_test` and the rest of that module): a transaction's `CommandId` is the `Seq` of
  its group's first record (the ledger entry, under `Writer::invoke`); engine kinds are `Kind::FIRST_APP` and up; engine
  drives `Writer` inline through `Writer::commit`, one transaction per group commit (no host takes the steps apart yet),
  restarts after any failure, takes the folder's advisory lock (`engine/it::durability::lock_refuses_a_second_writer`)
  and owns the close procedure: removing the folder and the ledger kept 24 hours after a clean close (`engine/it::durability::a_retry_after_close_and_reopen_returns_the_original_outcome_until_expiry`).
- **Versions**: records `FMJ2` (with commit marks), `HEAD` `FMH2` (the folder's version), checkpoint `FMC2`, books section
  version 1. A new layout gets a new magic (last byte). `JournalError::OtherVersion` is for a `HEAD` or a listed segment of
  another version only, and that folder is kept, nothing replayed; a checkpoint or books mismatch is `Damaged`. Checksum CRC-32C, not the design's blake3 (`journal/lib::crc::tests::matches_the_standard_check_value`).
- **format**: the checkpoint payload is opaque (a format 0 bundle), at most `MAX_CHECKPOINT`; a whole patch is at most `MAX_PAYLOAD`, and a larger one is written in parts of at most that size (`format/it::patch::a_patch_past_one_record_is_written_as_parts_that_assemble_to_it`). That a checkpoint and the patches after it recover the same map and ledger is `format/it::checkpoint::a_checkpoint_and_the_patches_after_it_recover_the_same_map_and_ledger`.
- **platform** provides the native `base::io` folder (durable write, file and folder sync, rename) and the advisory lock
  (`DirCap::try_lock`, `File::try_lock`); no threads yet (`base::Parallel` is to come). This crate has none, so it builds for the browser.
- **testkit** (dev only): the in-memory file system with fault injection, and the kill-test harness on a toy document
  (`testkit::kill`, `crates/testkit/src/kill/mod.rs`).

## Status

Roadmap P0b (R3.6), delivered:
- Records (checksummed frames) and segments with session headers.
- The single writer with group commit, also in three steps (#328 3c-2a); `Seq` and `TxId` assignment; commit marks and the unconfirmed groups.
- `HEAD` with epochs; checkpoints and watermarks; rollover.
- Fencing and restart, with in-doubt groups resolved by presence and the in-doubt outcome reported to the caller.
- Retirement; recovery of segments; the invocation ledger; sealed inputs and their tombstones; the close barrier.
- Its kill-test harness on a toy document lives in testkit (`testkit::kill`), run here on the in-memory file system and as
  a real process. Not here: the folder lock and the 24-hour kept ledger after a clean close (engine's, see Contracts).

## Read first, by task

- To change group commit, fencing, rollover, rotation or restart: read `src/writer.rs`, `src/write.rs`, then `src/folder.rs`; spec: architecture §3.5 "The protocol", §7.3.
- To change the record frame, `HEAD` or checkpoint layout (a version bump): `src/record.rs`, `src/head.rs`,
  `src/checkpoint.rs`; spec: architecture §3.5 "Other journals".
- To change recovery: `src/recover.rs`, then `src/segment.rs`.
- To change the books (ledger, sealed inputs): `src/ledger.rs`; spec: architecture §3.2, §3.5 invariant C, §3.6.
- To change the close barrier: `src/close.rs`, `tests/it/close.rs`; spec: architecture §3.6.
- To add a test: `tests/it/main.rs` (the `Session` helper, faults, reboots); acceptance tests: architecture §10.1 P0b.

## Checks

- `cargo test -p fantasymapcraft-journal`, `cargo clippy -p fantasymapcraft-journal --all-targets -- -D warnings`, `cargo xtask fmt`.
- `cargo xtask wasm` (L1); `cargo xtask layers` if a dependency changes (only `base` is allowed).
- `cargo xtask gate --durability` for any change here: it runs the durability tests (a `durability` or `kill` module, or
  names starting kill_test, invariant_, in_doubt_outcome, close_barrier; see `xtask/src/gate.rs`) at the nightly seeds.
  Locally: `FMC_KILL_SEEDS`, `FMC_KILL_PROCESS_SEEDS`, `FMC_KILL_SEED`, `FMC_KILL_TIMEOUT_SECS` (`tests/it/kill.rs`).
- A contract change also runs `cargo test -p fantasymapcraft-engine` and `cargo test -p fantasymapcraft-format`.
