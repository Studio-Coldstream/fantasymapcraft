//! Invariants A, B and D of the crash protocol (architecture §3.5, §10.1 P0b), on the toy document
//! driven by `testkit`'s session: a scripted session through every procedure (create, commits of
//! every kind of group, rollover by size and on request, rotation with retirement, a save, a
//! restart after a failed commit, closes through the close barrier with a stroke's pen down and
//! commands behind it, ended by pen-up and by "Close anyway", and opens for editing), killed at
//! every reply or at every operation, and random sessions ended by random faults. Each recovery is checked by
//! [`Model::check`](fantasymapcraft_testkit::kill::toy::Model::check): acknowledged ⊆ recovered ⊆ submitted, a gap-free prefix, whole, the document
//! equal to the uninterrupted session's at that prefix, the books exactly once.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};

use fantasymapcraft_base::io::{DirCap, Name, write_durable};
use fantasymapcraft_journal::{Ended, Head, Seq, Stop, Writer, open};
use fantasymapcraft_testkit::kill::Error;
use fantasymapcraft_testkit::kill::Rng;
use fantasymapcraft_testkit::kill::doc::Doc;
use fantasymapcraft_testkit::kill::memory::random_fault;
use fantasymapcraft_testkit::kill::script::{Action, ClosePlan, Event, EventKind, Observer, Session};
use fantasymapcraft_testkit::kill::toy::{BarrierStep, Folders, Toy, USER_FILE, UserFile};
use fantasymapcraft_testkit::memfs::{Fault, MemDir, MemFs, Outcome};

use crate::{files_and_named, new_fs, owned};

/// A step of the scripted session.
#[derive(Clone, Copy, Debug)]
enum Step {
    Act(Action),
    /// A commit whose sync fails, leaving its groups in doubt, and the restart that resolves them.
    FailedCommitThenRestart,
    /// A close as the plan says, and the open for editing after it.
    Close(ClosePlan),
    /// A close begun as the plan says and cancelled while it waits for pen-up: editing resumes.
    CancelledClose(ClosePlan),
}

use Action::{Command, Commit, Rollover, Rotate, Save};
use Step::{Act, CancelledClose, Close, FailedCommitThenRestart};

/// A close with a stroke's pen down and a command behind it, the pen lifted.
const PEN_UP: ClosePlan = ClosePlan { stroke: true, behind: 1, anyway: false };
/// A close with a stroke's pen down and two commands behind it, closed anyway.
const ANYWAY: ClosePlan = ClosePlan { stroke: true, behind: 2, anyway: true };
/// A close with a stroke's pen down and a command behind it, cancelled.
const CANCELLED: ClosePlan = ClosePlan { stroke: true, behind: 1, anyway: false };
/// A close of the map as it is (a pen still down from a cancelled close), the pen lifted.
const AGAIN: ClosePlan = ClosePlan { stroke: false, behind: 0, anyway: false };

/// Every procedure, in an order that has each one follow the others: commits of invocations,
/// strokes and their ends; commits that roll the segment over by size (the limit is small); a
/// rollover on request; rotations; a save; a failed commit and its restart; a close (the barrier,
/// the final save, the folder removed) and an open for editing; and more after it.
const SCRIPT: &[Step] = &[
    Act(Command),
    Act(Command),
    Act(Commit),
    Act(Rotate),
    Act(Command),
    Act(Command),
    Act(Command),
    Act(Commit),
    Act(Command),
    Act(Commit),
    Act(Rollover),
    Act(Command),
    Act(Command),
    Act(Save),
    Act(Commit),
    FailedCommitThenRestart,
    Act(Command),
    Act(Command),
    Act(Commit),
    Act(Rotate),
    Act(Command),
    Close(PEN_UP),
    Act(Command),
    Act(Command),
    Act(Commit),
    CancelledClose(CANCELLED),
    // Editing resumes with the pen down: new commands wait behind the stroke, and a save and a
    // rotation run meanwhile.
    Act(Command),
    Act(Command),
    Act(Save),
    Act(Rotate),
    Close(AGAIN),
    Act(Rotate),
    Act(Command),
    Act(Command),
    Close(ANYWAY),
    Act(Command),
    Act(Commit),
];

/// Notes each barrier step with the file system's operation count: the index of the operation
/// after it.
struct Boundaries {
    fs: MemFs,
    steps: Sender<(u64, BarrierStep)>,
}

impl Observer for Boundaries {
    fn before(&mut self, _: EventKind) -> Result<(), Error> {
        Ok(())
    }

    fn after(&mut self, _: Event) {}

    fn barrier(&mut self, step: BarrierStep) {
        let _ = self.steps.send((self.fs.ops(), step));
    }
}

fn folders(dir: &MemDir) -> Arc<dyn Folders> {
    Arc::new(dir.clone())
}

/// Runs the script with `seed` on `dir`: creates the map, then takes the first `steps` steps,
/// stopping at the first failure. Returns the session, how many steps succeeded (the create
/// counts as one), each step's success being a reply the caller got, and the barrier steps its
/// closes took.
fn scripted(fs: &MemFs, dir: &MemDir, seed: u64, steps: usize) -> (Session, usize, Vec<(u64, BarrierStep)>) {
    let mut session = Session::new(folders(dir), 2500);
    let (send, boundaries) = channel();
    session.observer = Some(Box::new(Boundaries { fs: fs.clone(), steps: send }));
    let (session, done) = take_steps(fs, session, seed, steps);
    (session, done, boundaries.try_iter().collect())
}

fn take_steps(fs: &MemFs, mut session: Session, seed: u64, steps: usize) -> (Session, usize) {
    let mut rng = Rng(seed);
    if steps == 0 || session.create().is_err() {
        return (session, 0);
    }
    let mut done = 1;
    for step in SCRIPT.iter().take(steps - 1) {
        let ok = match step {
            Act(action) => session.act(&mut rng, *action).is_ok(),
            FailedCommitThenRestart => (|| {
                let toy = session.toy().ok()?;
                toy.invoke_new(&mut rng).ok()?;
                fs.inject(fs.ops(), Fault::SyncFails);
                toy.commit().err()?;
                toy.restart().ok()
            })()
            .is_some(),
            Close(plan) => session.close(*plan, &mut rng).is_ok() && session.open_for_editing().is_ok(),
            CancelledClose(plan) => session.cancel_close(*plan, &mut rng).is_ok(),
        };
        if !ok {
            break;
        }
        done += 1;
    }
    (session, done)
}

/// Checks a folder after a power cut against the session's model, and starts the next session
/// on it; returns the started session's `HEAD`, or `None` if no map is left (only if the create
/// never returned).
fn recover(dir: &MemDir, session: &mut Session, case: &str) -> Option<Head> {
    session.drop_toy();
    match open(&owned(dir)).unwrap_or_else(|e| panic!("{case}: the folder opens: {e}")) {
        Some(opened) => {
            session.model.check(&opened).unwrap_or_else(|v| panic!("{case}: {v}"));
            let (toy, _) = Toy::resume_in(folders(dir), session.model.clone()).unwrap_or_else(|e| panic!("{case}: the next session starts: {e}"));
            session.install(toy);
        }
        None => match UserFile::read(&dir.clone()).unwrap() {
            Some(user) => {
                session.model.check_closed(&user).unwrap_or_else(|v| panic!("{case}: {v}"));
                session.open_for_editing().unwrap_or_else(|e| panic!("{case}: the closed map opens: {e}"));
            }
            None => {
                assert_eq!(session.model.doc, Doc::default(), "{case}: no map is left only if none was acknowledged");
                return None;
            }
        },
    }
    session.toy.as_ref().map(|t| t.writer.head())
}

/// `invariant_a_ack_after_registration`: killed immediately after each reply of the scripted
/// session (the create, every commit, rollover, rotation, save, restart, close and open), with
/// either reboot model, the map recovers every transaction acknowledged by then: its group was
/// durable and its segment listed in a durable `HEAD` before the reply. The writer's `HEAD` is the
/// durable one.
#[test]
fn invariant_a_ack_after_registration() {
    for seed in 0..6 {
        let (fs, dir) = new_fs();
        let (_, total, _) = scripted(&fs, &dir, seed, usize::MAX);
        assert_eq!(total, SCRIPT.len() + 1, "seed {seed}: the script runs through");
        for kill in 1..=total {
            for outcome in [Outcome::LoseUnsynced, Outcome::Seeded(seed * 100 + kill as u64)] {
                let case = format!("seed {seed}, killed after reply {kill}, {outcome:?}");
                let (fs, dir) = new_fs();
                let (mut session, done, _) = scripted(&fs, &dir, seed, kill);
                assert_eq!(done, kill, "{case}");
                let head = session.toy.as_ref().map(|t| t.writer.head());
                fs.reboot_with(outcome);
                if let Some(head) = head {
                    let opened = open(&owned(&dir)).unwrap().expect("HEAD survives");
                    assert_eq!((opened.head.epoch, &opened.head.segments), (head.epoch, &head.segments), "{case}: the writer's HEAD is the durable one");
                }
                recover(&dir, &mut session, &case);
            }
        }
    }
}

/// Removes the first commit mark of `segment`, if it starts with one after its session header:
/// a whole record taken out, so the next one does not carry the next `Seq`.
fn cut_out_first_mark(fs: &MemFs, dir: &MemDir, segment: &Name) -> bool {
    const SESSION: usize = 33 + 16 + 4;
    const MARK: usize = 33 + 4;
    let mut bytes = Vec::new();
    dir.open_read(segment).unwrap().read_to_end(&mut bytes).unwrap();
    // The kind byte of the record after the session header.
    if bytes.len() <= SESSION + MARK || bytes[SESSION + 8] != fantasymapcraft_journal::Kind::COMMIT.get() {
        return false;
    }
    bytes.drain(SESSION..SESSION + MARK);
    fs.plant("recovery", segment, &bytes);
    true
}

/// `invariant_b_contiguous_seq`: sessions of random commands (invocations, retries, strokes
/// sealed, committed, withdrawn and failed), commits, rollovers, rotations, saves and closes, each
/// ended by a random fault and a seeded crash, recover a gap-free sequence of `Seq`s from just
/// after the watermark (groups, session headers and commit marks), across segments and sessions;
/// failed, withdrawn and lost transactions leave no gap, and recovery stops only at the end or a
/// torn tail, never at a gap. Then injected corruption (a whole record cut out of a listed segment)
/// is the one thing that stops it at a gap, and no session starts after it.
#[test]
fn invariant_b_contiguous_seq() {
    let mut corrupted = 0;
    for seed in 0..48 {
        let (fs, dir) = new_fs();
        let mut rng = Rng(seed);
        let mut session = Session::new(folders(&dir), 1000 + rng.below(6000));
        session.create().unwrap();
        for round in 0..5 {
            let case = format!("seed {seed}, session {round}");
            fs.inject(fs.ops() + rng.below(80), random_fault(&mut rng));
            for _ in 0..1 + rng.below(16) {
                let action = Action::choose(&mut rng);
                if session.act(&mut rng, action).is_err() {
                    break;
                }
            }
            fs.reboot_with(Outcome::Seeded(seed * 8 + round));
            if recover(&dir, &mut session, &case).is_none() {
                session.create().unwrap();
            }
        }
        let Some(toy) = session.toy.take() else { continue };
        let head = toy.writer.head();
        drop(toy);
        fs.reboot();
        if head.segments.iter().any(|s| cut_out_first_mark(&fs, &dir, &s.name)) {
            corrupted += 1;
            let opened = open(&owned(&dir)).unwrap().unwrap();
            assert!(matches!(opened.recovery.stop, Stop::Gap { .. }), "seed {seed}: a record cut out is a gap: {:?}", opened.recovery.stop);
            assert!(!opened.is_intact(), "seed {seed}: and corruption");
            assert!(Writer::start(owned(&dir), &opened).is_err(), "seed {seed}: no session starts after it");
        }
    }
    assert!(corrupted > 0, "some folders were corrupted");
}

/// What becomes of the user's file after the crash.
#[derive(Clone, Copy, Debug)]
enum UserFileFate {
    Deleted,
    Replaced,
    Stale,
}

/// `invariant_d_recoverable_without_user_file`: a fault at every operation of the scripted
/// session (a crash, a failed sync, a failed rename, a full disk, torn and short writes), then a
/// power cut with either reboot model, leaves a `HEAD` that names a durable checkpoint and lists
/// segments holding every durable record after its watermark: the map recovers everything
/// acknowledged with the user's file deleted, replaced by other bytes or stale, never reading it;
/// the next session continues it and leaves no leftover. When the crash fell in a close after
/// `HEAD` was removed, the map is closed and its user's file holds it.
///
/// The script's closes drive the close barrier with a stroke's pen down (not in the journal) and
/// commands behind it: one lifting the pen, one cancelled while it waits for pen-up (editing
/// resumes, new commands wait behind the stroke) and closed again later, lifting the pen, and one
/// closing anyway. Faults fire at the last operation before and the first after every barrier step
/// (admission stopping, each transaction ending, pen-up and its seal, "Close anyway", the cancel
/// and the editing after it, done and the final save), each followed by a checked recovery.
#[test]
fn invariant_d_recoverable_without_user_file() {
    let (steps, boundaries) = {
        let (fs, dir) = new_fs();
        let (session, done, boundaries) = scripted(&fs, &dir, 21, usize::MAX);
        assert_eq!(done, SCRIPT.len() + 1);
        drop(session);
        (fs.ops(), boundaries)
    };
    let took = |wanted: &dyn Fn(&BarrierStep) -> bool| boundaries.iter().filter(|(_, step)| wanted(step)).count();
    assert_eq!(
        took(&|s| matches!(s, BarrierStep::Begin { open: true, behind: 1.., .. })),
        4,
        "every close, the cancelled one too, begins with a pen down and commands behind it: {boundaries:?}"
    );
    assert_eq!(took(&|s| *s == BarrierStep::Cancelled), 1, "one close is cancelled: {boundaries:?}");
    assert_eq!(
        took(&|s| matches!(s, BarrierStep::Begin { open: true, behind: 3, .. })),
        1,
        "the close after it finds the pen still down, the command handed back and two more behind it: {boundaries:?}"
    );
    assert_eq!(took(&|s| *s == BarrierStep::PenUp), 2, "two closes lift the pen: {boundaries:?}");
    assert_eq!(took(&|s| *s == BarrierStep::CloseAnyway), 1, "one closes anyway: {boundaries:?}");
    assert_eq!(took(&|s| *s == BarrierStep::Ended(Ended::Withdrawn)), 1, "the abandoned stroke is withdrawn: {boundaries:?}");
    assert!(took(&|s| *s == BarrierStep::Ended(Ended::Committed)) >= 4, "the stroke lifted and the commands behind both commit: {boundaries:?}");
    assert_eq!(took(&|s| *s == BarrierStep::Done), 3, "every close not cancelled is done: {boundaries:?}");
    let mut fired_at = BTreeSet::new();
    let faults = [Fault::Crash, Fault::SyncFails, Fault::RenameFails, Fault::DiskFull, Fault::TornWrite { keep: 9 }, Fault::PartialWrite { keep: 20 }];
    let user = Name::new(USER_FILE).unwrap();
    for at in 0..steps {
        for (i, fault) in faults.iter().enumerate() {
            for outcome in [Outcome::LoseUnsynced, Outcome::Seeded(at)] {
                let fate = [UserFileFate::Deleted, UserFileFate::Replaced, UserFileFate::Stale][(at as usize + i) % 3];
                let case = format!("{fault:?} at operation {at}, {outcome:?}, user's file {fate:?}");
                let (fs, dir) = new_fs();
                fs.inject(at, fault.clone());
                let (mut session, _, _) = scripted(&fs, &dir, 21, usize::MAX);
                fired_at.extend(fs.fired().into_iter().map(|(op, _)| op));
                fs.reboot_with(outcome);
                if open(&owned(&dir)).unwrap().is_some() {
                    let user_dir = fs.dir("user");
                    match fate {
                        UserFileFate::Deleted => {
                            let _ = user_dir.remove(&user);
                        }
                        UserFileFate::Replaced => {
                            write_durable(&user_dir, &user, b"not a map").unwrap();
                        }
                        UserFileFate::Stale => {
                            let stale = UserFile { watermark: Seq::ZERO, tx_floor: None, doc: Doc::default() };
                            write_durable(&user_dir, &user, &stale.encode()).unwrap();
                        }
                    }
                }
                if recover(&dir, &mut session, &case).is_none() {
                    continue;
                }
                let mut rng = Rng(at);
                let toy = session.toy().unwrap();
                toy.invoke_new(&mut rng).unwrap();
                toy.commit().unwrap();
                fs.reboot();
                let next = format!("{case}, next session");
                recover(&dir, &mut session, &next);
                let opened = open(&owned(&dir)).unwrap().unwrap();
                let (files, named) = files_and_named(&dir, &opened);
                assert_eq!(files, named, "{next}: the next session retired every leftover");
            }
        }
    }
    for (op, step) in &boundaries {
        assert!(fired_at.contains(&op.saturating_sub(1)) && fired_at.contains(op), "faults fired right before and after {step:?} at operation {op}");
    }
}
