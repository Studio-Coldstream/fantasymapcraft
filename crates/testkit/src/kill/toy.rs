//! The toy engine: the toy [`Doc`] edited through the journal, as the engine will edit the real
//! document (§3.5), with a [`Model`] of what the journal acknowledged that a recovered folder is
//! checked against.
//!
//! It submits invocations (new ones, and retries of old ones with a new outcome: a retry that was
//! applied again would come back with the new one), seals strokes and then commits, withdraws or
//! fails them, commits groups, rolls segments over, rotates with the document as the checkpoint,
//! restarts after a failure, saves the user's file, and closes the map and opens it again for
//! editing from that file. Every procedure of §3.5 has a method here, so the harnesses
//! ([`super::memory`], [`super::process`]) can drive and kill each one.
//!
//! **What stands in for the engine.** Close (the barrier, the final save, removing the recovery
//! folder) and open for editing are the engine's procedures, not the journal's yet (P0c); the toy
//! does them in the order §3.5 gives: the close drives the journal's [`CloseBarrier`] through an
//! open stroke (its pen down, not in the journal) and the commands admitted behind it, then
//! removes the recovery folder only once the user's file is durable, `HEAD` first, so a crash
//! leaves either the whole folder or none of its map.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use fantasymapcraft_base::io::{IoRefusal, Name, OwnedDir, RefusalKind, write_durable};
use fantasymapcraft_journal::ledger::MAX_RETAINED_OUTCOME;
use fantasymapcraft_journal::{
    CloseBarrier, Closing, Ended, Group, GroupSpan, Invocation, InvocationId, InvocationKey, InvocationStatus, Invoked, JournalError, Kind, Opened, Outcome,
    Position, Resolved, Seq, Stop, TxId, TxIds, Writer, open,
};

use super::doc::{Doc, Edit, SAVED, decode_edits, encode_edits, records};
use super::script::{Event, EventKind, Observer};
use super::{Error, Rng, Violation, ensure};

/// The user's file, in the user's folder.
pub const USER_FILE: &str = "map.toy";

/// The magic of the user's file.
const USER_MAGIC: &[u8; 4] = b"TOYU";

/// Where a map lives: its recovery folder, and the folder of the user's file.
pub trait Folders: Send + Sync {
    fn recovery(&self) -> OwnedDir;
    fn user(&self) -> OwnedDir;
}

/// The user's file: the document saved at a watermark, with the `TxId` floor then.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserFile {
    pub watermark: Seq,
    pub tx_floor: Option<TxId>,
    pub doc: Doc,
}

impl UserFile {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = USER_MAGIC.to_vec();
        out.extend_from_slice(&self.watermark.get().to_le_bytes());
        out.extend_from_slice(&self.tx_floor.map_or(0, TxId::get).to_le_bytes());
        out.extend_from_slice(&self.doc.encode());
        out
    }

    pub fn decode(bytes: &[u8]) -> Option<UserFile> {
        let (magic, rest) = bytes.split_at_checked(4)?;
        let (watermark, rest) = rest.split_at_checked(8)?;
        let (floor, doc) = rest.split_at_checked(8)?;
        if magic != USER_MAGIC {
            return None;
        }
        let word = |b: &[u8]| b.try_into().ok().map(u64::from_le_bytes);
        Some(UserFile { watermark: Seq::new(word(watermark)?), tx_floor: TxId::new(word(floor)?), doc: Doc::decode(doc)? })
    }

    /// The user's file in `folders`, if there is one that reads.
    pub fn read(folders: &dyn Folders) -> Result<Option<UserFile>, Error> {
        let user = folders.user();
        let mut source = match user.dir().open_read(&user_name()?) {
            Ok(source) => source,
            Err(e) if e.kind() == RefusalKind::NotFound => return Ok(None),
            Err(e) => return Err(Error::Journal(e.into())),
        };
        let mut bytes = Vec::new();
        source.read_to_end(&mut bytes).map_err(|e| Error::Journal(e.into()))?;
        UserFile::decode(&bytes).map(Some).ok_or_else(|| violation("the user's file does not decode"))
    }
}

fn user_name() -> Result<Name, Error> {
    Name::new(USER_FILE).map_err(|e| Error::Journal(e.into()))
}

fn violation(what: impl Into<String>) -> Error {
    Error::Violation(Violation::new(what))
}

fn barrier_error(e: fantasymapcraft_journal::BarrierError) -> Error {
    violation(format!("the close barrier refused a step: {e}"))
}

fn io(e: IoRefusal) -> Error {
    Error::Journal(e.into())
}

/// An invocation as first submitted.
#[derive(Clone, Debug)]
pub struct Sent {
    /// The result submitted with it: the original one a retry must get back.
    pub outcome: Outcome,
    /// Whether a commit acknowledged it (or a recovery found it committed).
    pub acked: bool,
    /// The stroke it commits, if it does.
    pub stroke: Option<TxId>,
    pub edits: Vec<Edit>,
}

/// How a stroke is to end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Commit,
    Withdraw,
    Fail,
}

/// A sealed stroke.
#[derive(Clone, Debug)]
pub struct Stroke {
    pub id: InvocationId,
    pub edits: Vec<Edit>,
    pub seal_acked: bool,
    /// How it was told to end, and whether that was acknowledged.
    pub end: Option<(End, bool)>,
}

/// What a submitted group does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    Invoke(InvocationId),
    Seal(TxId),
    End(TxId),
    Saved,
}

/// A submitted group: where the writer put it, what it does, and the toy's records in it.
#[derive(Clone, Debug)]
pub struct Submitted {
    pub span: GroupSpan,
    pub what: What,
    pub app: Vec<(Kind, Vec<u8>)>,
    pub acked: bool,
}

/// A stroke whose pen is down (§3.6 `Open`): admitted, its input still growing, and not in the
/// journal until pen-up seals it.
#[derive(Clone, Debug)]
pub struct PenDown {
    pub tx: TxId,
    pub id: InvocationId,
    pub edits: Vec<Edit>,
}

/// A command admitted while a pen is down (an agent's batch during a stroke, §3.6): sequenced after
/// the stroke, it waits for it to end and is submitted then.
#[derive(Clone, Debug)]
pub struct Behind {
    pub tx: TxId,
    pub id: InvocationId,
    pub edits: Vec<Edit>,
}

/// A step the close takes through its [`CloseBarrier`], told to the observer
/// ([`Observer::barrier`]) when it is taken, before the durable work that follows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarrierStep {
    /// Admission stopped, and the barrier waits for `waiting` transactions: the open stroke, if
    /// `open`, and `behind` commands behind it among them.
    Begin { waiting: usize, open: bool, behind: usize },
    /// The pen came up: the stroke is sealed next, then commits in its turn.
    PenUp,
    /// The user chose "Close anyway" for the open stroke.
    CloseAnyway,
    /// A transaction of the set ended.
    Ended(Ended),
    /// Every transaction of the set ended: the final save follows.
    Done,
    /// The close was cancelled, handing back the transactions still waited for: editing resumes.
    Cancelled,
}

/// What the journal acknowledged, and everything submitted.
#[derive(Clone, Debug)]
pub struct Model {
    /// The document as acknowledged.
    pub doc: Doc,
    pub sent: BTreeMap<InvocationId, Sent>,
    pub strokes: BTreeMap<TxId, Stroke>,
    /// The last acknowledged `Seq`: every group up to it is acknowledged.
    pub durable: Seq,
    /// The groups of the last commit that wrote anything, acknowledged or not.
    pub last_commit: Vec<Submitted>,
    /// Where in [`Doc::applied`] the current recovery folder's invocation ledger starts: opening a
    /// map for editing starts an empty ledger.
    pub ledger_from: usize,
    next: u64,
}

impl Default for Model {
    fn default() -> Self {
        Model { doc: Doc::default(), sent: BTreeMap::new(), strokes: BTreeMap::new(), durable: Seq::ZERO, last_commit: Vec::new(), ledger_from: 0, next: 0 }
    }
}

/// What [`Model::check`] found.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Checked {
    /// Groups recovered that were never acknowledged (all of the last group commit).
    pub unconfirmed: usize,
    /// Groups recovered in all, after the checkpoint.
    pub replayed: usize,
}

/// A session: a writer on a map's recovery folder, and the model it updates.
pub struct Toy {
    pub writer: Writer,
    pub model: Model,
    /// Told of each commit and close, before and after (the process harness's reports).
    pub observer: Option<Box<dyn Observer>>,
    txs: TxIds,
    queued: Vec<Submitted>,
    /// The groups of the commit that failed and fenced the writer, which the next restart must
    /// resolve, each one, in order; empty when no commit is in doubt.
    in_doubt: Vec<GroupSpan>,
    /// The stroke whose pen is down, and the commands admitted behind it.
    pen: Option<PenDown>,
    behind: Vec<Behind>,
    /// Whether a close began: admission stopped.
    closing: bool,
    folders: Arc<dyn Folders>,
}

/// The key a stroke of invocation `id` is sealed with.
pub fn key(id: &InvocationId) -> InvocationKey {
    InvocationKey { id: id.clone(), fingerprint: fingerprint(id) }
}

pub fn fingerprint(id: &InvocationId) -> Vec<u8> {
    id.as_bytes().iter().rev().copied().collect()
}

/// Random edits: counters mostly, sometimes a blob, one in four of those large.
fn random_edits(rng: &mut Rng, small: bool) -> Vec<Edit> {
    (0..1 + rng.below(3))
        .map(|_| {
            let key = rng.below(16) as u8;
            if rng.below(6) == 0 {
                let len = if !small && rng.below(4) == 0 { rng.below(48 * 1024) } else { rng.below(700) };
                Edit::Blob { key, bytes: (0..len).map(|_| rng.next_u64() as u8).collect() }
            } else {
                Edit::Add { key, delta: rng.next_u64() }
            }
        })
        .collect()
}

impl Model {
    /// Applies an acknowledged group: to the document unless `doc` is false (the document then
    /// comes from a recovery), and to what the model knows of invocations and strokes.
    fn acknowledge(&mut self, s: &Submitted, doc: bool) {
        match &s.what {
            What::Invoke(id) => {
                if let Some(sent) = self.sent.get_mut(id) {
                    sent.acked = true;
                    if doc {
                        self.doc.apply(id, &sent.edits);
                    }
                    if let Some(stroke) = sent.stroke.and_then(|tx| self.strokes.get_mut(&tx)) {
                        stroke.end = Some((End::Commit, true));
                    }
                }
            }
            What::Seal(tx) => {
                if let Some(stroke) = self.strokes.get_mut(tx) {
                    stroke.seal_acked = true;
                }
            }
            What::End(tx) => {
                if let Some(stroke) = self.strokes.get_mut(tx) {
                    stroke.end = stroke.end.map(|(end, _)| (end, true));
                }
            }
            What::Saved => {}
        }
    }

    /// Numbers new ids after every one the document and the strokes know, as a new process must
    /// so that its new invocations are new.
    fn number_after_known(&mut self) {
        let number = |id: &InvocationId| std::str::from_utf8(id.as_bytes()).ok().and_then(|s| s.rsplit('-').next()).and_then(|n| n.parse::<u64>().ok());
        self.next = self.doc.applied.iter().chain(self.strokes.values().map(|s| &s.id)).filter_map(number).max().unwrap_or(0);
    }

    /// Forgets the books: a map opened for editing starts an empty ledger and no sealed input.
    fn reset_books(&mut self) {
        self.sent.clear();
        self.strokes.clear();
        self.last_commit.clear();
        self.ledger_from = self.doc.applied.len();
    }

    /// Checks a folder recovered after a crash against what was acknowledged (§3.5, the restated
    /// HP-11 kill test, and invariants A to D), and takes on what the folder holds.
    ///
    /// - recovery read everything `HEAD` lists but a torn tail; the replayed `Seq`s (groups,
    ///   session headers, commit marks) run without a gap from just after the watermark;
    /// - acknowledged ⊆ recovered ⊆ submitted: every acknowledged group is recovered, and the ones
    ///   after them are a prefix of the last commit's unacknowledged groups, record for record;
    /// - every recovered, unacknowledged group is in the last group commit and listed as unconfirmed
    ///   (the list may name acknowledged groups too: [`fantasymapcraft_journal::Recovery::unconfirmed`]);
    /// - the recovered document's semantic hash equals the uninterrupted session's at that prefix;
    /// - invariant C: no invocation is applied twice; the ledger records exactly the applied ones,
    ///   each acknowledged one with its original result; a stroke whose withdrawal or failure was
    ///   acknowledged is never offered; one sealed, acknowledged and never told to end always is,
    ///   with its input; nothing is offered that was not sealed.
    ///
    /// Then the model takes the recovered state as acknowledged: unacknowledged invocations not
    /// recovered are lost (a retry applies them once), strokes not offered are gone.
    pub fn check(&mut self, opened: &Opened) -> Result<Checked, Violation> {
        let recovery = &opened.recovery;
        ensure(opened.is_intact(), || format!("recovery read everything HEAD lists but a torn tail: {:?}", recovery.stop))?;
        ensure(matches!(recovery.stop, Stop::End | Stop::Torn { .. }), || format!("recovery stopped at {:?}", recovery.stop))?;
        let watermark = opened.head.watermark;
        let mut seqs: Vec<u64> = recovery.groups.iter().flat_map(|g| g.records.iter().map(|r| r.seq.get())).collect();
        seqs.extend(recovery.sessions.iter().chain(&recovery.commits).map(|s| s.get()));
        seqs.sort_unstable();
        ensure(seqs.windows(2).all(|w| w[1] == w[0] + 1), || format!("invariant B: Seq is contiguous: {seqs:?}"))?;
        ensure(seqs.first().is_none_or(|first| *first == watermark.get() + 1), || format!("invariant B: replay starts just after the watermark {watermark}"))?;
        ensure(recovery.last() >= self.durable, || {
            format!("invariant A: an acknowledged group is missing: recovered to {}, acknowledged to {}", recovery.last(), self.durable)
        })?;

        let extra: Vec<_> = recovery.groups.iter().filter(|g| g.span().first > self.durable).collect();
        let unacked: Vec<Submitted> = self.last_commit.iter().filter(|s| !s.acked).cloned().collect();
        ensure(extra.len() <= unacked.len(), || format!("{} unacknowledged groups recovered, {} submitted", extra.len(), unacked.len()))?;
        for (group, sent) in extra.iter().zip(&unacked) {
            let app: Vec<(Kind, Vec<u8>)> = group.app_records().map(|r| (r.kind, r.payload.clone())).collect();
            ensure(group.span() == sent.span && app == sent.app, || format!("recovered group {:?} is the submitted {:?}, whole", group.span(), sent.span))?;
        }
        let unconfirmed: Vec<GroupSpan> = recovery.unconfirmed().iter().map(|g| g.span()).collect();
        for group in &extra {
            ensure(unconfirmed.contains(&group.span()), || format!("unacknowledged {:?} is listed as unconfirmed: {unconfirmed:?}", group.span()))?;
        }

        let mut expected = self.doc.clone();
        for sent in unacked.iter().take(extra.len()) {
            if let What::Invoke(id) = &sent.what
                && let Some(s) = self.sent.get(id)
            {
                expected.apply(id, &s.edits);
            }
        }
        let doc = Doc::recovered(opened)?;
        ensure(doc.hash() == expected.hash() && doc == expected, || {
            format!("the semantic hash {:x} equals the uninterrupted session's {:x} at that prefix", doc.hash(), expected.hash())
        })?;

        let ledger = opened.books.ledger();
        let applied = doc.applied.get(self.ledger_from..).unwrap_or_default();
        for id in applied {
            ensure(doc.count(id) == 1, || format!("invariant C: {id} is applied once, not twice"))?;
            ensure(ledger.get(id).is_some(), || format!("invariant C: {id} is applied and in the ledger"))?;
        }
        ensure(ledger.len() == applied.len(), || {
            format!("invariant C: the ledger records exactly the {} applied invocations, not {}", applied.len(), ledger.len())
        })?;
        for sent in unacked.iter().take(extra.len()) {
            self.acknowledge(sent, false);
        }
        for (id, sent) in &mut self.sent {
            match ledger.get(id) {
                Some(entry) => {
                    if sent.acked {
                        ensure(entry.outcome == sent.outcome, || format!("invariant C: {id} keeps its original result"))?;
                    }
                    sent.outcome = entry.outcome.clone();
                    sent.acked = true;
                }
                None => {
                    ensure(!sent.acked, || format!("invariant C: acknowledged {id} is recovered"))?;
                    ensure(ledger.status(id) == InvocationStatus::NotCommitted, || format!("invariant C: {id} was lost"))?;
                }
            }
        }
        let inputs = opened.books.inputs();
        for input in inputs.unfinished() {
            let stroke = self.strokes.get(&input.tx).ok_or_else(|| Violation::new(format!("invariant C: {} is offered but was never sealed", input.tx)))?;
            ensure(!matches!(stroke.end, Some((_, true))), || format!("invariant C: {} ended and was acknowledged, but is offered", input.tx))?;
            ensure(input.input == encode_edits(&stroke.edits) && input.invocation == Some(key(&stroke.id)), || {
                format!("invariant C: {} is offered whole", input.tx)
            })?;
        }
        for (tx, stroke) in &self.strokes {
            let offered = inputs.get(*tx).is_some();
            if stroke.seal_acked && stroke.end.is_none() {
                ensure(offered, || format!("invariant C: unfinished {tx} is offered"))?;
            }
            if let Some((End::Withdraw | End::Fail, true)) = stroke.end {
                ensure(!offered, || format!("invariant C: withdrawn or failed {tx} is never offered"))?;
            }
        }

        let checked = Checked { unconfirmed: extra.len(), replayed: recovery.groups.len() };
        self.doc = doc;
        self.durable = recovery.last();
        for s in &mut self.last_commit {
            s.acked = s.acked || extra.iter().any(|g| g.span() == s.span);
        }
        self.strokes.retain(|tx, _| inputs.get(*tx).is_some());
        for stroke in self.strokes.values_mut() {
            stroke.seal_acked = true;
            stroke.end = None;
        }
        // An unacknowledged stroke commit whose stroke is gone will never be retried.
        let strokes = &self.strokes;
        self.sent.retain(|_, s| s.acked || s.stroke.is_none_or(|tx| strokes.contains_key(&tx)));
        Ok(checked)
    }

    /// The model a new process builds from a folder it recovered, knowing nothing else: the
    /// recovered document, the ledger's invocations as committed, the unfinished inputs as strokes.
    pub fn adopt(opened: &Opened) -> Result<Model, Violation> {
        let doc = Doc::recovered(opened)?;
        let ledger = opened.books.ledger();
        let mut model = Model { durable: opened.recovery.last(), ledger_from: doc.applied.len().saturating_sub(ledger.len()), doc, ..Model::default() };
        for (id, entry) in ledger.iter() {
            model.sent.insert(id.clone(), Sent { outcome: entry.outcome.clone(), acked: true, stroke: None, edits: Vec::new() });
        }
        for input in opened.books.inputs().unfinished() {
            let id = input.invocation.as_ref().map(|k| k.id.clone()).ok_or_else(|| Violation::new(format!("{} was sealed for an invocation", input.tx)))?;
            let edits = decode_edits(&input.input).ok_or_else(|| Violation::new(format!("{}'s input decodes", input.tx)))?;
            model.strokes.insert(input.tx, Stroke { id, edits, seal_acked: true, end: None });
        }
        model.number_after_known();
        Ok(model)
    }

    /// The model of a closed map, from its user's file: its document, saved at its watermark.
    pub fn from_user(user: &UserFile) -> Model {
        let mut model = Model { doc: user.doc.clone(), durable: user.watermark, ..Model::default() };
        model.reset_books();
        model.number_after_known();
        model
    }

    /// Checks a closed map (its recovery folder holds no `HEAD`) against what was acknowledged:
    /// the user's file holds the acknowledged document. The map is opened for editing from it next,
    /// with an empty ledger.
    pub fn check_closed(&mut self, user: &UserFile) -> Result<(), Violation> {
        // Groups submitted and never acknowledged were lost with the map's journal, if it had them.
        ensure(user.doc.hash() == self.doc.hash() && user.doc == self.doc, || "a closed map's file holds the acknowledged document".to_string())?;
        self.reset_books();
        Ok(())
    }
}

impl Toy {
    fn with(writer: Writer, model: Model, txs: TxIds, folders: Arc<dyn Folders>) -> Self {
        Self { writer, model, observer: None, txs, queued: Vec::new(), in_doubt: Vec::new(), pen: None, behind: Vec::new(), closing: false, folders }
    }

    /// A new map, empty (§3.5 "create").
    pub fn create(folders: impl Folders + 'static) -> Result<Self, Error> {
        Self::create_in(Arc::new(folders), Model::default())
    }

    pub fn create_in(folders: Arc<dyn Folders>, model: Model) -> Result<Self, Error> {
        let writer = Writer::create(folders.recovery(), &[], Position::ORIGIN)?;
        Ok(Self::with(writer, model, TxIds::default(), folders))
    }

    /// The next session of a map whose model is `model`: opened, recovered and started (§3.5
    /// "Recovery"). `model` must have been checked against the folder ([`Model::check`]).
    pub fn resume(folders: impl Folders + 'static, model: Model) -> Result<(Self, Opened), Error> {
        Self::resume_in(Arc::new(folders), model)
    }

    pub fn resume_in(folders: Arc<dyn Folders>, model: Model) -> Result<(Self, Opened), Error> {
        let opened = open(&folders.recovery())?.ok_or_else(|| violation("a map is in the folder"))?;
        let writer = Writer::start(folders.recovery(), &opened)?;
        let txs = TxIds::after(opened.recovery.tx_floor());
        Ok((Self::with(writer, model, txs, folders), opened))
    }

    /// Opens the map in the user's file for editing (§3.5 "open for editing"): its document is
    /// the first checkpoint, at the file's watermark, with an empty ledger.
    pub fn open_for_editing(folders: Arc<dyn Folders>, mut model: Model) -> Result<Self, Error> {
        let user = UserFile::read(folders.as_ref())?.ok_or_else(|| violation("a closed map has its user's file"))?;
        model.reset_books();
        let at = Position { seq: user.watermark, tx_floor: user.tx_floor };
        let writer = Writer::create(folders.recovery(), &user.doc.encode(), at)?;
        Ok(Self::with(writer, model, TxIds::after(user.tx_floor), folders))
    }

    pub fn folders(&self) -> Arc<dyn Folders> {
        self.folders.clone()
    }

    /// Admits a transaction; none once a close began.
    pub fn admit(&mut self) -> Result<TxId, Error> {
        ensure(!self.closing, || "a map that is closing admits nothing".to_string())?;
        Ok(self.txs.admit()?)
    }

    /// Puts a pen down: admits a stroke and draws its input, which the journal sees only at
    /// pen-up. One pen at a time.
    pub fn pen_down(&mut self, rng: &mut Rng) -> Result<TxId, Error> {
        ensure(self.pen.is_none(), || "one pen is down at a time".to_string())?;
        let tx = self.admit()?;
        let id = self.new_id("stroke")?;
        self.pen = Some(PenDown { tx, id, edits: random_edits(rng, true) });
        Ok(tx)
    }

    /// Admits a new command while the pen is down: it waits behind the stroke.
    pub fn command_behind(&mut self, rng: &mut Rng) -> Result<TxId, Error> {
        ensure(self.pen.is_some(), || "a command waits behind a stroke whose pen is down".to_string())?;
        let tx = self.admit()?;
        let id = self.new_id("batch")?;
        self.behind.push(Behind { tx, id, edits: random_edits(rng, false) });
        Ok(tx)
    }

    /// The stroke whose pen is down, if one is.
    pub fn pen(&self) -> Option<&PenDown> {
        self.pen.as_ref()
    }

    pub fn new_id(&mut self, what: &str) -> Result<InvocationId, Error> {
        self.model.next += 1;
        InvocationId::new(format!("{what}-{}", self.model.next)).ok_or_else(|| violation("an invocation id"))
    }

    /// The invocation of `id` with a fresh outcome: one in four too long for the ledger to retain.
    fn invocation(&mut self, id: &InvocationId) -> Invocation {
        self.model.next += 1;
        let mut outcome = format!("{id} as of {}", self.model.next).into_bytes();
        if self.model.next.is_multiple_of(4) {
            outcome.resize(MAX_RETAINED_OUTCOME + 100, b'.');
        }
        Invocation { id: id.clone(), fingerprint: fingerprint(id), outcome }
    }

    /// The groups submitted since the last commit.
    pub fn queued(&self) -> &[Submitted] {
        &self.queued
    }

    /// Submits invocation `id` for transaction `tx` with `edits`: a new one, or a retry. A retry
    /// of a committed one must come back with its original result.
    pub fn invoke(&mut self, id: &InvocationId, tx: Option<TxId>, edits: Vec<Edit>) -> Result<Invoked, Error> {
        let invocation = self.invocation(id);
        let outcome = Outcome::of(&invocation.outcome);
        let app = records(id, &edits)?;
        let group = app.iter().cloned().fold(Group::new(tx), |g, (kind, payload)| g.record(kind, payload));
        let invoked = self.writer.invoke(invocation, group)?;
        match &invoked {
            Invoked::Submitted(span) => {
                if self.model.sent.get(id).is_some_and(|old| old.acked) {
                    return Err(violation(format!("{id}: an acknowledged invocation is submitted again")));
                }
                let stroke = tx.filter(|tx| self.model.strokes.contains_key(tx));
                self.model.sent.insert(id.clone(), Sent { outcome, acked: false, stroke, edits });
                self.queued.push(Submitted { span: *span, what: What::Invoke(id.clone()), app, acked: false });
            }
            Invoked::Known(InvocationStatus::Committed(entry)) => {
                let sent = self.model.sent.get(id).ok_or_else(|| violation(format!("{id}: a known invocation was sent")))?;
                ensure(entry.outcome == sent.outcome, || format!("{id}: a retry gets the original result back"))?;
            }
            Invoked::Known(InvocationStatus::Sealed(sealed)) => {
                let stroke = self.model.strokes.get(sealed).ok_or_else(|| violation(format!("{id}: pending through a sealed stroke")))?;
                ensure(stroke.id == *id, || format!("{id}: a retry attaches to the transaction its input was sealed for"))?;
            }
            Invoked::Known(_) => {}
        }
        Ok(invoked)
    }

    /// Submits a new invocation with random edits; returns its id.
    pub fn invoke_new(&mut self, rng: &mut Rng) -> Result<InvocationId, Error> {
        let id = self.new_id("inv")?;
        let tx = self.admit()?;
        let edits = random_edits(rng, false);
        let invoked = self.invoke(&id, Some(tx), edits)?;
        ensure(matches!(invoked, Invoked::Submitted(_)), || format!("a new invocation is submitted: {invoked:?}"))?;
        Ok(id)
    }

    /// The edits a retry of `id` carries: the ones it was first sent with.
    fn edits_of(&self, id: &InvocationId) -> Vec<Edit> {
        match self.model.sent.get(id) {
            Some(sent) => sent.edits.clone(),
            None => self.model.strokes.values().find(|s| s.id == *id).map(|s| s.edits.clone()).unwrap_or_default(),
        }
    }

    /// Retries a random invocation sent before, or the invocation of a sealed stroke, as a new
    /// transaction. A stroke's invocation is never submitted again while its input is unfinished:
    /// the retry attaches to the stroke.
    pub fn retry(&mut self, rng: &mut Rng) -> Result<(), Error> {
        let ids: Vec<InvocationId> = self.model.sent.keys().chain(self.model.strokes.values().map(|s| &s.id)).cloned().collect();
        let Some(id) = ids.get(rng.below(ids.len().max(1) as u64) as usize).cloned() else {
            return Ok(());
        };
        let tx = self.admit()?;
        let edits = self.edits_of(&id);
        let invoked = self.invoke(&id, Some(tx), edits)?;
        if let Invoked::Submitted(_) = invoked
            && let Some((stroke, s)) = self.model.strokes.iter().find(|(_, s)| s.id == id)
        {
            ensure(matches!(s.end, Some((End::Withdraw | End::Fail, true))), || format!("{id}: a retry of stroke {stroke} submitted while it is unfinished"))?;
        }
        Ok(())
    }

    /// Seals a new stroke.
    pub fn seal(&mut self, rng: &mut Rng) -> Result<TxId, Error> {
        let tx = self.admit()?;
        let id = self.new_id("stroke")?;
        self.seal_as(tx, id, rng)?;
        Ok(tx)
    }

    /// Seals stroke `tx`, already admitted, for invocation `id`, with random edits as its input.
    pub fn seal_as(&mut self, tx: TxId, id: InvocationId, rng: &mut Rng) -> Result<(), Error> {
        self.seal_with(tx, id, random_edits(rng, true))
    }

    /// Seals stroke `tx`, already admitted, for invocation `id`, with `edits` as its input.
    pub fn seal_with(&mut self, tx: TxId, id: InvocationId, edits: Vec<Edit>) -> Result<(), Error> {
        let input = encode_edits(&edits);
        ensure(decode_edits(&input).as_ref() == Some(&edits), || "a stroke's input decodes".to_string())?;
        let span = self.writer.seal(tx, Some(key(&id)), input)?;
        self.model.strokes.insert(tx, Stroke { id, edits, seal_acked: false, end: None });
        self.queued.push(Submitted { span, what: What::Seal(tx), app: Vec::new(), acked: false });
        Ok(())
    }

    /// Ends stroke `tx` as `end` says.
    pub fn end(&mut self, tx: TxId, end: End) -> Result<(), Error> {
        let stroke = self.model.strokes.get(&tx).ok_or_else(|| violation(format!("{tx} is a sealed stroke")))?;
        let (id, edits) = (stroke.id.clone(), stroke.edits.clone());
        match end {
            End::Commit => {
                self.invoke(&id, Some(tx), edits)?;
            }
            End::Withdraw => {
                let span = self.writer.withdraw(tx)?;
                self.queued.push(Submitted { span, what: What::End(tx), app: Vec::new(), acked: false });
            }
            End::Fail => {
                let span = self.writer.fail(tx, b"refused".to_vec())?;
                self.queued.push(Submitted { span, what: What::End(tx), app: Vec::new(), acked: false });
            }
        }
        if let Some(stroke) = self.model.strokes.get_mut(&tx) {
            stroke.end = Some((end, false));
        }
        Ok(())
    }

    /// The strokes sealed and not told to end yet.
    pub fn open_strokes(&self) -> Vec<TxId> {
        self.model.strokes.iter().filter(|(_, s)| s.end.is_none()).map(|(tx, _)| *tx).collect()
    }

    /// Ends a random stroke that has not been told to end yet, as `end` says or at random.
    pub fn end_some(&mut self, rng: &mut Rng, end: Option<End>) -> Result<(), Error> {
        let open = self.open_strokes();
        let Some(tx) = open.get(rng.below(open.len().max(1) as u64) as usize).copied() else {
            return Ok(());
        };
        let end = end.unwrap_or([End::Commit, End::Withdraw, End::Fail][rng.below(3) as usize]);
        self.end(tx, end)
    }

    /// The group commit: on success every queued group is acknowledged and applied; on failure
    /// none is, and they are the in-doubt groups of the last commit.
    pub fn commit(&mut self) -> Result<(), Error> {
        if self.queued.is_empty() {
            return Ok(());
        }
        let mut queued = std::mem::take(&mut self.queued);
        if let Some(observer) = &mut self.observer
            && let Err(e) = observer.before(EventKind::Commit)
        {
            // Stopped where a process could have died writing it: its groups are in doubt.
            self.model.last_commit = queued;
            return Err(e);
        }
        match self.writer.commit() {
            Ok(acked) => {
                let spans: Vec<GroupSpan> = queued.iter().map(|s| s.span).collect();
                ensure(acked == spans, || "a commit acknowledges exactly the groups submitted to it, in order".to_string())?;
                for s in &mut queued {
                    s.acked = true;
                    self.model.acknowledge(s, true);
                }
                self.model.durable = self.writer.durable();
                self.model.last_commit = queued;
                if let Some(observer) = &mut self.observer {
                    observer.after(Event { kind: EventKind::Commit, durable: self.model.durable, hash: self.model.doc.hash() });
                }
                Ok(())
            }
            Err(e) => {
                if let JournalError::InDoubt { groups, .. } = &e {
                    let spans: Vec<GroupSpan> = queued.iter().map(|s| s.span).collect();
                    ensure(*groups == spans, || format!("a failed commit leaves exactly its groups in doubt: {groups:?} against {spans:?}"))?;
                    self.in_doubt = spans;
                }
                self.model.last_commit = queued;
                Err(e.into())
            }
        }
    }

    /// Rolls the active segment over (§3.5 "rollover"), after committing what is queued.
    pub fn rollover(&mut self) -> Result<(), Error> {
        self.commit()?;
        Ok(self.writer.rollover()?)
    }

    /// Rotates (§3.5 "rotate"): the acknowledged document is the checkpoint at the last
    /// acknowledged `Seq`. Retirement follows the publication.
    pub fn checkpoint(&mut self) -> Result<(), Error> {
        self.commit()?;
        let payload = self.model.doc.encode();
        Ok(self.writer.checkpoint(self.writer.durable(), &payload)?)
    }

    /// Restarts the fenced writer (§3.2): the groups in doubt it resolves as committed are
    /// acknowledged, the lost ones forgotten (their `Seq`s go to later groups).
    pub fn restart(&mut self) -> Result<Resolved, Error> {
        let resolved = self.writer.restart()?;
        let in_doubt = std::mem::take(&mut self.in_doubt);
        // Every group of a failed commit is reported, committed or lost, in order; a restart of a
        // writer fenced by anything else (no commit in doubt) reports none.
        let reported: Vec<GroupSpan> = resolved.committed.iter().chain(&resolved.lost).copied().collect();
        ensure(reported == in_doubt, || format!("every group in doubt is resolved, in order: {reported:?} against {in_doubt:?}"))?;
        let invocations: Vec<(&InvocationId, bool)> =
            resolved.invocations.iter().map(|(id, status)| (id, matches!(status, InvocationStatus::Committed(_)))).collect();
        let expected: Vec<(&InvocationId, bool)> = self
            .model
            .last_commit
            .iter()
            .filter(|s| in_doubt.contains(&s.span))
            .filter_map(|s| match &s.what {
                What::Invoke(id) => Some((id, resolved.committed.contains(&s.span))),
                _ => None,
            })
            .collect();
        ensure(invocations == expected, || format!("the outcome of every invocation in doubt is reported: {invocations:?} against {expected:?}"))?;
        let mut last = std::mem::take(&mut self.model.last_commit);
        for s in &mut last {
            if resolved.committed.contains(&s.span) {
                s.acked = true;
                self.model.acknowledge(s, true);
                self.model.durable = self.model.durable.max(s.span.last);
            }
        }
        // A lost end leaves its stroke unfinished; a lost seal leaves no stroke.
        for s in last.iter().filter(|s| resolved.lost.contains(&s.span)) {
            let tx = match &s.what {
                What::End(tx) => Some(*tx),
                What::Invoke(id) => self.model.sent.get(id).and_then(|sent| sent.stroke),
                What::Seal(_) | What::Saved => None,
            };
            if let Some(stroke) = tx.and_then(|tx| self.model.strokes.get_mut(&tx)) {
                stroke.end = None;
            }
        }
        self.model.last_commit = last;
        let inputs = self.writer.books().inputs();
        self.model.strokes.retain(|tx, s| inputs.get(*tx).is_some() || matches!(s.end, Some((_, true))));
        for (tx, stroke) in &mut self.model.strokes {
            stroke.seal_acked = stroke.seal_acked || inputs.get(*tx).is_some();
        }
        Ok(resolved)
    }

    /// Saves (§3.5 "save"): the acknowledged document, at the last acknowledged `Seq`, durably as
    /// the user's file; then queues the informational `Saved` mark.
    pub fn save(&mut self) -> Result<(), Error> {
        self.commit()?;
        let user = UserFile { watermark: self.writer.durable(), tx_floor: self.writer.tx_floor(), doc: self.model.doc.clone() };
        write_durable(self.folders.user().dir(), &user_name()?, &user.encode()).map_err(io)?;
        let mark = Kind::app(SAVED).ok_or_else(|| violation("the save mark's kind"))?;
        let app = vec![(mark, user.watermark.get().to_le_bytes().to_vec())];
        let group = app.iter().cloned().fold(Group::new(None), |g, (kind, payload)| g.record(kind, payload));
        let span = self.writer.submit(group)?;
        self.queued.push(Submitted { span, what: What::Saved, app, acked: false });
        Ok(())
    }

    /// Closes the map (§3.5 "close", with the barrier of N5), through the journal's
    /// [`CloseBarrier`]:
    ///
    /// 1. admission stops, and the barrier waits for every admitted transaction that has not ended:
    ///    the queued groups' transactions, the sealed strokes not told to end, the stroke whose pen
    ///    is down and the commands behind it;
    /// 2. while the pen is down, the work ahead of the stroke ends: what is queued commits, and the
    ///    sealed strokes commit in their turn;
    /// 3. the open stroke ends: at pen-up (unless `anyway`) it is sealed, then commits; with "Close
    ///    anyway" it is withdrawn, which writes nothing, since it was never in the journal;
    /// 4. the commands behind it are submitted and commit, and the barrier is done.
    ///
    /// Each transaction is reported to the barrier as it ends, so a step that does not fit it is a
    /// violation. Then the final save writes the user's file durably, and the recovery folder's map
    /// is removed, `HEAD` first and durably, so a crash leaves either the whole map or none of it.
    /// The writer is dropped. Returns the model with its books forgotten once `HEAD` is gone.
    pub fn close(mut self, anyway: bool) -> (Model, Option<Box<dyn Observer>>, Result<(), Error>) {
        let result = (|| {
            let mut barrier = self.begin_close()?;
            let pen = self.pen.take();
            let behind = std::mem::take(&mut self.behind);
            if let Some(pen) = pen {
                ensure(barrier.state() == Closing::PenUp { stroke: pen.tx }, || format!("the close waits for pen-up: {:?}", barrier.state()))?;
                if anyway {
                    ensure(barrier.close_anyway() == Some(pen.tx), || "\"Close anyway\" abandons the open stroke".to_string())?;
                    self.barrier_step(BarrierStep::CloseAnyway);
                    barrier.ended(pen.tx, Ended::Withdrawn).map_err(barrier_error)?;
                    self.barrier_step(BarrierStep::Ended(Ended::Withdrawn));
                } else {
                    barrier.pen_up(pen.tx).map_err(barrier_error)?;
                    self.barrier_step(BarrierStep::PenUp);
                    self.seal_with(pen.tx, pen.id, pen.edits)?;
                    self.commit_for(&mut barrier)?;
                    self.end(pen.tx, End::Commit)?;
                    self.commit_for(&mut barrier)?;
                }
            }
            for b in behind {
                let invoked = self.invoke(&b.id, Some(b.tx), b.edits)?;
                ensure(matches!(invoked, Invoked::Submitted(_)), || format!("a command behind the stroke is submitted: {invoked:?}"))?;
            }
            self.commit_for(&mut barrier)?;
            ensure(barrier.state() == Closing::Done, || format!("the close barrier is done: {:?}", barrier.state()))?;
            self.barrier_step(BarrierStep::Done);
            let user = UserFile { watermark: self.writer.durable(), tx_floor: self.writer.tx_floor(), doc: self.model.doc.clone() };
            write_durable(self.folders.user().dir(), &user_name()?, &user.encode()).map_err(io)?;
            if let Some(observer) = &mut self.observer {
                observer.before(EventKind::Closed)?;
            }
            let recovery = self.folders.recovery();
            recovery.dir().remove(&Name::new("HEAD").map_err(io)?).map_err(io)?;
            recovery.dir().sync().map_err(io)?;
            self.model.reset_books();
            if let Some(observer) = &mut self.observer {
                observer.after(Event { kind: EventKind::Closed, durable: self.model.durable, hash: self.model.doc.hash() });
            }
            for entry in recovery.dir().list().map_err(io)? {
                match recovery.dir().remove(&entry.name) {
                    Ok(()) => {}
                    Err(e) if e.kind() == RefusalKind::NotFound => {}
                    Err(e) => return Err(io(e)),
                }
            }
            recovery.dir().sync().map_err(io)
        })();
        (self.model, self.observer, result)
    }

    /// Steps 1 and 2 of [`Toy::close`]: admission stops, the barrier begins with every admitted
    /// transaction that has not ended, and the work ahead of the open stroke commits. The stroke
    /// and the commands behind it stay where they are.
    fn begin_close(&mut self) -> Result<CloseBarrier, Error> {
        self.closing = true;
        let open = self.pen.as_ref().map(|p| p.tx);
        let waiting: BTreeSet<TxId> = self.queued.iter().filter_map(|s| s.span.tx).chain(self.open_strokes()).chain(self.behind.iter().map(|b| b.tx)).collect();
        let mut barrier = CloseBarrier::begin(waiting.iter().copied(), open);
        self.barrier_step(BarrierStep::Begin { waiting: waiting.len() + usize::from(open.is_some()), open: open.is_some(), behind: self.behind.len() });
        self.commit_for(&mut barrier)?;
        for tx in self.open_strokes() {
            self.end(tx, End::Commit)?;
        }
        self.commit_for(&mut barrier)?;
        Ok(barrier)
    }

    /// Begins a close (steps 1 and 2 of [`Toy::close`]), then cancels it while it waits for
    /// pen-up: the barrier hands back exactly the open stroke and the commands behind it, and
    /// editing resumes with the pen still down and admission open again.
    pub fn cancel_close(&mut self) -> Result<(), Error> {
        let result = self.begin_close().and_then(|barrier| {
            let expected: Vec<TxId> = self.pen.iter().map(|p| p.tx).chain(self.behind.iter().map(|b| b.tx)).collect::<BTreeSet<_>>().into_iter().collect();
            let handed = barrier.cancel();
            ensure(handed == expected, || format!("a cancelled close hands back the open stroke and what is behind it: {handed:?} against {expected:?}"))?;
            self.barrier_step(BarrierStep::Cancelled);
            Ok(())
        });
        self.closing = false;
        result
    }

    /// Commits what is queued, and reports to `barrier` every transaction that ended with it: a
    /// committed invocation, a withdrawn or failed stroke. A seal ends nothing.
    fn commit_for(&mut self, barrier: &mut CloseBarrier) -> Result<(), Error> {
        let groups: Vec<(Option<TxId>, What)> = self.queued.iter().map(|s| (s.span.tx, s.what.clone())).collect();
        self.commit()?;
        for (tx, what) in groups {
            let how = match &what {
                What::Invoke(_) => Ended::Committed,
                What::End(stroke) => match self.model.strokes.get(stroke).and_then(|s| s.end) {
                    Some((End::Fail, _)) => Ended::Failed,
                    _ => Ended::Withdrawn,
                },
                What::Seal(_) | What::Saved => continue,
            };
            let tx = tx.ok_or_else(|| violation(format!("a transaction that ended has an id: {what:?}")))?;
            barrier.ended(tx, how).map_err(barrier_error)?;
            self.barrier_step(BarrierStep::Ended(how));
        }
        Ok(())
    }

    fn barrier_step(&mut self, step: BarrierStep) {
        if let Some(observer) = &mut self.observer {
            observer.barrier(step);
        }
    }

    /// One random step of the scripts that tests share: a few submissions and a commit, or a
    /// rotation, or a rollover.
    pub fn step(&mut self, rng: &mut Rng) -> Result<(), Error> {
        match rng.below(10) {
            0 => return self.checkpoint(),
            1 => return self.rollover(),
            _ => {}
        }
        for _ in 0..1 + rng.below(3) {
            self.command(rng)?;
        }
        self.commit()
    }

    /// One random command: a new invocation, a retry, a seal or a stroke's end. While a pen is
    /// down, a new command admitted behind the stroke instead, which waits for it (§3.6).
    pub fn command(&mut self, rng: &mut Rng) -> Result<(), Error> {
        if self.pen.is_some() {
            return self.command_behind(rng).map(drop);
        }
        match rng.below(6) {
            0 | 1 => self.invoke_new(rng).map(drop),
            2 => self.retry(rng),
            3 => self.seal(rng).map(drop),
            _ => self.end_some(rng, None),
        }
    }

    /// First, retries the invocation of every stroke the folder offers, as a new transaction: it
    /// attaches to the stroke with the same parameters and is refused with others, submitting
    /// nothing either way. Then retries every invocation sent, but the commits of strokes the
    /// folder no longer offers, and commits: a committed one comes back with its original result
    /// (or the mark that it was not retained) and is applied no further; any other is applied once.
    /// Returns how many came back committed, and how many of those were recorded only in the
    /// checkpoint: their segment was retired.
    pub fn retry_all(&mut self) -> Result<(usize, usize), Error> {
        let mut committed = 0;
        let mut compacted = 0;
        let first_listed = self.writer.head().segments.first().map_or(Seq::ZERO, |s| s.first);
        let next = self.writer.next_seq();
        let strokes: Vec<(TxId, InvocationId)> = self.model.strokes.iter().map(|(tx, s)| (*tx, s.id.clone())).collect();
        for (stroke, id) in strokes {
            let tx = self.admit()?;
            let edits = self.edits_of(&id);
            let attached = self.invoke(&id, Some(tx), edits)?;
            ensure(attached == Invoked::Known(InvocationStatus::Sealed(stroke)), || format!("{id}: a retry attaches to its unfinished stroke: {attached:?}"))?;
            let other = Invocation { fingerprint: b"other parameters".to_vec(), ..self.invocation(&id) };
            let refused = self.writer.invoke(other, Group::new(Some(tx)));
            ensure(matches!(refused, Err(JournalError::FingerprintMismatch { .. })), || format!("{id}: other parameters are refused: {refused:?}"))?;
        }
        ensure(self.writer.next_seq() == next, || "the retries of unfinished strokes submitted nothing".to_string())?;
        let ids: Vec<(InvocationId, Option<TxId>, bool)> = self.model.sent.iter().map(|(id, s)| (id.clone(), s.stroke, s.acked)).collect();
        for (id, stroke, acked) in ids {
            let tx = match stroke {
                Some(tx) if self.writer.books().inputs().get(tx).is_none() && !acked => continue,
                Some(tx) => tx,
                None => self.admit()?,
            };
            let edits = self.edits_of(&id);
            match self.invoke(&id, Some(tx), edits)? {
                Invoked::Known(InvocationStatus::Committed(entry)) => {
                    committed += 1;
                    compacted += usize::from(entry.command < first_listed);
                }
                // `invoke` checked that it was never acknowledged: it was lost, and now applies once.
                Invoked::Submitted(_) => {}
                known => return Err(violation(format!("{id}: after a recovery nothing is pending or in doubt: {known:?}"))),
            }
        }
        self.commit()?;
        Ok((committed, compacted))
    }
}

/// Removes every file of the recovery folder without a map in it (no `HEAD`): leftovers of a close
/// or a create that a crash cut short. Writing a new map there retires them too; this keeps the
/// folder as the user would expect it.
pub fn clear_leftovers(folders: &dyn Folders) -> Result<(), Error> {
    let recovery = folders.recovery();
    for entry in recovery.dir().list().map_err(io)? {
        recovery.dir().remove(&entry.name).map_err(io)?;
    }
    recovery.dir().sync().map_err(io)
}
