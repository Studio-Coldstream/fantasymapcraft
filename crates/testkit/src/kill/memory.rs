//! The kill test on the in-memory file system (the restated HP-11 acceptance test, §3.5):
//! a session of random commands through every procedure, killed at chosen points, each kill
//! recovered and checked ([`Model::check`]), and the session continued after it.
//!
//! **A kill point** picks a procedure (a group commit, a rollover, a rotation with its retirement,
//! a save, a close through the close barrier, half the time with a stroke's pen down and commands
//! behind it, an open for editing, a restart of a fenced writer, the start of a session after a
//! crash, or the creation of a map), arms a random fault a random number of operations into it (a
//! crash, a torn write, a torn write with holes, a short write on a full disk, a failed sync, a
//! failed rename, a full disk) and runs it. A fault that fires as an error leaves the process up:
//! the toy then restarts in process half the time and goes on a few steps. Either way the kill
//! point ends in a power cut and a reboot, with the deterministic or the seeded loss model. A fault
//! that never fires makes it a kill at a step boundary. Recovery is then checked, the session
//! resumes (itself a procedure a fault may be armed in), and every invocation is retried.
//!
//! Everything comes from the seed, so a failure reproduces exactly: [`Failure`] names the seed,
//! the kill point and the step.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

use fantasymapcraft_journal::{Seq, open};

use super::doc::Doc;
use super::script::{Action, ClosePlan, Session};
use super::toy::{Folders, Model, Toy, UserFile, What};
use super::{Error, Rng};
use crate::memfs::{Fault, MemFs, Outcome};

/// The procedures of §3.5 a kill point targets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Procedure {
    Create,
    Start,
    Commit,
    Rollover,
    /// A rotation: the checkpoint, its publication and the retirement after it.
    Rotate,
    Restart,
    Save,
    Close,
    Open,
}

impl Procedure {
    pub const ALL: [Procedure; 9] = [
        Procedure::Create,
        Procedure::Start,
        Procedure::Commit,
        Procedure::Rollover,
        Procedure::Rotate,
        Procedure::Restart,
        Procedure::Save,
        Procedure::Close,
        Procedure::Open,
    ];

    /// About how many file operations it takes: a fault is armed at most this far into it.
    fn span(self) -> u64 {
        match self {
            Procedure::Commit | Procedure::Save => 10,
            Procedure::Create | Procedure::Rollover | Procedure::Open => 24,
            Procedure::Rotate | Procedure::Restart => 36,
            Procedure::Start => 40,
            // The barrier's commits, the final save and the folder's removal.
            Procedure::Close => 64,
        }
    }
}

/// How a run's kills reboot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reboots {
    /// Nothing unsynced survives.
    LoseUnsynced,
    /// Each unsynced change survives or not, whole or in pieces, by a seed.
    Seeded,
    /// Alternately.
    Both,
}

/// A run's size.
#[derive(Clone, Copy, Debug)]
pub struct Config {
    /// Commands in the run (invocations, retries, seals, a stroke's end).
    pub commands: usize,
    /// Kill points in the run.
    pub kills: usize,
    pub reboots: Reboots,
    pub segment_limit: u64,
}

impl Config {
    /// The restated HP-11 kill test: 2,000 commands, 50 kill points.
    pub const HP11: Config = Config { commands: 2000, kills: 50, reboots: Reboots::Both, segment_limit: 96 * 1024 };
}

/// What a run did.
#[derive(Clone, Debug, Default)]
pub struct Report {
    pub commands: usize,
    /// Power cuts, each followed by a checked recovery.
    pub kills: usize,
    /// Faults that fired, by the procedure they fired in.
    pub faults: BTreeMap<Procedure, usize>,
    /// The kinds of the groups in the group commits a fault fired in.
    pub in_commit: BTreeSet<&'static str>,
    /// Groups recovered that were never acknowledged (all listed as unconfirmed).
    pub unconfirmed: usize,
    /// In-process restarts after a failure, and how they resolved the groups in doubt.
    pub restarts: usize,
    pub resolved_committed: usize,
    pub resolved_lost: usize,
    /// Retries after recoveries that came back committed, and those of them recorded only in a
    /// checkpoint (their segment retired).
    pub retried: usize,
    pub compacted: usize,
    pub closes: usize,
}

impl Report {
    /// Adds another run's counts to this one.
    pub fn add(&mut self, other: &Report) {
        self.commands += other.commands;
        self.kills += other.kills;
        for (p, n) in &other.faults {
            *self.faults.entry(*p).or_default() += n;
        }
        self.in_commit.extend(&other.in_commit);
        self.unconfirmed += other.unconfirmed;
        self.restarts += other.restarts;
        self.resolved_committed += other.resolved_committed;
        self.resolved_lost += other.resolved_lost;
        self.retried += other.retried;
        self.compacted += other.compacted;
        self.closes += other.closes;
    }
}

/// A failed run: what failed, and where, to reproduce it.
#[derive(Clone, Debug)]
pub struct Failure {
    pub seed: u64,
    pub kill: usize,
    pub step: usize,
    pub what: String,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "seed {}, kill point {}, step {}: {} (reproduce with FMC_KILL_SEED={})", self.seed, self.kill, self.step, self.what, self.seed)
    }
}

/// A random fault.
pub fn random_fault(rng: &mut Rng) -> Fault {
    let at = |rng: &mut Rng| rng.below(2048) as usize;
    match rng.below(7) {
        0 => Fault::Crash,
        1 => Fault::TornWrite { keep: at(rng) },
        2 => {
            let (a, b) = (at(rng), at(rng));
            Fault::TornWriteRanges { ranges: vec![a.min(b)..a.max(b), a.max(b) + 1..a.max(b) + 600] }
        }
        3 => Fault::PartialWrite { keep: at(rng) },
        4 => Fault::SyncFails,
        5 => Fault::RenameFails,
        _ => Fault::DiskFull,
    }
}

/// A run in progress.
struct Run {
    seed: u64,
    config: Config,
    fs: MemFs,
    folders: Arc<dyn Folders>,
    rng: Rng,
    session: Session,
    report: Report,
    kill: usize,
    step: usize,
    /// Where each procedure started (operation index), with the kinds of a commit's groups.
    trace: Vec<(u64, Procedure, Vec<&'static str>)>,
    /// Faults that fired so far.
    fired: usize,
}

/// Runs the kill test with `seed`.
pub fn run(seed: u64, config: Config) -> Result<Report, Failure> {
    let fs = MemFs::new();
    let folders: Arc<dyn Folders> = Arc::new(fs.dir("recovery"));
    let session = Session::new(folders.clone(), config.segment_limit);
    let mut run = Run { seed, config, fs, folders, rng: Rng(seed), session, report: Report::default(), kill: 0, step: 0, trace: Vec::new(), fired: 0 };
    match run.all() {
        Ok(()) => Ok(run.report),
        Err(what) => Err(Failure { seed, kill: run.kill, step: run.step, what }),
    }
}

impl Run {
    fn all(&mut self) -> Result<(), String> {
        // Half the seeds create the map with a fault armed in the creation.
        let armed = self.seed.is_multiple_of(2);
        if armed {
            self.arm(Procedure::Create);
        }
        let created = self.create();
        let fired = self.fault_fired();
        match created {
            Err(e) if !fired => return Err(format!("the create failed with no fault: {e}")),
            Err(_) => self.after_fault()?,
            Ok(()) if armed => {
                self.power_cut();
                self.recover()?;
            }
            Ok(()) => {}
        }
        let mut points: Vec<usize> = (0..self.config.kills).map(|_| self.rng.below(self.config.commands as u64) as usize).collect();
        points.sort_unstable();
        let mut points = points.into_iter().peekable();
        while self.report.commands < self.config.commands {
            self.step += 1;
            if points.next_if(|p| *p <= self.report.commands).is_some() {
                self.kill += 1;
                self.kill_point()?;
                continue;
            }
            let action = Action::choose(&mut self.rng);
            let ops = self.fs.ops();
            self.action(action).map_err(|e| format!("{action:?} failed with no fault armed: {e} (ops {ops}, fired {:?})", self.fs.fired().last()))?;
        }
        // The end: a last kill, and a clean close whose file holds the acknowledged document.
        self.power_cut();
        self.recover()?;
        self.session.close(ClosePlan::default(), &mut self.rng).map_err(|e| format!("the last close: {e}"))?;
        let user = UserFile::read(self.folders.as_ref()).map_err(|e| e.to_string())?.ok_or("the closed map has its file")?;
        self.session.model.check_closed(&user).map_err(|v| v.to_string())?;
        self.report.closes += 1;
        Ok(())
    }

    /// Takes an action, wrapping its I/O in the procedures it runs.
    fn action(&mut self, action: Action) -> Result<(), Error> {
        match action {
            Action::Command => {
                self.report.commands += 1;
                self.session.act(&mut self.rng, action)
            }
            Action::Commit => self.commit(),
            Action::Rollover => self.after_commit(Procedure::Rollover, |s, _| s.toy()?.rollover()),
            Action::Rotate => self.after_commit(Procedure::Rotate, |s, _| s.toy()?.checkpoint()),
            Action::Save => self.after_commit(Procedure::Save, |s, _| s.toy()?.save()),
            Action::Close => {
                self.close()?;
                self.call(Procedure::Open, |s, _| s.open_for_editing())
            }
        }
    }

    fn commit(&mut self) -> Result<(), Error> {
        self.call(Procedure::Commit, |s, _| s.toy()?.commit())
    }

    fn close(&mut self) -> Result<(), Error> {
        self.report.closes += 1;
        self.call(Procedure::Close, |s, rng| {
            let plan = ClosePlan::random(rng);
            s.close(plan, rng)
        })
    }

    fn create(&mut self) -> Result<(), Error> {
        self.call(Procedure::Create, |s, _| s.create())
    }

    /// Commits what is queued, then runs `procedure`.
    fn after_commit(&mut self, procedure: Procedure, f: impl FnOnce(&mut Session, &mut Rng) -> Result<(), Error>) -> Result<(), Error> {
        self.commit()?;
        self.call(procedure, f)
    }

    /// Runs `procedure`, noting where it starts.
    fn call(&mut self, procedure: Procedure, f: impl FnOnce(&mut Session, &mut Rng) -> Result<(), Error>) -> Result<(), Error> {
        let kinds = match (&self.session.toy, procedure) {
            (Some(toy), Procedure::Commit) => toy.queued().iter().map(|s| kind_of(&toy.model, &s.what)).collect(),
            _ => Vec::new(),
        };
        self.trace.push((self.fs.ops(), procedure, kinds));
        f(&mut self.session, &mut self.rng)
    }

    /// Arms a random fault a random number of operations into `procedure`, which starts next.
    fn arm(&mut self, procedure: Procedure) {
        let fault = random_fault(&mut self.rng);
        let offset = self.rng.below(procedure.span());
        self.fs.inject(self.fs.ops() + offset, fault);
    }

    /// Whether a fault fired since the last call; notes where it fired.
    fn fault_fired(&mut self) -> bool {
        let fired = self.fs.fired();
        let new = fired.get(self.fired..).unwrap_or_default().to_vec();
        self.fired = fired.len();
        for (op, _) in &new {
            if let Some((_, procedure, kinds)) = self.trace.iter().rev().find(|(start, ..)| start <= op) {
                *self.report.faults.entry(*procedure).or_default() += 1;
                if *procedure == Procedure::Commit {
                    self.report.in_commit.extend(kinds.iter().copied());
                }
            }
        }
        !new.is_empty()
    }

    /// Queues up to `n` commands.
    fn commands(&mut self, n: u64) -> Result<(), String> {
        for _ in 0..self.rng.below(n + 1) {
            self.action(Action::Command).map_err(|e| format!("a command failed with no fault armed: {e}"))?;
        }
        Ok(())
    }

    fn kill_point(&mut self) -> Result<(), String> {
        // Creation is targeted at the start of half the runs (and wherever no map is left); group
        // commits, where most kills land in use, three times as often as the others.
        const TARGETS: [Procedure; 10] = [
            Procedure::Start,
            Procedure::Commit,
            Procedure::Commit,
            Procedure::Commit,
            Procedure::Rollover,
            Procedure::Rotate,
            Procedure::Restart,
            Procedure::Save,
            Procedure::Close,
            Procedure::Open,
        ];
        let target = TARGETS[self.rng.below(TARGETS.len() as u64) as usize];
        let clean = |r: Result<(), Error>, what: &str| r.map_err(|e| format!("{what} failed with no fault armed: {e}"));
        let result = match target {
            Procedure::Create | Procedure::Start => {
                // A kill at a step boundary; the fault is armed in the start that follows it.
                self.power_cut();
                return self.recover_with(true);
            }
            Procedure::Commit => {
                self.commands(4)?;
                self.arm(target);
                self.commit()
            }
            Procedure::Rollover | Procedure::Rotate | Procedure::Save => {
                self.commands(3)?;
                clean(self.commit(), "a commit")?;
                self.arm(target);
                self.action(match target {
                    Procedure::Rollover => Action::Rollover,
                    Procedure::Rotate => Action::Rotate,
                    _ => Action::Save,
                })
            }
            Procedure::Close => {
                self.commands(4)?;
                self.arm(target);
                match self.close() {
                    Ok(()) => self.call(Procedure::Open, |s, _| s.open_for_editing()),
                    Err(e) => Err(e),
                }
            }
            Procedure::Open => {
                self.commands(4)?;
                clean(self.close(), "a close")?;
                self.arm(target);
                self.call(Procedure::Open, |s, _| s.open_for_editing())
            }
            Procedure::Restart => {
                // A commit whose sync fails leaves its groups in doubt; the fault is in the restart.
                self.commands(4)?;
                let rng = &mut self.rng;
                self.session.toy().and_then(|t| t.invoke_new(rng)).map_err(|e| e.to_string())?;
                self.fs.inject(self.fs.ops(), Fault::SyncFails);
                let failed = self.commit();
                if failed.is_ok() || !self.fault_fired() {
                    return Err(format!("a commit with a failing sync failed: {failed:?}"));
                }
                self.arm(target);
                self.restart()
            }
        };
        if let Err(Error::Violation(v)) = &result {
            return Err(v.to_string());
        }
        let mut fired = self.fault_fired();
        if result.is_err() && !fired {
            return Err(format!("{target:?} failed with no fault: {result:?}"));
        }
        // Go on a few steps, which the fault may still fire in.
        if result.is_ok() {
            for _ in 0..self.rng.below(4) {
                let action = Action::choose(&mut self.rng);
                let r = self.action(action);
                fired = self.fault_fired() || fired;
                match r {
                    Err(Error::Violation(v)) => return Err(v.to_string()),
                    Err(e) if !fired => return Err(format!("{action:?} failed with no fault: {e}")),
                    Err(_) => break,
                    Ok(()) => {}
                }
            }
        }
        if fired {
            self.after_fault()
        } else {
            self.power_cut();
            self.recover()
        }
    }

    /// A fault fired: if the system is up and the map open, half the time the writer restarts in
    /// process and takes a few more steps; then the power is cut.
    fn after_fault(&mut self) -> Result<(), String> {
        if !self.fs.is_crashed() && self.session.toy.is_some() && self.rng.below(2) == 0 {
            match self.restart() {
                Ok(()) => {
                    for _ in 0..self.rng.below(4) {
                        let action = Action::choose(&mut self.rng);
                        match self.action(action) {
                            Ok(()) => {}
                            Err(Error::Violation(v)) => return Err(v.to_string()),
                            // A fault armed for the restart that it did not reach.
                            Err(_) if self.fault_fired() => break,
                            Err(e) => return Err(format!("{action:?} after a restart: {e}")),
                        }
                    }
                }
                Err(Error::Violation(v)) => return Err(v.to_string()),
                // A restart fails while what failed persists (a crash, a full disk, a fault still armed).
                Err(_) => {}
            }
        }
        self.power_cut();
        self.recover()
    }

    fn restart(&mut self) -> Result<(), Error> {
        let resolved = {
            self.trace.push((self.fs.ops(), Procedure::Restart, Vec::new()));
            self.session.toy()?.restart()?
        };
        self.report.restarts += 1;
        self.report.resolved_committed += resolved.committed.len();
        self.report.resolved_lost += resolved.lost.len();
        Ok(())
    }

    /// Cuts the power: the open map's toy dies with its model, and the file system reboots.
    fn power_cut(&mut self) {
        self.session.drop_toy();
        let outcome = match self.config.reboots {
            Reboots::LoseUnsynced => Outcome::LoseUnsynced,
            Reboots::Seeded => Outcome::Seeded(self.rng.next_u64()),
            Reboots::Both if self.report.kills.is_multiple_of(2) => Outcome::LoseUnsynced,
            Reboots::Both => Outcome::Seeded(self.rng.next_u64()),
        };
        self.fs.reboot_with(outcome);
        self.fired = self.fs.fired().len();
        self.report.kills += 1;
    }

    fn recover(&mut self) -> Result<(), String> {
        self.recover_with(false)
    }

    /// Recovers after a power cut, checks the folder against the model and starts the next
    /// session, arming a fault in that start (or open, or creation) when `armed`. A start that
    /// fails is another power cut, and recovery begins again.
    fn recover_with(&mut self, armed: bool) -> Result<(), String> {
        let mut armed = armed;
        for _ in 0..8 {
            let armed = std::mem::take(&mut armed);
            let opened = open(&self.folders.recovery()).map_err(|e| format!("a crash left a folder that does not open: {e}"))?;
            let started = match opened {
                Some(opened) => {
                    let checked = self.session.model.check(&opened).map_err(|v| v.to_string())?;
                    self.report.unconfirmed += checked.unconfirmed;
                    if armed {
                        self.arm(Procedure::Start);
                    }
                    let model = self.session.model.clone();
                    let folders = self.folders.clone();
                    self.call(Procedure::Start, move |s, _| {
                        let (toy, _) = Toy::resume_in(folders, model)?;
                        s.install(toy);
                        Ok(())
                    })
                }
                None => match UserFile::read(self.folders.as_ref()).map_err(|e| e.to_string())? {
                    Some(user) => {
                        self.session.model.check_closed(&user).map_err(|v| v.to_string())?;
                        if armed {
                            self.arm(Procedure::Open);
                        }
                        self.call(Procedure::Open, |s, _| s.open_for_editing())
                    }
                    None => {
                        let model = &self.session.model;
                        if model.durable > Seq::ZERO || model.doc != Doc::default() {
                            return Err("no map is left, but one was acknowledged".into());
                        }
                        if armed {
                            self.arm(Procedure::Create);
                        }
                        self.create()
                    }
                },
            };
            let fired = self.fault_fired();
            match started {
                // A fault armed in the start that it did not reach, or a crash in a step whose
                // failure the start ignores (retiring leftovers): cut the power again, so the
                // session after it runs on a file system that is up and has no fault armed.
                Ok(()) if (armed && !fired) || self.fs.is_crashed() => self.power_cut(),
                Ok(()) => return self.retry_all(),
                Err(Error::Violation(v)) => return Err(v.to_string()),
                Err(e) if !fired => return Err(format!("the start failed with no fault: {e}")),
                Err(_) => self.power_cut(),
            }
        }
        Err("recovery never started a session".into())
    }

    /// Retries every invocation (invariant C): committed ones come back with their original result.
    fn retry_all(&mut self) -> Result<(), String> {
        self.trace.push((self.fs.ops(), Procedure::Commit, Vec::new()));
        let (retried, compacted) = self.session.toy().and_then(|t| t.retry_all()).map_err(|e| format!("the retries after a recovery: {e}"))?;
        self.report.retried += retried;
        self.report.compacted += compacted;
        Ok(())
    }
}

/// What a queued group is, for the report.
fn kind_of(model: &Model, what: &What) -> &'static str {
    match what {
        What::Invoke(id) if model.sent.get(id).is_some_and(|s| s.stroke.is_some()) => "stroke commit",
        What::Invoke(_) => "invoke",
        What::Seal(_) => "seal",
        What::End(tx) => match model.strokes.get(tx).and_then(|s| s.end) {
            Some((super::toy::End::Fail, _)) => "fail",
            _ => "withdraw",
        },
        What::Saved => "save mark",
    }
}
