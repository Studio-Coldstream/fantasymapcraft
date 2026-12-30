//! Durability on the real document (architecture §3.5, §10.1: the P0b invariants "rerun on the
//! real document in P0c", and the P0c exit "killed and recovered"): P0c edits through the registry
//! and the sequencer, committed through the journal in a recovery folder on `testkit`'s in-memory
//! file system with its fault injection, killed (power cut and reboot, under both loss models) and
//! recovered with [`Session::recover`]; and with a real process on the native file system.
//!
//! The model ([`Model`]) is every transaction that reached the journal, in command order, with the
//! semantic hash of the committed map after it, whether it was acknowledged, and its invocation
//! with its original result. After every recovery ([`Model::check`]): acknowledged ⊆ recovered ⊆
//! submitted; recovered is a prefix in command order, whole; the recovered map's semantic hash is
//! the one after that prefix; every recovered transaction never acknowledged is listed as
//! unconfirmed; retrying any recovered invocation returns its original result and applies nothing.
//! Edits still in flight when their process ended are matched only within that process (transaction
//! ids start again in the next); the reopening accounts for each by its invocation: committed only
//! as the model has it, or unknown (it never reached the journal) and then retried, applied once.
//!
//! Seeds and their deadline come from the journal's kill-test variables (`FMC_KILL_SEEDS`,
//! `FMC_KILL_PROCESS_SEEDS`, `FMC_KILL_SEED`, `FMC_KILL_TIMEOUT_SECS`); a failure names its seed.

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

use craft_testkit::deadline::{DeadlineLimit, with_deadline};
use fantasymapcraft_base::io::{DirCap, Name, OwnedDir, RefusalKind, ReplaceTarget};
use fantasymapcraft_base::{InvocationId, TxId, WallClock};
use fantasymapcraft_derive::{CancelToken, NoProgress};
use fantasymapcraft_engine::{Authority, Call, Caller, DurableOptions, InvocationStatus, Recovery, Registry, SaveState, Session, Settled, ToolError};
use fantasymapcraft_format::{BundleLimits, Stamp};
use fantasymapcraft_journal::open;
use fantasymapcraft_testkit::kill::Rng;
use fantasymapcraft_testkit::kill::memory::random_fault;
use fantasymapcraft_testkit::memfs::{Fault, MemDir, MemFs, Outcome};
use serde_json::{Value, json};

use crate::{WORLD_LOOK, look, registry, test_pack};

mod dependents;
mod outline;
mod pages;
pub(crate) mod payloads;
mod strokes;
mod writing;

const USER_FILE: &str = "map.fmap";

fn stamp() -> Stamp {
    Stamp::new("fantasymapcraft-test", 0, 0).unwrap()
}

/// A wall clock the test sets.
#[derive(Debug, Default)]
struct TestClock(AtomicI64);

impl WallClock for TestClock {
    fn unix_ms(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}

/// Small segments and frequent rotations, so every procedure of §3.5 runs often; a wall clock that
/// stands still, so kept invocation ledgers never expire.
fn options() -> DurableOptions {
    options_at(Arc::new(TestClock(AtomicI64::new(1_800_000_000_000))))
}

fn options_at(clock: Arc<TestClock>) -> DurableOptions {
    development_build();
    DurableOptions { rotate_records: 24, segment_limit: 4096, ..DurableOptions::new(stamp(), clock) }
}

/// Fails at once, saying why, in a build that refuses the format (§6.0: release builds neither read
/// nor write a draft), instead of letting every edit fail and a later step report a missing map (#153).
/// Until the format is final, an optimised run of these tests keeps debug assertions: `--profile release-checked`.
fn development_build() {
    if !fantasymapcraft_format::bundle::SAVES {
        panic!(
            "the map format is a draft, for development builds only, so the durability tests need debug assertions: run them optimised with `--profile release-checked`"
        );
    }
}

fn owned(dir: &MemDir) -> OwnedDir {
    OwnedDir::new(Box::new(dir.clone()))
}

fn target(fs: &MemFs) -> ReplaceTarget {
    ReplaceTarget { dir: Box::new(fs.dir("user")), name: Name::new(USER_FILE).unwrap() }
}

fn user_file(fs: &MemFs) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    fs.dir("user").open_read(&Name::new(USER_FILE).unwrap()).ok()?.read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

/// The file `name` of `dir`: `None` if there is none; an error if it could not be read (a fault).
fn read_file(dir: &MemDir, name: &str) -> Result<Option<Vec<u8>>, String> {
    let mut bytes = Vec::new();
    match dir.open_read(&Name::new(name).map_err(|e| e.to_string())?) {
        Ok(mut f) => f.read_to_end(&mut bytes).map(|_| Some(bytes)).map_err(|e| format!("{name}: {e}")),
        Err(e) if e.kind() == RefusalKind::NotFound => Ok(None),
        Err(e) => Err(format!("{name}: {e}")),
    }
}

type Hash = Option<[u8; 32]>;

fn hash(s: &Session) -> Hash {
    s.map().map(|m| m.semantic_hash().0)
}

fn fresh(dir: &MemDir) -> Session {
    fresh_with(dir, options())
}

fn fresh_with(dir: &MemDir, options: DurableOptions) -> Session {
    let mut s = Session::new().with_look(look(WORLD_LOOK)).with_packs([test_pack()]);
    s.attach(owned(dir), options).unwrap();
    s
}

/// Runs `name` under invocation `id`, settling.
fn submit(r: &Registry, s: &mut Session, id: &InvocationId, name: &str, params: Value) -> Result<fantasymapcraft_engine::Outcome, ToolError> {
    let (authority, cancel) = (Authority::without_files(Caller::Mcp), CancelToken::new());
    r.submit(s, name, params, &Call { invocation: Some(id), authority: &authority, cancel: &cancel, progress: &NoProgress }).map_err(|r| r.error)
}

/// A transaction that reached the journal.
#[derive(Clone, Debug)]
struct Commit {
    command: u64,
    hash: Hash,
    acked: bool,
    /// Its invocation: id, command, parameters and original result.
    invocation: Option<(InvocationId, &'static str, Value, Value)>,
}

/// An edit admitted and not settled yet, tagged with the process (`epoch`) that admitted it:
/// transaction ids start again in every process, so a settlement matches only its own process's.
#[derive(Clone, Debug)]
struct InFlight {
    epoch: u64,
    tx: TxId,
    id: InvocationId,
    params: Value,
    /// The speculative map after it.
    hash: Hash,
}

/// What the journal was given and what it acknowledged (see the module docs).
#[derive(Clone, Debug, Default)]
struct Model {
    commits: Vec<Commit>,
    /// The first commit whose invocation the current recovery folder's ledger knows: opening a
    /// map from its file starts an empty ledger.
    ledger_from: usize,
    unconfirmed: usize,
    retried: usize,
    /// Edits in flight when their process ended that never reached the journal, retried anew.
    lost: usize,
}

impl Model {
    fn hash(&self) -> Hash {
        self.commits.last().and_then(|c| c.hash)
    }

    /// Records the outcome of one edit: committed, in doubt (its group written, its fate
    /// unknown), or refused (nothing reached the journal).
    fn record(
        &mut self,
        s: &Session,
        result: Result<fantasymapcraft_engine::Outcome, ToolError>,
        inv: (InvocationId, &'static str, Value),
        delivered: bool,
    ) -> Result<(), String> {
        match result {
            Ok(out) if out.value["state"] == "committed" && !delivered => {
                let command = out.value["command"].as_u64().ok_or("a committed edit has a command id")?;
                let (id, name, params) = inv;
                self.commits.push(Commit { command, hash: hash(s), acked: false, invocation: Some((id, name, params, Value::Null)) });
            }
            Ok(out) if out.value["state"] == "committed" => {
                if out.value["saved"] != true {
                    return Err(format!("a committed edit says it is saved: {}", out.value));
                }
                let command = out.value["command"].as_u64().ok_or("a committed edit has a command id")?;
                if self.commits.last().is_some_and(|c| c.command >= command) {
                    return Err(format!("command ids increase: {command} after {:?}", self.commits.last().map(|c| c.command)));
                }
                let (id, name, params) = inv;
                self.commits.push(Commit { command, hash: hash(s), acked: true, invocation: Some((id, name, params, out.value)) });
            }
            Ok(_) => {}
            Err(ToolError::InDoubt { .. }) => {
                let (_, command, map) = s.in_doubt().ok_or("an edit in doubt is in doubt")?;
                if self.commits.last().is_some_and(|c| c.command == command.get()) {
                    // Refused because an earlier edit is in doubt: this one reached nothing.
                    return Ok(());
                }
                if s.save_state().id() != "not_saved" {
                    return Err("a map with an edit in doubt says it is not saved".into());
                }
                let (id, name, params) = inv;
                self.commits.push(Commit {
                    command: command.get(),
                    hash: map.map(|m| m.semantic_hash().0),
                    acked: false,
                    invocation: Some((id, name, params, Value::Null)),
                });
            }
            Err(_) => {}
        }
        Ok(())
    }

    /// Settlements of edits admitted earlier in process `epoch` (`pending`), as a close or a settle
    /// reports them. `delivered`: whether the call that settled them returned (the process did not
    /// die in it).
    fn settled(&mut self, s: &Session, settled: &[Settled], pending: &mut Vec<InFlight>, epoch: u64, delivered: bool) {
        for st in settled {
            let Some(i) = pending.iter().position(|p| p.epoch == epoch && p.tx == st.tx()) else { continue };
            let InFlight { id, params, hash: h, .. } = pending.remove(i);
            match st {
                Settled::Committed(c) => self.commits.push(Commit {
                    command: c.command.get(),
                    hash: h,
                    acked: delivered,
                    invocation: Some((id, "layer.add", params, c.outcome.value.clone())),
                }),
                Settled::InDoubt { command, .. } => {
                    let h = s.in_doubt().and_then(|d| d.2).map(|m| m.semantic_hash().0);
                    self.commits.push(Commit { command: command.get(), hash: h, acked: false, invocation: Some((id, "layer.add", params, Value::Null)) });
                }
                Settled::Failed { .. } => {}
            }
        }
    }

    /// What [`Session::resolve`] decided for the transaction in doubt.
    fn resolved(&mut self, settled: &[Settled]) {
        for s in settled {
            match s {
                Settled::Committed(c) => {
                    if let Some(last) = self.commits.last_mut().filter(|l| l.command == c.command.get()) {
                        last.acked = true;
                        if let Some(inv) = &mut last.invocation {
                            inv.3 = c.outcome.value.clone();
                        }
                    }
                }
                Settled::Failed { .. } => {
                    if self.commits.last().is_some_and(|c| !c.acked) {
                        self.commits.pop();
                    }
                }
                Settled::InDoubt { .. } => {}
            }
        }
    }

    /// Checks a recovered session against the model, then retries every invocation its ledger
    /// should know (see the module docs); the model keeps the recovered prefix.
    fn check(&mut self, r: &Registry, s: &mut Session, last: u64, unconfirmed: &[u64]) -> Result<(), String> {
        let k = self.commits.partition_point(|c| c.command <= last);
        if let Some(lost) = self.commits.get(k..).and_then(|rest| rest.iter().find(|c| c.acked)) {
            return Err(format!("acknowledged command {} was lost (recovered to {last})", lost.command));
        }
        self.commits.truncate(k);
        let want = self.hash();
        if hash(s) != want {
            return Err(format!("the recovered map is not the map after command {:?} (recovered to {last})", self.commits.last().map(|c| c.command)));
        }
        for c in self.commits.iter_mut().filter(|c| !c.acked) {
            if !unconfirmed.contains(&c.command) {
                return Err(format!("recovered command {} was never acknowledged and is not listed as unconfirmed", c.command));
            }
            c.acked = true;
            self.unconfirmed += 1;
        }
        self.ledger_from = self.ledger_from.min(k);
        let before = hash(s);
        for c in self.commits.get(self.ledger_from..).unwrap_or_default() {
            let Some((id, name, params, original)) = &c.invocation else { continue };
            let again = submit(r, s, id, name, params.clone()).map_err(|e| format!("retrying {id}: {e}"))?;
            if again.value["command"].as_u64() != Some(c.command) {
                return Err(format!("a retry of {id} returns its command {}: {}", c.command, again.value));
            }
            // A whole result has its transaction; one too long to keep has only its command id.
            if !original.is_null() && again.value.get("tx").is_some() && again.value != *original {
                return Err(format!("a retry of {id} returns its original result: {} against {original}", again.value));
            }
            self.retried += 1;
        }
        if hash(s) != before {
            return Err("retries applied nothing".into());
        }
        Ok(())
    }
}

/// The P0c edits a script draws from.
fn edit(rng: &mut Rng, has_map: bool) -> (&'static str, Value) {
    if !has_map {
        return ("map.new", json!({ "kind": "world" }));
    }
    match rng.below(10) {
        0..=2 => {
            let (x, y, d) = (rng.below(400) as f64, rng.below(400) as f64, 4.0 + rng.below(40) as f64);
            ("land.fill_polygon", json!({ "rings": [[[x, y], [x + d, y], [x, y + d]]] }))
        }
        3 | 4 => ("layer.add", json!({ "core": "world.land", "name": format!("Layer {}", rng.below(100)) })),
        5 => ("layer.set_visible", json!({ "core": "world.water", "on": rng.below(2) == 0 })),
        6 => ("paper.set", json!({ "pack": "test-engine", "preset": "rough" })),
        7 | 8 => ("history.undo", json!({})),
        _ => ("history.redo", json!({})),
    }
}

/// The committed invocations a recovery folder holds, read without the session: the journal's
/// ledger (by the journal's reader) and the kept ledger of a closed map (by its file layout), with
/// the kept ledger's map.
#[derive(Debug, Default)]
struct Journalled {
    journal: Commands,
    kept: Option<([u8; 16], Commands)>,
}

/// Committed invocations: id, command.
type Commands = std::collections::BTreeMap<Vec<u8>, u64>;

impl Journalled {
    /// The command `id` committed as, for a session of `map`: the journal's, else the kept
    /// ledger's when it is that map's.
    fn command(&self, id: &str, map: Option<[u8; 16]>) -> Option<u64> {
        let kept = self.kept.as_ref().filter(|(m, _)| Some(*m) == map).and_then(|(_, k)| k.get(id.as_bytes()));
        self.journal.get(id.as_bytes()).or(kept).copied()
    }
}

/// [`Journalled`] for a folder (`opened`: its journal, if it holds a map; `kept`: its kept ledger
/// file, if it has one), or `None` when the kept ledger does not read whole: the session must not
/// be the only reader that can use it.
fn journalled(opened: Option<&fantasymapcraft_journal::Opened>, kept: Option<&[u8]>) -> Option<Journalled> {
    let journal = opened.map(|o| o.books.ledger().iter().map(|(id, e)| (id.as_bytes().to_vec(), e.command.get())).collect()).unwrap_or_default();
    let kept = match kept {
        Some(bytes) => Some(kept_commands(bytes)?),
        None => None,
    };
    Some(Journalled { journal, kept })
}

/// The map and the invocations' commands of a kept ledger file (`FMKL` version 2: map id, entries
/// of id, fingerprint, command, close time and outcome, the undelivered commits, a BLAKE3 digest).
fn kept_commands(bytes: &[u8]) -> Option<([u8; 16], Commands)> {
    let (body, digest) = bytes.split_at_checked(bytes.len().checked_sub(32)?)?;
    if fantasymapcraft_base::blake3::Hasher::new().update(body).finalize().as_slice() != digest {
        return None;
    }
    let mut r = body;
    let mut take = |n: usize| -> Option<&[u8]> {
        let (head, rest) = r.split_at_checked(n)?;
        r = rest;
        Some(head)
    };
    if take(4)? != b"FMKL" || take(4)? != 2u32.to_le_bytes() {
        return None;
    }
    let map: [u8; 16] = take(16)?.try_into().ok()?;
    let count = u32::from_le_bytes(take(4)?.try_into().ok()?);
    let mut commands = Commands::new();
    for _ in 0..count {
        let id_len = usize::from(*take(1)?.first()?);
        let id = take(id_len)?.to_vec();
        let fingerprint_len = usize::from(*take(1)?.first()?);
        take(fingerprint_len)?;
        let command = u64::from_le_bytes(take(8)?.try_into().ok()?);
        take(8)?;
        match take(1)?.first()? {
            0 => {
                let len = u16::from_le_bytes(take(2)?.try_into().ok()?);
                take(usize::from(len))?;
            }
            1 => {
                take(12)?;
            }
            _ => return None,
        }
        commands.insert(id, command);
    }
    let undelivered = u32::from_le_bytes(take(4)?.try_into().ok()?);
    take(usize::try_from(undelivered).ok()?.checked_mul(16)?)?;
    r.is_empty().then_some((map, commands))
}

/// A session of random edits on the in-memory file system, killed at random points.
struct Rig {
    fs: MemFs,
    dir: MemDir,
    r: Registry,
    rng: Rng,
    session: Option<Session>,
    model: Model,
    next_id: u64,
    /// Faults that had fired when the current kill point began.
    fired_seen: usize,
    /// Edits admitted and not settled yet, by the current process.
    pending: Vec<InFlight>,
    /// The current process: a kill, or a close and reopening, starts the next.
    epoch: u64,
    /// Edits an earlier process admitted and never settled, each kept until a reopening accounts
    /// for it with evidence (see [`Rig::account`]).
    stale: Vec<InFlight>,
    /// The first failure of the model's checks, kept even where a step's error is expected (an
    /// injected fault in a recovery): an oracle failure always fails the run.
    oracle: Option<String>,
    kills: usize,
    faults: usize,
    resolved: usize,
    /// Patches past this many bytes are written in parts ([`DurableOptions::part_bytes`]).
    part_bytes: usize,
    /// Recoveries that dropped a torn tail.
    torn: usize,
}

impl Rig {
    fn new(seed: u64) -> Rig {
        Rig::in_parts(seed, options().part_bytes)
    }

    /// A rig whose patches past `part_bytes` bytes are written in parts, records of their group.
    fn in_parts(seed: u64, part_bytes: usize) -> Rig {
        let fs = MemFs::new();
        let dir = fs.dir("recovery");
        let session = Some(fresh_with(&dir, DurableOptions { part_bytes, ..options() }));
        Rig {
            fs,
            dir,
            r: registry(),
            rng: Rng(seed),
            session,
            model: Model::default(),
            next_id: 0,
            fired_seen: 0,
            pending: Vec::new(),
            epoch: 0,
            stale: Vec::new(),
            oracle: None,
            kills: 0,
            faults: 0,
            resolved: 0,
            part_bytes,
            torn: 0,
        }
    }

    fn options(&self) -> DurableOptions {
        DurableOptions { part_bytes: self.part_bytes, ..options() }
    }

    /// Admits one `layer.add` under a new invocation id, without settling it.
    fn admit_one(&mut self) -> Result<(), String> {
        if self.session()?.map().is_none() {
            return Ok(());
        }
        self.next_id += 1;
        let id = InvocationId::new(format!("behind-{}", self.next_id)).ok_or("an id")?;
        let params = json!({ "core": "world.land", "name": format!("Behind {}", self.next_id) });
        let s = self.session.as_mut().ok_or("no session")?;
        if let Ok(admitted) = crate::admit_as(&self.r, s, Some(&id), "layer.add", params.clone()) {
            let h = s.view().0.map(|m| m.semantic_hash().0);
            self.pending.push(InFlight { epoch: self.epoch, tx: admitted.tx, id, params, hash: h });
        }
        Ok(())
    }

    /// Whether a fault fired since the current kill point began.
    fn faulted(&self) -> bool {
        self.fs.fired().len() > self.fired_seen
    }

    fn session(&mut self) -> Result<&mut Session, String> {
        self.session.as_mut().ok_or_else(|| "no session".to_string())
    }

    /// One random edit under a new invocation id.
    fn edit(&mut self) -> Result<(), String> {
        let has_map = self.session()?.map().is_some();
        let (name, params) = edit(&mut self.rng, has_map);
        self.edit_with(name, params)
    }

    /// The edit `name` with `params` under a new invocation id.
    fn edit_with(&mut self, name: &'static str, params: Value) -> Result<(), String> {
        self.next_id += 1;
        let id = InvocationId::new(format!("e{}", self.next_id)).ok_or("an id")?;
        let (r, s) = (&self.r, self.session.as_mut().ok_or("no session")?);
        let result = submit(r, s, &id, name, params.clone());
        // The first map of a run that no fault has touched yet is set-up, never an expected
        // refusal: its failure fails the run at once, with its reason (#153).
        if name == "map.new"
            && self.fs.fired().is_empty()
            && let Err(e) = &result
        {
            return Err(format!("map.new failed before any fault: {e}"));
        }
        // A crash during the edit ends the process: whatever it returned never reached the caller.
        let delivered = !self.fs.is_crashed();
        self.model.record(s, result, (id, name, params), delivered)
    }

    /// One procedure of §3.5, by number: edits (0 to 5, with rollovers and rotations inside their
    /// commits), a save (6), a close and reopening from the user's file (7), or a resolve.
    fn procedure(&mut self, which: u64) -> Result<(), String> {
        match which {
            0..=5 => {
                for _ in 0..1 + self.rng.below(6) {
                    self.edit()?;
                }
            }
            6 => {
                let t = target(&self.fs);
                let _ = self.session()?.save_to(&t, &stamp());
            }
            7 => {
                let t = target(&self.fs);
                let mut pending = std::mem::take(&mut self.pending);
                let s = self.session.as_mut().ok_or("no session")?;
                if s.map().is_none() {
                    return Ok(());
                }
                let closed = s.close(Some(&t), &stamp());
                let settled = match &closed {
                    Ok(c) => c.settled.clone(),
                    // A cancelled close: what settled on the way is reported by `settle`.
                    Err(_) => s.settle(),
                };
                // A crash inside the close (or the settle) ends the process before it returns.
                let delivered = !self.fs.is_crashed();
                self.model.settled(s, &settled, &mut pending, self.epoch, delivered);
                // Not settled (behind an edit in doubt): still pending in this process, or, once
                // the map is reopened, accounted for by the reopening.
                self.pending = pending;
                if closed.is_ok() {
                    // Closed: the map is in the user's file only; open it for editing again.
                    self.session = None;
                    match self.reopen() {
                        // A fault armed in the reopening: the kill point's power cut follows.
                        Err(_) if self.faulted() => self.session = None,
                        result => result?,
                    }
                    if !self.faulted() {
                        // No fault fired: a clean reopening, held to the clean reopening's checks.
                        self.accounted()?;
                    }
                }
            }
            8 => {
                // A batch: edits admitted, then settled together.
                for _ in 0..2 + self.rng.below(3) {
                    self.admit_one()?;
                }
                let mut pending = std::mem::take(&mut self.pending);
                let s = self.session.as_mut().ok_or("no session")?;
                let settled = s.settle();
                let delivered = !self.fs.is_crashed();
                self.model.settled(s, &settled, &mut pending, self.epoch, delivered);
                self.pending = pending;
            }
            _ => {
                let settled = self.session()?.resolve().unwrap_or_default();
                self.model.resolved(&settled);
            }
        }
        Ok(())
    }

    /// After a clean reopening (and at the end of every test that drives a rig): no oracle failure,
    /// and every edit of an earlier process accounted for.
    fn accounted(&mut self) -> Result<(), String> {
        if let Some(e) = self.oracle.take() {
            return Err(e);
        }
        match self.stale.first() {
            Some(f) => Err(format!("{} (in flight when its process ended) is not accounted for after a clean reopening", f.id)),
            None => Ok(()),
        }
    }

    /// Records an oracle failure (see [`Rig::oracle`]) and returns it.
    fn fail(&mut self, e: String) -> String {
        self.oracle.get_or_insert_with(|| e.clone());
        e
    }

    /// Opens the map again after a close or a crash: from the recovery folder if it holds one,
    /// else from the user's file into a new folder, else (nothing was ever acknowledged) anew.
    fn reopen(&mut self) -> Result<(), String> {
        self.session = None;
        // The process that admitted these is gone: the next one's transaction ids start again.
        self.stale.append(&mut self.pending);
        self.epoch += 1;
        let opened = open(&owned(&self.dir)).map_err(|e| format!("open: {e}"))?;
        // Read before the session touches the folder, by the journal's reader and the kept file's
        // layout, not through the session.
        let kept = read_file(&self.dir, fantasymapcraft_engine::session::KEPT_NAME)?;
        let Some(evidence) = journalled(opened.as_ref(), kept.as_deref()) else {
            return Err(self.fail("the kept ledger does not read whole".into()));
        };
        if opened.is_some() {
            let (s, rec) = Session::recover(owned(&self.dir), Some(look(WORLD_LOOK)), self.options()).map_err(|e| format!("recover: {e}"))?;
            self.torn += usize::from(rec.torn_tail);
            let mut s = s.with_packs([test_pack()]);
            let unconfirmed: Vec<u64> = rec.unconfirmed.iter().map(|u| u.command.get()).collect();
            if let Err(e) = self.model.check(&self.r, &mut s, rec.last, &unconfirmed) {
                return Err(self.fail(e));
            }
            self.session = Some(s);
            return self.account_for_stale(&evidence);
        }
        let mut s = match read_file(&self.fs.dir("user"), USER_FILE)? {
            Some(bytes) => {
                let s = Session::from_bundle(&bytes, Some(look(WORLD_LOOK)), &BundleLimits::default()).map_err(|e| format!("the user's file: {e}"))?;
                if hash(&s) != self.model.hash() {
                    return Err(self.fail("the user's file of a closed map holds every acknowledged edit".into()));
                }
                s.with_packs([test_pack()])
            }
            None => {
                if self.model.commits.iter().any(|c| c.acked) {
                    return Err(self.fail("no map is left, but edits were acknowledged".into()));
                }
                self.model.commits.clear();
                Session::new().with_look(look(WORLD_LOOK)).with_packs([test_pack()])
            }
        };
        // The ledger kept at the close answers retries of what was committed before it, and lists
        // what the close never returned: each such commit must be reported now.
        let report = s.attach(owned(&self.dir), self.options()).map_err(|e| format!("attach: {e}"))?;
        let reported: Vec<u64> = report.unconfirmed.iter().map(|u| u.command.get()).collect();
        if let Some(c) = self.model.commits.iter().find(|c| !c.acked && !reported.contains(&c.command)) {
            let e = format!("command {} of a close that never returned is not reported as unconfirmed on reopening", c.command);
            return Err(self.fail(e));
        }
        for c in self.model.commits.iter_mut().filter(|c| !c.acked) {
            c.acked = true;
            self.model.unconfirmed += 1;
        }
        self.session = Some(s);
        self.account_for_stale(&evidence)
    }

    /// Accounts for the edits earlier processes admitted and never settled ([`Rig::account`]): each
    /// stays listed until it is accounted for, across interrupted reopenings.
    fn account_for_stale(&mut self, evidence: &Journalled) -> Result<(), String> {
        let mut i = 0;
        while let Some(f) = self.stale.get(i).cloned() {
            match self.account(&f, evidence) {
                Ok(true) => {
                    self.stale.remove(i);
                }
                Ok(false) => i += 1,
                Err(e) => return Err(self.fail(e)),
            }
        }
        Ok(())
    }

    /// Accounts for `f`, an edit an earlier process admitted and never settled: `Ok(true)` once
    /// it is, `Ok(false)` to try again at the next reopening, `Err` for an oracle failure.
    ///
    /// The evidence is the folder as read before the reopening (`evidence`: the journal's ledger,
    /// read by the journal's own reader, and the kept ledger's file), and it must agree with what
    /// the session answers: in the journal as command `c` ⇔ `invocation.status` committed as `c`;
    /// absent ⇔ unknown. Committed, the model must hold `c` for this invocation (its retries are
    /// then checked with the model's); an edit that reached the journal unseen fails the run.
    /// Absent, it never reached the journal: retried now, it is accounted for only by a committed
    /// outcome, modelled like any edit (so every later recovery retries it and expects that
    /// command); a refusal or an outcome in doubt leaves it listed (in doubt, modelled too), for
    /// the next reopening to decide. With no map left anywhere, it had nothing to commit to.
    fn account(&mut self, f: &InFlight, evidence: &Journalled) -> Result<bool, String> {
        let s = self.session.as_mut().ok_or("no session")?;
        let map = s.map().map(|m| *m.meta().id.as_bytes());
        let journal = evidence.command(f.id.as_str(), map);
        match (journal, s.invocation_status(&f.id)) {
            (Some(c), InvocationStatus::Committed(said)) if said.get() == c => {
                if self.model.commits.iter().any(|m| m.command == c && m.invocation.as_ref().is_some_and(|i| i.0 == f.id)) {
                    Ok(true)
                } else {
                    Err(format!("{} (in flight when its process ended) reached the journal as command {c} unseen by the model", f.id))
                }
            }
            (None, InvocationStatus::Unknown) if map.is_none() => {
                self.model.lost += 1;
                Ok(true)
            }
            (None, InvocationStatus::Unknown) => {
                let result = submit(&self.r, s, &f.id, "layer.add", f.params.clone());
                let committed = result.as_ref().is_ok_and(|o| o.value["state"] == "committed");
                let delivered = !self.fs.is_crashed();
                self.model.record(s, result, (f.id.clone(), "layer.add", f.params.clone()), delivered)?;
                self.model.lost += usize::from(committed);
                Ok(committed)
            }
            (journal, said) => Err(format!("{} (in flight when its process ended): the journal holds {journal:?}, the session answers {said:?}", f.id)),
        }
    }

    /// A kill point: a fault armed a few operations into a random procedure; if it fired as an
    /// error, half the time a resolve in process first; then a power cut, a reboot, a recovery
    /// (itself a procedure a fault may be armed in, and retried after its own crash) and the check.
    fn kill(&mut self) -> Result<(), String> {
        let which = self.rng.below(10);
        let at = self.fs.ops() + self.rng.below(32);
        let fault = random_fault(&mut self.rng);
        self.fired_seen = self.fs.fired().len();
        self.fs.inject(at, fault);
        if self.session.is_some() {
            self.procedure(which)?;
        }
        let fired = self.faulted();
        self.faults += usize::from(fired);
        if fired
            && !self.fs.is_crashed()
            && self.rng.below(2) == 0
            && let Some(s) = self.session.as_mut()
            && let Ok(settled) = s.resolve()
        {
            self.resolved += settled.len();
            self.model.resolved(&settled);
        }
        self.session = None;
        let outcome = if self.rng.below(2) == 0 { Outcome::LoseUnsynced } else { Outcome::Seeded(self.rng.next_u64()) };
        self.fs.reboot_with(outcome);
        self.kills += 1;
        if self.rng.below(3) == 0 {
            // A fault in the recovery itself, then a clean one.
            self.fs.inject(self.fs.ops() + self.rng.below(40), Fault::Crash);
            let _ = self.reopen();
            self.session = None;
            self.fs.reboot();
        }
        self.reopen_clean()
    }

    /// [`Rig::reopen`] after a reboot (no fault armed), held to [`Rig::accounted`].
    fn reopen_clean(&mut self) -> Result<(), String> {
        self.reopen().and_then(|()| self.accounted())
    }
}

/// What a run did.
#[derive(Debug, Default)]
pub(super) struct Report {
    kills: usize,
    faults: usize,
    unconfirmed: usize,
    retried: usize,
    resolved: usize,
    lost: usize,
}

fn run(seed: u64, commands: usize, kills: usize) -> Result<Report, String> {
    run_in_parts(seed, commands, kills, options().part_bytes)
}

/// [`run`] with patches past `part_bytes` bytes written in parts.
fn run_in_parts(seed: u64, commands: usize, kills: usize, part_bytes: usize) -> Result<Report, String> {
    let mut rig = Rig::in_parts(seed, part_bytes);
    let every = (commands / kills.max(1)).max(1) as u64;
    for step in 0..commands {
        let which = rig.rng.below(9);
        let result = if rig.rng.below(every) == 0 { rig.kill() } else { rig.procedure(which) };
        result
            .and_then(|()| rig.oracle.take().map_or(Ok(()), Err))
            .map_err(|e| format!("seed {seed}, step {step}: {e} (reproduce with FMC_KILL_SEED={seed})"))?;
    }
    rig.kill().map_err(|e| format!("seed {seed}, the last kill: {e}"))?;
    Ok(Report {
        kills: rig.kills,
        faults: rig.faults,
        unconfirmed: rig.model.unconfirmed,
        retried: rig.model.retried,
        resolved: rig.resolved,
        lost: rig.model.lost,
    })
}

/// The seeds to run (`FMC_KILL_SEED` alone, `FMC_KILL_SEEDS` of them, or `default`).
fn seeds(count: &str, default: u64) -> (Vec<u64>, bool) {
    let var = |name: &str| std::env::var(name).ok().map(|v| v.parse::<u64>().unwrap_or_else(|e| panic!("{name}={v}: {e}")));
    match (var("FMC_KILL_SEED"), var(count)) {
        (Some(seed), _) => (vec![seed], false),
        (None, Some(n)) => ((0..n).collect(), n >= default),
        (None, None) => ((0..default).collect(), true),
    }
}

fn limit(secs: u64) -> DeadlineLimit<'static> {
    DeadlineLimit::new(Duration::from_secs(secs)).with_variable("FMC_KILL_TIMEOUT_SECS")
}

/// `kill_test` on the real document: per seed, 300 random P0c edits (and undos, redos, saves,
/// closes and reopenings, resolves) with 12 kill points inside every procedure, under both reboot
/// models; every recovery checked as the module docs say.
#[test]
fn kill_test() {
    let (seeds, coverage) = seeds("FMC_KILL_SEEDS", 4);
    let mut total = Report::default();
    for seed in seeds {
        let report = with_deadline(limit(120), &format!("engine kill test, seed {seed}"), move || run(seed, 300, 12)).unwrap_or_else(|e| panic!("{e}"));
        total.kills += report.kills;
        total.faults += report.faults;
        total.unconfirmed += report.unconfirmed;
        total.retried += report.retried;
        total.resolved += report.resolved;
        total.lost += report.lost;
    }
    eprintln!("engine kill test: {total:?}");
    if coverage {
        assert!(total.faults > 0 && total.retried > 0, "faults fired and recovered invocations were retried: {total:?}");
    }
}

/// A fixed script of edits, saves and rotations, with `fault` armed at operation `step`; at the
/// first failure or crash, a power cut by `outcome`; then (with the user's file deleted when
/// `without_file`) a recovery, checked. Returns how many recovered edits were unconfirmed.
fn faulty_script(step: u64, fault: Fault, outcome: Outcome, without_file: bool) -> Result<usize, String> {
    faulty_script_in_parts(step, fault, outcome, without_file, options().part_bytes).map(|(unconfirmed, _)| unconfirmed)
}

/// [`faulty_script`] with patches past `part_bytes` bytes written in parts; also whether the
/// recovery dropped a torn tail.
fn faulty_script_in_parts(step: u64, fault: Fault, outcome: Outcome, without_file: bool, part_bytes: usize) -> Result<(usize, bool), String> {
    let mut rig = Rig::in_parts(7, part_bytes);
    rig.fs.inject(rig.fs.ops() + step, fault);
    for i in 0..10 {
        if i % 4 == 3 {
            rig.procedure(6)?;
        } else {
            rig.edit()?;
        }
        if !rig.fs.fired().is_empty() {
            break;
        }
    }
    rig.session = None;
    rig.fs.reboot_with(outcome);
    if without_file {
        let _ = rig.fs.dir("user").remove(&Name::new(USER_FILE).unwrap());
        rig.dir.sync().map_err(|e| e.to_string())?;
    }
    rig.reopen_clean()?;
    Ok((rig.model.unconfirmed, rig.torn > 0))
}

/// The operations [`faulty_script`] takes without a fault.
fn script_ops() -> u64 {
    script_ops_in_parts(options().part_bytes)
}

fn script_ops_in_parts(part_bytes: usize) -> u64 {
    let mut rig = Rig::in_parts(7, part_bytes);
    let start = rig.fs.ops();
    for i in 0..10 {
        if i % 4 == 3 { rig.procedure(6).unwrap() } else { rig.edit().unwrap() }
    }
    rig.fs.ops() - start
}

fn faults() -> [Fault; 5] {
    [Fault::Crash, Fault::TornWrite { keep: 40 }, Fault::SyncFails, Fault::RenameFails, Fault::DiskFull]
}

/// Invariant A: an edit reported committed is in every recovery, whatever fails at whatever step
/// (a crash right after each reply included: the power cut follows the step that failed).
#[test]
fn invariant_a_ack_after_registration() {
    let mut unconfirmed = 0;
    for step in 0..script_ops() {
        for fault in faults() {
            for outcome in [Outcome::LoseUnsynced, Outcome::Seeded(step)] {
                unconfirmed += faulty_script(step, fault.clone(), outcome, false).unwrap_or_else(|e| panic!("{fault:?} at step {step}, {outcome:?}: {e}"));
            }
        }
    }
    assert!(unconfirmed > 0, "some recoveries kept edits that were never acknowledged, listed as unconfirmed");
}

/// Invariant B: command ids (the journal's `Seq`s) only increase, across failures, recoveries and
/// sessions, and recovery returns a gap-free prefix of the commands that reached the journal (the
/// model's check fails on a recovered map that is not the map after a prefix).
#[test]
fn invariant_b_contiguous_seq() {
    let mut rig = Rig::new(11);
    let mut last = 0;
    for round in 0..12 {
        for _ in 0..6 {
            rig.edit().unwrap();
        }
        let now = rig.model.commits.last().map_or(0, |c| c.command);
        assert!(now >= last, "round {round}: command ids never go back ({now} after {last})");
        last = now;
        rig.kill().unwrap_or_else(|e| panic!("round {round}: {e}"));
    }
    rig.accounted().unwrap();
}

/// Invariant C: after a crash, retrying every invocation (including ones only the checkpoint
/// remembers, their segments retired by rotation) returns its original result and command id and
/// applies nothing; `invocation.status` says committed.
#[test]
fn invariant_c_exactly_once() {
    let mut rig = Rig::new(3);
    for _ in 0..60 {
        rig.edit().unwrap();
    }
    let commits = rig.model.commits.clone();
    rig.session = None;
    rig.fs.reboot();
    rig.reopen_clean().unwrap();
    assert_eq!(rig.model.retried, commits.iter().filter(|c| c.invocation.is_some()).count(), "every invocation was retried");
    let first_listed = open(&owned(&rig.dir)).unwrap().unwrap().head.watermark.get();
    assert!(commits.first().is_some_and(|c| c.command <= first_listed), "some invocations are only in the checkpoint");
    let s = rig.session.as_ref().unwrap();
    for c in &commits {
        let (id, ..) = c.invocation.as_ref().unwrap();
        assert_eq!(s.invocation_status(id), fantasymapcraft_engine::InvocationStatus::Committed(fantasymapcraft_base::CommandId::new(c.command).unwrap()));
    }
}

/// Invariant D: at every step boundary of edits, saves and rotations, the recovery folder alone
/// recovers every acknowledged edit, with the user's file deleted.
#[test]
fn invariant_d_recoverable_without_user_file() {
    for step in 0..script_ops() {
        faulty_script(step, Fault::Crash, Outcome::Seeded(step), true).unwrap_or_else(|e| panic!("crash at step {step}: {e}"));
    }
}

/// An injected sync failure in a commit makes the edit in doubt: refused as not saved (never
/// success), the map read-only; a resolve, or a recovery after a crash, decides it by its group's
/// presence, and either way nothing acknowledged is lost.
#[test]
fn in_doubt_outcome() {
    let (mut in_doubt, mut committed, mut lost) = (0, 0, 0);
    for (step, fault, recover) in
        (0..40).flat_map(|step| [Fault::SyncFails, Fault::PartialWrite { keep: 10 }].into_iter().flat_map(move |f| [false, true].map(|r| (step, f.clone(), r))))
    {
        {
            let mut rig = Rig::new(5);
            for _ in 0..3 {
                rig.edit().unwrap();
            }
            rig.fs.inject(rig.fs.ops() + step, fault);
            rig.edit_with("layer.add", json!({ "core": "world.land", "name": "In doubt" })).unwrap();
            let s = rig.session.as_mut().unwrap();
            let Some((_, command, _)) = s.in_doubt() else { continue };
            in_doubt += 1;
            let refused = submit(&rig.r, s, &InvocationId::new("late").unwrap(), "layer.add", json!({ "core": "world.land", "name": "Late" }));
            assert!(matches!(refused, Err(ToolError::InDoubt { .. })), "a map with an edit in doubt is read-only: {refused:?}");
            if recover {
                rig.session = None;
                rig.fs.reboot();
                rig.reopen_clean().unwrap_or_else(|e| panic!("step {step}, recovered: {e}"));
            } else {
                let settled = rig.session.as_mut().unwrap().resolve().unwrap();
                match settled.as_slice() {
                    [Settled::Committed(c)] => {
                        assert_eq!(c.command, command);
                        committed += 1;
                    }
                    [Settled::Failed { error: ToolError::NotSaved { .. }, .. }] => lost += 1,
                    other => panic!("step {step}: a resolve decides the edit in doubt: {other:?}"),
                }
                rig.model.resolved(&settled);
                assert_eq!(rig.session.as_ref().unwrap().save_state(), SaveState::Saved);
                rig.edit().unwrap();
                rig.kill().unwrap_or_else(|e| panic!("step {step}, resolved: {e}"));
            }
        }
    }
    eprintln!("in doubt: {in_doubt}, resolved committed: {committed}, resolved lost: {lost}");
    assert!(in_doubt > 0 && committed > 0 && lost > 0, "failed syncs and writes left edits in doubt, and resolves decided them both ways");
}

/// Close with edits admitted and not committed: the barrier commits them all, the final save holds
/// them, and the recovery folder is emptied; a fault anywhere in the close loses nothing (it
/// cancels the close, or the recovery folder or the file has every acknowledged edit).
#[test]
fn close_barrier_terminates() {
    let r = registry();
    let fs = MemFs::new();
    let dir = fs.dir("recovery");
    let mut s = fresh(&dir);
    crate::call(&r, &mut s, "map.new", json!({ "kind": "world" })).unwrap();
    for i in 0..5 {
        crate::admit(&r, &mut s, "layer.add", json!({ "core": "world.land", "name": format!("Behind {i}") })).unwrap();
    }
    let speculative = s.view().0.map(|m| m.semantic_hash().0);
    let closed = s.close(Some(&target(&fs)), &stamp()).unwrap();
    assert!(closed.settled.len() == 5 && closed.settled.iter().all(|c| matches!(c, Settled::Committed(_))), "{closed:?}");
    assert!(closed.recovery == Recovery::Cleared && !closed.discarded, "{closed:?}");
    assert!(open(&owned(&dir)).unwrap().is_none(), "the recovery folder holds no map after a clean close");
    let reopened = Session::from_bundle(&user_file(&fs).unwrap(), Some(look(WORLD_LOOK)), &BundleLimits::default()).unwrap();
    assert_eq!(hash(&reopened), speculative, "the file holds every edit the barrier waited for");

    barrier_sweep(7, "close");
}

/// Faults at every step of procedure `which` (a close, a batch settle) while it holds outcomes it
/// has not returned yet: edits admitted and waiting. A crash anywhere in it ends the process
/// before its aggregate result returns; recovery must list every such committed edit as
/// unconfirmed (the model's check), including after the close's final save mark.
fn barrier_sweep(which: u64, what: &str) {
    let populated = |rig: &mut Rig| {
        for _ in 0..3 {
            rig.edit().unwrap();
        }
        for _ in 0..4 {
            rig.admit_one().unwrap();
        }
    };
    let steps = {
        let mut rig = Rig::new(9);
        populated(&mut rig);
        let start = rig.fs.ops();
        rig.procedure(which).unwrap();
        assert!(rig.pending.is_empty() && rig.model.commits.iter().all(|c| c.acked), "a fault-free {what} settles every admitted edit");
        rig.fs.ops() - start
    };
    let mut undelivered = 0;
    for step in 0..steps {
        for fault in faults() {
            let mut rig = Rig::new(9);
            populated(&mut rig);
            rig.fs.inject(rig.fs.ops() + step, fault.clone());
            rig.fired_seen = rig.fs.fired().len();
            rig.procedure(which).unwrap();
            undelivered += rig.model.commits.iter().filter(|c| !c.acked).count();
            if rig.session.as_ref().is_some_and(|s| s.map().is_some() && s.in_doubt().is_none()) {
                // Cancelled (or reopened): editing goes on.
                rig.edit().unwrap();
            }
            rig.kill().unwrap_or_else(|e| panic!("{fault:?} at {what} step {step}: {e}"));
        }
    }
    assert!(undelivered > 0, "some {what}s committed edits and died before returning them");
}

/// A batch of admitted edits settled together, with a fault at every step: nothing committed and
/// not returned is missing from recovery's unconfirmed list.
#[test]
fn settle_batch_faults_lose_no_undelivered_outcome() {
    barrier_sweep(8, "batch settle");
}

/// Save, then open the file again: the same map, and edits continue after its high water.
#[test]
fn save_then_reopen_round_trips() {
    let mut rig = Rig::new(21);
    for _ in 0..12 {
        rig.edit().unwrap();
    }
    let saved = rig.session.as_mut().unwrap().save_to(&target(&rig.fs), &stamp()).unwrap();
    assert!(saved.notices.is_empty(), "{saved:?}");
    let s = Session::from_bundle(&user_file(&rig.fs).unwrap(), Some(look(WORLD_LOOK)), &BundleLimits::default()).unwrap();
    assert_eq!(hash(&s), hash(rig.session.as_ref().unwrap()), "the file is the committed map");
    let mut s = s.with_packs([test_pack()]);
    let other = MemFs::new();
    s.attach(owned(&other.dir("recovery")), options()).unwrap();
    let out = crate::call(&rig.r, &mut s, "layer.add", json!({ "core": "world.land", "name": "After" })).unwrap();
    assert!(out.value["command"].as_u64().unwrap() > saved.watermark, "edits continue after the file's high water");
}

/// R5 V3b (C10): a title change is journalled as `MapTitle`, and so are its undo and redo, each
/// back to the title exactly as it was stored: spaced (as `map.new` keeps one) or empty (as a file
/// may hold one), never trimmed. Crashed after each step of set, undo, redo and undo, the recovery
/// folder alone gives the title and the map of that step: from the journal's records, and with a
/// rotation after every commit, from its checkpoint.
#[test]
fn a_title_change_and_its_undo_recover_from_the_recovery_folder() {
    let r = registry();
    // Longer than a part's own header, so that a small limit writes them in parts.
    let (old, new) = (format!("  Old  map {}", "of the old lands ".repeat(6)), format!("Named {}", "after them ".repeat(8).trim()));
    let script =
        [("map.set_title", json!({ "title": format!(" {new} ") })), ("history.undo", json!({})), ("history.redo", json!({})), ("history.undo", json!({}))];
    let mut recovered = 0;
    for stored in [old.as_str(), ""] {
        for (rotate_records, part_bytes) in [(options().rotate_records, options().part_bytes), (1, options().part_bytes), (options().rotate_records, 0)] {
            for steps in 1..=script.len() {
                let (fs, mut bk) = (MemFs::new(), fantasymapcraft_doc::Bookkeeping::default());
                let dir = fs.dir("recovery");
                let map = crate::new_map(fantasymapcraft_doc::MapKind::World, &mut bk).with_title(stored).unwrap();
                let mut s = Session::with_map(map, Some(look(WORLD_LOOK))).unwrap().with_packs([test_pack()]);
                s.attach(owned(&dir), DurableOptions { rotate_records, part_bytes, ..options() }).unwrap();
                let before = hash(&s);
                for (name, params) in &script[..steps] {
                    crate::call(&r, &mut s, name, params.clone()).unwrap();
                }
                let (title, after) = (s.map().unwrap().meta().title.clone(), hash(&s));
                let undone = steps % 2 == 0;
                assert_eq!((title.as_str(), after == before), (if undone { stored } else { new.as_str() }, undone), "{stored:?} after {steps} steps");
                drop(s);
                fs.reboot();
                let left = Session::left_in(&owned(&dir), &BundleLimits::default()).unwrap().unwrap();
                assert_eq!(
                    (&left.title, left.kind),
                    (&title, fantasymapcraft_doc::MapKind::World),
                    "{stored:?} after {steps} steps, told without recovering it"
                );
                let (s, _) = Session::recover(owned(&dir), Some(look(WORLD_LOOK)), options()).unwrap();
                assert_eq!(s.map().unwrap().meta().title, title, "{stored:?} after {steps} steps, rotating every {rotate_records}: the title exactly");
                assert_eq!(hash(&s), after, "{stored:?} after {steps} steps: the same map");
                recovered += 1;
            }
        }
    }
    assert_eq!(recovered, 24);
}

/// A person tells the maps a crash left from each other by their names and by when they were last edited, before any of them is
/// recovered: from the journal alone for a map made there, and from a checkpoint once the journal was rotated.
#[test]
fn a_folder_tells_which_map_it_holds_and_when_it_was_last_edited() {
    let r = registry();
    for (rotate_records, part_bytes) in [(options().rotate_records, options().part_bytes), (1, options().part_bytes), (options().rotate_records, 40)] {
        let (fs, clock) = (MemFs::new(), Arc::new(TestClock(AtomicI64::new(1_000))));
        let dir = fs.dir("recovery");
        let told = || Session::left_in(&owned(&dir), &BundleLimits::default()).unwrap();
        assert_eq!(told(), None);
        let mut s = fresh_with(&dir, DurableOptions { rotate_records, part_bytes, ..options_at(clock.clone()) });
        crate::call(&r, &mut s, "map.new", json!({ "kind": "world", "title": "Old" })).unwrap();
        let before = told().unwrap();
        clock.0.store(9_000, Ordering::SeqCst);
        crate::call(&r, &mut s, "layer.add", json!({ "core": "world.land", "name": "More" })).unwrap();
        let after = told().unwrap();
        assert_eq!((before.title.as_str(), after.title.as_str()), ("Old", "Old"));
        assert_eq!((before.edited_ms, after.edited_ms), (1_000, 9_000), "rotating every {rotate_records}");
        // A clock set back makes no edit older: not in this session, nor in one that goes on from it.
        clock.0.store(5_000, Ordering::SeqCst);
        crate::call(&r, &mut s, "layer.add", json!({ "core": "world.land", "name": "Third" })).unwrap();
        assert_eq!(told().unwrap().edited_ms, 9_000, "rotating every {rotate_records}");
        drop(s);
        let (s, _) = Session::recover(owned(&dir), Some(look(WORLD_LOOK)), DurableOptions { rotate_records: 1, ..options_at(clock.clone()) }).unwrap();
        crate::call(&r, &mut s.with_packs([test_pack()]), "layer.add", json!({ "core": "world.land", "name": "Fourth" })).unwrap();
        assert_eq!(told().unwrap().edited_ms, 9_000, "after a recovery, rotated");
    }
}

/// One writer per map: a second session, in this process or another, cannot take a recovery
/// folder that a session holds, and can once it is released.
#[test]
fn lock_refuses_a_second_writer() {
    let fs = MemFs::new();
    let dir = fs.dir("recovery");
    let first = fresh(&dir);
    let refused = Session::recover(owned(&dir), None, options()).map(drop);
    assert_eq!(refused, Err(ToolError::Locked), "a second session is refused");
    let mut other = Session::new();
    assert_eq!(other.attach(owned(&dir), options()).map(drop), Err(ToolError::Locked));
    drop(first);
    assert!(Session::recover(owned(&dir), None, options()).is_ok(), "the folder is free once its session is gone");

    let root = fantasymapcraft_testkit::kill::process::temp_folder("engine-lock", 0, &["recovery"]).unwrap();
    let native = || OwnedDir::new(Box::new(fantasymapcraft_platform::fs::NativeDir::open(root.0.join("recovery")).unwrap()));
    let mut held = Session::new();
    held.attach(native(), options()).unwrap();
    assert_eq!(Session::recover(native(), None, options()).map(drop), Err(ToolError::Locked), "the native lock refuses a second writer");
}

/// The child of [`kill_test_real_process`]: runs only when the parent starts this test binary
/// again with `FMC_ENGINE_CHILD` set to its folder.
#[test]
fn kill_test_real_process_child() {
    let (Ok(root), Ok(seed)) = (std::env::var("FMC_ENGINE_CHILD"), std::env::var("FMC_ENGINE_CHILD_SEED")) else { return };
    let report = fantasymapcraft_testkit::kill::process::report;
    let seed: u64 = seed.parse().unwrap();
    let dir = || OwnedDir::new(Box::new(fantasymapcraft_platform::fs::NativeDir::open(&root).unwrap()));
    // The test harness may print its own text before this line, on the same line: a line to
    // lose, so `started` arrives whole.
    report("begin");
    match child_script(dir, seed, u64::MAX, &mut |line| report(line)) {
        Ok(()) => report("done"),
        Err(e) => report(&format!("error {e}")),
    }
}

/// The most edits a child makes: more than it can make before it is killed.
const CHILD_EDITS: u64 = 3000;

fn hex(h: Hash) -> String {
    h.map_or("none".to_string(), |h| h.iter().map(|b| format!("{b:02x}")).collect())
}

/// The script a child runs, and the parent replays: continue the folder (or start one), then
/// `edits` edits from `seed`, telling `say` `started` and then each acknowledged command.
/// The replay stops once it has acknowledged a command at or past `until`.
fn child_script(dir: impl Fn() -> OwnedDir, seed: u64, until: u64, say: &mut dyn FnMut(&str)) -> Result<(), String> {
    let r = registry();
    let mut s = match open(&dir()).map_err(|e| e.to_string())? {
        Some(_) => Session::recover(dir(), Some(look(WORLD_LOOK)), options()).map_err(|e| e.to_string())?.0.with_packs([test_pack()]),
        None => {
            let mut s = Session::new().with_look(look(WORLD_LOOK)).with_packs([test_pack()]);
            s.attach(dir(), options()).map_err(|e| e.to_string())?;
            s
        }
    };
    say("started");
    say(&format!("initial {}", hex(hash(&s))));
    let mut rng = Rng(seed);
    for i in 0..CHILD_EDITS {
        let (name, params) = edit(&mut rng, s.map().is_some());
        let id = InvocationId::new(format!("c{seed}-{i}")).ok_or("an id")?;
        if let Ok(out) = submit(&r, &mut s, &id, name, params)
            && let Some(command) = out.value["command"].as_u64()
        {
            say(&format!("ack {command} {}", hex(hash(&s))));
            if command >= until {
                break;
            }
        }
    }
    Ok(())
}

/// The restated HP-11 test on the real document with a real process: a child edits a native
/// recovery folder and is killed at a random moment; the parent replays the same script on a copy
/// of the folder the child started from, recovers the folder the child left, and checks that every
/// command the child reported acknowledged is recovered, with the replay's map at the recovered
/// command.
#[test]
fn kill_test_real_process() {
    use fantasymapcraft_testkit::kill::process::{ChildRun, kill_child, no_child_starts, snapshot, temp_folder};
    let (seeds, coverage) = seeds("FMC_KILL_PROCESS_SEEDS", 2);
    let (mut editing, mut starting) = (0, 0);
    let exe = std::env::current_exe().unwrap();
    let test = format!("{}::kill_test_real_process_child", module_path!().split_once("::").map_or("", |(_, m)| m));
    for seed in seeds {
        let (exe, test) = (exe.clone(), test.clone());
        let report = with_deadline(limit(180), &format!("engine process kill test, seed {seed}"), move || {
            let root = temp_folder("engine-kill", seed, &["recovery"]).unwrap();
            let path = root.0.join("recovery");
            let native = || OwnedDir::new(Box::new(fantasymapcraft_platform::fs::NativeDir::open(&path).unwrap()));
            let mut rng = Rng(seed);
            let (mut killed_editing, mut killed_starting) = (0, 0);
            for round in 0..6 {
                let child_seed = rng.next_u64();
                let fs = MemFs::new();
                snapshot(&path, &fs, "copy").unwrap();
                let env = [("FMC_ENGINE_CHILD", path.display().to_string()), ("FMC_ENGINE_CHILD_SEED", child_seed.to_string())];
                let ChildRun { lines, errors, ended, finished } = kill_child(&exe, &test, &env, &mut rng, Duration::from_millis(400)).unwrap();
                let case = format!("seed {seed}, round {round}");
                assert!(!lines.iter().any(|l| l.starts_with("error")), "{case}: the child failed: {lines:?}\n{errors}");
                assert!(!ended || finished, "{case}: the child ended without finishing (did --exact {test} match?)\n{errors}");
                let acks: Vec<(u64, String)> = lines
                    .iter()
                    .filter_map(|l| l.strip_prefix("ack "))
                    .filter_map(|l| l.split_once(' ').and_then(|(c, h)| Some((c.parse().ok()?, h.to_string()))))
                    .collect();
                // Killed after it reported starting and an acknowledged edit: killed while editing.
                killed_editing += usize::from(!ended && lines.iter().any(|l| l == "started") && !acks.is_empty());
                killed_starting += usize::from(!ended && !lines.iter().any(|l| l == "started"));
                if open(&native()).unwrap_or_else(|e| panic!("{case}: reading the folder: {e}")).is_none() {
                    // Killed while starting, before its folder held a map (`HEAD`): nothing to
                    // recover. Right only if no map was ever published there (the snapshot the
                    // child started from had none) and the child acknowledged nothing.
                    let before = open(&owned(&fs.dir("copy"))).unwrap_or_else(|e| panic!("{case}: reading the snapshot: {e}"));
                    assert!(before.is_none(), "{case}: the child lost the map its folder held");
                    assert!(
                        !ended && !lines.iter().any(|l| l == "started") && acks.is_empty(),
                        "{case}: a child that started left no map to recover: {lines:?}"
                    );
                    continue;
                }
                // No child of this binary (the other process kill test's) may start while this
                // process holds the folder's lock: it would keep it held past `drop(s)` until its
                // exec, and the next round's child or recovery could be refused it (issue 191).
                // The session is dropped at once, so the other test's children wait only for this.
                let no_children = no_child_starts();
                let (s, rec) = Session::recover(native(), Some(look(WORLD_LOOK)), options()).unwrap_or_else(|e| panic!("{case}: recovery: {e}"));
                let recovered = hex(hash(&s));
                drop(s);
                drop(no_children);
                let replay_dir = fs.dir("copy");
                let mut replayed = Vec::new();
                child_script(|| owned(&replay_dir), child_seed, rec.last, &mut |l| replayed.push(l.to_string())).unwrap();
                let initial = replayed.iter().find_map(|l| l.strip_prefix("initial ")).unwrap_or("none").to_string();
                let replayed: Vec<(u64, String)> = replayed
                    .iter()
                    .filter_map(|l| l.strip_prefix("ack "))
                    .filter_map(|l| l.split_once(' ').and_then(|(c, h)| Some((c.parse().ok()?, h.to_string()))))
                    .collect();
                assert!(acks.len() <= replayed.len() && acks.iter().zip(&replayed).all(|(a, b)| a == b), "{case}: the replay is the child's script");
                assert!(acks.last().is_none_or(|(c, _)| *c <= rec.last), "{case}: every acknowledged command is recovered");
                let want = replayed.iter().rev().find(|(c, _)| *c <= rec.last).map_or(&initial, |(_, h)| h);
                assert_eq!(&recovered, want, "{case}: the recovered map is the replay's at command {}", rec.last);
            }
            eprintln!("engine process kill test, seed {seed}: {killed_editing} children killed while editing, {killed_starting} while starting");
            (killed_editing, killed_starting)
        });
        editing += report.0;
        starting += report.1;
    }
    eprintln!("engine process kill test: {editing} killed while editing, {starting} while starting");
    if coverage {
        assert!(editing > 0, "children were killed while editing: after they reported starting and an acknowledged edit");
    }
}

/// The deduplication lifetime outlives a clean close by 24 hours (§3.2): commit, close, open the
/// file again into the map's folder, retry: the original result, nothing applied twice. Once the
/// wall clock passes 24 hours, the id is new and applies.
#[test]
fn a_retry_after_close_and_reopen_returns_the_original_outcome_until_expiry() {
    let clock = Arc::new(TestClock(AtomicI64::new(1_800_000_000_000)));
    let fs = MemFs::new();
    let dir = fs.dir("recovery");
    let r = registry();
    let mut s = Session::new().with_look(look(WORLD_LOOK)).with_packs([test_pack()]);
    s.attach(owned(&dir), options_at(clock.clone())).unwrap();
    crate::call(&r, &mut s, "map.new", json!({ "kind": "world" })).unwrap();
    let id = InvocationId::new("kept").unwrap();
    let params = json!({ "core": "world.land", "name": "Once" });
    let original = submit(&r, &mut s, &id, "layer.add", params.clone()).unwrap();
    s.close(Some(&target(&fs)), &stamp()).unwrap();
    assert!(open(&owned(&dir)).unwrap().is_none(), "the map left its recovery folder");
    // The folder is spent once a retry can no longer be answered from it, and never while it holds a map.
    let spent = || fantasymapcraft_engine::folder_is_spent(&dir, clock.0.load(Ordering::SeqCst) + fantasymapcraft_engine::KEEP_MS);
    assert!(spent() && !fantasymapcraft_engine::folder_is_spent(&dir, clock.0.load(Ordering::SeqCst)));

    let reopen = || {
        let mut s = Session::from_bundle(&user_file(&fs).unwrap(), Some(look(WORLD_LOOK)), &BundleLimits::default()).unwrap().with_packs([test_pack()]);
        assert!(s.attach(owned(&dir), options_at(clock.clone())).unwrap().notices.is_empty());
        s
    };
    let mut s = reopen();
    let before = hash(&s);
    let again = submit(&r, &mut s, &id, "layer.add", params.clone()).unwrap();
    assert_eq!(again.value, original.value, "a retry after close and reopen returns the original result");
    assert_eq!(hash(&s), before, "and applies nothing");
    let other = submit(&r, &mut s, &id, "layer.add", json!({ "core": "world.land", "name": "Other" }));
    assert!(matches!(other, Err(ToolError::InvocationReused { .. })), "other parameters under the id are refused: {other:?}");
    // A crash now: recovery still knows the kept ledger.
    drop(s);
    fs.reboot();
    assert!(!spent(), "it holds a map");
    let (mut s, _) = Session::recover(owned(&dir), Some(look(WORLD_LOOK)), options_at(clock.clone())).unwrap();
    let s_before = hash(&s);
    let s_again = submit(&r, &mut s, &id, "layer.add", params.clone()).unwrap();
    assert_eq!((s_again.value, hash(&s)), (original.value.clone(), s_before), "after a crash too");
    s.close(Some(&target(&fs)), &stamp()).unwrap();

    clock.0.fetch_add(fantasymapcraft_engine::KEEP_MS, Ordering::SeqCst);
    let mut s = reopen();
    let before = hash(&s);
    let fresh = submit(&r, &mut s, &id, "layer.add", params).unwrap();
    assert!(fresh.value["command"] != original.value["command"] && hash(&s) != before, "after 24 hours the id is new and applies");
}

/// A saved map whose file could not be seen at its close stays in its recovery folder with a note of that file. It goes from there
/// only for that very content, whether the host sees the file again or it is opened, and never once the map was worked on since;
/// requests are answered as after any clean close.
#[test]
fn a_map_kept_because_its_file_was_out_of_sight_goes_once_the_file_is_seen_again() {
    use fantasymapcraft_engine::{InFile, LeftNote, Recovery};
    let r = registry();
    let id = InvocationId::new("kept").unwrap();
    let params = json!({ "core": "world.land", "name": "Once" });
    let kept = |edit_after_the_save: bool| {
        let fs = MemFs::new();
        let dir = fs.dir("recovery");
        let mut s = fresh(&dir);
        crate::call(&r, &mut s, "map.new", json!({ "kind": "world" })).unwrap();
        submit(&r, &mut s, &id, "layer.add", params.clone()).unwrap();
        let file = InFile { path: USER_FILE.into(), digest: s.save_to(&target(&fs), &stamp()).unwrap().digest };
        if edit_after_the_save {
            crate::call(&r, &mut s, "layer.add", json!({ "core": "world.land", "name": "Not saved" })).unwrap();
        }
        assert_eq!(s.close_keeping(&file, &stamp()).unwrap().recovery, Recovery::Kept);
        fs.reboot();
        (fs, dir, file)
    };
    let holds = |dir: &MemDir| open(&owned(dir)).unwrap().is_some();
    let from_file = |fs: &MemFs| Session::from_bundle(&user_file(fs).unwrap(), Some(look(WORLD_LOOK)), &BundleLimits::default()).unwrap();

    let (_, dir, file) = kept(false);
    assert_eq!(Session::left_note(&owned(&dir)), Some(LeftNote { file: file.clone(), declined: false }));
    Session::decline_left(&owned(&dir)).unwrap();
    assert!(Session::left_note(&owned(&dir)).is_some_and(|n| n.declined) && holds(&dir), "left, not lost");
    assert!(!Session::clear_left(&owned(&dir), &[7; 32], &options()).unwrap() && holds(&dir), "the file holds something else");
    assert!(Session::clear_left(&owned(&dir), &file.digest, &options()).unwrap() && !holds(&dir));

    // Opened again, the file is what the folder keeps: no more is asked, and a repeated request is answered.
    let (fs, dir, _) = kept(false);
    let mut s = from_file(&fs);
    s.attach(owned(&dir), options()).unwrap();
    let before = hash(&s);
    submit(&r, &mut s, &id, "layer.add", params.clone()).unwrap();
    assert_eq!(hash(&s), before, "it was applied before");

    // Work the file does not have.
    let (fs, dir, _) = kept(true);
    assert_eq!(Session::left_note(&owned(&dir)), None, "not all of it was saved");
    assert!(from_file(&fs).attach(owned(&dir), options()).is_err() && holds(&dir));
    let (fs, dir, file) = kept(false);
    let (mut s, _) = Session::recover(owned(&dir), Some(look(WORLD_LOOK)), options()).unwrap();
    crate::call(&r, &mut s, "layer.add", json!({ "core": "world.land", "name": "Since" })).unwrap();
    drop(s);
    fs.reboot();
    assert_eq!(Session::left_note(&owned(&dir)), None, "worked on since");
    assert!(!Session::clear_left(&owned(&dir), &file.digest, &options()).unwrap());
    assert!(from_file(&fs).attach(owned(&dir), options()).is_err() && holds(&dir));
}

/// #175: `layer.move` takes a group with all that is in it, and no layer to a place between those of a group it is not in. An older
/// program's journal, whose edits left a group's layers apart, is recovered with them together, and what is done after that is
/// recovered too.
#[test]
fn a_journal_that_left_a_groups_layers_apart_is_recovered_with_them_together() {
    use fantasymapcraft_doc::{CoreKind, LayerId};
    use fantasymapcraft_format::{Build, Patch};
    use fantasymapcraft_journal::{Group, Kind, Writer};
    let names = |s: &Session| s.map().unwrap().layer(CoreKind::WorldLand).unwrap().nodes.iter().skip(1).map(|n| n.name.clone()).collect::<Vec<_>>();
    let mut rig = Rig::new(29);
    rig.edit_with("map.new", json!({ "kind": "world" })).unwrap();
    let r = registry();
    let mut id = |name: &str, params: Value| crate::call(&r, rig.session.as_mut().unwrap(), name, params).unwrap().value["ids"]["layer"].as_u64();
    let group = id("layer.add", json!({ "core": "world.land", "name": "Isles", "group": true })).unwrap();
    let north = id("layer.add", json!({ "core": "world.land", "name": "North", "parent": group })).unwrap();
    let shoals = id("layer.add", json!({ "core": "world.land", "name": "Shoals" })).unwrap();
    let s = rig.session.as_mut().unwrap();
    assert!(crate::call(&rig.r, s, "layer.move", json!({ "layer": shoals, "to": 2 })).is_err(), "between the group and what is in it");
    assert!(crate::call(&rig.r, s, "layer.move", json!({ "layer": north, "to": 3 })).is_err(), "out of its group");
    crate::call(&rig.r, s, "layer.move", json!({ "layer": group, "to": 2 })).unwrap();
    assert_eq!(names(s), ["Shoals", "Isles", "North"]);
    crate::call(&rig.r, s, "layer.move", json!({ "layer": group, "to": 1 })).unwrap();

    // Two layers more in the group, on top of the list, as an older program added them, and the first moved within it.
    let (floor, raw) = (s.map().unwrap().max_id().unwrap().raw(), |id: u64| LayerId(fantasymapcraft_base::ObjectId::from_raw(id).unwrap()));
    let record = |patch: Patch| (Kind::app(Kind::FIRST_APP + 1).unwrap(), patch.encode(Build::CURRENT).unwrap());
    let add = |n: u64, name: &str| {
        record(Patch::NodeAdd { core: CoreKind::WorldLand, parent: Some(raw(group)), name: name.into(), group: false, id: raw(floor + n) })
    };
    rig.session = None;
    rig.fs.reboot();
    let opened = open(&owned(&rig.dir)).unwrap().unwrap();
    let mut writer = Writer::start(owned(&rig.dir), &opened).unwrap();
    let header = (Kind::app(Kind::FIRST_APP).unwrap(), json!({ "tool": "layer.add", "tx": 90, "delivered": 0, "at": 0 }).to_string().into_bytes());
    let records = [header, add(1, "South"), add(2, "East"), record(Patch::NodeMove { id: raw(floor + 2), to: 4 })];
    writer.submit(records.into_iter().fold(Group::new(None), |g, (kind, payload)| g.record(kind, payload))).unwrap();
    writer.commit().unwrap();
    drop(writer);

    let recover = |rig: &Rig| Session::recover(owned(&rig.dir), Some(look(WORLD_LOOK)), options()).unwrap().0.with_packs([test_pack()]);
    let mut s = recover(&rig);
    assert_eq!(names(&s), ["Shoals", "Isles", "North", "East", "South"]);
    assert_eq!(s.regrouped(), None, "nothing is drawn on them");
    crate::call(&rig.r, &mut s, "layer.move", json!({ "layer": shoals, "to": 5 })).unwrap();
    assert_eq!(names(&s), ["Isles", "North", "East", "South", "Shoals"]);
    let last = hash(&s);
    drop(s);
    rig.fs.reboot();
    assert_eq!(hash(&recover(&rig)), last);
}

/// The relation of the user's file to the recovered map survives the rotation that retires the
/// save's mark: the checkpoint carries the last save.
#[test]
fn recovery_reports_the_last_save_after_rotation() {
    let mut rig = Rig::new(13);
    rig.edit_with("map.new", json!({ "kind": "world" })).unwrap();
    for _ in 0..4 {
        rig.edit_with("layer.add", json!({ "core": "world.land", "name": "Before" })).unwrap();
    }
    let saved = rig.session.as_mut().unwrap().save_to(&target(&rig.fs), &stamp()).unwrap();
    for i in 0..40 {
        rig.edit_with("layer.set_visible", json!({ "core": "world.water", "on": i % 2 == 0 })).unwrap();
    }
    rig.session = None;
    rig.fs.reboot();
    let first_listed = open(&owned(&rig.dir)).unwrap().unwrap().head.watermark.get();
    assert!(first_listed > saved.watermark, "rotation retired the save's mark");
    let (_, rec) = Session::recover(owned(&rig.dir), Some(look(WORLD_LOOK)), options()).unwrap();
    assert_eq!(rec.saved_at, Some(saved.watermark), "recovery still knows the last save");
}

/// R5 V3c2 (C4's snapshot identity): a save's snapshot, written after later commits, holds the
/// map as it was taken, not the session's newer one; only marked once written, it is what recovery
/// reports as the last save.
#[test]
fn a_save_snapshot_holds_the_map_it_was_taken_of() {
    let mut rig = Rig::new(31);
    rig.edit_with("map.new", json!({ "kind": "world" })).unwrap();
    rig.edit_with("layer.add", json!({ "core": "world.land", "name": "Before" })).unwrap();
    let taken = hash(rig.session.as_ref().unwrap());
    let snapshot = rig.session.as_mut().unwrap().save_snapshot().unwrap();
    for _ in 0..3 {
        rig.edit_with("layer.add", json!({ "core": "world.land", "name": "After" })).unwrap();
    }
    assert_ne!(hash(rig.session.as_ref().unwrap()), taken, "the session moved on");
    let written = snapshot.write(&target(&rig.fs), &stamp()).unwrap();
    drop(snapshot);
    let file = Session::from_bundle(&user_file(&rig.fs).unwrap(), Some(look(WORLD_LOOK)), &BundleLimits::default()).unwrap();
    assert_eq!(hash(&file), taken, "the file holds the map as the snapshot took it");
    let saved = rig.session.as_mut().unwrap().mark_saved(written).unwrap();
    assert!(saved.notices.is_empty(), "{saved:?}");
    rig.session = None;
    rig.fs.reboot();
    let (_, rec) = Session::recover(owned(&rig.dir), Some(look(WORLD_LOOK)), options()).unwrap();
    assert_eq!(rec.saved_at, Some(written.watermark()), "the mark is the snapshot's");
}

/// R5 V3c2 (C4's no stale completion): two snapshots written, then marked newest first: the older
/// mark does not take the journal's last save back.
#[test]
fn an_older_save_mark_never_replaces_a_newer_one() {
    let mut rig = Rig::new(32);
    rig.edit_with("map.new", json!({ "kind": "world" })).unwrap();
    let older = rig.session.as_mut().unwrap().save_snapshot().unwrap();
    rig.edit_with("layer.add", json!({ "core": "world.land", "name": "Between" })).unwrap();
    let newer = rig.session.as_mut().unwrap().save_snapshot().unwrap();
    assert!(newer.watermark() > older.watermark());
    let older = older.write(&target(&rig.fs), &stamp()).unwrap();
    let newer = newer.write(&target(&rig.fs), &stamp()).unwrap();
    let s = rig.session.as_mut().unwrap();
    s.mark_saved(newer).unwrap();
    s.mark_saved(older).unwrap();
    rig.session = None;
    rig.fs.reboot();
    let (_, rec) = Session::recover(owned(&rig.dir), Some(look(WORLD_LOOK)), options()).unwrap();
    assert_eq!(rec.saved_at, Some(newer.watermark()), "the last save stays the newer one");
}

/// R5 V3c2 (C4's snapshot identity): a write of one map is not marked as a save of another: the
/// mark is refused and nothing is recorded.
#[test]
fn a_save_mark_for_another_map_is_refused() {
    let mut rig = Rig::new(33);
    rig.edit_with("map.new", json!({ "kind": "world" })).unwrap();
    let written = rig.session.as_mut().unwrap().save_snapshot().unwrap().write(&target(&rig.fs), &stamp()).unwrap();
    let fs = MemFs::new();
    let dir = fs.dir("recovery");
    let mut other = Session::new().with_look(look(WORLD_LOOK)).with_packs([test_pack()]).with_nonce([9; 16]);
    other.attach(owned(&dir), options()).unwrap();
    crate::call(&rig.r, &mut other, "map.new", json!({ "kind": "world" })).unwrap();
    assert_ne!(other.map().unwrap().meta().id, written.map_id());
    assert!(other.mark_saved(written).is_err(), "another map's write is refused");
    drop(other);
    fs.reboot();
    let (_, rec) = Session::recover(owned(&dir), Some(look(WORLD_LOOK)), options()).unwrap();
    assert_eq!(rec.saved_at, None, "nothing was recorded");
}

/// R5 V3c2 (C4's snapshot identity, Codex review 2): the same map reopened from its file in
/// another session, edited differently past the old session's watermark: that session's write is
/// still refused, so no save of another history is marked.
#[test]
fn a_save_mark_from_another_session_of_the_same_map_is_refused() {
    let mut rig = Rig::new(34);
    rig.edit_with("map.new", json!({ "kind": "world" })).unwrap();
    rig.edit_with("layer.add", json!({ "core": "world.land", "name": "First" })).unwrap();
    rig.session.as_mut().unwrap().save_to(&target(&rig.fs), &stamp()).unwrap();
    let file = user_file(&rig.fs).unwrap();
    for _ in 0..3 {
        rig.edit_with("layer.add", json!({ "core": "world.land", "name": "Old" })).unwrap();
    }
    let written = rig.session.as_mut().unwrap().save_snapshot().unwrap().write(&target(&rig.fs), &stamp()).unwrap();
    let fs = MemFs::new();
    let dir = fs.dir("recovery");
    let mut other = Session::from_bundle(&file, Some(look(WORLD_LOOK)), &BundleLimits::default()).unwrap().with_packs([test_pack()]);
    other.attach(owned(&dir), options()).unwrap();
    assert_eq!(other.map().unwrap().meta().id, written.map_id(), "the same map");
    for _ in 0..5 {
        crate::call(&rig.r, &mut other, "layer.add", json!({ "core": "world.water", "name": "New" })).unwrap();
    }
    let last = crate::call(&rig.r, &mut other, "layer.add", json!({ "core": "world.water", "name": "New" })).unwrap();
    assert!(last.value["command"].as_u64().unwrap() >= written.watermark(), "past the old watermark");
    assert!(other.mark_saved(written).is_err(), "another session's write is refused");
    drop(other);
    fs.reboot();
    let (_, rec) = Session::recover(owned(&dir), Some(look(WORLD_LOOK)), options()).unwrap();
    assert_eq!(rec.saved_at, None, "nothing was recorded");
}

/// R5 V3c2 (Codex verify): a clone is an independent history: edited apart from the attached
/// session it was cloned from, its write is refused there, even once the original has gone past
/// its watermark, so the original's journal never records a save of the clone's content.
#[test]
fn a_save_mark_from_a_divergent_clone_is_refused() {
    let mut rig = Rig::new(35);
    rig.edit_with("map.new", json!({ "kind": "world" })).unwrap();
    let mut clone = rig.session.as_ref().unwrap().clone();
    for _ in 0..2 {
        crate::call(&rig.r, &mut clone, "layer.add", json!({ "core": "world.water", "name": "Clone" })).unwrap();
    }
    let written = clone.save_snapshot().unwrap().write(&target(&rig.fs), &stamp()).unwrap();
    for _ in 0..4 {
        rig.edit_with("layer.add", json!({ "core": "world.land", "name": "Original" })).unwrap();
    }
    let s = rig.session.as_mut().unwrap();
    assert_eq!(s.map().unwrap().meta().id, written.map_id(), "the same map");
    assert_ne!(hash(s), hash(&clone), "the histories diverged");
    assert!(s.mark_saved(written).is_err(), "the clone's write is refused on the original");
    rig.session = None;
    rig.fs.reboot();
    let (_, rec) = Session::recover(owned(&rig.dir), Some(look(WORLD_LOOK)), options()).unwrap();
    assert_eq!(rec.saved_at, None, "nothing was recorded");
}

/// A clean close of map `nonce` in `dir` at `clock`'s time, committing `ids` (each a new layer):
/// returns their original outcomes.
fn closed_with(fs: &MemFs, dir: &MemDir, clock: &Arc<TestClock>, nonce: u8, ids: &[&str]) -> Vec<Value> {
    let r = registry();
    let mut s = Session::new().with_look(look(WORLD_LOOK)).with_packs([test_pack()]).with_nonce([nonce; 16]);
    s.attach(owned(dir), options_at(clock.clone())).unwrap();
    crate::call(&r, &mut s, "map.new", json!({ "kind": "world" })).unwrap();
    let outs = ids
        .iter()
        .map(|id| submit(&r, &mut s, &InvocationId::new(*id).unwrap(), "layer.add", json!({ "core": "world.land", "name": *id })).unwrap().value)
        .collect();
    s.close(Some(&target(fs)), &stamp()).unwrap();
    outs
}

/// The map in the user's file, opened again into `dir` at `clock`'s time, with the notices.
fn reopened(fs: &MemFs, dir: &MemDir, clock: &Arc<TestClock>) -> (Session, Vec<fantasymapcraft_base::Message>) {
    let mut s = Session::from_bundle(&user_file(fs).unwrap(), Some(look(WORLD_LOOK)), &BundleLimits::default()).unwrap().with_packs([test_pack()]);
    let notices = s.attach(owned(dir), options_at(clock.clone())).unwrap().notices;
    (s, notices)
}

fn kept_status(s: &Session, id: &str) -> bool {
    matches!(s.invocation_status(&InvocationId::new(id).unwrap()), fantasymapcraft_engine::InvocationStatus::Committed(_))
}

/// A kept ledger is its map's: another map attached to the same folder ignores it, says so, and
/// applies a request with the same id and parameters as new.
#[test]
fn a_kept_ledger_answers_only_its_own_map() {
    let clock = Arc::new(TestClock(AtomicI64::new(1_800_000_000_000)));
    let fs = MemFs::new();
    let dir = fs.dir("recovery");
    let original = closed_with(&fs, &dir, &clock, 1, &["same"]);
    // Map B, made elsewhere and saved, opened into map A's folder.
    let other = MemFs::new();
    closed_with(&other, &other.dir("recovery"), &clock, 2, &[]);
    let r = registry();
    let mut b = Session::from_bundle(&user_file(&other).unwrap(), Some(look(WORLD_LOOK)), &BundleLimits::default()).unwrap().with_packs([test_pack()]);
    let notices = b.attach(owned(&dir), options_at(clock.clone())).unwrap().notices;
    assert!(!notices.is_empty(), "attaching another map to the folder says its kept ledger is not used");
    let before = hash(&b);
    let out = submit(&r, &mut b, &InvocationId::new("same").unwrap(), "layer.add", json!({ "core": "world.land", "name": "same" })).unwrap();
    assert!(out.value["command"] != original[0]["command"] && hash(&b) != before, "map B applies the request as new");
}

/// Expiry follows the wall clock forward, and is never undone: setting the clock back neither
/// revives an expired entry in the session that saw it expire, nor in a later one (the file is
/// rewritten without it). Setting the clock back before an entry's close extends its retention.
#[test]
fn kept_ledger_expiry_under_clock_jumps() {
    let t = 1_800_000_000_000;
    let clock = Arc::new(TestClock(AtomicI64::new(t)));
    let fs = MemFs::new();
    let dir = fs.dir("recovery");
    closed_with(&fs, &dir, &clock, 1, &["a", "b"]);

    // Back before the close: a future-dated entry is kept.
    clock.0.store(t - 3_600_000, Ordering::SeqCst);
    let (s, _) = reopened(&fs, &dir, &clock);
    assert!(kept_status(&s, "a"), "retention extends when the clock is set back before the close");
    // Forward past 24 hours: expired; back again: still expired in this session.
    clock.0.store(t + fantasymapcraft_engine::KEEP_MS, Ordering::SeqCst);
    assert!(!kept_status(&s, "a"), "a forward jump past 24 hours expires the entry");
    clock.0.store(t, Ordering::SeqCst);
    assert!(!kept_status(&s, "a") && !kept_status(&s, "b"), "setting the clock back does not revive it");
    drop(s);

    // A later session (a recovery: the map is in the folder) reads the file past expiry, which
    // drops the entries for good.
    let recover = || Session::recover(owned(&dir), Some(look(WORLD_LOOK)), options_at(clock.clone())).unwrap().0;
    clock.0.store(t + fantasymapcraft_engine::KEEP_MS + 1, Ordering::SeqCst);
    drop(recover());
    clock.0.store(t, Ordering::SeqCst);
    let s = recover();
    assert!(!kept_status(&s, "b"), "an entry expired when the file was read never comes back");
}

/// D170: `close_discard` clears the recovery folder durably and releases its lock without writing
/// any user file, leaving nothing to recover after a reboot; discarded edits are not recorded in
/// the kept request ledger.
#[test]
fn close_discard_clears_the_recovery_folder_without_writing_any_file() {
    let clock = Arc::new(TestClock(AtomicI64::new(1_800_000_000_000)));
    let fs = MemFs::new();
    let dir = fs.dir("recovery");
    let r = registry();
    let mut s = Session::new().with_look(look(WORLD_LOOK)).with_packs([test_pack()]);
    s.attach(owned(&dir), options_at(clock.clone())).unwrap();
    crate::call(&r, &mut s, "map.new", json!({ "kind": "world" })).unwrap();
    submit(&r, &mut s, &InvocationId::new("saved-req").unwrap(), "layer.add", json!({ "core": "world.land", "name": "Saved" })).unwrap();
    s.save_to(&target(&fs), &stamp()).unwrap();
    let saved_bytes = user_file(&fs).unwrap();
    submit(&r, &mut s, &InvocationId::new("unsaved-req").unwrap(), "layer.add", json!({ "core": "world.land", "name": "Unsaved" })).unwrap();

    let closed = s.close_discard().unwrap();
    assert!(closed.recovery == Recovery::Cleared && closed.saved.is_none() && closed.discarded);
    assert!(s.map().is_none());
    assert_eq!(user_file(&fs).unwrap(), saved_bytes, "the user's file is untouched");

    fs.reboot();
    assert!(Session::recover(owned(&dir), Some(look(WORLD_LOOK)), options_at(clock.clone())).is_err(), "nothing left to recover");
    let (reopened_s, _) = reopened(&fs, &dir, &clock);
    assert!(!kept_status(&reopened_s, "unsaved-req"), "discarded edits are not recorded in the kept ledger");
}

/// An opened file already holds its initial map; only later unsaved work is discarded.
#[test]
fn close_discard_of_an_opened_file_reports_only_unsaved_work() {
    for (edit, save, edit_again) in [(true, false, false), (true, true, false), (true, true, true), (false, false, false)] {
        let fs = MemFs::new();
        let r = registry();
        let mut original = fresh(&fs.dir("original"));
        crate::call(&r, &mut original, "map.new", json!({ "kind": "world" })).unwrap();
        original.save_to(&target(&fs), &stamp()).unwrap();
        let mut s = Session::from_bundle(&user_file(&fs).unwrap(), Some(look(WORLD_LOOK)), &BundleLimits::default()).unwrap();
        s.attach(owned(&fs.dir("opened")), options()).unwrap();
        if edit {
            crate::call(&r, &mut s, "map.set_title", json!({ "title": "Edited" })).unwrap();
        }
        if save {
            s.save_to(&target(&fs), &stamp()).unwrap();
        }
        if edit_again {
            crate::call(&r, &mut s, "map.set_title", json!({ "title": "Edited again" })).unwrap();
        }
        let bytes = user_file(&fs).unwrap();
        if !edit {
            // A clean opened-file close must not add a kept-ledger write.
            fs.inject(fs.ops(), Fault::DiskFull);
        }
        let closed = s.close_discard().unwrap();
        assert!(closed.recovery == Recovery::Cleared, "close cleared recovery without introducing a write");
        assert_eq!(closed.discarded, (edit && !save) || edit_again, "edit={edit}, save={save}, edit_again={edit_again}");
        assert_eq!(user_file(&fs).unwrap(), bytes, "close never writes the file");
    }
}

/// A file baseline cannot hide pending work or a failed/uncertain file replacement.
#[test]
fn close_discard_of_an_opened_file_keeps_unsaved_status_through_failures() {
    let mut uncertain_replacement = false;
    let cases = std::iter::once(None).chain((0..8).flat_map(|step| [Fault::DiskFull, Fault::SyncFails].map(|fault| Some((step, fault)))));
    for case in cases {
        let fs = MemFs::new();
        let r = registry();
        let mut original = fresh(&fs.dir("original"));
        crate::call(&r, &mut original, "map.new", json!({ "kind": "world" })).unwrap();
        original.save_to(&target(&fs), &stamp()).unwrap();
        let bytes = user_file(&fs).unwrap();
        let mut s = Session::from_bundle(&bytes, Some(look(WORLD_LOOK)), &BundleLimits::default()).unwrap();
        s.attach(owned(&fs.dir("opened")), options()).unwrap();
        let auth = Authority::without_files(Caller::Ui);
        let cancel = CancelToken::new();
        let call = Call { invocation: None, authority: &auth, cancel: &cancel, progress: &NoProgress };
        r.admit(&mut s, "map.set_title", json!({ "title": "Unsaved" }), &call).unwrap();
        if let Some((step, fault)) = case {
            s.commit_next().unwrap();
            fs.inject(fs.ops() + step, fault);
            let failed = s.save_to(&target(&fs), &stamp()).is_err();
            uncertain_replacement |= failed && user_file(&fs).unwrap() != bytes;
            assert_eq!(s.close_discard().unwrap().discarded, failed, "only a successful save saves the edit");
        } else {
            assert!(s.close_discard().is_err(), "pending work refuses ordinary close");
            assert!(s.close_discard_anyway().unwrap().discarded);
        }
    }
    assert!(uncertain_replacement, "covered a replacement whose durability could not be confirmed");
}

/// The opened-file baseline is not a recovery save mark, even after checkpoint rotation.
#[test]
fn close_discard_of_a_recovered_opened_file_still_reports_discarded() {
    for edit in [false, true] {
        let fs = MemFs::new();
        let r = registry();
        let mut original = fresh(&fs.dir("original"));
        crate::call(&r, &mut original, "map.new", json!({ "kind": "world" })).unwrap();
        original.save_to(&target(&fs), &stamp()).unwrap();
        let mut s = Session::from_bundle(&user_file(&fs).unwrap(), Some(look(WORLD_LOOK)), &BundleLimits::default()).unwrap();
        let dir = fs.dir("opened");
        let opts = DurableOptions { rotate_records: 1, ..options() };
        s.attach(owned(&dir), opts.clone()).unwrap();
        if edit {
            crate::call(&r, &mut s, "map.set_title", json!({ "title": "Recovered edit" })).unwrap();
        }
        let before = hash(&s);
        drop(s);
        fs.reboot();
        let (mut s, report) = Session::recover(owned(&dir), Some(look(WORLD_LOOK)), opts).unwrap();
        assert!(report.saved_at.is_none(), "opening does not persist a save mark");
        assert_eq!(hash(&s), before, "recovery content is unchanged");
        assert!(s.close_discard().unwrap().discarded, "the discarded answer is deliberately cautious for a recovered, unedited session; edit={edit}");
    }
}

/// R3 & R6: when every committed edit was saved before `close_discard`, nothing is reported as
/// discarded and the 24-hour request ledger is kept so a retry after reopening is not applied twice;
/// if writing the kept ledger fails, the recovery folder is kept instead of cleared.
#[test]
fn close_discard_keeps_the_saved_request_ledger_and_reports_nothing_discarded() {
    let clock = Arc::new(TestClock(AtomicI64::new(1_800_000_000_000)));
    let fs = MemFs::new();
    let dir = fs.dir("recovery");
    let r = registry();
    let mut s = Session::new().with_look(look(WORLD_LOOK)).with_packs([test_pack()]);
    s.attach(owned(&dir), options_at(clock.clone())).unwrap();
    crate::call(&r, &mut s, "map.new", json!({ "kind": "world" })).unwrap();
    let orig = submit(&r, &mut s, &InvocationId::new("saved-req").unwrap(), "layer.add", json!({ "core": "world.land", "name": "Saved" })).unwrap();
    s.save_to(&target(&fs), &stamp()).unwrap();
    let saved_hash = hash(&s);

    let closed = s.close_discard().unwrap();
    assert!(closed.recovery == Recovery::Cleared && closed.saved.is_none());
    assert!(!closed.discarded, "clean close after save discarded nothing: {closed:?}");

    fs.reboot();
    assert!(Session::recover(owned(&dir), Some(look(WORLD_LOOK)), options_at(clock.clone())).is_err(), "recovery folder cleared");
    let (mut reopened_s, _) = reopened(&fs, &dir, &clock);
    assert!(kept_status(&reopened_s, "saved-req"), "saved invocation is still kept after clean close_discard");
    let retry = submit(&r, &mut reopened_s, &InvocationId::new("saved-req").unwrap(), "layer.add", json!({ "core": "world.land", "name": "Saved" })).unwrap();
    assert_eq!(retry.value["command"], orig.value["command"], "retry returns the original command");
    assert_eq!(hash(&reopened_s), saved_hash, "retry does not apply the edit a second time");
    drop(reopened_s);

    // If the kept ledger write fails during a clean close, the recovery folder must be kept.
    // `remove_map` performs no creates or writes, so `Fault::DiskFull` targets `Kept::write`
    // itself; `Fault::SyncFails` sweeps every sync in both `Kept::write` and `remove_map`. At
    // every step the invocation must survive either in the kept recovery folder or in the kept
    // ledger file, never neither.
    let mut kept_on_disk_full = false;
    for step in 0..8u64 {
        let fs = MemFs::new();
        let dir = fs.dir("recovery");
        let mut s = Session::new().with_look(look(WORLD_LOOK)).with_packs([test_pack()]);
        s.attach(owned(&dir), options_at(clock.clone())).unwrap();
        crate::call(&r, &mut s, "map.new", json!({ "kind": "world" })).unwrap();
        submit(&r, &mut s, &InvocationId::new("fail-ledger").unwrap(), "layer.add", json!({ "core": "world.land", "name": "Keep" })).unwrap();
        s.save_to(&target(&fs), &stamp()).unwrap();
        fs.inject(fs.ops() + step, Fault::DiskFull);
        let closed = s.close_discard().unwrap();
        fs.reboot();
        if closed.recovery == Recovery::Kept {
            kept_on_disk_full = true;
            let (rec_s, _) = Session::recover(owned(&dir), Some(look(WORLD_LOOK)), options_at(clock.clone())).unwrap();
            assert!(kept_status(&rec_s, "fail-ledger"), "step {step}: recovery folder kept the ledger when DiskFull hit its write");
        } else {
            let (reopened_s, _) = reopened(&fs, &dir, &clock);
            assert!(kept_status(&reopened_s, "fail-ledger"), "step {step}: kept ledger survived when recovery was cleared");
        }
    }
    assert!(kept_on_disk_full, "a DiskFull fault on the kept ledger write keeps the recovery folder");

    let mut kept_on_sync_fail = false;
    for step in 0..16u64 {
        let fs = MemFs::new();
        let dir = fs.dir("recovery");
        let mut s = Session::new().with_look(look(WORLD_LOOK)).with_packs([test_pack()]);
        s.attach(owned(&dir), options_at(clock.clone())).unwrap();
        crate::call(&r, &mut s, "map.new", json!({ "kind": "world" })).unwrap();
        submit(&r, &mut s, &InvocationId::new("fail-ledger").unwrap(), "layer.add", json!({ "core": "world.land", "name": "Keep" })).unwrap();
        s.save_to(&target(&fs), &stamp()).unwrap();
        fs.inject(fs.ops() + step, Fault::SyncFails);
        let closed = s.close_discard().unwrap();
        if closed.recovery != Recovery::Cleared {
            kept_on_sync_fail = true;
        }
        fs.reboot();
        match Session::recover(owned(&dir), Some(look(WORLD_LOOK)), options_at(clock.clone())) {
            Ok((rec_s, _)) => {
                assert!(kept_status(&rec_s, "fail-ledger"), "step {step}: recovery folder kept the ledger when SyncFails hit");
            }
            Err(_) => {
                let (reopened_s, _) = reopened(&fs, &dir, &clock);
                assert!(kept_status(&reopened_s, "fail-ledger"), "step {step}: kept ledger survived once HEAD was removed");
            }
        }
    }
    assert!(kept_on_sync_fail, "a SyncFails fault during clean close keeps the recovery folder");
}

/// #365: an unused candidate's `close_discard` (the editor's `discard_candidate` path: a map
/// read from its file and attached, never saved in this session) tells a clearing refused before
/// `HEAD` went (`Recovery::Kept`, offered again) from one that stops after `HEAD` is gone
/// (`Recovery::Incomplete`, nothing offered again, files may remain). Sweeping a crash and a
/// failing sync over every step, kept holds exactly while `HEAD` is there, and after a reboot a
/// kept folder recovers and a cleared one does not. Without the distinction both failures read
/// as kept, and the after-`HEAD` steps offer nothing while saying they do.
#[test]
fn a_discarded_candidate_tells_a_kept_folder_from_one_cleared_in_part() {
    let r = registry();
    let mut saw_kept_offered = false;
    let mut saw_incomplete_not_offered = false;
    for fault in [Fault::Crash, Fault::SyncFails] {
        for step in 0..16u64 {
            let fs = MemFs::new();
            let bytes = {
                let mut s = Session::new().with_look(look(WORLD_LOOK)).with_packs([test_pack()]);
                s.attach(owned(&fs.dir("first")), options()).unwrap();
                crate::call(&r, &mut s, "map.new", json!({ "kind": "world" })).unwrap();
                s.save_to(&target(&fs), &stamp()).unwrap();
                user_file(&fs).unwrap()
            };
            let dir = fs.dir("recovery");
            let mut candidate = Session::from_bundle(&bytes, None, &BundleLimits::default()).unwrap();
            candidate.attach(owned(&dir), options()).unwrap();
            fs.inject(fs.ops() + step, fault.clone());
            let closed = candidate.close_discard().unwrap();
            // Only a fault that fired during the close may be classified live: one armed past
            // its last operation would fire on the listing itself (the reboot below disarms it).
            if !fs.fired().is_empty() && !fs.is_crashed() {
                let head = dir.list().unwrap().iter().any(|e| e.name.as_str() == "HEAD");
                assert_eq!(closed.recovery == Recovery::Kept, head, "step {step} fault {fault:?}: kept exactly while HEAD is there: {closed:?}");
            }
            fs.reboot();
            let offered = Session::recover(owned(&dir), None, options()).is_ok();
            match closed.recovery {
                Recovery::Kept => assert!(offered, "step {step} fault {fault:?}: a kept folder is offered again"),
                Recovery::Cleared => assert!(!offered, "step {step} fault {fault:?}: a cleared folder offers nothing"),
                Recovery::Incomplete => {}
            }
            saw_kept_offered |= closed.recovery == Recovery::Kept && offered;
            saw_incomplete_not_offered |= closed.recovery == Recovery::Incomplete && !offered;
        }
    }
    assert!(saw_kept_offered, "a failure before HEAD is gone keeps the folder offered");
    assert!(saw_incomplete_not_offered, "a failure after HEAD is gone offers nothing");
}

/// R1: `close_discard` refuses without closing or deleting recovery while edits are pending, open,
/// unreported-failed, or in doubt.
#[test]
fn close_discard_refuses_while_edits_are_pending_open_failed_or_in_doubt() {
    let clock = Arc::new(TestClock(AtomicI64::new(1_800_000_000_000)));
    let r = registry();

    // 1. Sealed pending edit.
    {
        let fs = MemFs::new();
        let dir = fs.dir("recovery");
        let mut s = Session::new().with_look(look(WORLD_LOOK)).with_packs([test_pack()]);
        s.attach(owned(&dir), options_at(clock.clone())).unwrap();
        crate::call(&r, &mut s, "map.new", json!({ "kind": "world" })).unwrap();
        s.save_to(&target(&fs), &stamp()).unwrap();
        let auth = Authority::without_files(Caller::Ui);
        let cancel = CancelToken::new();
        let call = Call { invocation: None, authority: &auth, cancel: &cancel, progress: &NoProgress };
        r.admit(&mut s, "layer.add", json!({ "core": "world.land", "name": "Pending" }), &call).unwrap();
        assert!(s.close_discard().is_err(), "refused while an edit is pending");
        assert!(s.map().is_some(), "map stays open");
        assert!(open(&owned(&dir)).unwrap().is_some(), "recovery folder not deleted");
    }

    // 2. Open stroke.
    {
        let fs = MemFs::new();
        let dir = fs.dir("recovery");
        let mut s = Session::new().with_look(look(WORLD_LOOK)).with_packs([fantasymapcraft_engine::looks::development_pack().unwrap()]);
        s.attach(owned(&dir), options_at(clock.clone())).unwrap();
        crate::call(&r, &mut s, "map.new", json!({ "kind": "world" })).unwrap();
        s.save_to(&target(&fs), &stamp()).unwrap();
        let auth = Authority::without_files(Caller::Ui);
        let start = fantasymapcraft_engine::StrokeStart {
            target: fantasymapcraft_engine::StrokeTarget::New {
                kind: fantasymapcraft_doc::PaintedKind::MarkGroup,
                core: fantasymapcraft_doc::CoreKind::WorldLand,
                layer: None,
            },
            brush: fantasymapcraft_brush_model::BrushRef { id: fantasymapcraft_brush_model::BrushId::new("solid-rough").unwrap(), version: 1 },
            mode: fantasymapcraft_brush_model::Mode::Add,
            device: fantasymapcraft_brush_model::Device::Pen,
            seed: None,
            roughness: None,
        };
        let _stroke = fantasymapcraft_engine::StrokeSession::begin(&mut s, start, &auth).unwrap();
        assert!(s.close_discard().is_err(), "refused while a stroke is open");
        assert!(s.map().is_some(), "map stays open");
        assert!(open(&owned(&dir)).unwrap().is_some(), "recovery folder not deleted");
    }

    // 3. In-doubt edit.
    {
        let mut tested = false;
        for step in 0..32u64 {
            let fs = MemFs::new();
            let dir = fs.dir("recovery");
            let mut s = Session::new().with_look(look(WORLD_LOOK)).with_packs([test_pack()]);
            s.attach(owned(&dir), options_at(clock.clone())).unwrap();
            crate::call(&r, &mut s, "map.new", json!({ "kind": "world" })).unwrap();
            let auth = Authority::without_files(Caller::Ui);
            let cancel = CancelToken::new();
            let call = Call { invocation: None, authority: &auth, cancel: &cancel, progress: &NoProgress };
            r.admit(&mut s, "layer.add", json!({ "core": "world.land", "name": "Doubt" }), &call).unwrap();
            fs.inject(fs.ops() + step, Fault::SyncFails);
            let _ = s.commit_next();
            if s.in_doubt().is_some() {
                assert!(s.close_discard().is_err(), "refused while an edit is in doubt");
                assert!(s.map().is_some(), "map stays open");
                assert!(open(&owned(&dir)).unwrap().is_some(), "recovery folder not deleted");
                tested = true;
                break;
            }
        }
        assert!(tested, "found an in-doubt commit step");
    }

    // 4. Unreported failure (a pending edit that fails on rebase after an earlier edit is withdrawn).
    {
        let fs = MemFs::new();
        let dir = fs.dir("recovery");
        let mut s = Session::new().with_look(look(WORLD_LOOK)).with_packs([test_pack()]);
        s.attach(owned(&dir), options_at(clock.clone())).unwrap();
        crate::call(&r, &mut s, "map.new", json!({ "kind": "world" })).unwrap();
        let auth = Authority::without_files(Caller::Ui);
        let cancel = CancelToken::new();
        let call = Call { invocation: None, authority: &auth, cancel: &cancel, progress: &NoProgress };
        let a = r.admit(&mut s, "layer.add", json!({ "core": "world.land", "name": "Vanish" }), &call).unwrap();
        let (a_tx, a_id) = match a {
            fantasymapcraft_engine::Admission::Pending { admitted, .. } => (admitted.tx, admitted.value["ids"]["layer"].as_u64().unwrap()),
            _ => panic!("expected pending"),
        };
        r.admit(&mut s, "layer.set_visible", json!({ "layer": a_id, "on": false }), &call).unwrap();
        s.withdraw(a_tx).unwrap();
        // Now the second edit failed on rebase and sits unreported in `failures`, while `pending` is empty.
        assert!(s.pending().next().is_none(), "no pending edits remain; only the unreported failure");
        assert!(s.close_discard().is_err(), "refused while an unreported failure waits");
        assert!(s.map().is_some(), "map stays open");
        assert!(open(&owned(&dir)).unwrap().is_some(), "recovery folder not deleted");
        // Explicit `close_discard_anyway` ("Don't save") drops it and clears the recovery folder.
        let closed = s.close_discard_anyway().unwrap();
        assert!(closed.recovery == Recovery::Cleared && closed.discarded, "{closed:?}");
        assert!(s.map().is_none() && open(&owned(&dir)).unwrap().is_none());
    }
}

/// Bundle admission refuses before the atomic replacement and releases both successful and
/// refused saves' working memory; snapshots carry their charge to an off-thread writer.
#[test]
fn bundle_saves_reserve_memory_and_leave_refused_targets_unchanged() {
    let mut rig = Rig::new(393);
    rig.edit_with("map.new", json!({ "kind": "world" })).unwrap();
    let fs = &rig.fs;
    let s = rig.session.as_mut().unwrap();
    s.save_to(&target(fs), &stamp()).unwrap();
    let original = user_file(fs).unwrap();
    let before = s.measure_memory().accounts;
    let normal = s.memory_limits();
    s.set_memory_limits(fantasymapcraft_engine::MemoryLimits { budget: before.held(), history_cap: 0, ..normal }).unwrap();
    let before = s.measure_memory().accounts;
    let error = s.save_to(&target(fs), &stamp()).unwrap_err();
    assert!(error.to_string().contains("save needs more working memory than is free"), "{error}");
    assert_eq!(user_file(fs).unwrap(), original);
    assert_eq!(s.measure_memory().accounts, before);
    s.set_memory_limits(normal).unwrap();
    let before = s.measure_memory().accounts;
    let snapshot = s.save_snapshot().unwrap();
    let reserved = s.measure_memory().accounts.reserved;
    assert!(reserved > before.reserved);
    assert!(reserved < BundleLimits::default().max_archive_bytes(), "a known small map does not reserve the archive cap");
    std::thread::scope(|scope| {
        scope.spawn(move || snapshot.write(&target(fs), &stamp()).unwrap()).join().unwrap();
    });
    assert_eq!(s.measure_memory().accounts, before);
    s.save_to(&target(fs), &stamp()).unwrap();
    assert_eq!(s.measure_memory().accounts, before);
    let before_failed_write = user_file(fs).unwrap();
    fs.inject(fs.ops(), Fault::DiskFull);
    assert!(s.save_to(&target(fs), &stamp()).is_err());
    assert_eq!(s.measure_memory().accounts, before);
    assert_eq!(user_file(fs).unwrap(), before_failed_write);
}

#[test]
fn bundle_save_and_close_work_with_an_incomplete_measurement() {
    let mut rig = Rig::new(394);
    rig.edit_with("map.new", json!({ "kind": "world" })).unwrap();
    let s = rig.session.as_mut().unwrap();
    let normal = s.memory_limits();
    s.set_memory_limits(fantasymapcraft_engine::MemoryLimits { max_visits: 1, ..normal }).unwrap();
    assert!(!s.measure_memory().complete);
    let snapshot = s.save_snapshot().unwrap();
    assert!(s.measure_memory().accounts.reserved > 0);
    let written = snapshot.write(&target(&rig.fs), &stamp()).unwrap();
    drop(snapshot);
    s.mark_saved(written).unwrap();
    assert!(user_file(&rig.fs).is_some());
    s.close(Some(&target(&rig.fs)), &stamp()).unwrap();
    assert!(s.map().is_none());
}

#[test]
fn bundle_attach_refusal_leaves_no_files_or_lock_and_unknown_memory_is_admitted() {
    let mut rig = Rig::new(395);
    rig.edit_with("map.new", json!({ "kind": "world" })).unwrap();
    let bytes = {
        let s = rig.session.as_mut().unwrap();
        s.save_to(&target(&rig.fs), &stamp()).unwrap();
        user_file(&rig.fs).unwrap()
    };
    let mut s = Session::from_bundle(&bytes, Some(look(WORLD_LOOK)), &BundleLimits::default()).unwrap();
    let dir = rig.fs.dir("new-recovery");
    let normal = s.memory_limits();
    s.set_memory_limits(fantasymapcraft_engine::MemoryLimits { budget: 1, history_cap: 0, ..normal }).unwrap();
    let error = s.attach(owned(&dir), options()).unwrap_err();
    assert!(error.to_string().contains("needs more working memory"), "{error}");
    assert!(dir.list().unwrap().is_empty());
    let lock = dir.try_lock(&Name::new("lock").unwrap()).unwrap();
    drop(lock);
    s.set_memory_limits(fantasymapcraft_engine::MemoryLimits { max_visits: 1, ..normal }).unwrap();
    assert!(!s.measure_memory().complete);
    s.attach(owned(&dir), options()).unwrap();
    assert!(open(&owned(&dir)).unwrap().is_some());
}

#[test]
fn bundle_rotation_refusal_is_announced_once_and_retried_until_it_fits() {
    let fs = MemFs::new();
    let dir = fs.dir("rotation");
    let mut s = fresh_with(&dir, DurableOptions { rotate_records: 1, ..options() });
    let r = registry();
    submit(&r, &mut s, &InvocationId::new("map").unwrap(), "map.new", json!({"kind":"world"})).unwrap();
    // Establish a small-map size estimate before constraining the reservation.
    s.save_to(&target(&fs), &stamp()).unwrap();
    let initial = open(&owned(&dir)).unwrap().unwrap().head.watermark;
    let normal = s.memory_limits();
    s.set_memory_limits(fantasymapcraft_engine::MemoryLimits { budget: 128 << 10, history_cap: 0, ..normal }).unwrap();
    let mut notices = 0;
    for i in 0..4 {
        let outcome = submit(&r, &mut s, &InvocationId::new(format!("edit{i}")).unwrap(), "map.set_title", json!({"title": format!("Title {i}")})).unwrap();
        notices += outcome.notices.iter().filter(|n| n.key().contains("could not be compacted")).count();
        assert_eq!(open(&owned(&dir)).unwrap().unwrap().head.watermark, initial, "refused rotation wrote a checkpoint");
    }
    assert_eq!(notices, 1, "one notice across repeated attempts");
    s.set_memory_limits(normal).unwrap();
    submit(&r, &mut s, &InvocationId::new("retry").unwrap(), "map.set_title", json!({"title":"Room now"})).unwrap();
    assert!(open(&owned(&dir)).unwrap().unwrap().head.watermark > initial, "rotation remained due and succeeded");
    s.set_memory_limits(fantasymapcraft_engine::MemoryLimits { budget: 128 << 10, history_cap: 0, ..normal }).unwrap();
    let outcome = submit(&r, &mut s, &InvocationId::new("again").unwrap(), "map.set_title", json!({"title":"Again"})).unwrap();
    assert!(outcome.notices.iter().any(|n| n.key().contains("could not be compacted")), "successful rotation resets the notice");
}

#[test]
fn bundle_save_gives_history_room_to_its_buffers_before_refusing() {
    let mut rig = Rig::new(396);
    rig.edit_with("map.new", json!({"kind":"world"})).unwrap();
    for i in 0..8 {
        rig.edit_with("map.set_title", json!({"title": format!("Title {i}")})).unwrap();
    }
    let s = rig.session.as_mut().unwrap();
    s.save_to(&target(&rig.fs), &stamp()).unwrap();
    let before = s.measure_memory().accounts;
    assert!(before.history > 0);
    let snapshot = s.save_snapshot().unwrap();
    let need = s.measure_memory().accounts.reserved - before.reserved;
    drop(snapshot);
    let limits = s.memory_limits();
    let budget = before.held() - before.history + need;
    s.set_memory_limits(fantasymapcraft_engine::MemoryLimits { budget, history_cap: budget, ..limits }).unwrap();
    let saved = s.save_to(&target(&rig.fs), &stamp()).unwrap();
    assert!(s.measure_memory().accounts.history < before.history);
    assert!(saved.notices.iter().any(|n| n.key().contains("History")), "eviction is announced");
}

#[test]
fn bundle_refusal_preserves_history_when_eviction_cannot_help() {
    let mut rig = Rig::new(415);
    rig.edit_with("map.new", json!({"kind":"world"})).unwrap();
    for i in 0..8 {
        rig.edit_with("map.set_title", json!({"title": format!("Title {i}")})).unwrap();
    }
    let s = rig.session.as_mut().unwrap();
    let before = s.measure_memory().accounts;
    assert!(before.history > 0);
    let snapshot = s.save_snapshot().unwrap();
    let need = s.measure_memory().accounts.reserved;
    drop(snapshot);
    let budget = before.held() - before.history + need - 1;
    s.set_memory_limits(fantasymapcraft_engine::MemoryLimits { budget, history_cap: budget, ..s.memory_limits() }).unwrap();
    for _ in 0..4 {
        assert!(s.save_snapshot().is_err());
        assert_eq!(s.measure_memory().accounts.history, before.history);
    }
}

#[test]
fn bundle_first_encoding_uses_a_small_sufficient_reservation() {
    // No recovery folder: map.new has not already encoded a checkpoint.
    let mut s = Session::new().with_look(look(WORLD_LOOK)).with_packs([test_pack()]);
    let r = registry();
    submit(&r, &mut s, &InvocationId::new("map").unwrap(), "map.new", json!({"kind":"world"})).unwrap();
    let empty_snapshot = s.save_snapshot().unwrap();
    let empty_accounts = s.measure_memory().accounts;
    let empty_reserved = empty_accounts.reserved;
    let empty_json = serde_json::to_vec(s.map().unwrap()).unwrap().len();
    eprintln!("empty encoding: JSON={empty_json}, committed={}, ratio={:.4}", empty_accounts.committed, empty_json as f64 / empty_accounts.committed as f64);
    drop(empty_snapshot);
    let r = payloads::test_registry();
    // Reuse the payload fixtures: land, scattered symbols, labels and rivers, plus many
    // additive and subtractive coast strokes. No checkpoint or save has encoded this map.
    for _ in 0..80 {
        crate::call(&r, &mut s, "land.test_generate", json!({})).unwrap();
    }
    for _ in 0..80 {
        crate::call(&r, &mut s, "land.test_annotate", json!({})).unwrap();
    }
    s = s.with_packs([test_pack(), fantasymapcraft_engine::looks::development_pack().unwrap()]);
    strokes::encoding_strokes(&mut s);
    let snapshot = s.save_snapshot().unwrap();
    let accounts = s.measure_memory().accounts;
    // format::bundle::write serializes the Map directly into document.json.
    let json_len = serde_json::to_vec(s.map().unwrap()).unwrap().len() as u64;
    eprintln!("first encoding: JSON={json_len}, committed={}, ratio={:.4}", accounts.committed, json_len as f64 / accounts.committed as f64);
    assert!(accounts.reserved / 2 >= json_len, "each encoding copy must cover document.json");
    assert!(accounts.reserved > empty_reserved, "richer maps reserve more");
    assert!(accounts.reserved < BundleLimits::default().max_archive_bytes());
    let fs = MemFs::new();
    snapshot.write(&target(&fs), &stamp()).unwrap();
    let file = user_file(&fs).unwrap();
    assert!(accounts.reserved >= file.len() as u64);

    // The file is packed: opened again, or saved, the map still reserves what encoding it takes unpacked.
    let written = snapshot.write(&target(&fs), &stamp()).unwrap();
    drop(snapshot);
    s.mark_saved(written).unwrap();
    assert!((file.len() as u64) < json_len / 4, "packed to {} of {json_len}", file.len());
    let mut opened = Session::from_bundle(&file, None, &BundleLimits::default()).unwrap();
    for (how, s) in [("saved", &mut s), ("opened", &mut opened)] {
        let _snapshot = s.save_snapshot().unwrap();
        let reserved = s.measure_memory().accounts.reserved;
        assert!(reserved / 2 >= json_len, "{how}: {reserved} for two copies of {json_len}");
    }
}

#[test]
fn bundle_older_save_mark_keeps_the_newer_size_estimate() {
    let mut rig = Rig::new(416);
    rig.edit_with("map.new", json!({"kind":"world"})).unwrap();
    let old = rig.session.as_mut().unwrap().save_snapshot().unwrap();
    let older = old.write(&target(&rig.fs), &stamp()).unwrap();
    drop(old);
    rig.edit_with("map.set_title", json!({"title": "A much longer title for a differently sized encoding"})).unwrap();
    let s = rig.session.as_mut().unwrap();
    s.save_to(&target(&rig.fs), &stamp()).unwrap();
    let snapshot = s.save_snapshot().unwrap();
    let newer = s.measure_memory().accounts.reserved;
    drop(snapshot);
    s.mark_saved(older).unwrap();
    let _snapshot = s.save_snapshot().unwrap();
    assert_eq!(s.measure_memory().accounts.reserved, newer);
}
