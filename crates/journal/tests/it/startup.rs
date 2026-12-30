//! Startup under every fault at every step: creating a map (the first checkpoint, the first
//! segment's creation, header write, file sync and folder sync, the `HEAD` publication) and
//! starting a session on an existing one. Every fault leaves a folder that holds no map (only if
//! the create never returned) or recovers every acknowledged group, and that the next startup
//! continues.

use fantasymapcraft_journal::{JournalError, Position, TxIds, Writer, open};
use fantasymapcraft_testkit::memfs::{Fault, MemDir, MemFs, Outcome};

use crate::{Rng, Sent, Session, assert_opened, files_and_named, new_fs, owned, reopen};

fn faults() -> Vec<Fault> {
    vec![
        Fault::Crash,
        Fault::TornWrite { keep: 3 },
        Fault::TornWriteRanges { ranges: vec![0..4, 12..20] },
        Fault::PartialWrite { keep: 3 },
        Fault::SyncFails,
        Fault::RenameFails,
        Fault::DiskFull,
    ]
}

fn outcomes(step: u64) -> [Outcome; 3] {
    [Outcome::LoseUnsynced, Outcome::Seeded(step), Outcome::Seeded(step + 64)]
}

/// After the faulty startup and its crash: the folder recovers what `sent` and `acked` say, and a
/// fault-free startup (a create if there is no map) continues it, leaving no leftover behind.
fn assert_continues(fs: &MemFs, dir: &MemDir, sent: &[Sent], acked: usize, case: &str) {
    let (mut next, history) = match reopen(dir) {
        None => {
            assert_eq!(acked, 0, "{case}: a folder with acknowledged groups has a map");
            (Session::create(dir), Vec::new())
        }
        Some(opened) => {
            let history = assert_opened(&opened, sent, acked, case);
            (Session::resume(dir).0, history)
        }
    };
    next.commit(&mut Rng(17), 2).unwrap();
    fs.reboot();
    let all: Vec<Sent> = history.iter().chain(&next.sent).cloned().collect();
    let opened = reopen(dir).unwrap();
    assert_opened(&opened, &all, all.len(), &format!("{case}, next startup"));
    let (files, named) = files_and_named(dir, &opened);
    assert_eq!(files, named, "{case}: the next startup retired every leftover");
}

#[test]
fn every_fault_at_every_step_of_creating_a_map_leaves_a_recoverable_folder() {
    let steps = {
        let (fs, dir) = new_fs();
        Session::create(&dir);
        fs.ops()
    };
    for step in 0..steps {
        for fault in faults() {
            for outcome in outcomes(step) {
                let case = format!("{fault:?} at create step {step}, {outcome:?}");
                let (fs, dir) = new_fs();
                fs.inject(step, fault.clone());
                let created = Writer::create(owned(&dir), &[], Position::ORIGIN);
                let returned = created.is_ok();
                let (sent, acked) = match created {
                    Ok(writer) => {
                        let mut s = Session::with(writer, TxIds::default());
                        let _ = s.commit(&mut Rng(step), 3);
                        (s.sent, s.acked)
                    }
                    Err(_) => (Vec::new(), 0),
                };
                fs.reboot_with(outcome);
                assert!(!returned || reopen(&dir).is_some(), "{case}: a map whose create returned survives");
                assert_continues(&fs, &dir, &sent, acked, &case);
            }
        }
    }
}

/// A first session: a map with acknowledged groups, after a crash.
fn first_session(fs: &MemFs, dir: &MemDir) -> Session {
    let mut s = Session::create(dir);
    s.commit(&mut Rng(2), 3).unwrap();
    fs.reboot();
    s
}

#[test]
fn every_fault_at_every_step_of_starting_a_session_leaves_a_recoverable_folder() {
    let steps = {
        let (fs, dir) = new_fs();
        first_session(&fs, &dir);
        let before = fs.ops();
        Session::resume(&dir);
        fs.ops() - before
    };
    for step in 0..steps {
        for fault in faults() {
            for outcome in outcomes(step) {
                let case = format!("{fault:?} at start step {step}, {outcome:?}");
                let (fs, dir) = new_fs();
                let one = first_session(&fs, &dir);
                fs.inject(fs.ops() + step, fault.clone());
                let started = open(&owned(&dir)).and_then(|opened| {
                    let opened = opened.expect("a map is in the folder");
                    Writer::start(owned(&dir), &opened).map(|w| (w, opened))
                });
                let mut sent = one.sent.clone();
                let mut acked = one.acked;
                if let Ok((writer, opened)) = started {
                    let mut s = Session::with(writer, TxIds::after(opened.recovery.tx_floor()));
                    let _ = s.commit(&mut Rng(step), 3);
                    sent.extend(s.sent.iter().cloned());
                    acked += s.acked;
                }
                fs.reboot_with(outcome);
                assert!(reopen(&dir).is_some(), "{case}: a failed start never loses the map");
                assert_continues(&fs, &dir, &sent, acked, &case);
            }
        }
    }
}

/// Issue #14: a start writes after a folder read only if that read is the folder's current one. A
/// stale read (another start published since), a read of another folder, a read whose fields
/// were changed and one whose books alone were changed are refused before anything is copied, and the folder is left byte for byte as it
/// was.
#[test]
fn a_start_from_a_stale_or_foreign_read_copies_nothing() {
    let fs = MemFs::new();
    let (a, b) = (fs.dir("a"), fs.dir("b"));
    for dir in [&a, &b] {
        let mut session = Session::create(dir);
        session.commit(&mut Rng(5), 3).unwrap();
    }
    let stale = reopen(&a).unwrap();
    // Another start publishes a new epoch: `stale` no longer describes `a`.
    let mut writer = Writer::start(owned(&a), &reopen(&a).unwrap()).unwrap();
    let id = fantasymapcraft_journal::InvocationId::new(b"remembered".to_vec()).unwrap();
    writer
        .invoke(fantasymapcraft_journal::Invocation { id, fingerprint: vec![1], outcome: b"ok".to_vec() }, fantasymapcraft_journal::Group::new(None))
        .unwrap();
    writer.commit().unwrap();
    drop(writer);
    let foreign = reopen(&b).unwrap();
    let mut forged = reopen(&a).unwrap();
    forged.recovery.groups.clear();
    forged.head.segments.clear();
    // Only the books changed: a writer adopting them would forget the ledger's invocations.
    let mut forgetful = reopen(&a).unwrap();
    forgetful.books = Default::default();
    let before = contents(&a);
    for (read, case) in [(&stale, "stale"), (&foreign, "another folder's"), (&forged, "changed"), (&forgetful, "books-changed")] {
        let refused = Writer::start(owned(&a), read).map(drop);
        assert!(
            matches!(refused, Err(JournalError::Superseded { .. } | JournalError::Unvalidated { .. })),
            "a start from a {case} read is refused: {refused:?}"
        );
        assert_eq!(contents(&a), before, "a start from a {case} read leaves the folder as it was");
    }
    assert!(Writer::start(owned(&a), &reopen(&a).unwrap()).is_ok(), "the current read still starts");
}

/// Every file of `dir` with its bytes, by name.
fn contents(dir: &MemDir) -> Vec<(String, Vec<u8>)> {
    use fantasymapcraft_base::io::DirCap;
    let mut out: Vec<(String, Vec<u8>)> = dir
        .list()
        .unwrap()
        .into_iter()
        .map(|e| {
            let mut bytes = Vec::new();
            dir.open_read(&e.name).unwrap().read_to_end(&mut bytes).unwrap();
            (e.name.as_str().to_owned(), bytes)
        })
        .collect();
    out.sort();
    out
}
