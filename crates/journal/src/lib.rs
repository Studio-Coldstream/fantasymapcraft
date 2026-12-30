//! FantasyMapCraft `journal` (layer 1): a generic crash-safe log (architecture §3.5).
//!
//! Transactions are written as **groups** of checksummed **records** ([`record`] has the frame) into
//! append-only **segments** in the map's recovery folder, an [`OwnedDir`](fantasymapcraft_base::io::OwnedDir).
//! It is generic over payload bytes and does not know the document schema, so it can be built and
//! kill-tested before the schema settles.
//!
//! - [`Writer`] is the single owner of all appends: [`Writer::submit`] assigns each group its
//!   contiguous [`Seq`]s; [`Writer::commit`] is the group commit, which writes every submitted
//!   group, syncs once, and only then acknowledges them. A failed write or sync acknowledges
//!   nothing, leaves the commit's groups in doubt and fences the writer. Its three steps,
//!   [`Writer::begin`], [`JournalWrite::run`] (the only one that waits for the disk) and
//!   [`Writer::finish`], can be taken apart ([`write`]). It is a state machine that
//!   a thread outside this crate drives (see [`writer`]). Each segment it starts begins with a
//!   session header that makes the [`TxId`] floor durable.
//! - **`HEAD`** ([`Head`]) names the current [`Checkpoint`] (an opaque payload at a watermark
//!   `Seq`), the segments holding every record after it and the `TxId` floor, with an epoch one
//!   above the last. The writer publishes it before any group in a new segment is acknowledged:
//!   at creation, at each start, at rollover and at rotation ([`Writer::checkpoint`]); after each
//!   publication it retires the checkpoints and segments `HEAD` no longer names, and leftovers.
//! - [`open`] reads a folder back: `HEAD`, its checkpoint and the groups after the watermark.
//! - [`recover`] reads segments back, a record at a time, into the ordered stream of whole groups,
//!   stopping at a torn or corrupt tail, an incomplete group or a gap, and never reading past one.
//!   Each group commit starts with a commit mark, so recovery names the groups of the last one
//!   ([`Recovery::unconfirmed`]): the only groups that can be durable and yet unacknowledged.
//! - [`TxIds`] hands out admission ids ([`TxId`]) that never rewind, across recoveries; a
//!   [`Position`] carries the floor from recovery to the next writer.
//! - The journal's **books** ([`ledger`]): the invocation ledger ([`Writer::invoke`], deduplicating
//!   by [`InvocationId`]) and the sealed inputs of long edits with their tombstones
//!   ([`Writer::seal`], [`Writer::withdraw`], [`Writer::fail`]), in records of reserved kinds and in
//!   every checkpoint, so rotation forgets neither (invariant C). [`Writer::status`] and
//!   [`Resolved::invocations`] report which invocations are committed, lost or unknown, after a
//!   restart or in a new process.
//! - The close barrier ([`close`]): a finite state machine for a clean close with an open stroke
//!   and transactions behind it.
//!
//! **Invariant B, as this crate keeps it.** `Seq`s are contiguous in the *published, recoverable
//! prefix*: what [`recover`] returns, read through the listed segments, has no gap, across
//! segments and sessions. The bytes of a segment past that prefix (a torn tail, or whole records of
//! a group recovery dropped) may carry `Seq`s that the next session assigns again; they are never
//! read again, because the next session seals that segment at the recovered end (its `last` in
//! `HEAD`) before anything after it is acknowledged.
//!
//! **Invariants A and D, as this crate keeps them.** A: a group is acknowledged only after its
//! records are synced, in a segment that a durable `HEAD` lists (a writer gets a segment only
//! through a publication that returned `Ok`). D: every `HEAD` names a checkpoint that was durable
//! before it was published and lists, contiguous from just after the watermark, the segments
//! that hold every durable record after it; files are retired only after a `HEAD` that no longer
//! names them is durable. So at every instant the durable `HEAD` (the old or the new one) is
//! complete.
//!
//! **The checksum is CRC-32C, not the design's blake3 digest**, with an accepted risk of about 2⁻³²
//! that a random corruption passes; see [`record`].
//!
//! **No adopted bytes that are not durable.** A writer never seals a segment past bytes it has not
//! itself made durable: [`Writer::restart`] (in the process whose sync failed) and
//! [`Writer::start`] (in a new process, which cannot tell whether an earlier sync failed) copy the
//! active segment through its last whole group into a new, synced file before `HEAD` lists it.
//!
//! Present: records, segments with session headers, the writer, group commit, `Seq` and `TxId`
//! assignment, recovery of segments, `HEAD` publication with epochs, checkpoints and watermarks,
//! rollover, fencing and restart with in-doubt groups resolved by presence ([`Resolved`]),
//! retirement, the invocation ledger, sealed inputs and their tombstones, the in-doubt outcome
//! reported to the caller, the close barrier, commit marks and the unconfirmed groups (roadmap
//! P0b). The kill tests that hold it to invariants A to D drive a toy document through it from
//! `testkit` (`testkit::kill`), on the in-memory file system and as a real process. The folder's
//! advisory lock is a `base::io` capability (`DirCap::try_lock`) that the engine takes; closing a
//! map (removing the folder) and the ledger kept for 24 hours after a clean close are the engine's
//! close procedure.
//!
//! It depends on no FantasyMapCraft crate but `base`, so it can move to craft-libs unchanged.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

mod checkpoint;
pub mod close;
mod codec;
mod crc;
mod error;
mod folder;
mod head;
pub mod ledger;
pub mod record;
mod recover;
mod segment;
mod seq;
pub mod write;
pub mod writer;

pub use checkpoint::{Checkpoint, MAX_CHECKPOINT};
pub use close::{BarrierError, CloseBarrier, Closing, Ended};
pub use error::JournalError;
pub use folder::{Opened, open};
pub use head::{Head, MAX_SEGMENTS};
pub use ledger::{Books, Inputs, Invocation, InvocationId, InvocationKey, InvocationStatus, Ledger, LedgerEntry, Outcome, SealedInput, Settlement};
pub use record::{Kind, MAX_GROUP_BYTES, MAX_GROUP_RECORDS, MAX_PAYLOAD, Torn};
pub use recover::{Record, RecoveredGroup, Recovery, Stop, recover};
pub use segment::{SegmentRef, segment_name};
pub use seq::{Position, Seq, TxId, TxIds};
pub use write::{JournalWrite, WriteDone};
pub use writer::{Group, GroupSpan, Invoked, Resolved, SEGMENT_LIMIT, Writer};
