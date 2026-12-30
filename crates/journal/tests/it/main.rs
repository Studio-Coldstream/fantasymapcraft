//! `journal` integration tests, on the in-memory file system: records, segments, the writer and
//! group commit, `HEAD`, checkpoints, rollover, fencing and retirement, recovery, the books
//! (invocation ledger, sealed inputs) and the close barrier, under every fault at every step and
//! across seeded reboots.
//!
//! The tests of the §10.1 P0b table run on `testkit`'s toy document and harness
//! (`fantasymapcraft_testkit::kill`): `invariant_a_ack_after_registration`,
//! `invariant_b_contiguous_seq` and `invariant_d_recoverable_without_user_file` in [`invariants`],
//! `invariant_c_exactly_once` and `in_doubt_outcome` in [`books`], `close_barrier_terminates` in
//! [`close`], and `kill_test` with its real-process leg in [`kill`].

mod books;
mod close;
mod dedup;
mod faults;
mod group_commit;
mod hostile;
mod invariants;
mod kill;
mod publication;
mod rotation;
mod round_trip;
mod startup;
mod toy;
mod writing;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use fantasymapcraft_base::io::{Access, DirCap, Entry, IoRefusal, Name, OwnedDir, RefusalKind, Sink, Source, TempName};
use fantasymapcraft_journal::{
    Group, GroupSpan, JournalError, Kind, Opened, Position, Recovery, Resolved, SegmentRef, Seq, Stop, TxId, TxIds, Writer, open, recover,
};
use fantasymapcraft_testkit::kill::Rng;
use fantasymapcraft_testkit::memfs::{MemDir, MemFs};

/// A group as submitted: where the writer put it, and its records.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Sent {
    span: GroupSpan,
    records: Vec<(Kind, Vec<u8>)>,
}

/// A session's writer and everything submitted to it, with how many groups were acknowledged.
struct Session {
    writer: Writer,
    sent: Vec<Sent>,
    acked: usize,
    txs: TxIds,
}

impl Session {
    /// A new map, with an empty checkpoint at the origin.
    fn create(dir: &MemDir) -> Self {
        Self::with(Writer::create(owned(dir), &[], Position::ORIGIN).unwrap(), TxIds::default())
    }

    /// The next session of a folder: opened, recovered and started; with what was recovered.
    fn resume(dir: &MemDir) -> (Self, Opened) {
        let opened = open(&owned(dir)).unwrap().expect("a map is in the folder");
        let writer = Writer::start(owned(dir), &opened).unwrap();
        (Self::with(writer, TxIds::after(opened.recovery.tx_floor())), opened)
    }

    fn with(writer: Writer, txs: TxIds) -> Self {
        Self { writer, sent: Vec::new(), acked: 0, txs }
    }

    /// Submits a random group: one to three records of up to three sectors each, so records
    /// straddle the sectors a seeded crash tears at.
    fn submit(&mut self, rng: &mut Rng) -> GroupSpan {
        let tx = if rng.below(8) == 0 { None } else { Some(self.txs.admit().unwrap()) };
        let records: Vec<(Kind, Vec<u8>)> = (0..=rng.below(3))
            .map(|_| {
                let kind = Kind::app(Kind::FIRST_APP + rng.below(4) as u8).unwrap();
                (kind, (0..rng.below(1536)).map(|_| rng.next_u64() as u8).collect())
            })
            .collect();
        let group = records.iter().cloned().fold(Group::new(tx), |g, (kind, payload)| g.record(kind, payload));
        let span = self.writer.submit(group).unwrap();
        self.sent.push(Sent { span, records });
        span
    }

    /// Submits `n` random groups and commits them: on success they are all acknowledged, in order;
    /// on failure none is, and all are in doubt.
    fn commit(&mut self, rng: &mut Rng, n: u64) -> Result<(), JournalError> {
        if let Some(cause) = self.writer.fenced() {
            // A rollover after an earlier commit failed: the writer takes nothing.
            return Err(JournalError::Fenced { cause: Box::new(cause.clone()) });
        }
        let spans: Vec<GroupSpan> = (0..n).map(|_| self.submit(rng)).collect();
        match self.writer.commit() {
            Ok(acked) => {
                assert_eq!(acked, spans, "a commit acknowledges exactly the groups submitted to it, in order");
                self.acked = self.sent.len();
                Ok(())
            }
            Err(JournalError::InDoubt { groups, cause }) => {
                assert_eq!(groups, spans, "a failed commit leaves every group of it in doubt");
                assert!(self.writer.fenced().is_some(), "a failed commit fences the writer");
                Err(JournalError::InDoubt { groups, cause })
            }
            Err(e) => panic!("a commit fails only with its groups in doubt: {e:?}"),
        }
    }

    /// Restarts the fenced writer: the groups in doubt it resolves as committed join the
    /// acknowledged ones, and the lost ones are forgotten, since their `Seq`s go to later groups.
    fn restart(&mut self) -> Result<Resolved, JournalError> {
        let resolved = self.writer.restart()?;
        let in_doubt: Vec<GroupSpan> = self.sent[self.acked..].iter().map(|s| s.span).collect();
        assert_eq!([resolved.committed.clone(), resolved.lost.clone()].concat(), in_doubt, "every group in doubt is resolved, in order");
        self.sent.truncate(self.acked + resolved.committed.len());
        self.acked = self.sent.len();
        Ok(resolved)
    }

    /// Commits one to `max` random groups.
    fn commit_some(&mut self, rng: &mut Rng, max: u64) -> Result<(), JournalError> {
        let n = 1 + rng.below(max);
        self.commit(rng, n)
    }

    fn acked(&self) -> &[Sent] {
        &self.sent[..self.acked]
    }
}

fn owned(dir: &MemDir) -> OwnedDir {
    OwnedDir::new(Box::new(dir.clone()))
}

fn recover_from(dir: &MemDir, segments: &[SegmentRef], from: Position) -> Recovery {
    recover(&owned(dir), segments, from).unwrap()
}

/// The recovered groups, in the shape they were sent.
fn recovered(recovery: &Recovery) -> Vec<Sent> {
    recovery.groups.iter().map(|g| Sent { span: g.span(), records: g.records.iter().map(|r| (r.kind, r.payload.clone())).collect() }).collect()
}

/// The contract between what was sent and what recovery returns, for one or more sessions in
/// order: acknowledged ⊆ recovered ⊆ submitted, recovered is a prefix of the submitted groups,
/// record for record, and its `Seq`s are contiguous from the first.
fn assert_prefix(recovery: &Recovery, sent: &[Sent], acked: usize, case: &str) {
    let got = recovered(recovery);
    assert!(got.len() >= acked, "{case}: an acknowledged group is missing ({} recovered, {acked} acknowledged)", got.len());
    assert!(got.len() <= sent.len(), "{case}: more groups recovered than submitted");
    assert_eq!(got, sent[..got.len()], "{case}: recovered groups are the submitted ones, whole and in order");
    // The callers' records, the session headers and the commit marks together: every Seq from the
    // first, once.
    let mut seqs: Vec<u64> = recovery.groups.iter().flat_map(|g| g.records.iter().map(|r| r.seq.get())).collect();
    seqs.extend(recovery.sessions.iter().chain(&recovery.commits).map(|s| s.get()));
    seqs.sort_unstable();
    assert!(seqs.windows(2).all(|w| w[1] == w[0] + 1), "{case}: Seq is contiguous: {seqs:?}");
    assert!(seqs.first().is_none_or(|first| *first == 1), "{case}: the sequence starts at the first Seq: {seqs:?}");
    if let Some(last) = seqs.last() {
        assert_eq!(recovery.last().get(), *last, "{case}: recovery resumes after its last record");
    }
    let max_tx = recovery.groups.iter().filter_map(|g| g.tx).max();
    assert!(recovery.tx_floor() >= max_tx, "{case}: the TxId floor covers every recovered transaction");
}

/// The folder as a new process finds it: `None` when no map was ever published.
fn reopen(dir: &MemDir) -> Option<Opened> {
    open(&owned(dir)).unwrap()
}

/// The toy document of the checkpoint tests: the spans of the groups applied, in order.
fn toy(groups: &[Sent]) -> Vec<u8> {
    groups.iter().flat_map(|g| [g.span.tx.map_or(0, TxId::get), g.span.first.get(), g.span.last.get()]).flat_map(u64::to_le_bytes).collect()
}

fn untoy(payload: &[u8]) -> Vec<GroupSpan> {
    let words: Vec<u64> = payload.as_chunks::<8>().0.iter().map(|c| u64::from_le_bytes(*c)).collect();
    words.as_chunks::<3>().0.iter().map(|[tx, first, last]| GroupSpan { tx: TxId::new(*tx), first: Seq::new(*first), last: Seq::new(*last) }).collect()
}

/// The contract of a reopened folder (invariants A, B and D) for everything sent to it in order:
/// recovery read everything `HEAD` lists but a torn tail; the checkpoint's groups followed by the
/// replayed ones are a prefix of the submitted groups that holds every acknowledged one; the
/// replayed groups are whole; and the replayed `Seq`s run without a gap from just after the
/// watermark. Returns the recovered groups, the checkpoint's by span only.
fn assert_opened(opened: &Opened, sent: &[Sent], acked: usize, case: &str) -> Vec<Sent> {
    assert!(opened.is_intact(), "{case}: recovery read everything HEAD lists, but a torn tail: {:?}", opened.recovery.stop);
    assert!(matches!(opened.recovery.stop, Stop::End | Stop::Torn { .. }), "{case}");
    let watermark = opened.head.watermark;
    let checkpointed = untoy(&opened.checkpoint.payload);
    let replayed = recovered(&opened.recovery);
    let n = checkpointed.len() + replayed.len();
    assert!(n >= acked, "{case}: an acknowledged group is missing ({n} recovered, {acked} acknowledged)");
    assert!(n <= sent.len(), "{case}: more groups recovered than submitted");
    let spans: Vec<GroupSpan> = sent[..n].iter().map(|s| s.span).collect();
    assert_eq!(checkpointed, spans[..checkpointed.len()], "{case}: the checkpoint holds the first groups");
    assert_eq!(replayed, sent[checkpointed.len()..n], "{case}: replay continues them, whole and in order");
    assert!(checkpointed.iter().all(|g| g.last <= watermark), "{case}: the checkpoint holds nothing after its watermark");
    let mut seqs: Vec<u64> = opened.recovery.groups.iter().flat_map(|g| g.records.iter().map(|r| r.seq.get())).collect();
    seqs.extend(opened.recovery.sessions.iter().chain(&opened.recovery.commits).map(|s| s.get()));
    seqs.sort_unstable();
    assert!(seqs.windows(2).all(|w| w[1] == w[0] + 1), "{case}: Seq is contiguous: {seqs:?}");
    assert!(seqs.first().is_none_or(|first| *first == watermark.get() + 1), "{case}: replay starts just after the watermark: {seqs:?}");
    assert!(opened.recovery.tx_floor() >= sent[..n].iter().filter_map(|s| s.span.tx).max(), "{case}: the TxId floor covers every recovered transaction");
    sent[..n].to_vec()
}

/// The files of the folder that are not `HEAD`, and the ones `HEAD` names.
fn files_and_named(dir: &MemDir, opened: &Opened) -> (Vec<Name>, Vec<Name>) {
    let mut files: Vec<Name> = dir.list().unwrap().into_iter().map(|e| e.name).filter(|n| n.as_str() != "HEAD").collect();
    let mut named: Vec<Name> = opened.head.segments.iter().map(|s| s.name.clone()).chain([opened.head.checkpoint.clone()]).collect();
    files.sort();
    named.sort();
    (files, named)
}

/// A folder whose files can count their syncs, or skip them: a sync that is skipped fails without
/// reaching the disk, as if the process had ended between a write and its sync. They can also
/// panic, once, at the next write or sync.
#[derive(Clone)]
struct Wrapped {
    dir: MemDir,
    syncs: Arc<AtomicUsize>,
    skip: Arc<AtomicBool>,
    write_panics: Arc<AtomicBool>,
    sync_panics: Arc<AtomicBool>,
}

struct WrappedSink {
    sink: Box<dyn Sink>,
    folder: Wrapped,
}

/// Panics if `armed`, and disarms it.
fn panic_once(armed: &AtomicBool) {
    if armed.swap(false, Ordering::SeqCst) {
        std::panic::resume_unwind(Box::new("a test's file panicked"));
    }
}

impl WrappedSink {
    fn sync(&mut self, sync: impl FnOnce(&mut dyn Sink) -> Result<(), IoRefusal>) -> Result<(), IoRefusal> {
        self.folder.syncs.fetch_add(1, Ordering::SeqCst);
        panic_once(&self.folder.sync_panics);
        if self.folder.skip.load(Ordering::SeqCst) {
            return Err(IoRefusal::new(RefusalKind::Io, "the process ended before this sync"));
        }
        sync(self.sink.as_mut())
    }
}

impl Sink for WrappedSink {
    fn write_all(&mut self, bytes: &[u8]) -> Result<(), IoRefusal> {
        panic_once(&self.folder.write_panics);
        self.sink.write_all(bytes)
    }

    fn sync_data(&mut self) -> Result<(), IoRefusal> {
        self.sync(|s| s.sync_data())
    }

    fn sync_all(&mut self) -> Result<(), IoRefusal> {
        self.sync(|s| s.sync_all())
    }
}

impl Wrapped {
    fn new(dir: MemDir) -> Self {
        Self { dir, syncs: Arc::default(), skip: Arc::default(), write_panics: Arc::default(), sync_panics: Arc::default() }
    }

    fn wrap(&self, sink: Box<dyn Sink>) -> Box<dyn Sink> {
        Box::new(WrappedSink { sink, folder: self.clone() })
    }

    fn owned(&self) -> OwnedDir {
        OwnedDir::new(Box::new(self.clone()))
    }
}

impl DirCap for Wrapped {
    fn list(&self) -> Result<Vec<Entry>, IoRefusal> {
        self.dir.list()
    }

    fn open_read(&self, name: &Name) -> Result<Box<dyn Source>, IoRefusal> {
        self.dir.open_read(name)
    }

    fn create_new(&self, name: &Name) -> Result<Box<dyn Sink>, IoRefusal> {
        self.dir.create_new(name).map(|s| self.wrap(s))
    }

    fn create_temporary(&self, temp: &TempName) -> Result<Box<dyn Sink>, IoRefusal> {
        self.dir.create_temporary(temp).map(|s| self.wrap(s))
    }

    fn admit(&self, temp: &TempName, name: &Name) -> Access {
        self.dir.admit(temp, name)
    }

    fn open_append(&self, name: &Name) -> Result<Box<dyn Sink>, IoRefusal> {
        self.dir.open_append(name).map(|s| self.wrap(s))
    }

    fn replace(&self, temp: &Name, name: &Name) -> Result<(), IoRefusal> {
        self.dir.replace(temp, name)
    }

    fn remove(&self, name: &Name) -> Result<(), IoRefusal> {
        self.dir.remove(name)
    }

    fn sync(&self) -> Result<(), IoRefusal> {
        self.dir.sync()
    }
}

fn new_fs() -> (MemFs, MemDir) {
    let fs = MemFs::new();
    let dir = fs.dir("recovery");
    (fs, dir)
}
