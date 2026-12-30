//! A group commit under every write fault at every step: recovery ends at the last whole durable
//! record.

use fantasymapcraft_journal::{Group, Kind, Position, Recovery, SegmentRef, Stop, Torn, TxId, TxIds, Writer};
use fantasymapcraft_testkit::memfs::{Fault, MemDir, MemFs, Outcome};

use crate::{Rng, Session, assert_prefix, new_fs, owned, recover_from, recovered, reopen};

/// The groups committed before the faulty commit, and in it.
const BEFORE: u64 = 2;
const BATCH: u64 = 3;

/// Every write fault. Each tears what it touches (no record of the faulty commit is left whole on
/// the disk) except the last, a "torn" write that keeps all of itself, so the first group of the
/// commit can survive unacknowledged.
fn faults() -> Vec<(Fault, bool)> {
    vec![
        (Fault::Crash, true),
        (Fault::TornWrite { keep: 1 }, true),
        (Fault::TornWrite { keep: 30 }, true),
        (Fault::TornWriteRanges { ranges: vec![0..8, 16..24] }, true),
        (Fault::PartialWrite { keep: 1 }, true),
        (Fault::PartialWrite { keep: 30 }, true),
        (Fault::SyncFails, true),
        (Fault::DiskFull, true),
        (Fault::TornWrite { keep: usize::MAX }, false),
    ]
}

/// The operations a commit of the batch takes, measured on a fault-free run of the same groups.
fn commit_steps() -> u64 {
    let (fs, dir) = new_fs();
    let mut rng = Rng(7);
    let mut s = Session::create(&dir);
    s.commit(&mut rng, BEFORE).unwrap();
    let start = fs.ops();
    s.commit(&mut rng, BATCH).unwrap();
    fs.ops() - start
}

#[test]
fn a_fault_in_a_group_commit_leaves_recovery_at_the_last_whole_durable_record() {
    let steps = commit_steps();
    for step in 0..steps {
        for (fault, tears) in faults() {
            for outcome in [Outcome::LoseUnsynced, Outcome::Seeded(step), Outcome::Seeded(step + 100)] {
                let case = format!("{fault:?} at step {step}, {outcome:?}");
                let (fs, dir) = new_fs();
                let mut rng = Rng(7);
                let mut s = Session::create(&dir);
                s.commit(&mut rng, BEFORE).unwrap();
                let durable_len = s.writer.segment_len();
                fs.inject(fs.ops() + step, fault.clone());
                let result = s.commit(&mut rng, BATCH);
                assert_eq!(result.is_err(), !fs.fired().is_empty(), "{case}: the commit fails exactly when the fault fires");
                let segment = s.writer.segment();
                fs.reboot_with(outcome);

                let recovery = recover_from(&dir, std::slice::from_ref(&segment), Position::ORIGIN);
                assert_prefix(&recovery, &s.sent, s.acked, &case);
                assert!(matches!(recovery.stop, Stop::End | Stop::Torn { .. }), "{case}: a crash leaves at most a torn tail: {:?}", recovery.stop);
                if result.is_err() && tears && outcome == Outcome::LoseUnsynced {
                    assert_eq!(recovered(&recovery), s.acked(), "{case}: exactly the acknowledged groups");
                    if let Stop::Torn { valid_len, .. } = recovery.stop {
                        assert_eq!(valid_len, durable_len, "{case}: the kept prefix is the durable one");
                    }
                }
            }
        }
    }
}

/// A session whose last group is cut between its two records: the cut group's transaction and
/// the segment that recovery must seal before it.
struct Cut {
    first: SegmentRef,
    recovery: Recovery,
    /// The transaction of the cut group.
    dropped: TxId,
    /// The length of the kept prefix: the session header, the whole group before the cut and the
    /// cut commit's mark.
    kept: u64,
}

fn cut_group(fs: &MemFs, dir: &MemDir) -> Cut {
    let kind = Kind::app(Kind::FIRST_APP).unwrap();
    let mut txs = TxIds::default();
    let mut writer = Writer::create(owned(dir), &[], Position::ORIGIN).unwrap();
    let before = writer.segment_len();
    writer.submit(Group::new(Some(txs.admit().unwrap())).record(kind, vec![1; 300])).unwrap();
    writer.commit().unwrap();
    let committed = writer.segment_len();
    // The next commit's mark and the first record of its group are as long as the commit just
    // written: its mark and its one record.
    let one_record = (committed - before) as usize;
    let mark = (fantasymapcraft_journal::record::HEADER_LEN + fantasymapcraft_journal::record::TRAILER_LEN) as u64;
    let kept = committed + mark;
    let dropped = txs.admit().unwrap();
    fs.inject(fs.ops(), Fault::TornWrite { keep: one_record });
    writer.submit(Group::new(Some(dropped)).record(kind, vec![2; 300]).record(kind, vec![3; 300])).unwrap();
    assert!(writer.commit().is_err());
    fs.reboot();
    let first = writer.segment();
    let recovery = recover_from(dir, std::slice::from_ref(&first), Position::ORIGIN);
    Cut { first, recovery, dropped, kept }
}

/// A crash that cuts a group between two of its records drops the whole group, and the next
/// session reuses its `Seq`s: the whole record left behind is never read again.
#[test]
fn a_group_cut_between_its_records_is_dropped_whole() {
    let (fs, dir) = new_fs();
    let Cut { first, recovery, kept, .. } = cut_group(&fs, &dir);
    assert_eq!(recovery.groups.len(), 1, "the cut group is dropped");
    assert_eq!(recovery.stop, Stop::Torn { segment: first.name.clone(), valid_len: kept, why: Torn::IncompleteGroup });

    let kind = Kind::app(Kind::FIRST_APP).unwrap();
    let mut next = Writer::start(owned(&dir), &reopen(&dir).unwrap()).unwrap();
    let sealed = &next.head().segments[0];
    assert_eq!((sealed.first, sealed.last), (first.first, Some(recovery.last())), "the next session seals the segment at the recovered end");
    assert_ne!(sealed.name, first.name, "as a durable copy of its whole groups");
    let span = next.submit(Group::new(None).record(kind, vec![4; 10])).unwrap();
    next.commit().unwrap();
    let both = recover_from(&dir, &next.head().segments, Position::ORIGIN);
    assert_eq!(both.stop, Stop::End);
    assert_eq!(both.groups.last().map(|g| g.span()), Some(span), "the next session's group follows the kept one");
    assert_eq!(both.groups.len(), 2);
}

/// The `TxId` of a dropped group stays below every later admission across two restarts, the
/// second with no transaction in between: the next session's header keeps the floor durable
/// once the sealed segment no longer lets recovery read the dropped record.
#[test]
fn a_dropped_groups_txid_is_never_admitted_again_across_restarts() {
    let (fs, dir) = new_fs();
    let Cut { recovery, dropped, .. } = cut_group(&fs, &dir);
    assert!(recovery.tx_floor() >= Some(dropped), "the first recovery reads the dropped group's whole record");

    // A restart that admits and journals nothing, then a crash.
    let quiet = Writer::start(owned(&dir), &reopen(&dir).unwrap()).unwrap();
    let segments = quiet.head().segments;
    fs.reboot();
    let again = recover_from(&dir, &segments, Position::ORIGIN);
    assert_eq!(again.stop, Stop::End);
    assert!(TxIds::after(again.tx_floor()).admit().unwrap() > dropped, "the next admission is above the dropped transaction");
}
