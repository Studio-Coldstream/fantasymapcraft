//! `HEAD` publication: nothing is acknowledged in a segment before a durable `HEAD` lists it, at
//! any step of a rollover; fencing and restart with a new epoch, also under faults in the
//! resolution; and two writers told apart by the epoch.

use std::sync::atomic::Ordering;

use fantasymapcraft_base::io::{DirCap, RefusalKind};
use fantasymapcraft_journal::{Group, JournalError, Kind, Writer};
use fantasymapcraft_testkit::memfs::{Fault, MemDir, MemFs, Outcome};

use crate::{Rng, Session, Wrapped, assert_opened, new_fs, owned, recovered, reopen};

fn kind() -> Kind {
    Kind::app(Kind::FIRST_APP).unwrap()
}

/// The faults a rollover meets at each of its steps: creating the segment, writing and syncing
/// its header and its name, reading the current `HEAD`, writing, syncing and renaming the new one,
/// syncing the folder, and retiring.
fn faults() -> Vec<Fault> {
    vec![Fault::Crash, Fault::TornWrite { keep: 5 }, Fault::PartialWrite { keep: 5 }, Fault::SyncFails, Fault::RenameFails, Fault::DiskFull]
}

fn rollover_steps() -> u64 {
    let (fs, dir) = new_fs();
    let mut s = Session::create(&dir);
    s.commit(&mut Rng(3), 2).unwrap();
    let before = fs.ops();
    s.writer.rollover().unwrap();
    fs.ops() - before
}

/// A fault at any step of a rollover: until a `HEAD` listing the new segment is durable, nothing
/// is acknowledged in it; a writer that failed takes nothing until a restart publishes a new epoch
/// (also when only the folder sync after the new `HEAD`'s rename failed, so the `HEAD` in place
/// may not survive); and every acknowledged group survives the crash that follows.
#[test]
fn a_group_is_never_acknowledged_in_a_segment_no_durable_head_lists() {
    let steps = rollover_steps();
    for step in 0..steps {
        for fault in faults() {
            for outcome in [Outcome::LoseUnsynced, Outcome::Seeded(step), Outcome::Seeded(step + 77)] {
                let case = format!("{fault:?} at rollover step {step}, {outcome:?}");
                let (fs, dir) = new_fs();
                let mut rng = Rng(3);
                let mut s = Session::create(&dir);
                s.commit(&mut rng, 2).unwrap();
                let epoch = s.writer.head().epoch;
                fs.inject(fs.ops() + step, fault.clone());
                let rolled = s.writer.rollover();
                if rolled.is_err() {
                    assert!(s.writer.fenced().is_some(), "{case}: a failed rollover fences the writer");
                    let refused = s.writer.submit(Group::new(None).record(kind(), vec![1]));
                    assert!(matches!(refused, Err(JournalError::Fenced { .. })), "{case}: a fenced writer takes nothing: {refused:?}");
                    if !fs.is_crashed() {
                        s.restart().unwrap_or_else(|e| panic!("{case}: the restart publishes a new epoch: {e:?}"));
                        assert!(s.writer.head().epoch > epoch, "{case}: a new epoch");
                    }
                }
                if !fs.is_crashed() {
                    // The fault may also fire here, if the rollover did not reach it.
                    let _ = s.commit(&mut rng, 2);
                }
                fs.reboot_with(outcome);
                let opened = reopen(&dir).expect("HEAD survives");
                assert_opened(&opened, &s.sent, s.acked, &case);
            }
        }
    }
}

/// A session whose last commit failed, leaving its groups in doubt: `fault` armed `at` operations
/// into the commit of three groups, after two acknowledged ones.
fn in_doubt(seed: u64, at: u64, fault: Fault) -> (MemFs, MemDir, Session, Rng) {
    let (fs, dir) = new_fs();
    let mut rng = Rng(seed);
    let mut s = Session::create(&dir);
    s.commit(&mut rng, 2).unwrap();
    fs.inject(fs.ops() + at, fault);
    assert!(s.commit(&mut rng, 3).is_err(), "seed {seed}: the commit fails");
    (fs, dir, s, rng)
}

/// In-doubt outcome under a crash during the resolution: a fault at every step of a restart, with
/// either reboot model, leaves a folder that recovers every acknowledged group and at most the
/// groups in doubt after them; a restart that returned has its outcome survive.
#[test]
fn in_doubt_outcome_survives_a_fault_at_every_step_of_the_resolution() {
    let steps = {
        let (fs, _dir, mut s, _) = in_doubt(1, 0, Fault::SyncFails);
        let before = fs.ops();
        s.restart().unwrap();
        fs.ops() - before
    };
    for step in 0..steps {
        for fault in faults() {
            for outcome in [Outcome::LoseUnsynced, Outcome::Seeded(step)] {
                let case = format!("{fault:?} at restart step {step}, {outcome:?}");
                let (fs, dir, mut s, mut rng) = in_doubt(1, 0, Fault::SyncFails);
                fs.inject(fs.ops() + step, fault.clone());
                let restarted = s.restart();
                if restarted.is_err() {
                    assert!(s.writer.fenced().is_some(), "{case}: a failed restart stays fenced");
                    if !fs.is_crashed() {
                        s.restart().unwrap_or_else(|e| panic!("{case}: a second restart resolves: {e:?}"));
                    }
                }
                if !fs.is_crashed() {
                    let _ = s.commit(&mut rng, 2);
                }
                fs.reboot_with(outcome);
                assert_opened(&reopen(&dir).expect("HEAD survives"), &s.sent, s.acked, &case);
            }
        }
    }
}

/// A process that ended between a write and its sync leaves records that only the page cache
/// holds; the next session makes them durable before it seals the segment after them, so the
/// groups it acknowledges next are never cut off by a crash.
#[test]
fn a_new_session_makes_what_it_recovered_durable_before_sealing_it() {
    let (fs, dir) = new_fs();
    let wrapped = Wrapped::new(dir.clone());
    let mut rng = Rng(9);
    let mut one = Session::with(Writer::create(wrapped.owned(), &[], fantasymapcraft_journal::Position::ORIGIN).unwrap(), Default::default());
    one.commit(&mut rng, 2).unwrap();
    wrapped.skip.store(true, Ordering::SeqCst);
    assert!(one.commit(&mut rng, 2).is_err(), "the process ends before the sync");
    drop(one.writer);

    // The next process, with no reboot: it reads the unsynced groups and continues after them.
    let (mut two, opened) = Session::resume(&dir);
    assert_eq!(recovered(&opened.recovery), one.sent, "the unsynced groups are still readable");
    two.commit(&mut rng, 2).unwrap();
    fs.reboot();
    let all: Vec<_> = one.sent.iter().chain(&two.sent).cloned().collect();
    assert_opened(&reopen(&dir).unwrap(), &all, all.len(), "after a crash");
}

/// A second writer that opens the folder publishes the next epoch; the first one then finds an
/// epoch it did not publish at its next publication and stops for good, publishing nothing,
/// while the second one goes on.
#[test]
fn two_writers_on_one_folder_are_told_apart_by_the_epoch() {
    let (fs, dir) = new_fs();
    let mut rng = Rng(4);
    let mut first = Session::create(&dir);
    first.commit(&mut rng, 2).unwrap();
    let (mut second, _) = Session::resume(&dir);
    assert!(second.writer.head().epoch > first.writer.head().epoch, "the second writer publishes a later epoch");
    second.commit(&mut rng, 2).unwrap();
    let head = reopen(&dir).unwrap().head;

    for (what, result) in [("a rollover", first.writer.rollover()), ("a restart", first.writer.restart().map(drop))] {
        assert!(matches!(result, Err(JournalError::Superseded { .. })), "{what} of the first writer: {result:?}");
    }
    assert!(first.writer.checkpoint(first.writer.durable(), &[]).is_err(), "a superseded writer is fenced");
    assert!(matches!(first.writer.submit(Group::new(None).record(kind(), vec![1])), Err(JournalError::Fenced { .. })));
    assert_eq!(reopen(&dir).unwrap().head, head, "the first writer published nothing");

    second.writer.rollover().unwrap();
    second.commit(&mut rng, 1).unwrap();
    fs.reboot();
    let all: Vec<_> = first.sent.iter().chain(&second.sent).cloned().collect();
    assert_opened(&reopen(&dir).unwrap(), &all, all.len(), "the second writer's groups");
}

/// A folder that holds a map is never created over.
#[test]
fn a_map_is_never_created_over() {
    let (_fs, dir) = new_fs();
    let mut s = Session::create(&dir);
    s.commit(&mut Rng(1), 1).unwrap();
    let refused = Writer::create(owned(&dir), &[], fantasymapcraft_journal::Position::ORIGIN).err();
    assert!(matches!(&refused, Some(JournalError::Io(e)) if e.kind() == RefusalKind::AlreadyExists), "{refused:?}");
    assert_opened(&reopen(&dir).unwrap(), &s.sent, s.acked, "the map is intact");
}

/// A folder whose recovery stops before the end of what `HEAD` lists, anywhere but at a torn tail
/// of the active segment, is corrupt: no writer starts on it, and it is left as it is.
#[test]
fn no_writer_starts_after_corruption() {
    let (fs, dir) = new_fs();
    let mut rng = Rng(12);
    let mut s = Session::create(&dir);
    s.commit(&mut rng, 3).unwrap();
    s.writer.rollover().unwrap();
    s.commit(&mut rng, 1).unwrap();
    fs.reboot();
    let sealed = reopen(&dir).unwrap().head.segments[0].clone();
    let mut bytes = Vec::new();
    dir.open_read(&sealed.name).unwrap().read_to_end(&mut bytes).unwrap();
    fs.plant("recovery", &sealed.name, &bytes[..bytes.len() - 1]);

    let opened = reopen(&dir).unwrap();
    assert!(!opened.is_intact(), "a sealed segment cut short is corruption: {:?}", opened.recovery.stop);
    let refused = Writer::start(owned(&dir), &opened).err();
    assert!(matches!(refused, Some(JournalError::Unrecoverable(_))), "{refused:?}");
    assert_eq!(reopen(&dir).unwrap(), opened, "the folder is left as it is");
}
