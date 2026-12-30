//! Deduplication at its edges: invocations whose results are at and over what the ledger retains,
//! and retries of invocations whose input is sealed but not yet committed.

use fantasymapcraft_base::io::DirCap;
use fantasymapcraft_journal::ledger::MAX_RETAINED_OUTCOME;
use fantasymapcraft_journal::{
    Group, Invocation, InvocationId, InvocationStatus, Invoked, JournalError, Kind, Outcome as Kept, Position, Seq, TxId, TxIds, Writer, open,
};
use fantasymapcraft_testkit::memfs::{MemDir, Outcome};

use crate::toy::{End, Toy, encode_doc, fingerprint, recovered_doc};
use crate::{Rng, new_fs, owned, reopen};

fn kind() -> Kind {
    Kind::app(Kind::FIRST_APP).unwrap()
}

/// The invocation of `id` with an outcome of `len` bytes, and a group that applies it.
fn invocation(id: &InvocationId, len: usize, txs: &mut TxIds) -> (Invocation, Group) {
    let outcome = (0..len).map(|i| (i % 251) as u8).collect();
    let group = Group::new(Some(txs.admit().unwrap())).record(kind(), id.as_bytes().to_vec());
    (Invocation { id: id.clone(), fingerprint: fingerprint(id), outcome }, group)
}

/// Retries every one of `sent` (with a new outcome) and checks that each comes back committed as it
/// was kept, submitting nothing. Returns how many were recorded only in the checkpoint.
fn retry_all(writer: &mut Writer, sent: &[(InvocationId, Kept)], txs: &mut TxIds, case: &str) -> usize {
    let next = writer.next_seq();
    let first_listed = writer.head().segments[0].first;
    let mut compacted = 0;
    for (id, kept) in sent {
        let (retry, group) = invocation(id, 7, txs);
        match writer.invoke(retry, group).unwrap() {
            Invoked::Known(InvocationStatus::Committed(entry)) => {
                assert_eq!(&entry.outcome, kept, "{case}: {id} comes back as it was kept");
                compacted += usize::from(entry.command < first_listed);
            }
            other => panic!("{case}: {id} is committed, never applied again: {other:?}"),
        }
    }
    assert_eq!(writer.next_seq(), next, "{case}: the retries submitted nothing");
    compacted
}

/// The ledger forgets nothing before its count: invocations with results at the retained bound,
/// just over it and far over it (enough of them that the 64 MiB of results a byte bound would have
/// dropped the oldest), retried after their commit, after a checkpoint retired their segments,
/// after a restart and after a crash (either reboot model), are never applied again. A result at
/// the bound comes back whole; one over it comes back as committed, result not retained.
#[test]
fn results_at_and_over_the_retained_bound_are_never_applied_again() {
    for outcome in [Outcome::LoseUnsynced, Outcome::Seeded(3)] {
        let case = format!("{outcome:?}");
        let (fs, dir) = new_fs();
        let mut txs = TxIds::default();
        let mut writer = Writer::create(owned(&dir), &[], Position::ORIGIN).unwrap();
        let mut sent = Vec::new();
        let mut doc = Vec::new();
        let lens = [MAX_RETAINED_OUTCOME, MAX_RETAINED_OUTCOME + 1].into_iter().chain(std::iter::repeat_n(64 * 1024, 1100));
        for (n, len) in lens.enumerate() {
            let id = InvocationId::new(format!("big-{n}")).unwrap();
            let (inv, group) = invocation(&id, len, &mut txs);
            let kept = Kept::of(&inv.outcome);
            assert!(matches!(writer.invoke(inv, group).unwrap(), Invoked::Submitted(_)));
            sent.push((id.clone(), kept));
            doc.push(id);
            if n % 50 == 49 {
                writer.commit().unwrap();
            }
        }
        writer.commit().unwrap();
        assert_eq!(sent[0].1.retained().map(<[u8]>::len), Some(MAX_RETAINED_OUTCOME), "a result at the bound is retained");
        assert!(sent[1..].iter().all(|(_, k)| matches!(k, Kept::Elided { .. })), "a result over the bound is elided");
        retry_all(&mut writer, &sent, &mut txs, &format!("{case}, committed"));

        let segments: Vec<_> = writer.head().segments.iter().map(|s| s.name.clone()).collect();
        writer.checkpoint(writer.durable(), &encode_doc(&doc)).unwrap();
        let files: Vec<_> = dir.list().unwrap().into_iter().map(|e| e.name).collect();
        assert!(segments.iter().all(|s| !files.contains(s)), "{case}: the checkpoint retired the segments that held them");
        let compacted = retry_all(&mut writer, &sent, &mut txs, &format!("{case}, after the checkpoint"));
        assert_eq!(compacted, sent.len(), "{case}: every one is recorded only in the checkpoint");

        writer.restart().unwrap();
        retry_all(&mut writer, &sent, &mut txs, &format!("{case}, after a restart"));
        writer.commit().unwrap();

        fs.reboot_with(outcome);
        let opened = reopen(&dir).unwrap();
        let mut txs = TxIds::after(opened.recovery.tx_floor());
        let mut writer = Writer::start(owned(&dir), &opened).unwrap();
        retry_all(&mut writer, &sent, &mut txs, &format!("{case}, after a crash"));
        assert_eq!(recovered_doc(&opened), doc, "{case}: each applied once");
    }
}

/// A stroke sealed and not yet committed, in a new session of `dir` after a crash with `outcome`;
/// or, with no outcome, in the session that sealed it.
fn sealed_stroke(dir: &MemDir, fs: &fantasymapcraft_testkit::memfs::MemFs, outcome: Option<Outcome>) -> (Toy, fantasymapcraft_journal::TxId, InvocationId) {
    let mut rng = Rng(11);
    let mut toy = Toy::create(dir.clone()).unwrap();
    let stroke = toy.seal(&mut rng).unwrap();
    toy.commit().unwrap();
    let id = toy.model.strokes[&stroke].id.clone();
    let Some(outcome) = outcome else {
        return (toy, stroke, id);
    };
    fs.reboot_with(outcome);
    let (mut next, opened) = Toy::resume(dir.clone(), std::mem::take(&mut toy.model)).unwrap();
    next.model.check(&opened).unwrap();
    assert!(opened.books.inputs().get(stroke).is_some(), "the stroke is offered again");
    (next, stroke, id)
}

/// A retry of an invocation whose input is sealed and not committed, before its commit and after a
/// crash (either reboot model): with the same parameters it attaches to the sealed transaction and
/// submits nothing; with other parameters it is refused. While the seal itself is still submitted,
/// the retry attaches to it the same way. The original transaction's commit then settles the input
/// and records the ledger entry: the invocation is applied once and offered no more.
#[test]
fn a_retry_of_a_sealed_invocation_attaches_to_its_transaction() {
    for outcome in [None, Some(Outcome::LoseUnsynced), Some(Outcome::Seeded(5))] {
        let case = format!("{outcome:?}");
        let (fs, dir) = new_fs();
        let (mut toy, stroke, id) = sealed_stroke(&dir, &fs, outcome);
        assert_eq!(toy.writer.status(&id), InvocationStatus::Sealed(stroke), "{case}");
        let next = toy.writer.next_seq();
        for _ in 0..2 {
            let tx = toy.admit().unwrap();
            assert_eq!(toy.invoke(&id, Some(tx), Vec::new()).unwrap(), Invoked::Known(InvocationStatus::Sealed(stroke)), "{case}: the retry attaches");
            let other = Invocation { id: id.clone(), fingerprint: b"other parameters".to_vec(), outcome: Vec::new() };
            let refused = toy.writer.invoke(other, Group::new(Some(tx)));
            assert!(matches!(refused, Err(JournalError::FingerprintMismatch { .. })), "{case}: {refused:?}");
        }
        assert_eq!(toy.writer.next_seq(), next, "{case}: the retries submitted nothing");

        // A seal still submitted: a retry attaches to it as well.
        let mut rng = Rng(12);
        let queued = toy.seal(&mut rng).unwrap();
        let queued_id = toy.model.strokes[&queued].id.clone();
        let tx = toy.admit().unwrap();
        let pending = toy.invoke(&queued_id, Some(tx), Vec::new()).unwrap();
        assert!(matches!(pending, Invoked::Known(InvocationStatus::Pending(span)) if span.tx == Some(queued)), "{case}: {pending:?}");

        // The original transaction commits: the input is settled, the invocation recorded once.
        toy.end(stroke, End::Commit).unwrap();
        toy.commit().unwrap();
        let committed = toy.writer.status(&id);
        assert!(matches!(&committed, InvocationStatus::Committed(entry) if entry.tx == Some(stroke)), "{case}: {committed:?}");
        assert!(toy.writer.books().inputs().get(stroke).is_none(), "{case}: the input is settled");
        let tx = toy.admit().unwrap();
        assert_eq!(toy.invoke(&id, Some(tx), Vec::new()).unwrap(), Invoked::Known(committed), "{case}: a retry now gets the result");
        fs.reboot();
        let opened = open(&owned(&dir)).unwrap().unwrap();
        assert_eq!(recovered_doc(&opened).iter().filter(|d| **d == id).count(), 1, "{case}: applied once");
        assert!(opened.books.inputs().get(stroke).is_none(), "{case}: no longer offered");
    }
}

/// Every way to commit sealed transaction `stroke` other than as its invocation `id` is refused and
/// submits nothing: a plain group, a group under another invocation, and its own id with other
/// parameters.
fn assert_commits_only_as_its_invocation(toy: &mut Toy, stroke: TxId, id: &InvocationId, case: &str) {
    let next = toy.writer.next_seq();
    let group = || Group::new(Some(stroke)).record(kind(), id.as_bytes().to_vec());
    let plain = toy.writer.submit(group());
    assert!(matches!(&plain, Err(JournalError::SealedFor { tx, id: of }) if *tx == stroke && of == id), "{case}: a plain group: {plain:?}");
    let other = toy.new_id("other").unwrap();
    let under_other = Invocation { id: other.clone(), fingerprint: fingerprint(&other), outcome: Vec::new() };
    let refused = toy.writer.invoke(under_other, group());
    assert!(matches!(&refused, Err(JournalError::SealedFor { .. })), "{case}: another invocation: {refused:?}");
    assert_eq!(toy.writer.status(&other), InvocationStatus::NotCommitted, "{case}: the other invocation is not recorded");
    let mismatched = Invocation { id: id.clone(), fingerprint: b"other parameters".to_vec(), outcome: Vec::new() };
    let refused = toy.writer.invoke(mismatched, group());
    assert!(matches!(&refused, Err(JournalError::FingerprintMismatch { .. })), "{case}: other parameters: {refused:?}");
    assert_eq!(toy.writer.next_seq(), next, "{case}: nothing was submitted");
}

/// Retries `id` as a new transaction: it is committed, by `stroke`, and nothing is submitted.
fn assert_retry_is_committed(toy: &mut Toy, stroke: TxId, id: &InvocationId, case: &str) -> Seq {
    let next = toy.writer.next_seq();
    let tx = toy.admit().unwrap();
    let retried = toy.invoke(id, Some(tx), Vec::new()).unwrap();
    let Invoked::Known(InvocationStatus::Committed(entry)) = retried else { panic!("{case}: {retried:?}") };
    assert_eq!(entry.tx, Some(stroke), "{case}: committed by the sealed transaction");
    assert_eq!(toy.writer.next_seq(), next, "{case}: the retry submitted nothing");
    entry.command
}

/// A transaction sealed for an invocation commits only through `invoke` as that invocation: a
/// plain group, another invocation and other parameters are refused while the seal is submitted,
/// once it is durable and after a crash (either reboot model). Its commit as the invocation then
/// records it, so a retry after the commit, after a checkpoint retired its segment, after a restart
/// and after another crash comes back committed and the command is applied exactly once. A
/// transaction sealed with no invocation still commits as a plain group.
#[test]
fn a_sealed_transaction_commits_only_as_its_invocation() {
    for outcome in [Outcome::LoseUnsynced, Outcome::Seeded(7)] {
        let case = format!("{outcome:?}");
        let (fs, dir) = new_fs();
        let mut rng = Rng(13);
        let mut toy = Toy::create(dir.clone()).unwrap();
        let stroke = toy.seal(&mut rng).unwrap();
        let id = toy.model.strokes[&stroke].id.clone();
        assert_commits_only_as_its_invocation(&mut toy, stroke, &id, &format!("{case}, seal submitted"));
        toy.commit().unwrap();
        assert_commits_only_as_its_invocation(&mut toy, stroke, &id, &format!("{case}, seal durable"));
        fs.reboot_with(outcome);
        let (mut next, opened) = Toy::resume(dir.clone(), std::mem::take(&mut toy.model)).unwrap();
        next.model.check(&opened).unwrap_or_else(|v| panic!("{case}: {v}"));
        toy = next;
        assert_commits_only_as_its_invocation(&mut toy, stroke, &id, &format!("{case}, after a crash"));

        toy.end(stroke, End::Commit).unwrap();
        toy.commit().unwrap();
        assert_retry_is_committed(&mut toy, stroke, &id, &format!("{case}, committed"));
        let segments: Vec<_> = toy.writer.head().segments.iter().map(|s| s.name.clone()).collect();
        toy.checkpoint().unwrap();
        let files: Vec<_> = dir.list().unwrap().into_iter().map(|e| e.name).collect();
        assert!(segments.iter().all(|s| !files.contains(s)), "{case}: the checkpoint retired its segment");
        let command = assert_retry_is_committed(&mut toy, stroke, &id, &format!("{case}, after the checkpoint"));
        assert!(command < toy.writer.head().segments[0].first, "{case}: recorded only in the checkpoint");
        toy.writer.restart().unwrap();
        assert_retry_is_committed(&mut toy, stroke, &id, &format!("{case}, after a restart"));
        toy.commit().unwrap();
        fs.reboot_with(outcome);
        let (mut next, opened) = Toy::resume(dir.clone(), std::mem::take(&mut toy.model)).unwrap();
        next.model.check(&opened).unwrap_or_else(|v| panic!("{case}: {v}"));
        toy = next;
        assert_retry_is_committed(&mut toy, stroke, &id, &format!("{case}, after another crash"));
        assert_eq!(recovered_doc(&opened).iter().filter(|d| **d == id).count(), 1, "{case}: applied exactly once");

        let plain = toy.admit().unwrap();
        toy.writer.seal(plain, None, b"no invocation".to_vec()).unwrap();
        toy.writer.submit(Group::new(Some(plain)).record(kind(), b"plain".to_vec())).unwrap();
        toy.writer.commit().unwrap();
        assert!(toy.writer.books().inputs().get(plain).is_none(), "{case}: a seal with no invocation commits as a plain group");
    }
}
