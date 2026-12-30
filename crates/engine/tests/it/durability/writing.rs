//! Writes apart from the frame (#328 3c-2b): a host takes the journal's writes out and gives them
//! back ([`Session::take_write`]), and a stored result too large for the room goes to the bulk lane
//! alone ([`Session::take_front_result`], 3c-2c). No threads and no waits: a write or a batch "out"
//! is one taken and not run yet, a "lost" one is dropped. The kill tests of this mode are in
//! [`super::strokes`]; what needs the engine's insides (the backlog's cap, a refused request) is in
//! its `apart_tests`.

use fantasymapcraft_base::{InvocationId, Tool, TxId};
use fantasymapcraft_brush_model::{Device, Mode};
use fantasymapcraft_derive::InOrder;
use fantasymapcraft_doc::Payload;
use fantasymapcraft_engine::{
    DiskWrite, Lane, MemoryLimits, Recovery, SaveState, Session, Settled, StrokeSession, StrokeStart, StrokeTarget, TakeWrite, ToolError, TxState, WorkBudget,
};
use fantasymapcraft_journal::open;
use fantasymapcraft_testkit::memfs::{Fault, MemDir, MemFs, Outcome};
use serde_json::json;

use super::strokes::{all_committed, crash, durable, gesture, new_marks, object, reopen, seal, square, start, ui};
use super::{hash, options, owned, stamp, submit, target};
use crate::{WORLD_LOOK, look, registry, test_pack};

/// [`durable`] with writes apart, its files and its folder.
fn apart() -> (MemFs, MemDir, Session) {
    let fs = MemFs::new();
    let dir = fs.dir("recovery");
    let mut s = durable(&dir);
    s.set_writes_apart(true).unwrap();
    (fs, dir, s)
}

fn marks(target: StrokeTarget) -> StrokeStart {
    start(target, "solid-rough", Mode::Add, None, Device::Pen)
}

/// Draws a new mark group at `x` and lifts the pen.
fn draw(s: &mut Session, x: f64) -> TxId {
    seal(s, marks(new_marks()), &gesture(20, x, 300.0, 0.0, Tool::Pen)).0
}

/// Runs every job that is due: what is sealed then has its stored result, as a host's lanes give it.
pub(super) fn results(s: &mut Session) {
    for _ in 0..200 {
        if s.work(&InOrder, WorkBudget { max_jobs: 256, backlog: 4096 }).unwrap().ran == [0; 3] {
            return;
        }
    }
    panic!("the work never ends");
}

fn take(s: &mut Session, what: TakeWrite) -> DiskWrite {
    if what == TakeWrite::Ready {
        results(s);
    }
    let taken = s.take_write(what);
    assert!(taken.notices.is_empty(), "{:?}", taken.notices);
    taken.write.expect("something to write")
}

/// Takes, runs and gives back writes until nothing waits; what settled.
fn drain(s: &mut Session) -> Vec<Settled> {
    let mut settled = Vec::new();
    loop {
        results(s);
        let Some(write) = s.take_write(TakeWrite::Ready).write else { return settled };
        settled.extend(s.finish_write(write.run()).unwrap());
    }
}

fn add_layer(s: &mut Session) -> TxId {
    crate::admit(&registry(), s, "layer.add", json!({ "core": "world.water", "name": "Later" })).unwrap().tx
}

fn undo(s: &mut Session, id: &str) -> Result<fantasymapcraft_engine::Outcome, ToolError> {
    submit(&registry(), s, &InvocationId::new(id).unwrap(), "history.undo", json!({}))
}

fn still_saving<T: std::fmt::Debug>(result: Result<T, ToolError>) {
    assert!(matches!(result, Err(ToolError::StillSaving)), "{result:?}");
}

/// While an edit's write is out nothing else prepares, commits or fails it, with a seal and a mark
/// waiting behind it; given back, it commits, and the rest after it.
#[test]
fn settling_while_a_write_is_out_neither_prepares_nor_fails_the_commit() {
    let (fs, dir, mut s) = apart();
    let first = draw(&mut s, 10.0);
    let write = take(&mut s, TakeWrite::Ready);
    let second = draw(&mut s, 60.0);
    s.save_to(&target(&fs), &stamp()).unwrap();
    results(&mut s);
    let before = hash(&s);
    for _ in 0..2 {
        assert!(s.settle().is_empty() && s.commit_ready().is_empty() && s.commit_ready_with_fallback().is_empty());
        assert!(s.commit_next().is_none() && s.begin_commit().is_none());
        assert!(s.take_write(TakeWrite::Ready).write.is_none(), "one write at a time");
        assert_eq!((s.state(first), s.state(second)), (Some(TxState::Committing), Some(TxState::Sealed)));
    }
    assert!(hash(&s) == before && s.save_state() == SaveState::Saving);
    let settled = s.finish_write(write.run()).unwrap();
    assert!(all_committed(&settled) && settled.len() == 1 && settled[0].tx() == first, "{settled:?}");
    assert!(hash(&s) != before, "published as it is given back");
    let settled = drain(&mut s);
    assert!(all_committed(&settled) && settled.len() == 1 && settled[0].tx() == second, "{settled:?}");
    assert_eq!(s.save_state(), SaveState::Saved);
    let h = hash(&s);
    crash(&fs, s);
    let (s, rec) = reopen(&dir, true);
    assert!(hash(&s) == h && rec.strokes.is_empty());
}

/// A pen-up's seal and a save's mark write themselves only, in both modes: an edit that is ready
/// commits where the host settles, so its outcome is returned there.
#[test]
fn a_seal_or_a_mark_never_commits_a_ready_edit() {
    for on in [false, true] {
        let (fs, _dir, mut s) = apart();
        s.set_writes_apart(on).unwrap();
        let edit = add_layer(&mut s);
        draw(&mut s, 10.0);
        s.save_to(&target(&fs), &stamp()).unwrap();
        results(&mut s);
        if on {
            let write = take(&mut s, TakeWrite::Requests);
            assert!(s.finish_write(write.run()).unwrap().is_empty());
            assert!(s.begin_commit().is_none() && s.settle().is_empty(), "only a write taken for it commits it");
        }
        assert_eq!(s.state(edit), Some(TxState::Sealed), "apart {on}");
        let settled = if on { drain(&mut s) } else { s.settle() };
        assert!(all_committed(&settled) && settled.len() == 2 && settled[0].tx() == edit, "apart {on}: {settled:?}");
    }
}

/// A stroke undone while its seal is being written: its tombstone follows the seal. Killed after
/// each step, the stroke is offered again exactly while its seal alone is on disk, and never
/// committed; the undo says it is not saved yet, and blames nobody.
#[test]
fn an_undo_while_its_seal_is_written_is_recorded_after_it() {
    for steps in 0..=5 {
        let (fs, dir, mut s) = apart();
        let before = hash(&s);
        let tx = draw(&mut s, 10.0);
        let mut write = Some(take(&mut s, TakeWrite::Requests));
        let undone = undo(&mut s, "u").unwrap();
        assert!(undone.value["saved"] == json!(false) && undone.notices.is_empty(), "{undone:?}");
        assert_eq!((s.state(tx), s.save_state()), (Some(TxState::Cancelled), SaveState::Saving));
        assert!(s.recovered_strokes().is_empty() && s.undurable_decisions().is_empty(), "not offered, and not refused");
        let (mut done, mut offered) = (None, Vec::new());
        for step in 0..steps {
            match step {
                0 => (done, offered) = (write.take().map(DiskWrite::run), vec![tx]),
                1 | 4 => drop(s.finish_write(done.take().unwrap()).unwrap()),
                2 => write = Some(take(&mut s, TakeWrite::Requests)),
                _ => (done, offered) = (write.take().map(DiskWrite::run), Vec::new()),
            }
            assert!(s.recovered_strokes().is_empty(), "not offered to the one who undid it");
        }
        assert_eq!(s.save_state(), if steps == 5 { SaveState::Saved } else { SaveState::Saving }, "after {steps} steps");
        drop((write, done));
        crash(&fs, s);
        let (s, rec) = reopen(&dir, true);
        assert_eq!(rec.strokes, offered, "after {steps} steps");
        assert!(hash(&s) == before, "never committed");
    }
}

/// The same when the seal's write fails, or is lost, and the undo comes before the restart: if the
/// seal is in the file after all, its tombstone is written; if not, nothing is owed.
#[test]
fn an_undo_after_its_seals_write_failed_is_recorded_when_the_restart_finds_the_seal() {
    // A failed sync, a write cut short, lost after its sync, lost before it.
    for (case, found) in [(0, true), (1, false), (2, true), (3, false)] {
        let (fs, dir, mut s) = apart();
        let tx = draw(&mut s, 10.0);
        let write = take(&mut s, TakeWrite::Requests);
        match case {
            0 | 1 => {
                fs.inject(fs.ops(), if case == 0 { Fault::SyncFails } else { Fault::PartialWrite { keep: 9 } });
                assert!(s.finish_write(write.run()).unwrap().is_empty());
            }
            2 => {
                let done = write.run();
                still_saving(s.write_lost());
                drop(done);
                assert!(s.write_lost().unwrap().is_empty());
            }
            _ => {
                still_saving(s.write_lost());
                drop(write);
                assert!(s.write_lost().unwrap().is_empty());
            }
        }
        assert!(matches!(s.save_state(), SaveState::NotSaved(_)), "case {case}");
        s.withdraw(tx).unwrap();
        let next = s.take_write(TakeWrite::Requests);
        assert!(next.notices.is_empty(), "case {case}: {:?}", next.notices);
        assert_eq!(next.write.is_some(), found, "case {case}: a tombstone for a seal that is there");
        if let Some(write) = next.write {
            s.finish_write(write.run()).unwrap();
        }
        assert_eq!(s.save_state(), SaveState::Saved, "case {case}");
        crash(&fs, s);
        assert!(reopen(&dir, true).1.strokes.is_empty(), "case {case}");
    }
}

/// A recovered stroke discarded: the command says that its tombstone still waits, and the session
/// offers it no more. Killed before the tombstone is submitted, or before it is synced, the stroke
/// is offered again; once synced, and once given back, never. Inline the answer is the bare one.
#[test]
fn a_discard_says_it_is_not_saved_until_its_tombstone_is() {
    for steps in 0..=3 {
        let (fs, dir, mut s) = apart();
        let tx = draw(&mut s, 10.0);
        let write = take(&mut s, TakeWrite::Requests);
        s.finish_write(write.run()).unwrap();
        crash(&fs, s);
        let (mut s, rec) = reopen(&dir, true);
        assert_eq!(rec.strokes, vec![tx]);
        s.set_writes_apart(true).unwrap();
        let before = hash(&s);
        let discard = |s: &mut Session| crate::call(&registry(), s, "brush.discard", json!({ "tx": tx.get() }));
        let out = discard(&mut s).unwrap();
        assert_eq!(out.value, json!({ "tx": tx.get(), "discarded": true, "saved": false }));
        assert!(out.notices.is_empty() && s.save_state() == SaveState::Saving, "{out:?}");
        assert!(s.recovered_strokes().is_empty() && discard(&mut s).is_err(), "decided once");
        let (mut write, mut done) = (None, None);
        for step in 0..steps {
            match step {
                0 => write = Some(take(&mut s, TakeWrite::Requests)),
                1 => done = write.take().map(DiskWrite::run),
                _ => drop(s.finish_write(done.take().unwrap()).unwrap()),
            }
        }
        assert_eq!(s.save_state(), if steps == 3 { SaveState::Saved } else { SaveState::Saving }, "after {steps} steps");
        drop((write, done));
        crash(&fs, s);
        let (mut s, rec) = reopen(&dir, true);
        assert_eq!(rec.strokes, if steps < 2 { vec![tx] } else { Vec::new() }, "after {steps} steps");
        assert!(hash(&s) == before, "never committed");
        if steps == 0 {
            assert_eq!(discard(&mut s).unwrap().value, json!({ "tx": tx.get(), "discarded": true }), "inline it is written at once");
        }
    }
}

/// An undo of a stroke whose seal still waits takes it off the list: nothing is written of it.
#[test]
fn an_undo_of_a_waiting_seal_writes_nothing() {
    let (fs, dir, mut s) = apart();
    draw(&mut s, 10.0);
    assert!(undo(&mut s, "u").unwrap().value["saved"] == json!(true), "nothing is owed");
    assert!(s.take_write(TakeWrite::Ready).write.is_none());
    assert_eq!(s.save_state(), SaveState::Saved);
    crash(&fs, s);
    assert!(reopen(&dir, true).1.strokes.is_empty());
}

/// An undo of the edit being written is refused for now, not answered with the step before it, and
/// the refusal is no final answer: the same request asked again undoes that edit.
#[test]
fn an_undo_while_its_commit_is_written_never_undoes_the_step_before() {
    let (_fs, _dir, mut s) = apart();
    add_layer(&mut s);
    drain(&mut s);
    let layered = hash(&s);
    draw(&mut s, 10.0);
    let write = take(&mut s, TakeWrite::Ready);
    still_saving(undo(&mut s, "again"));
    assert!(hash(&s) == layered && s.pending().count() == 1, "nothing was undone");
    assert!(all_committed(&s.finish_write(write.run()).unwrap()));
    // Admitted; it commits with the next write.
    assert!(matches!(undo(&mut s, "again"), Err(ToolError::StillPending { .. })));
    assert!(all_committed(&drain(&mut s)));
    assert!(hash(&s) == layered, "the stroke was undone, and only it");
}

/// A restored stroke's new ids come before what uses them. A stroke restored with new ids and one
/// sealed onto what it makes, with a fault at each step of their writing: after a crash both are
/// restorable or committed, never the second alone; after an error, or a lost write, both commit.
#[test]
fn a_restored_strokes_new_ids_are_written_before_anything_that_uses_them() {
    // `early`: the new ids leave in a write of their own. `lose`: the write that is dropped.
    let run = |early: bool, fault: Option<(u64, Fault, Outcome)>, lose: Option<usize>| -> u64 {
        let case = format!("early {early}, {fault:?}, losing {lose:?}");
        let (fs, dir, mut s) = apart();
        s.set_writes_apart(false).unwrap();
        let (group, _) = seal(&mut s, marks(new_marks()), &gesture(20, 10.0, 300.0, 0.0, Tool::Pen));
        crash(&fs, s);
        let (mut s, _) = reopen(&dir, true);
        crate::call(&registry(), &mut s, "layer.add", json!({ "core": "world.water", "name": "Takes ids" })).unwrap();
        s.set_writes_apart(true).unwrap();
        let from = fs.ops();
        if let Some((at, fault, _)) = &fault {
            fs.inject(from + at, fault.clone());
        }
        let restored = s.restore_stroke(group, &ui()).unwrap();
        assert_eq!(fs.ops(), from, "{case}: a restore writes nothing itself");
        let mut turn = 0;
        // One write; `false` when there is nothing more to write or the disk has failed.
        let mut write = |s: &mut Session, what| {
            results(s);
            let Some(write) = s.take_write(what).write else { return false };
            turn += 1;
            if lose == Some(turn) {
                drop(write);
                s.write_lost().unwrap();
            } else {
                s.finish_write(write.run()).unwrap();
            }
            true
        };
        if early {
            write(&mut s, TakeWrite::Requests);
            if matches!(s.save_state(), SaveState::NotSaved(_)) {
                // Failed or lost: a pen goes down again once that is decided.
                let _ = s.resolve();
            }
        }
        let on = marks(StrokeTarget::Object(object(&restored.value)));
        if let Ok(mut pen) = StrokeSession::begin(&mut s, on, &ui()) {
            pen.push(&mut s, &gesture(20, 20.0, 310.0, 0.1, Tool::Pen)).unwrap();
            pen.seal(&mut s).unwrap();
        }
        if early {
            // So does the second stroke's seal: killed here, it is offered with the first.
            write(&mut s, TakeWrite::Requests);
        }
        while write(&mut s, TakeWrite::Ready) {}
        let ops = fs.ops() - from;
        if !fs.is_crashed() {
            // An edit in doubt is decided (a fault not met yet may hit that, once); the rest goes on.
            let resolved = s.resolve().or_else(|_| s.resolve());
            assert!(resolved.is_ok() || fs.is_crashed(), "{case}: {resolved:?}");
            drain(&mut s);
        }
        if fs.is_crashed() {
            drop(s);
            fs.reboot_with(fault.map_or(Outcome::LoseUnsynced, |f| f.2));
            let (again, rec) = reopen(&dir, true);
            s = again;
            for tx in rec.strokes {
                s.restore_stroke(tx, &ui()).unwrap_or_else(|e| panic!("{case}: {tx:?} is restorable: {e:?}"));
            }
            s.settle();
        }
        assert_eq!((s.save_state(), s.pending().count()), (SaveState::Saved, 0), "{case}");
        let h = hash(&s);
        crash(&fs, s);
        let (s, rec) = reopen(&dir, true);
        assert!(hash(&s) == h && rec.strokes.is_empty(), "{case}: recovered as it was, none offered");
        ops
    };
    for early in [false, true] {
        let ops = run(early, None, None);
        assert!(ops > 0);
        for at in 0..ops {
            for fault in [Fault::Crash, Fault::TornWrite { keep: 90 }, Fault::PartialWrite { keep: 90 }, Fault::SyncFails] {
                for outcome in [Outcome::LoseUnsynced, Outcome::Seeded(at)] {
                    run(early, Some((at, fault.clone(), outcome)), None);
                }
            }
        }
        for lost in 1..=3 {
            // Killed at each step, those after the loss included: what was lost still comes first.
            let ops = run(early, None, Some(lost));
            for at in 0..ops {
                run(early, Some((at, Fault::Crash, Outcome::LoseUnsynced)), Some(lost));
            }
        }
    }
}

/// A file finished while the journal is busy counts as saved at once, and its mark is written with
/// the next write; a mark alone is no edit on its way, and holds up no close.
#[test]
fn a_mark_made_while_a_write_is_out_counts_at_once_and_is_written_later() {
    for close in [false, true] {
        let (fs, dir, mut s) = apart();
        add_layer(&mut s);
        drain(&mut s);
        draw(&mut s, 10.0);
        let write = take(&mut s, TakeWrite::Ready);
        let saved = s.save_to(&target(&fs), &stamp()).unwrap();
        assert!(saved.notices.is_empty() && saved.pending == 1, "{saved:?}");
        assert!(all_committed(&s.finish_write(write.run()).unwrap()));
        assert_eq!(s.save_state(), SaveState::Saved, "a mark is no edit");
        if close {
            let closed = s.close(Some(&target(&fs)), &stamp()).unwrap();
            assert!(closed.recovery == Recovery::Cleared && closed.notices.is_empty(), "{closed:?}");
            assert!(open(&owned(&dir)).unwrap().is_none());
            continue;
        }
        let write = take(&mut s, TakeWrite::Requests);
        s.finish_write(write.run()).unwrap();
        crash(&fs, s);
        assert_eq!(reopen(&dir, true).1.saved_at, Some(saved.watermark));
    }
}

/// Of two files finished in the other order, the newer one's mark is the one written, whether the
/// first still waits, is being written, or its write was lost.
#[test]
fn of_two_marks_the_greater_is_written() {
    for case in 0..3 {
        let (fs, dir, mut s) = apart();
        let older = s.save_snapshot().unwrap().write(&target(&fs), &stamp()).unwrap();
        add_layer(&mut s);
        drain(&mut s);
        let newer = s.save_snapshot().unwrap().write(&target(&fs), &stamp()).unwrap();
        let (first, second) = if case == 2 { (older, newer) } else { (newer, older) };
        s.mark_saved(first).unwrap();
        let out = (case > 0).then(|| take(&mut s, TakeWrite::Requests));
        s.mark_saved(second).unwrap();
        match out {
            Some(write) if case == 1 => drop(s.finish_write(write.run()).unwrap()),
            lost => {
                drop(lost);
                s.write_lost().unwrap();
            }
        }
        drain(&mut s);
        crash(&fs, s);
        assert_eq!(reopen(&dir, true).1.saved_at, Some(newer.watermark()), "case {case}");
    }
}

/// A tombstone that waits is on its way; one the disk refused is not saved until it is written.
#[test]
fn a_waiting_tombstone_is_saving_and_a_refused_one_is_not_saved() {
    let (fs, dir, mut s) = apart();
    let tx = draw(&mut s, 10.0);
    let write = take(&mut s, TakeWrite::Requests);
    s.finish_write(write.run()).unwrap();
    s.withdraw(tx).unwrap();
    assert!(s.save_state() == SaveState::Saving && s.undurable_decisions().is_empty());
    still_saving(s.close(None, &stamp()));
    let write = take(&mut s, TakeWrite::Requests);
    fs.inject(fs.ops(), Fault::PartialWrite { keep: 3 });
    s.finish_write(write.run()).unwrap();
    assert!(matches!(s.save_state(), SaveState::NotSaved(_)) && s.undurable_decisions() == [tx]);
    assert!(s.recovered_strokes().is_empty(), "decided, though not on disk");
    s.resolve().unwrap();
    assert!(s.save_state() == SaveState::Saving && s.undurable_decisions().is_empty(), "it waits again");
    drain(&mut s);
    assert_eq!(s.save_state(), SaveState::Saved);
    crash(&fs, s);
    assert!(reopen(&dir, true).1.strokes.is_empty());
}

/// A restart that fails pauses everything and loses nothing: no edit fails, what waits keeps
/// waiting, edits are refused, and once the disk answers a resolve lets all of it be written.
#[test]
fn a_restart_that_fails_fails_no_edit_and_keeps_the_list() {
    let (fs, dir, mut s) = apart();
    let first = draw(&mut s, 10.0);
    let write = take(&mut s, TakeWrite::Requests);
    fs.inject(fs.ops(), Fault::SyncFails);
    s.finish_write(write.run()).unwrap();
    let second = draw_fenced(&mut s);
    results(&mut s);
    // Every operation of the restart refused once: it cannot succeed.
    for at in 0..40 {
        fs.inject(fs.ops() + at, Fault::DiskFull);
    }
    let taken = s.take_write(TakeWrite::Ready);
    assert!(taken.write.is_none() && taken.notices.len() == 1, "{:?}", taken.notices);
    for _ in 0..2 {
        let taken = s.take_write(TakeWrite::Ready);
        assert!(taken.write.is_none() && taken.notices.is_empty(), "said once, and only a resolve tries again");
        assert!(s.settle().is_empty());
    }
    let pending: Vec<_> = s.pending().collect();
    assert_eq!(pending, [Some(first), second].into_iter().flatten().map(|tx| (tx, TxState::Sealed)).collect::<Vec<_>>());
    assert!(matches!(s.save_state(), SaveState::NotSaved(_)));
    assert!(matches!(undo(&mut s, "paused"), Err(ToolError::NotSaved { .. })), "edits are refused");
    let resolved = (0..60).any(|_| s.resolve().is_ok());
    assert!(resolved, "the disk answers again");
    let settled = drain(&mut s);
    assert!(all_committed(&settled) && settled.len() == pending.len(), "{settled:?}");
    let h = hash(&s);
    crash(&fs, s);
    let (s, rec) = reopen(&dir, true);
    assert!(hash(&s) == h && rec.strokes.is_empty());
}

/// A stroke drawn while the writer is fenced, if a pen may go down then.
fn draw_fenced(s: &mut Session) -> Option<TxId> {
    let mut pen = StrokeSession::begin(s, marks(new_marks()), &ui()).ok()?;
    pen.push(s, &gesture(20, 60.0, 300.0, 0.0, Tool::Pen)).unwrap();
    let tx = pen.tx();
    pen.seal(s).unwrap();
    Some(tx)
}

/// With less memory than one full stroke's reservation the brushes paint as ever: the backlog's
/// room is its own.
#[test]
fn a_budget_smaller_than_one_reservation_still_paints() {
    let (fs, dir, mut s) = apart();
    let small = fantasymapcraft_engine::session::STROKE_RESERVE / 2;
    let limits = s.memory_limits();
    s.set_memory_limits(MemoryLimits { budget: small, history_cap: small, derived_cap: small, ..limits }).unwrap();
    let drawn: Vec<TxId> = (0..4).map(|i| draw(&mut s, 10.0 + 40.0 * f64::from(i))).collect();
    let settled = drain(&mut s);
    assert!(all_committed(&settled) && settled.iter().map(Settled::tx).eq(drawn), "{settled:?}");
    let h = hash(&s);
    crash(&fs, s);
    assert!(hash(&reopen(&dir, true).0) == h);
}

/// Between a write's sync and its return the edit is on disk and not in the map: a save says so,
/// and a rotation due with the next write holds only what was published.
#[test]
fn a_snapshot_and_a_rotation_never_claim_an_edit_not_published() {
    let (fs, dir, mut s) = apart();
    let mut rotated = false;
    for i in 0..40 {
        let before = hash(&s);
        let watermark = open(&owned(&dir)).unwrap().unwrap().head.watermark;
        crate::admit(&registry(), &mut s, "layer.set_visible", json!({ "core": "world.water", "on": i % 2 == 0 })).unwrap();
        let done = take(&mut s, TakeWrite::Ready).run();
        let opened = open(&owned(&dir)).unwrap().unwrap();
        rotated |= opened.head.watermark > watermark;
        let snapshot = s.save_snapshot().unwrap();
        snapshot.write(&target(&fs), &stamp()).unwrap();
        let file = Session::from_bundle(&super::user_file(&fs).unwrap(), Some(look(WORLD_LOOK)), &Default::default()).unwrap();
        assert!(hash(&file) == before, "the file is the published map");
        assert!(all_committed(&s.finish_write(done).unwrap()));
        assert!(snapshot.watermark() < s.save_snapshot().unwrap().watermark(), "and is labelled as it");
    }
    assert!(rotated, "the journal rotated on the way");
    let h = hash(&s);
    crash(&fs, s);
    assert!(hash(&reopen(&dir, true).0) == h);
}

/// No way of closing clears the folder while a write is out, or while an edit waits to be written
/// (but "Don't save"); then each does what it does with writes inline.
#[test]
fn no_close_removes_the_folder_while_a_write_is_out() {
    let (fs, dir, mut s) = apart();
    draw(&mut s, 10.0);
    let write = take(&mut s, TakeWrite::Ready);
    let closes = |s: &mut Session| {
        still_saving(s.close(Some(&target(&fs)), &stamp()));
        still_saving(s.close_anyway(Some(&target(&fs)), &stamp()));
        still_saving(s.close_discard());
        still_saving(s.set_writes_apart(false));
    };
    closes(&mut s);
    still_saving(s.close_discard_anyway());
    still_saving(s.resolve());
    assert!(open(&owned(&dir)).unwrap().is_some());
    let second = draw(&mut s, 60.0);
    assert!(all_committed(&s.finish_write(write.run()).unwrap()));
    closes(&mut s);
    assert_eq!(s.state(second), Some(TxState::Sealed), "refused, changing nothing");
    drain(&mut s);
    let h = hash(&s);
    let closed = s.close(Some(&target(&fs)), &stamp()).unwrap();
    assert!(closed.recovery == Recovery::Cleared && closed.settled.is_empty(), "{closed:?}");
    let file = Session::from_bundle(&super::user_file(&fs).unwrap(), Some(look(WORLD_LOOK)), &Default::default()).unwrap();
    assert!(hash(&file) == h && open(&owned(&dir)).unwrap().is_none());
    assert!(!s.writes_apart(), "a closed session has no folder to write to");
}

/// A session dropped with a write out leaves its folder locked until that write is gone.
#[test]
fn a_folder_stays_locked_until_its_write_ends() {
    let (_fs, dir, mut s) = apart();
    let tx = draw(&mut s, 10.0);
    let write = take(&mut s, TakeWrite::Requests);
    drop(s);
    let recover = || Session::recover(owned(&dir), Some(look(WORLD_LOOK)), options());
    assert!(recover().is_err(), "locked while it waits to run");
    let done = write.run();
    assert!(recover().is_err(), "and until its result is dropped");
    drop(done);
    assert_eq!(recover().unwrap().1.strokes, vec![tx]);
}

/// With writes apart no call computes a stored result on the frame: an edit whose result is not
/// there waits, whatever is asked, and commits as the inline mode stores it once a lane gave it.
#[test]
fn no_result_is_computed_on_the_frame_in_apart_mode() {
    let stored = |on: bool| -> Option<[u8; 32]> {
        let (_fs, _dir, mut s) = apart();
        s.set_writes_apart(on).unwrap();
        let inline = s.work_trace().inline;
        draw(&mut s, 10.0);
        if on {
            for _ in 0..2 {
                assert!(s.settle().is_empty() && s.commit_ready_with_fallback().is_empty());
                if let Some(write) = s.take_write(TakeWrite::Ready).write {
                    assert!(s.finish_write(write.run()).unwrap().is_empty(), "only its seal was written");
                }
            }
            still_saving(s.close(None, &stamp()));
            assert!(all_committed(&drain(&mut s)));
            assert_eq!(s.work_trace().inline, inline);
        } else {
            assert!(all_committed(&s.settle()));
            assert!(s.work_trace().inline > inline, "inline computes it as it settles");
        }
        hash(&s)
    };
    assert_eq!(stored(true), stored(false));
}

/// Nor when a deep edit whose result is in is cancelled: it is withdrawn as it would commit, and
/// the stroke behind it, its result not computed yet or made stale by the withdrawal, waits for a
/// lane like any other. It commits then, as the inline mode commits it.
#[test]
fn an_edit_behind_a_cancelled_one_is_not_computed_on_the_frame_either() {
    for stale in [false, true] {
        let stored = |on: bool| -> Option<[u8; 32]> {
            let (_fs, _dir, mut s) = apart();
            s.set_writes_apart(on).unwrap();
            let land = square(&s);
            let on_land = |s: &mut Session, turns| {
                let gesture = gesture(40, 230.0, 120.0, turns, Tool::Mouse);
                seal(s, start(StrokeTarget::Object(land), "land-rough", Mode::Add, None, Device::Mouse), &gesture).0
            };
            let settle = |s: &mut Session| if on { drain(s) } else { s.settle() };
            on_land(&mut s, 0.0);
            on_land(&mut s, 0.1);
            assert!(all_committed(&settle(&mut s)));
            let first = match s.map().unwrap().object(land).unwrap().payload() {
                Payload::Painted { painted, .. } => painted.entries[1].id().raw(),
                other => panic!("{other:?}"),
            };
            let reshape = json!({ "object": land.raw(), "stroke": first, "offset": [2.0, 0.0] });
            let deep = crate::admit(&registry(), &mut s, "stroke.reshape", reshape).unwrap().tx;
            let progress = s.edit_progress(deep).expect("it waits for its replay");
            results(&mut s);
            let behind = if stale { on_land(&mut s, 0.2) } else { draw(&mut s, 10.0) };
            if stale {
                results(&mut s);
            }
            assert!(!s.is_evaluating(deep) && s.is_evaluating(behind) != stale, "stale {stale}");
            let inline = s.work_trace().inline;
            progress.cancel();
            if on {
                for _ in 0..2 {
                    if let Some(write) = s.take_write(TakeWrite::Ready).write {
                        assert!(s.finish_write(write.run()).unwrap().is_empty(), "only the seal was written");
                    }
                }
                assert_eq!((s.state(deep), s.state(behind)), (Some(TxState::Cancelled), Some(TxState::Sealed)), "stale {stale}");
                assert!(s.is_evaluating(behind), "stale {stale}: it waits for a lane");
            }
            let settled = settle(&mut s);
            assert!(settled.iter().any(|x| matches!(x, Settled::Committed(c) if c.tx == behind)), "stale {stale}: {settled:?}");
            assert_eq!(s.work_trace().inline > inline, !on, "stale {stale}");
            hash(&s)
        };
        assert_eq!(stored(true), stored(false), "stale {stale}");
    }
}

/// What a bulk take may hold.
const BULK: WorkBudget = WorkBudget { max_jobs: 256, backlog: 4096 };

/// Memory too tight for any stored result's reservation: no take picks one.
fn tight(s: &mut Session) {
    let limits = s.memory_limits();
    s.set_memory_limits(MemoryLimits { derived_cap: 1, ..limits }).unwrap();
}

/// A host's drain with writes apart: a write if one is due, else a bulk batch (`take_work`, or the
/// oldest edit's result alone when that gives none), run and given back; until nothing is taken.
fn host_drain(s: &mut Session) -> Vec<Settled> {
    let mut settled = Vec::new();
    for _ in 0..400 {
        if let Some(write) = s.take_write(TakeWrite::Ready).write {
            settled.extend(s.finish_write(write.run()).unwrap());
            continue;
        }
        let Some(batch) = s.take_work(Lane::Bulk, BULK).unwrap().or_else(|| s.take_front_result()) else { return settled };
        s.finish_work(batch.run(&InOrder)).unwrap();
    }
    panic!("the drain never ends");
}

/// The semantic hash of the file a close wrote.
fn file_hash(fs: &MemFs) -> Option<[u8; 32]> {
    hash(&Session::from_bundle(&super::user_file(fs).unwrap(), Some(look(WORLD_LOOK)), &Default::default()).unwrap())
}

/// Halts `s`'s writes: a write fails, and so does the restart after it.
fn halt(fs: &MemFs, s: &mut Session) {
    let write = take(s, TakeWrite::Requests);
    fs.inject(fs.ops(), Fault::SyncFails);
    s.finish_write(write.run()).unwrap();
    for at in 0..40 {
        fs.inject(fs.ops() + at, Fault::DiskFull);
    }
    let taken = s.take_write(TakeWrite::Requests);
    assert!(taken.write.is_none() && taken.notices.len() == 1, "{:?}", taken.notices);
}

/// A land stroke on the square, `turns` into its curl, sealed.
fn on_land(s: &mut Session, land: fantasymapcraft_base::ObjectId, turns: f64) -> TxId {
    let gesture = gesture(40, 230.0, 120.0, turns, Tool::Mouse);
    seal(s, start(StrokeTarget::Object(land), "land-rough", Mode::Add, None, Device::Mouse), &gesture).0
}

/// Results too large for the room are picked by no take, and nothing computes them on the frame:
/// a close waits, and the host's drain takes each alone when nothing else is due. The drain ends,
/// the close stores the map, and the file is what the inline mode stores.
#[test]
fn a_close_with_a_result_too_large_for_the_room_drains_and_stores_as_inline() {
    let stored = |on: bool| {
        let (fs, _dir, mut s) = apart();
        s.set_writes_apart(on).unwrap();
        tight(&mut s);
        let inline = s.work_trace().inline;
        let drawn = [draw(&mut s, 10.0), draw(&mut s, 60.0)];
        if on {
            assert!(s.take_work(Lane::Bulk, BULK).unwrap().is_none(), "a take picked a result past the room");
            still_saving(s.close(Some(&target(&fs)), &stamp()));
            let settled = host_drain(&mut s);
            assert!(all_committed(&settled) && settled.iter().map(Settled::tx).eq(drawn), "{settled:?}");
            assert_eq!(s.work_trace().inline, inline, "computed on the frame");
        }
        let closed = s.close(Some(&target(&fs)), &stamp()).unwrap();
        assert!(closed.recovery == Recovery::Cleared && closed.saved.is_some(), "apart {on}: {closed:?}");
        assert_eq!(closed.settled.is_empty(), on, "inline the close commits them");
        file_hash(&fs)
    };
    assert_eq!(stored(true), stored(false));
}

/// The oldest edit's result lost with its batch (its worker gone): once the batch is recovered its
/// charge is given back, and the result is taken again and commits.
#[test]
fn a_lost_front_result_gives_its_charge_back_and_is_taken_again() {
    let (_fs, _dir, mut s) = apart();
    tight(&mut s);
    let tx = draw(&mut s, 10.0);
    assert_eq!(s.work_reserved(), 0);
    let batch = s.take_front_result().expect("its result is missing");
    assert!(s.work_reserved() > 0, "nothing charged to the batch");
    assert!(s.take_front_result().is_none(), "one bulk batch at a time");
    drop(batch);
    assert_eq!(s.finish_abandoned(), 1);
    assert_eq!(s.work_reserved(), 0, "the charge outlived the batch");
    assert!(s.is_evaluating(tx));
    let again = s.take_front_result().expect("not taken again");
    s.finish_work(again.run(&InOrder)).unwrap();
    assert!(!s.is_evaluating(tx) && s.work_reserved() == 0);
    let settled = host_drain(&mut s);
    assert!(all_committed(&settled) && settled.len() == 1, "{settled:?}");
}

/// While the oldest edit's result is out, its charge is in what other work reads: the scheduler's
/// account, which the host's allowances, job admission and history leave room for, holds it beside
/// all it held; the finish gives it back.
#[test]
fn a_front_results_charge_is_seen_while_it_is_out() {
    let (_fs, _dir, mut s) = apart();
    tight(&mut s);
    draw(&mut s, 10.0);
    s.measure_memory();
    let before = s.memory().derived;
    let batch = s.take_front_result().expect("its result is missing");
    let reserved = s.work_reserved();
    s.measure_memory();
    let during = s.memory().derived;
    assert!(reserved > 0 && during >= before + reserved, "{during} with the batch out, {before} before, {reserved} reserved");
    s.finish_work(batch.run(&InOrder)).unwrap();
    assert_eq!(s.work_reserved(), 0);
}

/// The oldest edit withdrawn while its result is out: that result, back late, is dropped, used
/// neither for it nor for the edit behind it on the same land, which the withdrawal staged again
/// and which is taken in its turn. The map is what the inline mode makes of the same withdrawal.
#[test]
fn a_front_result_back_after_its_edit_was_withdrawn_is_not_used() {
    let stored = |on: bool| {
        let (_fs, _dir, mut s) = apart();
        s.set_writes_apart(on).unwrap();
        tight(&mut s);
        let land = square(&s);
        let first = on_land(&mut s, land, 0.0);
        let behind = on_land(&mut s, land, 0.1);
        let batch = on.then(|| s.take_front_result().expect("its result is missing"));
        s.withdraw(first).unwrap();
        let settled = match batch {
            Some(batch) => {
                assert!(s.take_front_result().is_none(), "one bulk batch at a time");
                let report = s.finish_work(batch.run(&InOrder)).unwrap();
                assert_eq!((report.published, report.stale), (0, 1), "{report:?}");
                assert!(s.is_evaluating(behind), "the late result was used for the edit behind");
                host_drain(&mut s)
            }
            None => s.settle(),
        };
        assert!(all_committed(&settled) && settled.iter().map(Settled::tx).eq([behind]), "apart {on}: {settled:?}");
        assert_eq!(s.state(first), Some(TxState::Cancelled));
        hash(&s)
    };
    assert_eq!(stored(true), stored(false));
}

/// With writes halted (a restart failed) a close runs inline, and still computes no result on the
/// frame: while one is missing, "Close" and "Close anyway" are refused with why writes are halted,
/// changing nothing. Once the disk answers and the lanes gave it, the close stores what the inline
/// mode stores.
#[test]
fn a_close_while_writes_are_halted_computes_no_result_on_the_frame() {
    let stored = |on: bool, anyway: bool| {
        let (fs, dir, mut s) = apart();
        s.set_writes_apart(on).unwrap();
        tight(&mut s);
        let inline = s.work_trace().inline;
        let tx = draw(&mut s, 10.0);
        let close = |s: &mut Session| if anyway { s.close_anyway(Some(&target(&fs)), &stamp()) } else { s.close(Some(&target(&fs)), &stamp()) };
        if on {
            halt(&fs, &mut s);
            let refused = close(&mut s);
            assert!(matches!(refused, Err(ToolError::NotSaved { .. })), "anyway {anyway}: {refused:?}");
            assert_eq!(s.work_trace().inline, inline, "anyway {anyway}: computed on the frame");
            assert!(s.is_evaluating(tx) && s.writes_apart() && open(&owned(&dir)).unwrap().is_some(), "anyway {anyway}: changed");
            assert!((0..60).any(|_| s.resolve().is_ok()), "the disk answers again");
            assert!(all_committed(&host_drain(&mut s)));
            assert_eq!(s.work_trace().inline, inline, "anyway {anyway}: computed on the frame");
        }
        let closed = close(&mut s).unwrap();
        assert!(closed.recovery == Recovery::Cleared && closed.saved.is_some(), "anyway {anyway}: {closed:?}");
        file_hash(&fs)
    };
    for anyway in [false, true] {
        assert_eq!(stored(true, anyway), stored(false, anyway), "anyway {anyway}");
    }
}

/// Nor when the result goes missing in the close itself: with writes halted, a deep edit cancelled
/// after its result was in is withdrawn as the close would commit it, and the stroke behind it on
/// the same land loses its result. The close stops there, refused, and computes nothing; once the
/// disk answers and the lanes gave it, it stores what the inline mode stores.
#[test]
fn a_result_lost_during_a_halted_close_is_not_computed_on_the_frame() {
    let stored = |on: bool| {
        let (fs, _dir, mut s) = apart();
        s.set_writes_apart(on).unwrap();
        let land = square(&s);
        on_land(&mut s, land, 0.0);
        on_land(&mut s, land, 0.1);
        assert!(all_committed(&if on { drain(&mut s) } else { s.settle() }));
        let first = match s.map().unwrap().object(land).unwrap().payload() {
            Payload::Painted { painted, .. } => painted.entries[1].id().raw(),
            other => panic!("{other:?}"),
        };
        let reshape = json!({ "object": land.raw(), "stroke": first, "offset": [2.0, 0.0] });
        let deep = crate::admit(&registry(), &mut s, "stroke.reshape", reshape).unwrap().tx;
        let progress = s.edit_progress(deep).expect("it waits for its replay");
        results(&mut s);
        let behind = on_land(&mut s, land, 0.2);
        results(&mut s);
        assert!(!s.is_evaluating(deep) && !s.is_evaluating(behind));
        progress.cancel();
        let inline = s.work_trace().inline;
        if on {
            halt(&fs, &mut s);
            let refused = s.close(Some(&target(&fs)), &stamp());
            assert!(matches!(refused, Err(ToolError::NotSaved { .. })), "{refused:?}");
            assert_eq!(s.work_trace().inline, inline, "computed on the frame");
            assert!(s.is_evaluating(behind) && s.writes_apart());
            assert!((0..60).any(|_| s.resolve().is_ok()), "the disk answers again");
            let settled = host_drain(&mut s);
            assert!(settled.iter().any(|x| matches!(x, Settled::Committed(c) if c.tx == behind)), "{settled:?}");
            assert_eq!(s.work_trace().inline, inline, "computed on the frame");
        } else {
            // Settled first; a close that withdraws the cancelled deep edit itself is
            // `a_close_withdraws_a_deep_edit_cancelled_through_its_progress`.
            assert!(s.settle().iter().any(|x| matches!(x, Settled::Committed(c) if c.tx == behind)));
        }
        let closed = s.close(Some(&target(&fs)), &stamp()).unwrap_or_else(|e| panic!("apart {on}: {e:?}"));
        assert!(closed.recovery == Recovery::Cleared && closed.saved.is_some(), "apart {on}: {closed:?}");
        file_hash(&fs)
    };
    assert_eq!(stored(true), stored(false));
}

/// The serpentine rows of the `memory` restaging test: `edges` edges in rows 4,096 map units
/// across, in quanta.
fn serpentine_points(edges: i64) -> Vec<fantasymapcraft_geom::GridPoint> {
    use fantasymapcraft_geom::GridPoint;
    let mu = 1024;
    let rows = (edges - 2) / 2;
    let mut points: Vec<GridPoint> = (0..rows)
        .flat_map(|r| {
            let (l, r_) = (GridPoint::new(0, r * 4 * mu), GridPoint::new(4096 * mu, r * 4 * mu));
            if r % 2 == 0 { [l, r_] } else { [r_, l] }
        })
        .collect();
    points.extend([GridPoint::new(-2 * mu, rows * 4 * mu), GridPoint::new(-2 * mu, -2 * mu)]);
    points
}

/// A durable session over the serpentine stack of the `memory` restaging test (its long fill,
/// then two squares across its first rows), apart when `on`: the land object and its first
/// square's entry, whose deletion replays the serpentine first and is staged again past its
/// estimate. The map is built whole, as that test builds it; no stroke paints 33,000 edges.
fn serpentine_session(on: bool) -> (MemFs, MemDir, Session, fantasymapcraft_base::ObjectId, fantasymapcraft_base::ObjectId) {
    use fantasymapcraft_base::{Limits, Mu, Seed};
    use fantasymapcraft_brush_model::{BrushId, BrushRef, Entry, Mode, Outline, Painted, PolygonEntry};
    use fantasymapcraft_doc::{Bookkeeping, CoreKind, Map, MapKind, MapMeta, ObjectContent, PaintedKind};
    use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon, Polygon, Ring};
    let fs = MemFs::new();
    let dir = fs.dir("recovery");
    let limits = Limits::default();
    let mut bk = Bookkeeping::default();
    let half = 500_000 * 1024;
    let meta = MapMeta {
        id: fantasymapcraft_base::MapId::from_bytes([9; 16]),
        kind: MapKind::World,
        title: "Serpentine".into(),
        extent: GridRect::new(GridPoint::new(-half, -half), GridPoint::new(half, half)),
        seed: Seed(1),
        grid: None,
        min_feature_mu: 0.5,
        limits: Limits::default(),
    };
    let mu = 1024;
    let fill = |bk: &mut Bookkeeping, body: MultiPolygon| PolygonEntry {
        id: bk.ids.allocate().unwrap(),
        brush: BrushRef { id: BrushId::new("land.fill").unwrap(), version: 1 },
        seed: Seed(9),
        mode: Mode::Add,
        body,
        tips: None,
    };
    let quad = |x: i64| {
        let s = 100 * mu;
        let ring = Ring::new([(x, -10 * mu), (x + s, -10 * mu), (x + s, s - 10 * mu), (x, s - 10 * mu)].map(|(x, y)| GridPoint::new(x, y)), &limits).unwrap();
        MultiPolygon::new([Polygon::new(ring, [])])
    };
    let bodies = [MultiPolygon::new([Polygon::new(Ring::new(serpentine_points(33_000), &limits).unwrap(), [])]), quad(1000 * mu), quad(2000 * mu)];
    let entries: Vec<Entry> = bodies.into_iter().map(|body| Entry::polygon(fill(&mut bk, body)).unwrap()).collect();
    let deleted = entries[1].id();
    let mut outline = Outline::empty();
    for e in &entries {
        outline = fantasymapcraft_engine::apply_entry(&outline, e, None, Mu(0.5), &limits).unwrap().outline;
    }
    let painted = Painted { base: None, entries, outline };
    let content = ObjectContent::new("Coast", Payload::Painted { kind: PaintedKind::Region, painted });
    let map = Map::new(meta, &mut bk).unwrap();
    let (map, coast) = map.with_new_object(CoreKind::WorldLand, None, content, &mut bk).unwrap();
    let mut s = Session::with_map(map, Some(look(WORLD_LOOK))).unwrap().with_packs([test_pack(), fantasymapcraft_engine::looks::development_pack().unwrap()]);
    s.attach(owned(&dir), options()).unwrap();
    if on {
        s.set_writes_apart(true).unwrap();
    }
    (fs, dir, s, coast, deleted)
}

/// Runs the oldest deep edit's first replay alone on the bulk lane: past its estimate it is
/// staged again, once, and its reservation is given back.
fn restage(s: &mut Session, deep: TxId) {
    let before = s.restaged_edits();
    let batch = s.take_work(Lane::Bulk, BULK).unwrap().expect("the deep edit's replay is taken");
    assert!(s.work_reserved() > 0, "nothing charged to the batch");
    s.finish_work(batch.run(&InOrder)).unwrap();
    assert_eq!(s.work_reserved(), 0, "the first replay's reservation outlived its batch");
    assert!(s.is_evaluating(deep), "it was not staged again");
    assert_eq!(s.restaged_edits(), before + 1, "staged again other than once");
}

/// One named byte count (`needed` or `room`) of a past-room refusal.
fn refusal_bytes(error: &ToolError, name: &str) -> u64 {
    let message = fantasymapcraft_base::Explain::message(error);
    let (_, arg) = message.args().find(|(n, _)| *n == name).unwrap_or_else(|| panic!("no {name} in {message:?}"));
    let fantasymapcraft_base::Arg::Literal(text) = arg else { panic!("{name} is {arg:?}") };
    text.parse().unwrap_or_else(|_| panic!("{name} is {text:?}"))
}

/// The deep deletion of [`serpentine_session`]'s first square, admitted.
fn serpentine_delete(s: &mut Session, coast: fantasymapcraft_base::ObjectId, entry: fantasymapcraft_base::ObjectId) -> TxId {
    crate::admit(&registry(), s, "stroke.delete", json!({ "object": coast.raw(), "stroke": entry.raw() })).unwrap().tx
}

/// A deep edit staged again past its estimate, taken on the front lane with less room than it
/// needs, is refused by name as it is inline, and the edit behind it is taken in the same call
/// and drains; each batch's reservation is back to zero after it.
#[test]
fn a_restaged_deep_edit_past_the_room_is_refused_on_the_front_lane_as_inline() {
    let (_fs, _dir, mut s, coast, entry) = serpentine_session(true);
    let deep = serpentine_delete(&mut s, coast, entry);
    restage(&mut s, deep);
    let next = draw(&mut s, 10.0);
    let kept = s.memory_limits();
    s.set_memory_limits(MemoryLimits { budget: 1, history_cap: 1, derived_cap: 1, ..kept }).unwrap();
    assert!(s.take_work(Lane::Bulk, BULK).unwrap().is_none(), "a take picked work past the room");
    let batch = s.take_front_result().expect("the edit behind the refused one is taken");
    assert_eq!(s.state(deep), Some(TxState::Failed));
    assert!(!s.is_evaluating(deep) && s.is_evaluating(next), "the batch out is the next edit's");
    let error = s.failure(deep).expect("the refusal is named").clone();
    let message = fantasymapcraft_base::Explain::message(&error);
    assert!(message.english().contains("budget leaves it"), "{}", message.english());
    assert!(refusal_bytes(&error, "needed") > refusal_bytes(&error, "room"), "refused inside its room: {}", message.english());
    assert!(s.work_reserved() > 0, "nothing charged to the batch");
    s.finish_work(batch.run(&InOrder)).unwrap();
    assert_eq!(s.work_reserved(), 0, "the charge outlived the batch");
    assert!(!s.is_evaluating(next));
    let refused = s.commit_next().expect("the failure is reported");
    assert!(matches!(refused, Settled::Failed { tx, .. } if tx == deep), "{refused:?}");
    s.set_memory_limits(kept).unwrap();
    let settled = host_drain(&mut s);
    assert!(all_committed(&settled) && settled.iter().map(Settled::tx).eq([next]), "{settled:?}");
    assert_eq!(s.work_reserved(), 0);
}

/// The same restaged edit, taken on the front lane with room between what it needs and what it
/// was restaged with, runs with its limit held to that room and commits, as inline; the edit
/// behind it drains after it, and each batch's reservation is back to zero. The room is read
/// from the edit itself: inline it commits and says what it was restaged with, and past a
/// smaller room it names what it needs; the front lane then gets the room between the two.
#[test]
fn a_restaged_deep_edit_inside_the_room_runs_on_the_front_lane_at_the_room_and_commits() {
    // Inline, the same edit commits: what it was first reserved, what it was restaged with, and
    // what the committed document holds.
    let (_fs, _dir, mut s, coast, entry) = serpentine_session(false);
    s.measure_memory();
    let committed = s.memory().committed;
    assert!(committed > 0);
    let deep = serpentine_delete(&mut s, coast, entry);
    let settled = s.settle();
    let outcome = settled
        .iter()
        .find_map(|x| match x {
            Settled::Committed(c) if c.tx == deep => Some(c.outcome.value.clone()),
            _ => None,
        })
        .expect("the inline edit commits");
    assert_eq!(outcome["restaged"], json!(true), "{outcome}");
    let estimated = outcome["estimated_bytes"].as_u64().unwrap();
    let restaged_with = outcome["reserved_bytes"].as_u64().unwrap();
    assert!(restaged_with > estimated, "{outcome}");
    drop(s);
    // Past a room of nothing, the same edit names what it needs.
    let (_fs, _dir, mut s, coast, entry) = serpentine_session(true);
    let deep = serpentine_delete(&mut s, coast, entry);
    restage(&mut s, deep);
    let kept = s.memory_limits();
    s.set_memory_limits(MemoryLimits { budget: 1, history_cap: 1, ..kept }).unwrap();
    assert!(s.take_front_result().is_none(), "taken, not refused past its room");
    let error = s.failure(deep).expect("the refusal is named").clone();
    let needed = refusal_bytes(&error, "needed");
    assert!(needed > refusal_bytes(&error, "room"));
    drop(s);
    assert!(needed < restaged_with, "no room between the need {needed} and the reservation {restaged_with} holds a limit below it");
    let room = needed + (restaged_with - needed) / 2;
    // On the front lane, with that room.
    let (_fs, _dir, mut s, coast, entry) = serpentine_session(true);
    let deep = serpentine_delete(&mut s, coast, entry);
    restage(&mut s, deep);
    let next = draw(&mut s, 10.0);
    s.measure_memory();
    assert_eq!(s.memory().committed, committed, "the twins hold different documents");
    let kept = s.memory_limits();
    tight(&mut s);
    let budget = committed + room;
    s.set_memory_limits(MemoryLimits { budget, history_cap: budget / 2, ..s.memory_limits() }).unwrap();
    assert!(s.take_work(Lane::Bulk, BULK).unwrap().is_none(), "a take picked work past the room");
    let batch = s.take_front_result().expect("its result is missing");
    assert!(s.work_reserved() > 0, "nothing charged to the batch");
    assert!(s.is_evaluating(deep));
    s.finish_work(batch.run(&InOrder)).unwrap();
    assert_eq!(s.work_reserved(), 0, "the charge outlived the batch");
    assert!(!s.is_evaluating(deep));
    s.set_memory_limits(kept).unwrap();
    let settled = host_drain(&mut s);
    assert!(all_committed(&settled) && settled.iter().map(Settled::tx).eq([deep, next]), "{settled:?}");
    let outcome = settled
        .iter()
        .find_map(|x| match x {
            Settled::Committed(c) if c.tx == deep => Some(c.outcome.value.clone()),
            _ => None,
        })
        .expect("the front edit commits");
    assert_eq!(outcome["restaged"], json!(true), "{outcome}");
    assert_eq!(outcome["reserved_bytes"].as_u64(), Some(room), "{outcome}");
    assert!(outcome["reserved_bytes"].as_u64().unwrap() > estimated, "{outcome}");
    assert_eq!(s.work_reserved(), 0);
}

/// A deep edit whose result is in, cancelled through its progress, is withdrawn as the close would
/// commit it, and the close's barrier counts it as ended (#686): the close finishes at the first
/// press, with a file or without, with a stroke waiting behind it or not, and stores what a settle
/// before it stores. With writes apart the close waits for the drain, which withdraws it, and is
/// pressed again; with writes halted it runs inline and meets the withdrawal itself, and is
/// refused only for the stroke behind, which fails there.
#[test]
fn a_close_withdraws_a_deep_edit_cancelled_through_its_progress() {
    let stored = |mode: &str, file: bool, behind: bool, settle_first: bool| {
        let (fs, _dir, mut s) = apart();
        s.set_writes_apart(mode != "inline").unwrap();
        let land = square(&s);
        on_land(&mut s, land, 0.0);
        on_land(&mut s, land, 0.1);
        assert!(all_committed(&if mode == "inline" { s.settle() } else { drain(&mut s) }));
        let first = match s.map().unwrap().object(land).unwrap().payload() {
            Payload::Painted { painted, .. } => painted.entries[1].id().raw(),
            other => panic!("{other:?}"),
        };
        let reshape = json!({ "object": land.raw(), "stroke": first, "offset": [2.0, 0.0] });
        let deep = crate::admit(&registry(), &mut s, "stroke.reshape", reshape).unwrap().tx;
        let progress = s.edit_progress(deep).expect("it waits for its replay");
        results(&mut s);
        let behind = behind.then(|| draw(&mut s, 10.0));
        results(&mut s);
        progress.cancel();
        let case = format!("{mode}, file {file}, behind {}, settled first {settle_first}", behind.is_some());
        let target = file.then(|| target(&fs));
        match mode {
            "apart" => {
                still_saving(s.close(target.as_ref(), &stamp()));
                drain(&mut s);
            }
            "halted" => {
                // The stroke behind fails on the halted writer and the disk refuses its record:
                // that refuses the close once its barrier finished, never the barrier itself.
                halt(&fs, &mut s);
                let refused = format!("{:?}", s.close(target.as_ref(), &stamp()));
                assert!(refused.contains("the disk refused to record") && s.state(deep) == Some(TxState::Cancelled), "{case}: {refused}");
                assert!((0..60).any(|_| s.resolve().is_ok()), "the disk answers again");
                drain(&mut s);
            }
            _ if settle_first => drop(s.settle()),
            _ => {}
        }
        let closed = s.close(target.as_ref(), &stamp()).unwrap_or_else(|e| panic!("{case}: {e:?}"));
        assert_eq!(closed.saved.is_some(), file, "{case}: {closed:?}");
        assert_eq!(s.state(deep), None, "{case}: the session was not closed");
        if mode == "inline" && !settle_first {
            let committed: Vec<TxId> = closed.settled.iter().filter(|x| matches!(x, Settled::Committed(_))).map(Settled::tx).collect();
            assert_eq!(committed, behind.into_iter().collect::<Vec<_>>(), "{case}: {closed:?}");
        }
        (closed.recovery, if file { file_hash(&fs) } else { None })
    };
    for file in [true, false] {
        for behind in [false, true] {
            let settled_first = stored("inline", file, behind, true);
            assert_eq!(stored("inline", file, behind, false), settled_first, "file {file}, behind {behind}");
            assert_eq!(stored("apart", file, behind, false), settled_first, "apart, file {file}, behind {behind}");
        }
        assert_eq!(stored("halted", file, true, false), stored("inline", file, false, true), "halted, file {file}: the stroke behind failed");
    }
}
