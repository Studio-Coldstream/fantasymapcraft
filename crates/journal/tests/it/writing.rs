//! A commit taken apart (`Writer::begin`, `JournalWrite::run`, `Writer::finish`): what the writer
//! does while the write is out, and how a write that never comes back is decided. A held write is
//! one that was begun and not run: no thread and no waiting.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::Ordering;

use fantasymapcraft_journal::{Group, Invocation, InvocationId, InvocationKey, InvocationStatus, Invoked, JournalError, JournalWrite, Kind, Position, Writer};
use fantasymapcraft_testkit::memfs::{Fault, Outcome};

use crate::{Rng, Session, Wrapped, assert_opened, new_fs, owned, reopen};

/// The write of everything submitted.
fn begin(writer: &mut Writer) -> JournalWrite {
    writer.begin().unwrap().expect("groups are submitted")
}

fn group(tx: Option<fantasymapcraft_journal::TxId>) -> Group {
    Group::new(tx).record(Kind::app(Kind::FIRST_APP).unwrap(), vec![7; 40])
}

fn invocation(name: &[u8]) -> Invocation {
    Invocation { id: InvocationId::new(name.to_vec()).unwrap(), fingerprint: vec![1], outcome: Vec::new() }
}

/// While a write is out, before and after its thread is done with it, the writer takes nothing,
/// begins nothing and neither rolls over, rotates nor restarts, so no group can get a `Seq` that a
/// rollover would give away. The write then counts as if nobody had asked.
#[test]
fn nothing_is_submitted_while_a_write_is_out() {
    let (fs, dir) = new_fs();
    let mut rng = Rng(3);
    let mut s = Session::create(&dir);
    let sealed = s.txs.admit().unwrap();
    s.writer.seal(sealed, None, vec![1; 20]).unwrap();
    s.writer.commit().unwrap();
    let span = s.submit(&mut rng);
    let write = begin(&mut s.writer);

    let refuse = |s: &mut Session, when: &str| {
        let tx = s.txs.admit().unwrap();
        let before = (fs.ops(), s.writer.next_seq(), s.writer.durable(), s.writer.tx_floor(), s.writer.head());
        let w = &mut s.writer;
        let refused = [
            ("submit", w.submit(group(None)).map(drop)),
            ("invoke", w.invoke(invocation(b"new"), group(Some(tx))).map(drop)),
            ("seal", w.seal(tx, None, vec![2; 20]).map(drop)),
            ("withdraw", w.withdraw(sealed).map(drop)),
            ("fail", w.fail(sealed, Vec::new()).map(drop)),
            ("begin", w.begin().map(drop)),
            ("commit", w.commit().map(drop)),
            ("rollover", w.rollover()),
            ("checkpoint", w.checkpoint(w.durable(), &[])),
            ("restart", w.restart().map(drop)),
        ];
        for (what, result) in refused {
            assert_eq!(result, Err(JournalError::Writing), "{when}: {what}");
        }
        let after = (fs.ops(), s.writer.next_seq(), s.writer.durable(), s.writer.tx_floor(), s.writer.head());
        assert_eq!(after, before, "{when}: nothing changed");
    };
    refuse(&mut s, "before it ran");
    let done = write.run();
    refuse(&mut s, "after it ran");

    assert_eq!(s.writer.finish(done).unwrap(), vec![span], "it counts as if nobody had asked");
    s.writer.withdraw(sealed).unwrap();
    s.writer.commit().unwrap();
}

/// A group being written is neither forgotten nor acknowledged: a retry of its invocation, or of
/// the one its input was sealed for, attaches to it, and only `finish` takes it into the books,
/// also when its bytes have been synced for long.
#[test]
fn a_group_being_written_is_known_and_not_acknowledged() {
    let (_fs, dir) = new_fs();
    let mut s = Session::create(&dir);
    let (sealed, edit) = (s.txs.admit().unwrap(), s.txs.admit().unwrap());
    let of_seal = invocation(b"stroke");
    let key = InvocationKey { id: of_seal.id.clone(), fingerprint: of_seal.fingerprint.clone() };
    s.writer.seal(sealed, Some(key.clone()), vec![1; 20]).unwrap();
    s.writer.invoke(invocation(b"edit"), group(Some(edit))).unwrap();
    let durable = s.writer.durable();
    let write = begin(&mut s.writer);

    let known = |s: &mut Session, when: &str| {
        for of in [of_seal.clone(), invocation(b"edit")] {
            assert!(matches!(s.writer.status(&of.id), InvocationStatus::Pending(_)), "{when}: {} is pending", of.id);
            let tx = s.txs.admit().unwrap();
            let retry = s.writer.invoke(of, group(Some(tx))).unwrap();
            assert!(matches!(retry, Invoked::Known(InvocationStatus::Pending(_))), "{when}: a retry attaches to it: {retry:?}");
        }
        assert_eq!(s.writer.durable(), durable, "{when}: nothing is acknowledged");
        assert!(s.writer.books().inputs().get(sealed).is_none(), "{when}: the books don't have it");
    };
    known(&mut s, "before it ran");
    let done = write.run();
    known(&mut s, "after it ran");

    s.writer.finish(done).unwrap();
    assert!(s.writer.durable() > durable);
    assert!(matches!(s.writer.status(&invocation(b"edit").id), InvocationStatus::Committed(_)));
    assert!(s.writer.books().inputs().get(sealed).is_some());
    assert!(matches!(s.writer.seal(sealed, Some(key), vec![1; 20]), Err(JournalError::InputState { .. })), "sealed once only");
}

/// A write whose thread ended without handing it back: its groups are in doubt, the writer is
/// fenced, and a restart decides each by whether the file holds it whole. They are not there when it
/// never ran, all there when it ended after the sync, and a prefix when it was cut. What the restart said survives a crash,
/// and so do the groups written after it.
#[test]
fn a_write_lost_before_or_after_its_sync_is_decided_by_what_the_file_holds() {
    // What the thread did with the write, and whether all, none or (`None`) some of its groups are there.
    let cases =
        [(None, Some(false)), (Some(None), Some(true)), (Some(Some(Fault::PartialWrite { keep: 30 })), None), (Some(Some(Fault::SyncFails)), Some(true))];
    for (ran, whole) in cases {
        for seed in 0..8 {
            let case = format!("{ran:?}, seed {seed}");
            let (fs, dir) = new_fs();
            let mut rng = Rng(seed);
            let mut s = Session::create(&dir);
            s.commit(&mut rng, 2).unwrap();
            for _ in 0..3 {
                s.submit(&mut rng);
            }
            let write = begin(&mut s.writer);
            match &ran {
                None => drop(write),
                Some(fault) => {
                    if let Some(fault) = fault {
                        // The second group's write, for a cut one.
                        fs.inject(fs.ops() + 1, fault.clone());
                    }
                    drop(write.run());
                    assert_eq!(fs.fired().len(), usize::from(fault.is_some()), "{case}: the fault fired");
                }
            }
            let in_doubt: Vec<_> = s.sent[s.acked..].iter().map(|g| g.span).collect();
            let lost = s.writer.lost();
            assert!(matches!(&lost, Err(JournalError::InDoubt { groups, .. }) if *groups == in_doubt), "{case}: {lost:?}");
            assert!(s.writer.fenced().is_some(), "{case}: the writer is fenced");
            assert_eq!(s.writer.lost(), Ok(()), "{case}: it is lost once");

            let resolved = s.restart().unwrap();
            match whole {
                Some(true) => assert!(resolved.lost.is_empty(), "{case}: {resolved:?}"),
                Some(false) => assert!(resolved.committed.is_empty(), "{case}: {resolved:?}"),
                None => assert!(!resolved.committed.is_empty() && !resolved.lost.is_empty(), "{case}: {resolved:?}"),
            }
            s.commit(&mut rng, 2).unwrap();
            fs.reboot_with(if seed % 2 == 0 { Outcome::LoseUnsynced } else { Outcome::Seeded(seed) });
            let got = assert_opened(&reopen(&dir).unwrap(), &s.sent, s.acked, &case);
            assert_eq!(got.len(), s.acked, "{case}: exactly what was acknowledged");
        }
    }
}

/// A panic inside an ordinary `commit`, caught further out by a caller that keeps the writer, leaves
/// it as a write that was lost does: fenced, the groups in doubt, and a restart decides them. They are
/// not there when the write panicked, and all there when the sync did. The panic goes on to the caller.
#[test]
fn a_commit_that_panics_leaves_its_groups_in_doubt() {
    for in_sync in [false, true] {
        let case = format!("in the sync: {in_sync}");
        let (fs, dir) = new_fs();
        let wrapped = Wrapped::new(dir.clone());
        let mut rng = Rng(9);
        let mut s = Session::with(Writer::create(wrapped.owned(), &[], Position::ORIGIN).unwrap(), Default::default());
        s.commit(&mut rng, 2).unwrap();
        let in_doubt = [s.submit(&mut rng), s.submit(&mut rng)];
        if in_sync { &wrapped.sync_panics } else { &wrapped.write_panics }.store(true, Ordering::SeqCst);
        let panic = catch_unwind(AssertUnwindSafe(|| s.writer.commit())).expect_err("the panic reaches the caller");
        assert_eq!(panic.downcast_ref::<&str>(), Some(&"a test's file panicked"), "{case}: the same panic");

        assert!(matches!(s.writer.fenced(), Some(JournalError::InDoubt { groups, .. }) if *groups == in_doubt), "{case}: {:?}", s.writer.fenced());
        assert!(matches!(s.writer.submit(group(None)), Err(JournalError::Fenced { .. })), "{case}");
        let resolved = s.restart().unwrap();
        assert_eq!(resolved.committed.len(), if in_sync { in_doubt.len() } else { 0 }, "{case}: {resolved:?}");
        s.commit(&mut rng, 2).unwrap();
        fs.reboot();
        assert_eq!(assert_opened(&reopen(&dir).unwrap(), &s.sent, s.acked, &case).len(), s.acked, "{case}");
    }
}

/// Only a write that nobody has any more is lost: while its thread still has it, or its result
/// waits to be finished, nothing is put in doubt, and the write goes on to count.
#[test]
fn a_write_is_not_lost_while_somebody_has_it() {
    let (_fs, dir) = new_fs();
    let mut rng = Rng(5);
    let mut s = Session::create(&dir);
    assert_eq!(s.writer.lost(), Ok(()), "with no write out there is nothing to lose");
    let span = s.submit(&mut rng);
    let write = begin(&mut s.writer);
    assert_eq!(s.writer.lost(), Err(JournalError::Writing));
    // On a thread of its own, as a host runs it.
    let done = std::thread::spawn(move || write.run()).join().unwrap();
    assert_eq!(s.writer.lost(), Err(JournalError::Writing));
    assert!(s.writer.fenced().is_none());
    assert_eq!(s.writer.finish(done).unwrap(), vec![span]);
}

/// A write finished on a writer that has another one out, or none, changes nothing there: no group
/// of either is acknowledged by it, and the writer's own write still counts.
#[test]
fn only_the_write_that_is_out_is_finished() {
    let (_fs, dir) = new_fs();
    let (_other_fs, other_dir) = new_fs();
    let mut rng = Rng(6);
    let mut s = Session::create(&dir);
    let mut other = Writer::create(owned(&other_dir), &[], Position::ORIGIN).unwrap();
    // Each time the other writer's own write, which it would have taken.
    let foreign = |other: &mut Writer| {
        other.submit(group(None)).unwrap();
        begin(other).run()
    };
    let durable = s.writer.durable();
    assert_eq!(s.writer.finish(foreign(&mut other)), Err(JournalError::ForeignWrite), "with none out");
    assert!(matches!(other.lost(), Err(JournalError::InDoubt { .. })), "the refused write is gone, so it is lost where it belongs");
    other.restart().unwrap();
    let span = s.submit(&mut rng);
    let write = begin(&mut s.writer);
    assert_eq!(s.writer.finish(foreign(&mut other)), Err(JournalError::ForeignWrite), "with another one out");
    assert_eq!(s.writer.durable(), durable);
    assert!(s.writer.fenced().is_none());
    assert_eq!(s.writer.finish(write.run()).unwrap(), vec![span]);
}

/// The write that fills the segment rolls it over when it is finished, not before: until then
/// `HEAD` is as it was. The next group goes to the new segment, and everything comes back. When that
/// rollover fails, the write's groups stay acknowledged and the writer is fenced.
#[test]
fn a_full_segment_rolls_over_when_its_write_is_finished() {
    for fails in [false, true] {
        let (fs, dir) = new_fs();
        let mut rng = Rng(8);
        let mut s = Session::create(&dir);
        s.writer.set_segment_limit(1);
        let first = s.submit(&mut rng);
        let (head, ops) = (s.writer.head(), fs.ops());
        let write = begin(&mut s.writer);
        assert_eq!(fs.ops(), ops, "beginning a write touches no file");
        let done = write.run();
        assert_eq!(s.writer.head(), head, "the segment is still the active one");
        if fails {
            fs.inject(fs.ops(), Fault::SyncFails);
        }
        assert_eq!(s.writer.finish(done).unwrap(), vec![first], "acknowledged, whatever the rollover did");
        s.acked = s.sent.len();
        assert_eq!(s.writer.fenced().is_some(), fails);
        if fails {
            s.restart().unwrap();
        }
        assert!(s.writer.head().epoch > head.epoch);
        s.commit(&mut rng, 1).unwrap();
        fs.reboot();
        let got = assert_opened(&reopen(&dir).unwrap(), &s.sent, s.acked, &format!("rollover fails: {fails}"));
        assert_eq!(got.len(), s.sent.len());
    }
}
