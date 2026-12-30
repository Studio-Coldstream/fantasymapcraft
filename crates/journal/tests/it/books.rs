//! The journal's books under faults: invariant C (exactly once, through rotation), the in-doubt
//! outcome reported to the caller, and a new process that never builds on bytes an earlier one
//! could not save.

use fantasymapcraft_journal::{Invocation, InvocationId, InvocationStatus, Invoked, JournalError};
use fantasymapcraft_testkit::kill::Error as KillError;
use fantasymapcraft_testkit::memfs::{Fault, Outcome};

use crate::toy::{Toy, recovered_doc};
use crate::{Rng, new_fs, reopen};
use fantasymapcraft_testkit::kill::memory::random_fault;

/// Invariant C: sessions of invocations, retries, strokes sealed and then committed, withdrawn or
/// failed, rollovers and rotations, each ended by a random fault and a crash with either reboot
/// model. After each crash ([`crate::toy::Model::check`]): nothing is applied twice, every
/// acknowledged invocation is applied once with its original result, withdrawn or failed inputs
/// are never offered and unfinished ones always are. Then retrying every invocation id returns the
/// original result of each committed one, also once rotation retired its segment, and applies the
/// lost ones once; and a last crash keeps exactly that document.
#[test]
fn invariant_c_exactly_once() {
    let mut committed = 0;
    let mut compacted = 0;
    for seed in 0..40 {
        let (fs, dir) = new_fs();
        let mut rng = Rng(seed);
        let mut toy = Toy::create(dir.clone()).unwrap();
        for session in 0..3 {
            let case = format!("seed {seed}, session {session}");
            toy.writer.set_segment_limit(1500 + rng.below(3000));
            fs.inject(fs.ops() + rng.below(600), random_fault(&mut rng));
            for _ in 0..30 {
                if toy.step(&mut rng).is_err() {
                    break;
                }
            }
            fs.reboot_with(if session % 2 == 0 { Outcome::LoseUnsynced } else { Outcome::Seeded(seed * 8 + session) });
            let (next, opened) = Toy::resume(dir.clone(), std::mem::take(&mut toy.model)).unwrap();
            toy = next;
            toy.model.check(&opened).unwrap_or_else(|v| panic!("{case}: {v}"));
            let (c, r) = toy.retry_all().unwrap();
            committed += c;
            compacted += r;
            let doc = &toy.model.doc.applied;
            assert!(doc.iter().all(|id| doc.iter().filter(|d| *d == id).count() == 1), "{case}: the retries applied nothing twice");
            let sent = toy.model.sent.len();
            assert_eq!(doc.len(), sent, "{case}: after the retries every invocation is applied, once");
        }
        fs.reboot();
        assert_eq!(recovered_doc(&reopen(&dir).unwrap()), toy.model.doc.applied, "seed {seed}: the last crash keeps the document");
    }
    assert!(compacted > 0, "some retried invocations were recorded only in a checkpoint");
    assert!(committed > compacted, "and others still in listed segments");
}

/// A known invocation id with other parameters is refused, and nothing is submitted.
#[test]
fn a_known_invocation_with_other_parameters_is_refused() {
    let (_fs, dir) = new_fs();
    let mut toy = Toy::create(dir.clone()).unwrap();
    let id = InvocationId::new(*b"same").unwrap();
    let tx = toy.admit().unwrap();
    toy.invoke(&id, Some(tx), Vec::new()).unwrap();
    let other = Invocation { id: id.clone(), fingerprint: b"other parameters".to_vec(), outcome: Vec::new() };
    let next = toy.writer.next_seq();
    for _ in 0..2 {
        let refused = toy.writer.invoke(other.clone(), fantasymapcraft_journal::Group::new(None));
        assert!(matches!(refused, Err(JournalError::FingerprintMismatch { .. })), "{refused:?}");
        assert_eq!(toy.writer.next_seq(), next, "nothing submitted");
        toy.commit().unwrap();
    }
}

/// The faults that leave a commit in doubt, each armed `at` operations into it: a sync failure
/// after every group was written, and a disk that fills during the second group's write.
fn in_doubt_faults() -> [(Fault, u64); 3] {
    [(Fault::SyncFails, 0), (Fault::PartialWrite { keep: 50 }, 1), (Fault::DiskFull, 2)]
}

/// A session with acknowledged invocations, then a commit of three invocations and a stroke seal
/// that `fault` leaves in doubt. Returns the ids in doubt.
fn in_doubt_session(fs: &fantasymapcraft_testkit::memfs::MemFs, toy: &mut Toy, rng: &mut Rng, fault: Fault, at: u64) -> Vec<InvocationId> {
    for _ in 0..4 {
        toy.step(rng).unwrap();
    }
    let ids: Vec<InvocationId> = (0..3).map(|_| toy.invoke_new(rng).unwrap()).collect();
    toy.seal(rng).unwrap();
    fs.inject(fs.ops() + at, fault);
    let failed = toy.commit();
    assert!(matches!(failed, Err(KillError::Journal(JournalError::InDoubt { .. }))), "{failed:?}");
    ids
}

/// `in_doubt_outcome`: a failed commit (a failed sync after every group was written, or a write cut
/// short by a full disk) fences the writer and marks its invocations in doubt (a retry attaches to
/// them, submitting nothing); recovery resolves each by the presence of its group (all of them
/// after the failed sync; the whole ones before the cut otherwise, the rest lost, their `Seq`s
/// taken by the next segment), and the caller learns which: in the same process from [`Writer::restart`]'s
/// `Resolved::invocations`, in a new process after a crash from [`Writer::status`]. Each resolution
/// survives a later crash.
///
/// [`Writer::restart`]: fantasymapcraft_journal::Writer::restart
/// [`Writer::status`]: fantasymapcraft_journal::Writer::status
#[test]
fn in_doubt_outcome() {
    for seed in 0..8 {
        for (fault, at) in in_doubt_faults() {
            for restart in [true, false] {
                let outcome = Outcome::Seeded(seed);
                let case = format!("seed {seed}, {fault:?}, restart {restart}");
                let (fs, dir) = new_fs();
                let mut rng = Rng(seed);
                let mut toy = Toy::create(dir.clone()).unwrap();
                let ids = in_doubt_session(&fs, &mut toy, &mut rng, fault.clone(), at);
                assert!(toy.writer.fenced().is_some(), "{case}: the failure fences the writer");
                for id in &ids {
                    assert!(matches!(toy.writer.status(id), InvocationStatus::InDoubt(_)), "{case}: {id} is in doubt");
                    let tx = toy.admit().unwrap();
                    let retry = toy.invoke(id, Some(tx), Vec::new()).unwrap();
                    assert!(matches!(retry, Invoked::Known(InvocationStatus::InDoubt(_))), "{case}: a retry attaches to it: {retry:?}");
                }

                let resolved: Vec<(InvocationId, bool)> = if restart {
                    let resolved = toy.writer.restart().unwrap();
                    let got: Vec<&InvocationId> = resolved.invocations.iter().map(|(id, _)| id).collect();
                    assert_eq!(got, ids.iter().collect::<Vec<_>>(), "{case}: every invocation in doubt is reported, in order");
                    for (id, status) in &resolved.invocations {
                        let committed = matches!(status, InvocationStatus::Committed(entry) if resolved.committed.iter().any(|g| g.first == entry.command));
                        assert!(committed || *status == InvocationStatus::NotCommitted, "{case}: {id} is committed or lost: {status:?}");
                        assert_eq!(&toy.writer.status(id), status, "{case}: the writer agrees");
                    }
                    if fault == Fault::SyncFails {
                        assert!(resolved.lost.is_empty(), "{case}: groups written whole, read back by the restart, commit: {resolved:?}");
                    } else {
                        // A write cut short: the whole groups before the cut commit; the cut one and
                        // those after it are lost, and the next segment takes their Seqs.
                        assert!(!resolved.committed.is_empty() && !resolved.lost.is_empty(), "{case}: {resolved:?}");
                        assert!(toy.writer.segment().first <= resolved.lost[0].first, "{case}: the next segment takes the lost Seqs");
                    }
                    resolved.invocations.iter().map(|(id, s)| (id.clone(), matches!(s, InvocationStatus::Committed(_)))).collect()
                } else {
                    fs.reboot_with(outcome);
                    let (next, opened) = Toy::resume(dir.clone(), std::mem::take(&mut toy.model)).unwrap();
                    toy = next;
                    let present = |id: &InvocationId| opened.recovery.groups.iter().any(|g| g.app_records().any(|r| r.payload == id.as_bytes()));
                    ids.iter()
                        .map(|id| {
                            let committed = match toy.writer.status(id) {
                                InvocationStatus::Committed(_) => true,
                                InvocationStatus::NotCommitted => false,
                                other => panic!("{case}: {id} is resolved: {other:?}"),
                            };
                            assert_eq!(committed, present(id), "{case}: {id} is resolved by the presence of its group");
                            (id.clone(), committed)
                        })
                        .collect()
                };

                fs.reboot_with(Outcome::Seeded(seed + 100));
                let (next, opened) = Toy::resume(dir.clone(), std::mem::take(&mut toy.model)).unwrap();
                toy = next;
                for (id, committed) in resolved {
                    assert_eq!(opened.books.ledger().get(&id).is_some(), committed, "{case}: {id}'s resolution survives a crash");
                }
                toy.model.check(&opened).unwrap_or_else(|v| panic!("{case}: {v}"));
            }
        }
    }
}

/// The start-time copy (the cross-process limit of slice 3, closed): a process whose sync failed
/// ends without a restart and leaves its groups readable but not on the disk. A new process, with
/// no reboot in between, reads them and reports them committed; its own commits come after them.
/// A crash then, with either reboot model, loses nothing it reported committed.
#[test]
fn a_new_process_never_builds_on_bytes_a_failed_sync_left_unsaved() {
    for seed in 0..12 {
        for outcome in [Outcome::LoseUnsynced, Outcome::Seeded(seed)] {
            let case = format!("seed {seed}, {outcome:?}");
            let (fs, dir) = new_fs();
            let mut rng = Rng(seed);
            let mut one = Toy::create(dir.clone()).unwrap();
            let ids = in_doubt_session(&fs, &mut one, &mut rng, Fault::SyncFails, 0);
            let model = std::mem::take(&mut one.model);
            drop(one);

            let (mut two, opened) = Toy::resume(dir.clone(), model).unwrap();
            two.model.check(&opened).unwrap_or_else(|v| panic!("{case}: {v}"));
            for id in &ids {
                assert!(matches!(two.writer.status(id), InvocationStatus::Committed(_)), "{case}: {id} is readable, so reported committed");
            }
            for _ in 0..3 {
                two.step(&mut rng).unwrap();
            }
            fs.reboot_with(outcome);
            let opened = reopen(&dir).unwrap();
            assert!(opened.is_intact(), "{case}: recovery reads every listed segment: {:?}", opened.recovery.stop);
            for id in &ids {
                assert!(opened.books.ledger().get(id).is_some(), "{case}: {id}, reported committed, survives");
            }
            two.model.check(&opened).unwrap_or_else(|v| panic!("{case}: {v}"));
        }
    }
}
