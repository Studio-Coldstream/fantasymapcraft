//! Group commit: one sync per commit, nothing acknowledged before it, and nothing after a failure.

use std::sync::atomic::Ordering;

use fantasymapcraft_journal::{Group, JournalError, Kind, Position, Stop, Writer};
use fantasymapcraft_testkit::memfs::{Fault, Outcome};

use crate::{Rng, Session, Wrapped, assert_prefix, new_fs, recover_from, recovered};

/// The file syncs one commit of `n` groups takes.
fn syncs_per_commit(n: usize) -> usize {
    let (_fs, dir) = new_fs();
    let wrapped = Wrapped::new(dir);
    let syncs = wrapped.syncs.clone();
    let mut writer = Writer::create(wrapped.owned(), &[], Position::ORIGIN).unwrap();
    let kind = Kind::app(Kind::FIRST_APP).unwrap();
    for i in 0..n {
        writer.submit(Group::new(None).record(kind, vec![i as u8; 100])).unwrap();
    }
    let before = syncs.load(Ordering::SeqCst);
    assert_eq!(writer.commit().unwrap().len(), n);
    syncs.load(Ordering::SeqCst) - before
}

#[test]
fn a_group_commit_syncs_once_however_many_groups_it_holds() {
    let one = syncs_per_commit(1);
    assert!(one > 0, "a commit syncs");
    assert_eq!(syncs_per_commit(16), one, "many groups share the sync of one");
}

/// Submitting acknowledges nothing and writes nothing: a crash before the commit loses the groups
/// without a trace, and none of them was ever reported durable.
#[test]
fn nothing_is_written_or_acknowledged_before_the_commit() {
    let (fs, dir) = new_fs();
    let mut rng = Rng(11);
    let mut s = Session::create(&dir);
    s.commit(&mut rng, 2).unwrap();
    let ops = fs.ops();
    for _ in 0..3 {
        s.submit(&mut rng);
    }
    assert_eq!(fs.ops(), ops, "submitting touches no file");
    assert!(s.writer.durable() < s.writer.next_seq(), "submitted groups are not durable");
    let segment = s.writer.segment();
    fs.reboot_with(Outcome::Seeded(11));
    assert_eq!(recovered(&recover_from(&dir, &[segment], Position::ORIGIN)), s.acked());
}

/// A failed sync acknowledges nothing, fences the writer, and is never retried into a false
/// success: after a reboot with any outcome, exactly the earlier acknowledged groups are there.
#[test]
fn a_failed_sync_acknowledges_nothing_and_fences_the_writer() {
    for seed in 0..32 {
        let (fs, dir) = new_fs();
        let mut rng = Rng(seed);
        let mut s = Session::create(&dir);
        s.commit_some(&mut rng, 3).unwrap();
        fs.inject(fs.ops(), Fault::SyncFails);
        assert!(s.commit_some(&mut rng, 3).is_err());
        let kind = Kind::app(Kind::FIRST_APP).unwrap();
        assert!(matches!(s.writer.submit(Group::new(None).record(kind, vec![1])), Err(JournalError::Fenced { .. })), "a fenced writer takes nothing");
        assert!(matches!(s.writer.commit(), Err(JournalError::Fenced { .. })), "a fenced writer commits nothing");
        let segment = s.writer.segment();
        fs.reboot_with(Outcome::Seeded(seed));
        let recovery = recover_from(&dir, &[segment], Position::ORIGIN);
        assert_prefix(&recovery, &s.sent, s.acked, &format!("seed {seed}"));
        assert_eq!(recovered(&recovery), s.acked(), "seed {seed}: what the failed sync covered is gone");
        assert!(matches!(recovery.stop, Stop::End | Stop::Torn { .. }));
    }
}
