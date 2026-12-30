//! Sealed strokes on disk (P1b-D1; architecture §3.5 "Sealed inputs" and "close", §3.6; the P1b
//! plan's §4 rows 8 and 11): a stroke's recovery envelope is journalled at its seal and settled by
//! its commit, withdrawal or failure; after a crash exactly the unfinished strokes are offered,
//! and restoring them gives the map an uninterrupted run gives; a save keeps the stroke being
//! drawn, and a close waits for its pen-up or "Close anyway".

use fantasymapcraft_base::{Explain, InvocationId, ObjectId, Sample, Seed, Tool, TxId};
use fantasymapcraft_brush_model::{BrushId, BrushRef, Device, Mode};
use fantasymapcraft_doc::{CoreKind, PaintedKind};
use fantasymapcraft_engine::looks::development_pack;
use fantasymapcraft_engine::session::{CLOSE_WAITS_FOR_PEN_UP, CLOSE_WAITS_FOR_RECORDS, RESTORED};
use fantasymapcraft_engine::{
    Authority, Caller, DiskDone, DiskWrite, Recovered, Recovery, SaveState, Session, Settled, StrokeEvent, StrokeSession, StrokeStart, StrokeTarget, TakeWrite,
    ToolError, TxState,
};
use fantasymapcraft_format::BundleLimits;
use fantasymapcraft_journal::open;
use fantasymapcraft_testkit::memfs::{Fault, MemDir, MemFs, Outcome};
use serde_json::{Value, json};

use super::{hash, options, owned, stamp, submit, target, user_file};
use crate::{Followers, WORLD_LOOK, followed, following_session, look, registry, test_pack, world_session};

pub(super) fn ui() -> Authority {
    Authority::without_files(Caller::Ui)
}

/// [`world_session`] (a land square from (0, 0) to (256, 256)) with the development brushes,
/// given a recovery folder in `dir`.
pub(super) fn durable(dir: &MemDir) -> Session {
    let mut s = world_session().0.with_packs([test_pack(), development_pack().unwrap()]);
    s.attach(owned(dir), options()).unwrap();
    s
}

/// [`durable`] with a follower in the terrain layer that follows every change of the land
/// ([`Followers`], R5 AD1a), its edits' dependents.
fn durable_following(dir: &MemDir, followers: &std::sync::Arc<Followers>) -> Session {
    let mut s = following_session(std::sync::Arc::clone(followers)).with_packs([test_pack(), development_pack().unwrap()]);
    s.attach(owned(dir), options()).unwrap();
    s
}

/// The power is cut: the session is gone, and what was not synced with it.
pub(super) fn crash(fs: &MemFs, s: Session) {
    drop(s);
    fs.reboot();
}

/// The folder recovered, with the development brushes loaded when `brushes`.
pub(super) fn reopen(dir: &MemDir, brushes: bool) -> (Session, Recovered) {
    let (s, recovered) = Session::recover(owned(dir), Some(look(WORLD_LOOK)), options()).unwrap();
    let s = if brushes { s.with_packs([test_pack(), development_pack().unwrap()]) } else { s.with_packs([test_pack()]) };
    (s, recovered)
}

fn sin_cos(turns: f64) -> (f64, f64) {
    fantasymapcraft_base::canon::canon_sin_cos(turns)
}

/// A wavy gesture of `n` samples 8 ms apart from (`x`, `y`) heading `turns`, at half a map unit
/// per pixel; a pen's with pressure.
pub(super) fn gesture(n: usize, x: f64, y: f64, turns: f64, tool: Tool) -> Vec<Sample> {
    let (s, c) = sin_cos(turns);
    (0..n)
        .map(|i| {
            let t = i as f64;
            let wave = 3.0 * sin_cos(t / 60.0).0;
            let pressure = (tool == Tool::Pen).then_some(0.5 + 0.3 * sin_cos(t / 50.0).0 as f32);
            Sample { t_ms: 8.0 * t, x: x + c * 1.5 * t - s * wave, y: y + s * 1.5 * t + c * wave, scale: 0.5, pressure, tilt: None, twist: None, tool }
        })
        .collect()
}

/// `samples` `ms` later: the same pen going on.
fn later(mut samples: Vec<Sample>, ms: f64) -> Vec<Sample> {
    for s in &mut samples {
        s.t_ms += ms;
    }
    samples
}

pub(super) fn start(target: StrokeTarget, brush: &str, mode: Mode, seed: Option<Seed>, device: Device) -> StrokeStart {
    StrokeStart {
        target,
        brush: BrushRef { id: BrushId::new(brush).unwrap(), version: 1 },
        mode,
        device,
        seed,
        roughness: (brush == "land-rough").then_some(2.5),
    }
}

fn new_land() -> StrokeTarget {
    StrokeTarget::New { kind: PaintedKind::Region, core: CoreKind::WorldLand, layer: None }
}

pub(super) fn new_marks() -> StrokeTarget {
    StrokeTarget::New { kind: PaintedKind::MarkGroup, core: CoreKind::WorldLand, layer: None }
}

/// Draws `samples` in batches of 5 and lifts the pen: the stroke's transaction and its sealed value.
pub(super) fn seal(s: &mut Session, start: StrokeStart, samples: &[Sample]) -> (TxId, Value) {
    let mut stroke = StrokeSession::begin(s, start, &ui()).unwrap();
    for chunk in samples.chunks(5) {
        stroke.push(s, chunk).unwrap();
    }
    let tx = stroke.tx();
    let sealed = stroke.seal(s).unwrap();
    assert!(sealed.value.get("warnings").is_none(), "its input was kept: {}", sealed.value);
    (tx, sealed.value)
}

pub(super) fn object(value: &Value) -> ObjectId {
    ObjectId::from_raw(value["ids"]["object"].as_u64().unwrap()).unwrap()
}

/// The land square of [`world_session`].
pub(super) fn square(s: &Session) -> ObjectId {
    s.map().unwrap().layer(CoreKind::WorldLand).unwrap().nodes[0].objects()[0]
}

/// Seals, committing none: new land and more land on it (default seeds); the square's land with
/// `Add` (default seed) and `Remove` (an explicit one); a new mark group (an explicit seed) and a
/// second mark on it (the default). Their transactions, in order.
fn strokes(s: &mut Session) -> Vec<TxId> {
    let land = square(s);
    let mouse = |x, y, turns| gesture(40, x, y, turns, Tool::Mouse);
    let (new, v) = seal(s, start(new_land(), "land-rough", Mode::Add, None, Device::Mouse), &mouse(400.0, 400.0, 0.1));
    let island = object(&v);
    let (add, _) = seal(s, start(StrokeTarget::Object(land), "land-rough", Mode::Add, None, Device::Mouse), &mouse(230.0, 120.0, 0.0));
    let (remove, _) = seal(s, start(StrokeTarget::Object(land), "land-rough", Mode::Remove, Some(Seed(7)), Device::Mouse), &mouse(128.0, -10.0, 0.25));
    let (more, _) = seal(s, start(StrokeTarget::Object(island), "land-rough", Mode::Add, None, Device::Mouse), &mouse(430.0, 380.0, 0.4));
    let (group, v) = seal(s, start(new_marks(), "solid-rough", Mode::Add, Some(Seed(99)), Device::Pen), &gesture(30, 50.0, 300.0, 0.0, Tool::Pen));
    let marks = object(&v);
    let (mark, _) = seal(s, start(StrokeTarget::Object(marks), "solid-rough", Mode::Add, None, Device::Pen), &gesture(30, 60.0, 320.0, 0.05, Tool::Pen));
    vec![new, add, remove, more, group, mark]
}

pub(super) fn all_committed(settled: &[Settled]) -> bool {
    !settled.is_empty() && settled.iter().all(|s| matches!(s, Settled::Committed(_)))
}

/// Restoring the strokes a crash caught gives the map, by semantic hash, that committing them
/// without the crash gives: new land, existing land with `Add` and `Remove`, a mark group, default
/// and explicit seeds. Each commits exactly once: a second crash offers none of them again.
#[test]
fn restored_strokes_equal_uninterrupted_ones() {
    let uninterrupted = MemFs::new();
    let mut s = durable(&uninterrupted.dir("recovery"));
    let before = hash(&s);
    strokes(&mut s);
    assert!(all_committed(&s.settle()));
    let expected = hash(&s);
    assert_ne!(expected, before, "the strokes changed the map");

    let fs = MemFs::new();
    let dir = fs.dir("recovery");
    let mut s = durable(&dir);
    let sealed = strokes(&mut s);
    crash(&fs, s);
    let (mut s, recovered) = reopen(&dir, true);
    assert_eq!(hash(&s), before, "nothing of them was committed");
    assert_eq!(recovered.strokes, sealed, "every sealed stroke is offered, in order");
    assert!(s.recovered_strokes().iter().all(|r| r.mismatch.is_none() && r.envelope.is_some()));
    assert_eq!(hash(&s), before, "offered, not applied");
    for tx in &sealed {
        s.restore_stroke(*tx, &ui()).unwrap();
    }
    assert!(s.recovered_strokes().is_empty(), "a stroke being restored is not offered again");
    let settled = s.settle();
    assert!(all_committed(&settled), "{settled:?}");
    let Settled::Committed(first) = &settled[0] else { unreachable!() };
    assert!(first.outcome.notices.iter().any(|m| m.english() == RESTORED), "the outcome says it was restored");
    assert_eq!(hash(&s), expected, "the restored strokes give the uninterrupted map");

    crash(&fs, s);
    let (s, recovered) = reopen(&dir, true);
    assert!(recovered.strokes.is_empty() && s.recovered_strokes().is_empty(), "each restored stroke committed once");
    assert_eq!(hash(&s), expected);
}

/// A stroke through all land caught by a crash takes away, restored, from the same land as without the crash: from what it crosses, not
/// from the one it names; and one within a layer from that layer's alone. (Its entries in the others are named by the commit they came with,
/// which is another after a crash.)
#[test]
fn a_restored_stroke_through_land_takes_away_from_the_same_land() {
    for target in [StrokeTarget::Through as fn(ObjectId) -> StrokeTarget, StrokeTarget::Within] {
        restored_through(target);
    }
}

fn restored_through(target: fn(ObjectId) -> StrokeTarget) {
    let r = registry();
    let drawn = |s: &mut Session| {
        let named = square(s);
        let (new, v) = seal(s, start(new_land(), "land-rough", Mode::Add, None, Device::Mouse), &gesture(40, 400.0, 400.0, 0.1, Tool::Mouse));
        let crossed = object(&v);
        assert!(all_committed(&s.settle()));
        let other = crate::call(&r, s, "layer.add", json!({ "core": "world.land", "name": "Other" })).unwrap().value["ids"]["layer"].clone();
        let ring = json!([[[380.0, 300.0], [700.0, 300.0], [700.0, 500.0], [380.0, 500.0]]]);
        let apart = crate::call(&r, s, "land.fill_polygon", json!({ "rings": ring, "layer": other })).unwrap().value["ids"]["object"].as_u64();
        let apart = apart.and_then(ObjectId::from_raw).unwrap();
        let (sea, _) = seal(s, start(target(named), "land-rough", Mode::Remove, None, Device::Mouse), &gesture(40, 420.0, 390.0, 0.3, Tool::Mouse));
        assert_ne!(new, sea);
        (sea, [named, crossed, apart])
    };
    let of = |s: &Session, id: ObjectId| match s.map().unwrap().object(id).unwrap().payload() {
        fantasymapcraft_doc::Payload::Painted { painted, .. } => (painted.outline.to_region(), painted.entries.len()),
        _ => panic!("land"),
    };
    let through = MemFs::new();
    let mut s = durable(&through.dir("recovery"));
    let (_, lands) = drawn(&mut s);
    let before = lands.map(|id| of(&s, id));
    assert!(all_committed(&s.settle()));
    let expected = lands.map(|id| of(&s, id));
    assert!(expected[0] == before[0] && expected[1].0 != before[1].0 && expected[1].1 == before[1].1 + 1);
    assert_eq!(expected[2] == before[2], matches!(target(lands[0]), StrokeTarget::Within(_)), "another layer's");

    let fs = MemFs::new();
    let dir = fs.dir("recovery");
    let mut s = durable(&dir);
    let (sea, _) = drawn(&mut s);
    crash(&fs, s);
    let (mut s, recovered) = reopen(&dir, true);
    assert_eq!(recovered.strokes, [sea]);
    s.restore_stroke(sea, &ui()).unwrap();
    assert!(all_committed(&s.settle()));
    assert_eq!(lands.map(|id| of(&s, id)), expected);
}

/// A folder where a stroke within a layer waits says so where an older program, which could not read that stroke, stops: a record of a kind
/// it does not know before it, and a later version of the checkpoint that takes it on. A stroke through all land leaves both as they were, and
/// so does the next checkpoint once the stroke is settled. This program stops so at what a newer one asks for, in words, and changes nothing.
#[test]
fn a_folder_older_programs_must_not_go_on_from_says_so() {
    use fantasymapcraft_journal::{Group, Kind, Writer};
    let needs = Kind::app(Kind::FIRST_APP + 5).unwrap();
    let edit = |s: &mut Session, name: &str| {
        crate::call(&registry(), s, "layer.add", json!({ "core": "world.water", "name": name })).unwrap();
        s.settle();
    };
    let often = |dir: &MemDir| {
        let options = fantasymapcraft_engine::DurableOptions { rotate_records: 1, ..options() };
        let (s, recovered) = Session::recover(owned(dir), Some(look(WORLD_LOOK)), options).unwrap();
        (s.with_packs([test_pack(), development_pack().unwrap()]), recovered)
    };
    let version = |dir: &MemDir| open(&owned(dir)).unwrap().unwrap().checkpoint.payload[4];
    let marks = |dir: &MemDir| {
        let opened = open(&owned(dir)).unwrap().unwrap();
        opened.recovery.groups.iter().flat_map(|g| g.app_records()).filter(|r| r.kind == needs).count()
    };
    let mut plain = None;
    for (target, marked) in [(StrokeTarget::Through as fn(ObjectId) -> StrokeTarget, false), (StrokeTarget::Within, true)] {
        let fs = MemFs::new();
        let dir = fs.dir("recovery");
        let mut s = durable(&dir);
        let named = square(&s);
        let (sea, _) = seal(&mut s, start(target(named), "land-rough", Mode::Remove, None, Device::Mouse), &gesture(40, 100.0, 90.0, 0.3, Tool::Mouse));
        crash(&fs, s);
        assert_eq!(marks(&dir), usize::from(marked));
        // The records before the stroke retire with this edit's checkpoint; what it needs is said there.
        let (mut s, _) = often(&dir);
        edit(&mut s, "One");
        edit(&mut s, "Two");
        crash(&fs, s);
        let plain = *plain.get_or_insert(version(&dir));
        assert_eq!((marks(&dir), version(&dir) > plain), (0, marked));
        let (mut s, recovered) = often(&dir);
        assert_eq!(recovered.strokes, [sea]);
        s.restore_stroke(sea, &ui()).unwrap();
        assert!(all_committed(&s.settle()));
        edit(&mut s, "Three");
        edit(&mut s, "Four");
        crash(&fs, s);
        assert_eq!(version(&dir), plain, "settled, older programs go on from it");

        let opened = open(&owned(&dir)).unwrap().unwrap();
        let mut newer = Writer::start(owned(&dir), &opened).unwrap();
        newer.submit(Group::new(None).record(needs, vec![2])).unwrap();
        newer.commit().unwrap();
        drop(newer);
        let read = |dir: &MemDir| open(&owned(dir)).unwrap().map(|o| (o.head.clone(), o.recovery.last())).unwrap();
        let before = read(&dir);
        let why = Session::recover(owned(&dir), Some(look(WORLD_LOOK)), options()).map(|_| ()).unwrap_err().to_string();
        assert!(why.contains("this version cannot replay") && why.contains("kept as it is"), "{why}");
        assert!(read(&dir) == before, "nothing is written");
    }
}

/// Only strokes sealed and never committed, withdrawn or failed are offered, also from a checkpoint
/// rotation wrote after their seal; a stroke still being drawn is not (its input was never
/// complete). A mismatched one (its brush is not loaded) is reported and refused, never applied,
/// and stays offered; a discarded one is never offered again.
#[test]
fn recovery_offers_exactly_the_unfinished_strokes() {
    let r = registry();
    let fs = MemFs::new();
    let dir = fs.dir("recovery");
    let mut s = durable(&dir);
    let pen = |x, y| gesture(20, x, y, 0.0, Tool::Pen);
    let marks = || start(new_marks(), "solid-rough", Mode::Add, None, Device::Pen);
    // Enough commits that the next one rotates the journal first.
    for i in 0..30 {
        crate::call(&r, &mut s, "layer.add", json!({ "core": "world.water", "name": format!("Layer {i}") })).unwrap();
    }

    // Committed.
    seal(&mut s, marks(), &pen(10.0, 300.0));
    assert!(all_committed(&s.settle()));
    // Withdrawn while sealed, by undo.
    let (withdrawn, _) = seal(&mut s, marks(), &pen(20.0, 310.0));
    crate::call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(s.state(withdrawn), Some(TxState::Cancelled));
    // Failed: the land it paints, a pending fill, is withdrawn beneath it.
    let fill = crate::admit(&r, &mut s, "land.fill_polygon", json!({ "rings": [[[600.0, 600.0], [700.0, 600.0], [600.0, 700.0]]] })).unwrap();
    let (failed, _) = seal(
        &mut s,
        start(StrokeTarget::Object(object(&fill.value)), "land-rough", Mode::Add, None, Device::Mouse),
        &gesture(30, 610.0, 610.0, 0.1, Tool::Mouse),
    );
    s.withdraw(fill.tx).unwrap();
    assert_eq!(s.state(failed), Some(TxState::Failed));
    assert!(matches!(s.commit_next(), Some(Settled::Failed { tx, .. }) if tx == failed), "reported");
    // Unfinished, behind an edit whose commit rotates the journal: the checkpoint carries it.
    let edit = crate::admit(&r, &mut s, "layer.add", json!({ "core": "world.water", "name": "Before it" })).unwrap();
    let (unfinished, _) = seal(&mut s, marks(), &pen(30.0, 320.0));
    assert!(matches!(s.commit_next(), Some(Settled::Committed(c)) if c.tx == edit.tx));
    // Being drawn.
    let mut open_stroke = StrokeSession::begin(&mut s, marks(), &ui()).unwrap();
    open_stroke.push(&mut s, &pen(40.0, 330.0)).unwrap();
    crash(&fs, s);

    let opened = open(&owned(&dir)).unwrap().unwrap();
    let input = opened.books.inputs().get(fantasymapcraft_journal::TxId::new(unfinished.get()).unwrap()).unwrap();
    assert!(input.sealed <= opened.head.watermark, "its envelope is carried by the checkpoint, not a segment");

    let (mut s, recovered) = reopen(&dir, false);
    assert_eq!(recovered.strokes, vec![unfinished], "exactly the unfinished stroke");
    let offered = s.recovered_strokes();
    assert_eq!(offered.len(), 1);
    assert_eq!(offered[0].envelope.as_ref().unwrap().samples, pen(30.0, 320.0), "the samples as they were drawn");
    assert!(offered[0].mismatch.is_some(), "its brush is not loaded");
    let before = hash(&s);
    assert!(matches!(s.restore_stroke(unfinished, &ui()), Err(ToolError::Failed(_))), "a mismatch is refused, not applied");
    assert!(s.settle().is_empty());
    assert_eq!(hash(&s), before);
    assert_eq!(s.recovered_strokes().len(), 1, "and kept");
    assert!(s.discard_stroke(failed).is_err(), "only offered strokes can be discarded");

    assert!(s.discard_stroke(unfinished).unwrap(), "durable at once");
    assert!(s.recovered_strokes().is_empty());
    crash(&fs, s);
    let (s, recovered) = reopen(&dir, true);
    assert!(recovered.strokes.is_empty() && s.recovered_strokes().is_empty(), "a discarded stroke is never offered again");
}

/// Only strokes no live transaction owns are offered (#110 review): a stroke sealed in this
/// session and still pending, ahead of a stroke being drawn, and a whole request admitted behind
/// that stroke are neither listed, restored nor discarded, by the session or by the commands; each
/// then commits exactly once, giving the map a run without those calls gives, and a crash after
/// offers none of them.
#[test]
fn a_live_pending_stroke_is_neither_offered_restored_nor_discarded() {
    let r = registry();
    let pen = |x, y| gesture(20, x, y, 0.0, Tool::Pen);
    let marks = || start(new_marks(), "solid-rough", Mode::Add, None, Device::Pen);
    let run = |s: &mut Session, meddle: bool| {
        let (sealed, _) = seal(s, marks(), &pen(10.0, 300.0));
        let mut open_stroke = StrokeSession::begin(s, marks(), &ui()).unwrap();
        open_stroke.push(s, &pen(40.0, 330.0)).unwrap();
        let behind = crate::admit(&r, s, "brush.stroke", request(&gesture(25, 60.0, 340.0, 0.0, Tool::Pen))).unwrap().tx;
        if meddle {
            let before = hash(s);
            assert!(s.recovered_strokes().is_empty(), "live strokes are not offered");
            let listed = crate::call(&r, s, "brush.recovered", json!({})).unwrap();
            assert_eq!(listed.value["strokes"], json!([]), "nor listed by the command");
            for tx in [sealed, behind] {
                assert!(s.restore_stroke(tx, &ui()).is_err(), "a live stroke is not restored");
                assert!(s.discard_stroke(tx).is_err(), "a live stroke is not discarded");
                for command in ["brush.restore", "brush.discard"] {
                    assert!(crate::call(&r, s, command, json!({ "tx": tx.get() })).is_err(), "{command} of a live stroke");
                }
            }
            assert_eq!(hash(s), before, "nothing changed");
        }
        open_stroke.seal(s).unwrap();
        let settled = s.settle();
        assert!(all_committed(&settled), "{settled:?}");
        let committed: Vec<TxId> = settled.iter().map(Settled::tx).collect();
        for tx in [sealed, behind] {
            assert_eq!(committed.iter().filter(|t| **t == tx).count(), 1, "{tx:?} commits once: {committed:?}");
        }
        assert_eq!(committed.len(), 3, "and nothing else commits: {committed:?}");
    };
    let uninterrupted = MemFs::new();
    let mut s = durable(&uninterrupted.dir("recovery"));
    run(&mut s, false);
    let expected = hash(&s);

    let fs = MemFs::new();
    let dir = fs.dir("recovery");
    let mut s = durable(&dir);
    run(&mut s, true);
    assert_eq!(hash(&s), expected, "the calls changed nothing that committed");
    crash(&fs, s);
    let (s, recovered) = reopen(&dir, true);
    assert!(recovered.strokes.is_empty() && s.recovered_strokes().is_empty(), "each committed, none is left to offer");
    assert_eq!(hash(&s), expected);
}

/// Row 8: a save writes the committed map at its start without draining pending work: the sealed
/// stroke behind it and the stroke being drawn are not in the file, the open stroke goes on, and
/// both commit afterwards.
#[test]
fn a_save_returns_without_waiting_for_pending_work_and_keeps_the_open_stroke() {
    let fs = MemFs::new();
    let mut s = durable(&fs.dir("recovery"));
    let committed = hash(&s);
    let marks = || start(new_marks(), "solid-rough", Mode::Add, None, Device::Pen);
    let (sealed, _) = seal(&mut s, marks(), &gesture(20, 10.0, 300.0, 0.0, Tool::Pen));
    let mut drawing = StrokeSession::begin(&mut s, marks(), &ui()).unwrap();
    drawing.push(&mut s, &gesture(20, 20.0, 310.0, 0.0, Tool::Pen)).unwrap();

    let saved = s.save_to(&target(&fs), &stamp()).unwrap();
    assert_eq!(saved.pending, 2, "both strokes are still pending");
    let file = Session::from_bundle(&user_file(&fs).unwrap(), Some(look(WORLD_LOOK)), &BundleLimits::default()).unwrap();
    assert_eq!(hash(&file), committed, "the file is the committed map");
    assert_eq!(s.state(drawing.tx()), Some(TxState::Open), "the stroke being drawn is kept");
    assert_eq!(s.state(sealed), Some(TxState::Sealed));

    drawing.push(&mut s, &later(gesture(10, 40.0, 330.0, 0.0, Tool::Pen), 1000.0)).unwrap();
    drawing.seal(&mut s).unwrap();
    let settled = s.settle();
    assert_eq!(settled.iter().filter(|x| matches!(x, Settled::Committed(_))).count(), 2, "{settled:?}");
    s.save_to(&target(&fs), &stamp()).unwrap();
    let file = Session::from_bundle(&user_file(&fs).unwrap(), Some(look(WORLD_LOOK)), &BundleLimits::default()).unwrap();
    assert_eq!(hash(&file), hash(&s), "the next save has them");
}

/// A close waits for pen-up: refused while a stroke is being drawn, changing nothing; at pen-up it
/// commits the stroke and closes. "Close anyway" cancels the stroke being drawn and says so.
#[test]
fn a_close_waits_for_pen_up_or_close_anyway() {
    let fs = MemFs::new();
    let mut s = durable(&fs.dir("recovery"));
    let marks = || start(new_marks(), "solid-rough", Mode::Add, None, Device::Pen);
    let mut drawing = StrokeSession::begin(&mut s, marks(), &ui()).unwrap();
    drawing.push(&mut s, &gesture(20, 10.0, 300.0, 0.0, Tool::Pen)).unwrap();
    let refused = s.close(Some(&target(&fs)), &stamp()).unwrap_err();
    assert_eq!(refused.message().english(), CLOSE_WAITS_FOR_PEN_UP);
    assert!(s.map().is_some() && s.is_durable(), "the map stays open");
    drawing.push(&mut s, &later(gesture(10, 20.0, 310.0, 0.0, Tool::Pen), 1000.0)).unwrap();
    let tx = drawing.tx();
    drawing.seal(&mut s).unwrap();
    let closed = s.close(Some(&target(&fs)), &stamp()).unwrap();
    assert!(closed.settled.iter().any(|x| matches!(x, Settled::Committed(c) if c.tx == tx)), "the stroke was committed and saved");

    let fs = MemFs::new();
    let mut s = durable(&fs.dir("recovery"));
    let committed = hash(&s);
    let mut drawing = StrokeSession::begin(&mut s, marks(), &ui()).unwrap();
    drawing.push(&mut s, &gesture(20, 10.0, 300.0, 0.0, Tool::Pen)).unwrap();
    let closed = s.close_anyway(Some(&target(&fs)), &stamp()).unwrap();
    assert!(closed.notices.iter().any(|m| m.english().contains("stroke being drawn was cancelled")), "{:?}", closed.notices);
    let file = Session::from_bundle(&user_file(&fs).unwrap(), Some(look(WORLD_LOOK)), &BundleLimits::default()).unwrap();
    assert_eq!(hash(&file), committed, "nothing of the cancelled stroke was saved");
    assert!(drawing.push(&mut s, &later(gesture(2, 30.0, 320.0, 0.0, Tool::Pen), 1000.0)).is_err(), "the stroke is no longer open");
}

/// A withdrawal or failure whose tombstone the disk refused (a failed write, a failed sync, or the
/// writer already fenced by one) is not forgotten: the map says it is not saved, the tombstone is
/// written once the writer is resolved, and a crash after that offers none of the strokes.
#[test]
fn a_withdrawal_or_failure_the_disk_refused_is_recorded_once_the_writer_recovers() {
    let r = registry();
    for fault in [Fault::DiskFull, Fault::SyncFails] {
        let fs = MemFs::new();
        let dir = fs.dir("recovery");
        let mut s = durable(&dir);
        let marks = || start(new_marks(), "solid-rough", Mode::Add, None, Device::Pen);
        let fill = crate::admit(&r, &mut s, "land.fill_polygon", json!({ "rings": [[[600.0, 600.0], [700.0, 600.0], [600.0, 700.0]]] })).unwrap();
        let (failed, _) = seal(
            &mut s,
            start(StrokeTarget::Object(object(&fill.value)), "land-rough", Mode::Add, None, Device::Mouse),
            &gesture(30, 610.0, 610.0, 0.1, Tool::Mouse),
        );
        let (cancelled, _) = seal(&mut s, marks(), &gesture(20, 10.0, 300.0, 0.0, Tool::Pen));
        let (undone, _) = seal(&mut s, marks(), &gesture(20, 20.0, 310.0, 0.0, Tool::Pen));

        // The undo's tombstone meets the fault; the cancel and the failure come while the writer
        // is fenced.
        fs.inject(fs.ops(), fault.clone());
        crate::call(&r, &mut s, "history.undo", json!({})).unwrap();
        assert_eq!(s.state(undone), Some(TxState::Cancelled));
        s.withdraw(cancelled).unwrap();
        s.withdraw(fill.tx).unwrap();
        assert_eq!(s.state(failed), Some(TxState::Failed));
        assert!(matches!(s.save_state(), SaveState::NotSaved(_)), "{fault:?}: the map says it is not saved");

        s.resolve().unwrap();
        assert_eq!(s.save_state(), SaveState::Saved, "{fault:?}: recorded once the writer recovered");
        crash(&fs, s);
        let (s, recovered) = reopen(&dir, true);
        assert!(recovered.strokes.is_empty() && s.recovered_strokes().is_empty(), "{fault:?}: none is offered: {:?}", recovered.strokes);
    }
}

/// A close with a target saves the map but keeps the recovery folder while recovered strokes wait
/// for Restore or Discard, whether they can be restored or are kept for a mismatch; once none
/// waits, the close clears it.
#[test]
fn a_close_keeps_the_recovery_folder_while_recovered_strokes_wait() {
    let fs = MemFs::new();
    let dir = fs.dir("recovery");
    let mut s = durable(&dir);
    let (stroke, _) = seal(&mut s, start(new_marks(), "solid-rough", Mode::Add, None, Device::Pen), &gesture(20, 10.0, 300.0, 0.0, Tool::Pen));
    crash(&fs, s);

    // Kept for a mismatch: its brush is not loaded.
    let (mut s, _) = reopen(&dir, false);
    assert!(s.recovered_strokes()[0].mismatch.is_some());
    let closed = s.close(Some(&target(&fs)), &stamp()).unwrap();
    assert!(closed.saved.is_some() && closed.recovery == Recovery::Kept, "{closed:?}");
    // Restorable.
    let (mut s, recovered) = reopen(&dir, true);
    assert_eq!(recovered.strokes, vec![stroke], "still offered after the close");
    assert!(s.recovered_strokes()[0].mismatch.is_none());
    assert!(s.close(Some(&target(&fs)), &stamp()).unwrap().recovery == Recovery::Kept);
    // Decided.
    let (mut s, _) = reopen(&dir, true);
    s.discard_stroke(stroke).unwrap();
    let closed = s.close(Some(&target(&fs)), &stamp()).unwrap();
    assert!(closed.recovery == Recovery::Cleared, "{closed:?}");
    assert!(open(&owned(&dir)).unwrap().is_none(), "the folder holds no map once nothing waits");
}

/// A device that reports each time more than once: the stroke continues as a new one before its
/// samples outgrow one recovery envelope (also when the repeats straddle the batches), both strokes
/// are kept, and restored they give the uninterrupted map.
#[test]
fn a_stroke_of_repeated_sample_times_continues_within_one_envelope_and_is_restored() {
    // 100,000 distinct times, each reported three times: more samples than one envelope holds,
    // fewer times than the per-stroke limit.
    let samples: Vec<Sample> = (0..300_000)
        .map(|i| {
            let t = f64::from(i / 3);
            Sample { t_ms: t, x: 5.0 + t / 65536.0, y: 5.0, scale: 1.0, pressure: Some(0.7), tilt: None, twist: None, tool: Tool::Pen }
        })
        .collect();
    let draw = |s: &mut Session| {
        let mut stroke = StrokeSession::begin(s, start(new_marks(), "solid-rough", Mode::Add, None, Device::Synthetic), &ui()).unwrap();
        let mut continued = Vec::new();
        for chunk in samples.chunks(7001) {
            let tail = stroke.push(s, chunk).unwrap();
            continued.extend(tail.events.iter().filter_map(|e| if let StrokeEvent::Continued { sealed, .. } = e { Some(*sealed) } else { None }));
        }
        continued.push(stroke.tx());
        let sealed = stroke.seal(s).unwrap();
        assert!(sealed.value.get("warnings").is_none(), "{}", sealed.value);
        continued
    };
    let uninterrupted = MemFs::new();
    let mut s = durable(&uninterrupted.dir("recovery"));
    assert_eq!(draw(&mut s).len(), 2, "continued once");
    let settled = s.settle();
    assert!(
        all_committed(&settled)
            && settled.iter().all(|x| !matches!(x, Settled::Committed(c) if c.outcome.notices.iter().any(|m| m.english().contains("not kept"))))
    );
    let expected = hash(&s);

    let fs = MemFs::new();
    let dir = fs.dir("recovery");
    let mut s = durable(&dir);
    let strokes = draw(&mut s);
    crash(&fs, s);
    let (mut s, recovered) = reopen(&dir, true);
    assert_eq!(recovered.strokes, strokes, "both strokes were kept");
    for tx in strokes {
        s.restore_stroke(tx, &ui()).unwrap();
    }
    assert!(all_committed(&s.settle()));
    assert_eq!(hash(&s), expected);
}

/// `brush.stroke` parameters for `samples`, as an agent sends them.
fn request(samples: &[Sample]) -> Value {
    let samples: Vec<Value> = samples.iter().map(|s| json!({ "t_ms": s.t_ms, "x": s.x, "y": s.y, "pressure": s.pressure })).collect();
    json!({ "new": { "kind": "mark_group", "core": "world.land" }, "brush": { "id": "solid-rough", "version": 1 }, "mode": "add",
        "input": { "device": "pen", "samples": samples }, "default_scale": 0.5 })
}

/// A whole `brush.stroke` request admitted pending is kept at its admission like a drawn stroke:
/// after a crash it is offered, a retry of the request is refused while it waits (never applied
/// twice), and restored it commits as that request, giving the uninterrupted map; a retry then
/// gets its outcome and applies nothing.
#[test]
fn a_whole_stroke_request_is_kept_at_admission_and_restored_as_its_request() {
    let r = registry();
    let id = InvocationId::new("agent-stroke-1").unwrap();
    let params = request(&gesture(25, 10.0, 300.0, 0.0, Tool::Pen));
    let uninterrupted = MemFs::new();
    let mut s = durable(&uninterrupted.dir("recovery"));
    crate::admit_as(&r, &mut s, Some(&id), "brush.stroke", params.clone()).unwrap();
    assert!(all_committed(&s.settle()));
    let expected = hash(&s);

    let fs = MemFs::new();
    let dir = fs.dir("recovery");
    let mut s = durable(&dir);
    let admitted = crate::admit_as(&r, &mut s, Some(&id), "brush.stroke", params.clone()).unwrap();
    crash(&fs, s);
    let (mut s, recovered) = reopen(&dir, true);
    assert_eq!(recovered.strokes, vec![admitted.tx]);
    let offered = s.recovered_strokes();
    assert_eq!(offered[0].envelope.as_ref().unwrap().invocation.as_ref(), Some(&id));
    assert!(offered[0].mismatch.is_none());
    let before = hash(&s);
    assert!(matches!(submit(&r, &mut s, &id, "brush.stroke", params.clone()), Err(ToolError::Failed(_))), "a retry is refused while it waits");
    assert_eq!(hash(&s), before);

    s.restore_stroke(admitted.tx, &ui()).unwrap();
    assert!(all_committed(&s.settle()));
    assert_eq!(hash(&s), expected);
    submit(&r, &mut s, &id, "brush.stroke", params).unwrap();
    assert_eq!(hash(&s), expected, "a retry after the restore applies nothing");
}

/// A close does not lose a withdrawal the disk refused to record: it is refused, naming the
/// stroke, until the writer recovers and records it, then closes; a crash before that offers the
/// stroke again (never applies it), as the session said it might; "Close anyway" says so too.
#[test]
fn a_close_waits_for_an_unrecorded_withdrawal_and_a_crash_before_it_offers_the_stroke_again() {
    let marks = || start(new_marks(), "solid-rough", Mode::Add, None, Device::Pen);
    let cancelled_unrecorded = |fs: &MemFs, s: &mut Session| {
        let (tx, _) = seal(s, marks(), &gesture(20, 10.0, 300.0, 0.0, Tool::Pen));
        fs.inject(fs.ops(), Fault::DiskFull);
        s.withdraw(tx).unwrap();
        assert_eq!(s.undurable_decisions(), vec![tx], "reported as not recorded");
        assert!(matches!(s.save_state(), SaveState::NotSaved(m) if m.english().contains("offered again")));
        // Withdrawn in this session: not offered here while its record is owed (#110 review).
        assert!(s.recovered_strokes().is_empty() && s.restore_stroke(tx, &ui()).is_err(), "it is offered");
        tx
    };

    // Refused, then closed once recorded.
    let fs = MemFs::new();
    let dir = fs.dir("recovery");
    let mut s = durable(&dir);
    let tx = cancelled_unrecorded(&fs, &mut s);
    let refused = s.close(None, &stamp()).unwrap_err();
    assert!(refused.message().key() == CLOSE_WAITS_FOR_RECORDS && refused.message().english().contains(&format!("t{}", tx.get())), "{refused:?}");
    assert!(s.map().is_some() && s.is_durable(), "the session stays, to record it");
    s.resolve().unwrap();
    assert!(s.undurable_decisions().is_empty());
    s.close(None, &stamp()).unwrap();
    let (s, recovered) = reopen(&dir, true);
    assert!(recovered.strokes.is_empty() && s.recovered_strokes().is_empty(), "the withdrawal was recorded");
    drop(s);

    // A crash before it is recorded: offered again, not applied.
    let fs = MemFs::new();
    let dir = fs.dir("recovery");
    let mut s = durable(&dir);
    let before = hash(&s);
    let tx = cancelled_unrecorded(&fs, &mut s);
    crash(&fs, s);
    let (s, recovered) = reopen(&dir, true);
    assert_eq!(recovered.strokes, vec![tx]);
    assert_eq!(hash(&s), before);
    drop(s);

    // Close anyway: closed, and it says the stroke may be offered again.
    let fs = MemFs::new();
    let dir = fs.dir("recovery");
    let mut s = durable(&dir);
    let tx = cancelled_unrecorded(&fs, &mut s);
    let closed = s.close_anyway(None, &stamp()).unwrap();
    assert!(
        closed.recovery == Recovery::Kept
            && closed.notices.iter().any(|m| m.english().contains(&format!("t{}", tx.get())) && m.english().contains("offered again")),
        "{closed:?}"
    );
}

/// An undo that withdraws a sealed stroke whose tombstone the disk refuses (its write or its
/// sync) says so: `"saved": false` with a notice, never saved from the folder's attachment alone.
/// Once `resolve` records the tombstone the stroke is not offered again; a retry of the named
/// undo repeats its original answer. Without a fault the same undo answers saved, as before.
#[test]
fn an_undo_says_not_saved_when_the_disk_refuses_its_tombstone() {
    let r = registry();
    let marks = || start(new_marks(), "solid-rough", Mode::Add, None, Device::Pen);
    // No fault: the undo's tombstone is durable and the answer is saved, with no such notice.
    {
        let fs = MemFs::new();
        let dir = fs.dir("recovery");
        let mut s = durable(&dir);
        let (tx, _) = seal(&mut s, marks(), &gesture(20, 10.0, 300.0, 0.0, Tool::Pen));
        let out = crate::call(&r, &mut s, "history.undo", json!({})).unwrap();
        assert_eq!(out.value["saved"], true, "{out:?}");
        assert_eq!(out.value["withdrawn"], tx.get());
        assert!(s.undurable_decisions().is_empty());
        assert!(out.notices.iter().all(|n| !n.english().contains("not saved")), "{:?}", out.notices);
    }
    for fault in [Fault::DiskFull, Fault::SyncFails] {
        let fs = MemFs::new();
        let dir = fs.dir("recovery");
        let mut s = durable(&dir);
        let (tx, _) = seal(&mut s, marks(), &gesture(20, 10.0, 300.0, 0.0, Tool::Pen));
        let before = hash(&s);
        let id = InvocationId::new("undo-owed").unwrap();
        fs.inject(fs.ops(), fault.clone());
        let out = submit(&r, &mut s, &id, "history.undo", json!({})).unwrap();
        assert_eq!(out.value["saved"], false, "{fault:?}: {out:?}");
        assert!(
            out.notices.iter().any(|n| n.english().contains("not saved yet") && n.english().contains("offer the stroke again")),
            "{fault:?}: {:?}",
            out.notices
        );
        assert_eq!(s.undurable_decisions(), vec![tx], "{fault:?}");
        assert_eq!(s.state(tx), Some(TxState::Cancelled));
        s.resolve().unwrap();
        assert!(s.undurable_decisions().is_empty(), "{fault:?}");
        // A retry repeats the original answer, `saved: false` included, though the record is
        // durable now: the ledger's answer is final, and `save_state` says the later truth.
        let again = submit(&r, &mut s, &id, "history.undo", json!({})).unwrap();
        assert_eq!(again, out, "{fault:?}");
        crash(&fs, s);
        let (s, recovered) = reopen(&dir, true);
        assert!(recovered.strokes.is_empty() && s.recovered_strokes().is_empty(), "{fault:?}: the stroke is offered again");
        assert_eq!(hash(&s), before, "{fault:?}");
    }
}

/// The same for a stroke restored after a crash: its tombstone names the transaction it was
/// sealed as, not the one it has here, and is found all the same.
#[test]
fn an_undo_of_a_restored_stroke_says_not_saved_when_the_disk_refuses_its_tombstone() {
    let r = registry();
    let fs = MemFs::new();
    let dir = fs.dir("recovery");
    let mut s = durable(&dir);
    let (sealed, _) = seal(&mut s, start(new_marks(), "solid-rough", Mode::Add, None, Device::Pen), &gesture(20, 10.0, 300.0, 0.0, Tool::Pen));
    let before = hash(&s);
    crash(&fs, s);
    let (mut s, recovered) = reopen(&dir, true);
    assert_eq!(recovered.strokes, vec![sealed]);
    let live = s.restore_stroke(sealed, &ui()).unwrap().tx;
    assert_ne!(live, sealed, "the case needs two names for the stroke");
    fs.inject(fs.ops(), Fault::DiskFull);
    let out = crate::call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(out.value["withdrawn"], live.get());
    assert_eq!(out.value["saved"], false, "{out:?}");
    assert!(out.notices.iter().any(|n| n.english().contains("not saved yet")), "{:?}", out.notices);
    s.resolve().unwrap();
    assert!(s.undurable_decisions().is_empty());
    crash(&fs, s);
    let (s, recovered) = reopen(&dir, true);
    assert!(recovered.strokes.is_empty(), "the stroke is offered again");
    assert_eq!(hash(&s), before);
}

// ---------------------------------------------------------------------------------------------
/// A failure first produced by the close drain must not be closed over while its tombstone
/// cannot be recorded; retrying the close keeps the decision until the writer is resolved.
#[test]
fn a_close_waits_for_a_failure_generated_while_draining_when_its_tombstone_is_refused() {
    use fantasymapcraft_base::Message;
    use fantasymapcraft_brush::IncrementalChain;
    use fantasymapcraft_brush_model::{Painted, Ribbon};
    use fantasymapcraft_engine::{BrushEvaluator, Painting, StrokeContext, StrokeEvaluator};
    use std::sync::Arc;

    #[derive(Debug)]
    struct Refusing;

    const REASON: &str = "This stroke is refused during the close drain for the test.";

    impl StrokeEvaluator for Refusing {
        fn versions(&self) -> Vec<(&'static str, u32)> {
            BrushEvaluator.versions()
        }

        fn wet_chain(&self, cx: &StrokeContext<'_>) -> Result<IncrementalChain, ToolError> {
            BrushEvaluator.wet_chain(cx)
        }

        fn paint(&self, _: PaintedKind, _: Option<&Painted>, _: Ribbon, _: &StrokeContext<'_>) -> Result<Painting, ToolError> {
            Err(ToolError::Failed(Message::new(REASON)))
        }
    }

    for fault in [Fault::DiskFull, Fault::SyncFails] {
        let fs = MemFs::new();
        let dir = fs.dir("recovery");
        let mut s = durable(&dir).with_stroke_evaluator(Arc::new(Refusing));
        let before = hash(&s);
        let (tx, _) = seal(&mut s, start(new_marks(), "solid-rough", Mode::Add, None, Device::Pen), &gesture(20, 10.0, 300.0, 0.0, Tool::Pen));
        assert_eq!(s.state(tx), Some(TxState::Sealed), "evaluation has not failed before close");
        assert!(s.undurable_decisions().is_empty());

        let fired = fs.fired().len();
        fs.inject(fs.ops(), fault.clone());
        for _ in 0..2 {
            let refused = s.close(None, &stamp()).unwrap_err();
            assert!(
                refused.message().key() == CLOSE_WAITS_FOR_RECORDS && refused.message().english().contains(&format!("t{}", tx.get())),
                "{fault:?}: the refusal names the unrecorded failure: {refused:?}"
            );
            assert_eq!(s.state(tx), Some(TxState::Failed));
            assert_eq!(s.undurable_decisions(), vec![tx], "the decision survives another close");
            assert!(s.map().is_some() && s.is_durable(), "the session stays open to record it");
            assert_eq!(hash(&s), before, "the failed stroke changes nothing committed");
        }
        assert!(fs.fired().len() > fired, "{fault:?}: the tombstone met the injected fault");
        let settled = s.settle();
        assert!(
            matches!(settled.as_slice(), [Settled::Failed { tx: failed, error }] if *failed == tx && error.message().english().contains(REASON)),
            "the drain's evaluation failure is still reported: {settled:?}"
        );
        assert!(s.settle().is_empty(), "reported once");
        s.resolve().unwrap();
        assert!(s.undurable_decisions().is_empty(), "retry records the tombstone");
        s.close(None, &stamp()).unwrap();
        let (s, recovered) = reopen(&dir, true);
        assert!(recovered.strokes.is_empty() && s.recovered_strokes().is_empty(), "the failed stroke is never offered again");
        assert_eq!(hash(&s), before);
    }
}

// ---------------------------------------------------------------------------------------------
// P1b-D2: the kill tests with strokes on the real document (the P1b plan's §4 rows 8 and 11;
// architecture §3.5 and §10.1, HP-11 §5 test 1). A random workload of strokes (drawn and lifted,
// left open, sealed as whole requests, withdrawn, failed under a withdrawn target, retried by
// their invocation, restored or discarded after a recovery) beside ordinary edits, saves, closes
// and resolves, killed in memory at random kill points and as a real process. After every
// recovery the map is the map after a prefix of what was committed (`Model`), and each stroke is
// in exactly one allowed state for the kill point: recovered (committed in the prefix, and then
// not offered), offered (sealed and not recovered), or gone (never kept, or ended durably); never
// committed and offered, never kept and lost, never offered when it was never sealed.
// ---------------------------------------------------------------------------------------------

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use craft_testkit::deadline::with_deadline;
use fantasymapcraft_base::io::{Name, OwnedDir, ReplaceTarget};
use fantasymapcraft_engine::{Closed, Registry};
use fantasymapcraft_testkit::kill::Rng;
use fantasymapcraft_testkit::kill::memory::random_fault;

use super::{Commit, Hash, Model, USER_FILE, hex, limit, read_file, seeds};

/// What the workload asks of the disk under it: in memory, how many faults fired and whether the
/// power is cut; a real process's disk reports neither (a kill ends the process).
trait Disk {
    fn faults_fired(&self) -> usize;
    fn power_cut(&self) -> bool;
}

impl Disk for MemFs {
    fn faults_fired(&self) -> usize {
        self.fired().len()
    }

    fn power_cut(&self) -> bool {
        self.is_crashed()
    }
}

/// The native file system of a process a kill ends.
struct Native;

impl Disk for Native {
    fn faults_fired(&self) -> usize {
        0
    }

    fn power_cut(&self) -> bool {
        false
    }
}

/// What the workload did, for a model to judge.
#[derive(Debug)]
enum Event {
    /// A stroke was sealed (drawn and lifted, or a whole `brush.stroke` request admitted) as `tx`.
    /// `kept`: its envelope was journalled and synced (no warning, no fault, the power on);
    /// `request`: the request's invocation and parameters.
    Sealed { tx: TxId, kept: bool, request: Option<(InvocationId, Value)> },
    /// A pending transaction settled, by a commit (or a resolve, `resolved`). `stroke`: the
    /// transaction the stroke was sealed as, if it is one (a restored stroke's is its first
    /// process's); `hash`: the committed map after it (in doubt, the map it gives if durable);
    /// `delivered`: returned to its caller (the power was on).
    Settled { settled: Settled, stroke: Option<TxId>, hash: Hash, delivered: bool, resolved: bool },
    /// A sealed stroke ended without committing (withdrawn, failed, discarded); `durable`: its
    /// tombstone was written and synced, so it is never offered again; `failed`: it failed.
    Ended { stroke: TxId, durable: bool, failed: bool },
    /// With writes apart: these strokes' envelopes were synced by a write that was given back.
    Kept(Vec<TxId>),
    /// With writes apart: nothing waits to be written any more, tombstones included.
    Recorded,
    /// An edit run to its outcome under an invocation.
    Submitted { id: InvocationId, name: &'static str, params: Value, result: Result<fantasymapcraft_engine::Outcome, ToolError>, delivered: bool },
}

/// The stroke being drawn.
struct Drawing {
    stroke: StrokeSession,
    tool: Tool,
    /// It makes a new mark group, a target for later marks.
    group: bool,
    /// Its samples' time so far.
    t_ms: f64,
}

/// A write taken out of the session (writes apart), run or not yet, with the strokes sealed before
/// it and the faults fired by then.
enum Out {
    Write(DiskWrite, Vec<TxId>, usize),
    Done(DiskDone, Vec<TxId>, usize),
}

/// The workload's actions, by [`Workload::choose`]'s numbers.
const DRAW: u64 = 0;
const OPEN: u64 = 5;
const SETTLE: u64 = 6;
const WITHDRAW: u64 = 9;
const UNDO: u64 = 10;
const FILL: u64 = 11;
const REQUEST: u64 = 12;
const EDIT: u64 = 14;

/// A random stroke-driving workload on one session at a time; deterministic per seed.
struct Workload {
    rng: Rng,
    /// Its invocation ids' prefix.
    tag: String,
    next_id: u64,
    drawing: Option<Drawing>,
    /// Mark groups that pending strokes of this process make, by their transaction.
    groups: Vec<(TxId, ObjectId)>,
    /// Land that pending fills make: a stroke on one fails when the fill is withdrawn.
    fills: Vec<(TxId, ObjectId)>,
    /// Pending strokes of this process: the transaction pending, and the one it was sealed as.
    strokes: Vec<(TxId, TxId)>,
    /// Writes apart: taking, running and giving back a write are steps of their own.
    apart: bool,
    /// Whether some writes are lost, before or after they ran.
    lossy: bool,
    out: Option<Out>,
    /// Strokes sealed since the last write was taken.
    unkept: Vec<TxId>,
}

impl Workload {
    fn new(seed: u64, tag: &str) -> Workload {
        Workload {
            rng: Rng(seed),
            tag: tag.to_string(),
            next_id: 0,
            drawing: None,
            groups: Vec::new(),
            fills: Vec::new(),
            strokes: Vec::new(),
            apart: false,
            lossy: false,
            out: None,
            unkept: Vec::new(),
        }
    }

    /// A new process: nothing of the last one is pending.
    fn restart(&mut self) {
        self.drawing = None;
        self.groups.clear();
        self.fills.clear();
        self.strokes.clear();
        self.out = None;
        self.unkept.clear();
    }

    fn id(&mut self) -> InvocationId {
        self.next_id += 1;
        InvocationId::new(format!("{}{}", self.tag, self.next_id)).unwrap()
    }

    fn choose(&mut self) -> u64 {
        self.rng.below(16)
    }

    /// Whether `action` may end sealed strokes (a withdrawal, an undo; or what fails beneath them).
    fn ends(action: u64) -> bool {
        matches!(action, WITHDRAW | UNDO)
    }

    /// Runs `action`, then reports the strokes that failed in it (see [`Workload::failed`]).
    fn run(&mut self, action: u64, s: &mut Session, r: &Registry, disk: &dyn Disk) -> Vec<Event> {
        let mut out = self.act(action, s, r, disk);
        out.extend(self.failed(s));
        out
    }

    fn act(&mut self, action: u64, s: &mut Session, r: &Registry, disk: &dyn Disk) -> Vec<Event> {
        match action {
            DRAW..OPEN => self.draw(s, disk),
            OPEN => {
                self.open(s);
                Vec::new()
            }
            SETTLE..WITHDRAW if self.apart => (0..=self.rng.below(4))
                .flat_map(|_| {
                    let what = if self.rng.below(3) == 0 { TakeWrite::Requests } else { TakeWrite::Ready };
                    self.pace(s, disk, what)
                })
                .collect(),
            SETTLE..WITHDRAW => self.settle(s, disk),
            WITHDRAW => self.withdraw(s),
            UNDO => self.undo(s, r, disk),
            FILL => {
                // A fill and a stroke on its land: withdrawing the fill fails the stroke.
                self.fill(s, r);
                let Some(&(_, land)) = self.fills.last() else { return Vec::new() };
                let start = start(StrokeTarget::Object(land), "land-rough", Mode::Add, None, Device::Mouse);
                match self.drawing.is_none().then(|| self.begin(s, start, Tool::Mouse)).flatten() {
                    Some(mut d) => {
                        self.feed(s, &mut d);
                        self.lift(s, d, disk)
                    }
                    None => Vec::new(),
                }
            }
            REQUEST..EDIT => self.request(s, r, disk),
            _ => self.edit(s, r, disk),
        }
    }

    fn step(&mut self, s: &mut Session, r: &Registry, disk: &dyn Disk) -> Vec<Event> {
        let action = self.choose();
        self.run(action, s, r, disk)
    }

    fn gesture(&mut self, tool: Tool) -> Vec<Sample> {
        let (x, y) = (self.rng.below(600) as f64, self.rng.below(600) as f64);
        let turns = self.rng.below(100) as f64 / 100.0;
        let n = 16 + self.rng.below(16) as usize;
        gesture(n, x, y, turns, tool)
    }

    /// Where the next stroke goes: a new mark group or more marks on one a pending stroke makes,
    /// the land square (`Add` or `Remove`), new land, or land a pending fill makes; default or
    /// explicit seeds.
    fn start(&mut self, s: &Session) -> (StrokeStart, Tool) {
        let seed = (self.rng.below(2) == 0).then(|| Seed(self.rng.next_u64()));
        let pen = |target| (start(target, "solid-rough", Mode::Add, seed, Device::Pen), Tool::Pen);
        let land = |target, mode| (start(target, "land-rough", mode, seed, Device::Mouse), Tool::Mouse);
        let pick = self.rng.next_u64() as usize;
        match self.rng.below(9) {
            0 | 1 if !self.groups.is_empty() => pen(StrokeTarget::Object(self.groups[pick % self.groups.len()].1)),
            2 | 3 if !self.fills.is_empty() => land(StrokeTarget::Object(self.fills[pick % self.fills.len()].1), Mode::Add),
            4 => land(StrokeTarget::Object(square(s)), Mode::Add),
            5 => land(StrokeTarget::Object(square(s)), Mode::Remove),
            6 => land(new_land(), Mode::Add),
            _ => pen(new_marks()),
        }
    }

    fn begin(&mut self, s: &mut Session, start: StrokeStart, tool: Tool) -> Option<Drawing> {
        let group = matches!(start.target, StrokeTarget::New { kind: PaintedKind::MarkGroup, .. });
        StrokeSession::begin(s, start, &ui()).ok().map(|stroke| Drawing { stroke, tool, group, t_ms: 0.0 })
    }

    /// Pushes a gesture onto `d`, in batches of 5, after its samples so far.
    fn feed(&mut self, s: &mut Session, d: &mut Drawing) {
        let samples = later(self.gesture(d.tool), d.t_ms);
        d.t_ms = samples.last().map_or(d.t_ms, |x| x.t_ms + 8.0);
        for chunk in samples.chunks(5) {
            if d.stroke.push(s, chunk).is_err() {
                break;
            }
        }
    }

    /// Begins a stroke and leaves the pen down, unless one is being drawn.
    fn open(&mut self, s: &mut Session) {
        if self.drawing.is_some() {
            return;
        }
        let (start, tool) = self.start(s);
        if let Some(mut d) = self.begin(s, start, tool) {
            self.feed(s, &mut d);
            self.drawing = Some(d);
        }
    }

    /// Draws a stroke and lifts the pen: the one being drawn, continued, or a new one.
    fn draw(&mut self, s: &mut Session, disk: &dyn Disk) -> Vec<Event> {
        let d = match self.drawing.take() {
            Some(d) => Some(d),
            None => {
                let (start, tool) = self.start(s);
                self.begin(s, start, tool)
            }
        };
        let Some(mut d) = d else { return Vec::new() };
        self.feed(s, &mut d);
        self.lift(s, d, disk)
    }

    /// Lifts the pen of the stroke being drawn, if one is.
    fn pen_up(&mut self, s: &mut Session, disk: &dyn Disk) -> Vec<Event> {
        match self.drawing.take() {
            Some(d) => self.lift(s, d, disk),
            None => Vec::new(),
        }
    }

    fn lift(&mut self, s: &mut Session, d: Drawing, disk: &dyn Disk) -> Vec<Event> {
        let tx = d.stroke.tx();
        let fired = disk.faults_fired();
        match d.stroke.seal(s) {
            Ok(sealed) => {
                self.unkept.push(tx);
                let kept = !self.apart && sealed.value.get("warnings").is_none() && disk.faults_fired() == fired && !disk.power_cut();
                if d.group
                    && let Some(group) = sealed.value["ids"]["object"].as_u64().and_then(ObjectId::from_raw)
                {
                    self.groups.push((tx, group));
                }
                self.strokes.push((tx, tx));
                vec![Event::Sealed { tx, kept, request: None }]
            }
            Err(_) => {
                // Not sealed: nothing of it was journalled.
                let _ = s.withdraw(tx);
                Vec::new()
            }
        }
    }

    /// Whether `stroke`'s end is on disk, as far as the session says: with writes apart not before
    /// [`Event::Recorded`].
    fn recorded(&self, s: &Session, stroke: &TxId) -> bool {
        !self.apart && !s.undurable_decisions().contains(stroke)
    }

    /// With writes apart, one step of the host's: a write taken, run, or given back (sometimes
    /// lost instead, before or after it ran), and what it settled.
    fn pace(&mut self, s: &mut Session, disk: &dyn Disk, what: TakeWrite) -> Vec<Event> {
        let lose = self.lossy && self.rng.below(8) == 0;
        let mut out = Vec::new();
        let settled = match self.out.take() {
            None => {
                super::writing::results(s);
                let fired = disk.faults_fired();
                if let Some(write) = s.take_write(what).write {
                    self.out = Some(Out::Write(write, std::mem::take(&mut self.unkept), fired));
                }
                Vec::new()
            }
            Some(Out::Write(write, sealed, fired)) if !lose => {
                self.out = Some(Out::Done(write.run(), sealed, fired));
                Vec::new()
            }
            Some(Out::Done(done, sealed, fired)) if !lose => {
                let settled = s.finish_write(done).unwrap();
                if disk.faults_fired() == fired && !disk.power_cut() {
                    out.push(Event::Kept(sealed));
                }
                settled
            }
            lost => {
                drop(lost);
                s.write_lost().unwrap()
            }
        };
        for x in settled {
            out.extend(self.report(s, x, !disk.power_cut()));
        }
        // What failed on the way.
        while let Some(x) = s.commit_next() {
            out.extend(self.report(s, x, !disk.power_cut()));
        }
        if self.out.is_none() && s.save_state() == SaveState::Saved && !disk.power_cut() {
            out.push(Event::Recorded);
        }
        out
    }

    /// [`Workload::settled`] with the map it left.
    fn report(&mut self, s: &Session, settled: Settled, delivered: bool) -> Vec<Event> {
        let h = match &settled {
            Settled::Committed(_) => hash(s),
            Settled::InDoubt { .. } => s.in_doubt().and_then(|d| d.2).map(|m| m.semantic_hash().0),
            Settled::Failed { .. } => None,
        };
        self.settled(s, settled, h, delivered, false)
    }

    /// Commits what is pending, one transaction at a time, until nothing is ready or the power
    /// is cut.
    fn settle(&mut self, s: &mut Session, disk: &dyn Disk) -> Vec<Event> {
        let mut out = Vec::new();
        while self.apart && !disk.power_cut() {
            let idle = self.out.is_none();
            out.extend(self.pace(s, disk, TakeWrite::Ready));
            if idle && self.out.is_none() {
                break;
            }
        }
        while let Some(settled) = s.commit_next() {
            let delivered = !disk.power_cut();
            out.extend(self.report(s, settled, delivered));
            if !delivered {
                break;
            }
        }
        out
    }

    /// The events of one settlement, with the committed map `h` after it.
    fn settled(&mut self, s: &Session, settled: Settled, h: Hash, delivered: bool, resolved: bool) -> Vec<Event> {
        let tx = settled.tx();
        let stroke = self.strokes.iter().find(|(live, _)| *live == tx).map(|(_, sealed)| *sealed);
        if !matches!(settled, Settled::InDoubt { .. }) {
            self.strokes.retain(|(live, _)| *live != tx);
            self.groups.retain(|(t, _)| *t != tx);
            self.fills.retain(|(t, _)| *t != tx);
        }
        let mut out = Vec::new();
        if let (Settled::Failed { .. }, Some(stroke)) = (&settled, stroke) {
            out.push(Event::Ended { stroke, durable: self.recorded(s, &stroke), failed: true });
        }
        out.push(Event::Settled { settled, stroke, hash: h, delivered, resolved });
        out
    }

    /// Withdraws a pending sealed stroke or fill (a stroke on that land then fails).
    fn withdraw(&mut self, s: &mut Session) -> Vec<Event> {
        let n = self.strokes.len() + self.fills.len();
        if n == 0 {
            return Vec::new();
        }
        // Half the time a fill, if any: the strokes on its land then fail.
        let i = if !self.fills.is_empty() && self.rng.below(2) == 0 {
            self.strokes.len() + self.rng.below(self.fills.len() as u64) as usize
        } else {
            self.rng.below(n as u64) as usize
        };
        let mut out = Vec::new();
        if let Some(&(live, stroke)) = self.strokes.get(i) {
            if s.withdraw(live).is_ok() {
                self.strokes.remove(i);
                self.groups.retain(|(t, _)| *t != live);
                out.push(Event::Ended { stroke, durable: self.recorded(s, &stroke), failed: false });
            }
        } else if let Some(&(live, _)) = self.fills.get(i - self.strokes.len())
            && s.withdraw(live).is_ok()
        {
            self.fills.retain(|(t, _)| *t != live);
        }
        out
    }

    /// The strokes that failed beneath a withdrawal, a failure or a resolve (what they paint on
    /// was withdrawn or failed): their tombstones are written then, though their failures are
    /// reported at the next settle.
    fn failed(&self, s: &Session) -> Vec<Event> {
        self.strokes
            .iter()
            .filter(|(live, _)| s.state(*live) == Some(TxState::Failed))
            .map(|(_, stroke)| Event::Ended { stroke: *stroke, durable: self.recorded(s, stroke), failed: true })
            .collect()
    }

    /// `history.undo`: it withdraws the newest sealed edit, if any, else undoes a step.
    fn undo(&mut self, s: &mut Session, r: &Registry, disk: &dyn Disk) -> Vec<Event> {
        let id = self.id();
        let result = submit(r, s, &id, "history.undo", json!({}));
        let delivered = !disk.power_cut();
        let mut out = Vec::new();
        for (live, stroke) in self.strokes.clone() {
            if s.state(live) == Some(TxState::Cancelled) {
                self.strokes.retain(|(t, _)| *t != live);
                self.groups.retain(|(t, _)| *t != live);
                out.push(Event::Ended { stroke, durable: self.recorded(s, &stroke), failed: false });
            }
        }
        self.fills.retain(|(t, _)| s.state(*t) != Some(TxState::Cancelled));
        out.push(Event::Submitted { id, name: "history.undo", params: json!({}), result, delivered });
        out
    }

    /// Admits a land fill, pending: a target that may be withdrawn beneath a stroke.
    fn fill(&mut self, s: &mut Session, r: &Registry) {
        let (x, y) = (600.0 + self.rng.below(200) as f64, 600.0 + self.rng.below(200) as f64);
        if let Ok(a) = crate::admit(r, s, "land.fill_polygon", json!({ "rings": [[[x, y], [x + 80.0, y], [x, y + 80.0]]] }))
            && let Some(land) = a.value["ids"]["object"].as_u64().and_then(ObjectId::from_raw)
        {
            self.fills.push((a.tx, land));
        }
    }

    /// Admits a whole `brush.stroke` request under a new invocation, pending: sealed on arrival.
    fn request(&mut self, s: &mut Session, r: &Registry, disk: &dyn Disk) -> Vec<Event> {
        let id = self.id();
        let params = request(&self.gesture(Tool::Pen));
        let fired = disk.faults_fired();
        match crate::admit_as(r, s, Some(&id), "brush.stroke", params.clone()) {
            Ok(a) => {
                self.unkept.push(a.tx);
                let kept = !self.apart && disk.faults_fired() == fired && !disk.power_cut();
                self.strokes.push((a.tx, a.tx));
                vec![Event::Sealed { tx: a.tx, kept, request: Some((id, params)) }]
            }
            Err(_) => Vec::new(),
        }
    }

    /// An edit under a new invocation, run to its outcome, after what is ready commits (so the
    /// edit's own commit settles only itself).
    fn edit(&mut self, s: &mut Session, r: &Registry, disk: &dyn Disk) -> Vec<Event> {
        let mut out = Vec::new();
        if self.apart {
            // Pending: it commits with a write of its own, and the model takes it then.
            let _ = crate::admit(r, s, "layer.add", json!({ "core": "world.water", "name": format!("Layer {}", self.next_id) }));
            self.next_id += 1;
            return out;
        }
        out.extend(self.settle(s, disk));
        if disk.power_cut() {
            return out;
        }
        let id = self.id();
        let params = json!({ "core": "world.water", "name": format!("Layer {}", self.next_id) });
        let result = submit(r, s, &id, "layer.add", params.clone());
        out.push(Event::Submitted { id, name: "layer.add", params, result, delivered: !disk.power_cut() });
        out
    }

    /// Decides each stroke a recovery offers: Restore (pending again), Discard, or neither yet.
    fn decide(&mut self, s: &mut Session) -> Vec<Event> {
        let mut out = Vec::new();
        for offered in s.recovered_strokes() {
            match self.rng.below(3) {
                0 => {
                    if let Ok(a) = s.restore_stroke(offered.tx, &ui()) {
                        self.strokes.push((a.tx, offered.tx));
                    }
                }
                1 => out.push(Event::Ended { stroke: offered.tx, durable: matches!(s.discard_stroke(offered.tx), Ok(true)), failed: false }),
                _ => {}
            }
        }
        out
    }

    /// Resolves what is in doubt, if anything.
    fn resolve(&mut self, s: &mut Session, disk: &dyn Disk) -> Vec<Event> {
        let Ok(settled) = s.resolve() else { return Vec::new() };
        let mut out = Vec::new();
        for st in settled {
            let h = matches!(st, Settled::Committed(_)).then(|| hash(s)).flatten();
            out.extend(self.settled(s, st, h, !disk.power_cut(), true));
        }
        out.extend(self.failed(s));
        out
    }

    /// The sealed strokes of this process pending and unfinished now, as they were sealed.
    fn kept(&self, s: &Session) -> Vec<TxId> {
        self.strokes.iter().filter(|(live, _)| s.state(*live) == Some(TxState::Sealed)).map(|(_, sealed)| *sealed).collect()
    }
}

/// What may become of a stroke the folder holds, by what the session was told.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Fate {
    /// Sealed (or offered) and not settled.
    Unfinished,
    /// Committed as this command (or in doubt as it: recovery decides).
    Committed(u64),
    /// Withdrawn, failed or discarded; `durable`: its tombstone was synced.
    Ended { durable: bool },
}

#[derive(Clone, Debug)]
struct Track {
    /// Its envelope was synced at its seal (or a recovery offered it).
    kept: bool,
    fate: Fate,
    request: Option<(InvocationId, Value)>,
}

#[derive(Debug, Default)]
struct StrokeReport {
    kills: usize,
    faults: usize,
    sealed: usize,
    committed: usize,
    failed: usize,
    ended: usize,
    offered: usize,
    unconfirmed: usize,
    retried: usize,
    /// Plans the follower of the land made (R5 AD1a).
    followed: u64,
}

impl StrokeReport {
    fn add(&mut self, o: &StrokeReport) {
        self.followed += o.followed;
        self.kills += o.kills;
        self.faults += o.faults;
        self.sealed += o.sealed;
        self.committed += o.committed;
        self.failed += o.failed;
        self.ended += o.ended;
        self.offered += o.offered;
        self.unconfirmed += o.unconfirmed;
        self.retried += o.retried;
    }
}

/// The workload on a recovery folder in memory, killed at random kill points and judged after
/// every recovery (see the section's docs).
struct StrokeRig {
    fs: MemFs,
    dir: MemDir,
    r: Registry,
    rng: Rng,
    session: Option<Session>,
    work: Workload,
    model: Model,
    /// The strokes the folder may offer, by the transaction they were sealed as.
    tracks: BTreeMap<u64, Track>,
    fired_seen: usize,
    /// The first failure of a check, kept where a step's error is expected (a fault).
    oracle: Option<String>,
    report: StrokeReport,
    /// The edits' dependents (R5 AD1a): a follower of the land.
    followers: std::sync::Arc<Followers>,
}

impl StrokeRig {
    /// [`StrokeRig::new`] with writes apart, some of them lost when `lossy`.
    fn apart(seed: u64, lossy: bool) -> StrokeRig {
        let mut rig = StrokeRig::new(seed);
        (rig.work.apart, rig.work.lossy) = (true, lossy);
        rig.session.as_mut().unwrap().set_writes_apart(true).unwrap();
        rig
    }

    fn new(seed: u64) -> StrokeRig {
        let fs = MemFs::new();
        let dir = fs.dir("recovery");
        let followers = std::sync::Arc::new(Followers { spawn: 1, ..Followers::default() });
        let s = durable_following(&dir, &followers);
        let model = Model { commits: vec![Commit { command: 0, hash: hash(&s), acked: true, invocation: None }], ..Model::default() };
        StrokeRig {
            fs,
            dir,
            r: registry(),
            rng: Rng(seed ^ 0x5EED),
            session: Some(s),
            work: Workload::new(seed, "w"),
            model,
            tracks: BTreeMap::new(),
            fired_seen: 0,
            oracle: None,
            report: StrokeReport::default(),
            followers,
        }
    }

    fn fail(&mut self, e: String) -> String {
        self.oracle.get_or_insert_with(|| e.clone());
        e
    }

    fn faulted(&self) -> bool {
        self.fs.fired().len() > self.fired_seen
    }

    /// Folds the workload's events into the model and the strokes' fates.
    fn apply(&mut self, events: Vec<Event>) -> Result<(), String> {
        for e in events {
            match e {
                Event::Sealed { tx, kept, request } => {
                    self.report.sealed += 1;
                    self.tracks.insert(tx.get(), Track { kept, fate: Fate::Unfinished, request });
                }
                Event::Kept(sealed) => {
                    for t in sealed {
                        if let Some(t) = self.tracks.get_mut(&t.get()) {
                            t.kept = true;
                        }
                    }
                }
                Event::Recorded => {
                    for t in self.tracks.values_mut() {
                        if let Fate::Ended { durable } = &mut t.fate {
                            *durable = true;
                        }
                    }
                }
                Event::Ended { stroke, durable, failed } => {
                    if let Some(t) = self.tracks.get_mut(&stroke.get()) {
                        if !matches!(t.fate, Fate::Ended { .. }) {
                            self.report.ended += 1;
                            self.report.failed += usize::from(failed);
                        }
                        t.fate = Fate::Ended { durable };
                    }
                }
                Event::Settled { settled, stroke, hash: h, delivered, resolved } => {
                    let track = stroke.and_then(|t| self.tracks.get_mut(&t.get()));
                    let request = track.as_ref().and_then(|t| t.request.clone());
                    if resolved {
                        if let (Settled::Committed(c), Some(t)) = (&settled, track) {
                            t.fate = Fate::Committed(c.command.get());
                        }
                        self.model.resolved(&[settled]);
                        continue;
                    }
                    match settled {
                        Settled::Committed(c) => {
                            let invocation = request.map(|(id, params)| (id, "brush.stroke", params, c.outcome.value.clone()));
                            self.model.commits.push(Commit { command: c.command.get(), hash: h, acked: delivered, invocation });
                            if let Some(t) = track {
                                t.fate = Fate::Committed(c.command.get());
                                self.report.committed += 1;
                            }
                        }
                        Settled::InDoubt { command, .. } => {
                            let invocation = request.map(|(id, params)| (id, "brush.stroke", params, Value::Null));
                            self.model.commits.push(Commit { command: command.get(), hash: h, acked: false, invocation });
                            if let Some(t) = track {
                                t.fate = Fate::Committed(command.get());
                            }
                        }
                        Settled::Failed { .. } => {}
                    }
                }
                Event::Submitted { id, name, params, result, delivered } => {
                    let s = self.session.as_ref().ok_or("no session")?;
                    self.model.record(s, result, (id, name, params), delivered)?;
                }
            }
        }
        Ok(())
    }

    /// One procedure: workload steps (0 to 6), a save (7), a close and reopening (8), a resolve.
    fn procedure(&mut self, which: u64) -> Result<(), String> {
        let s = self.session.as_mut().ok_or("no session")?;
        let events = match which {
            0..=6 => self.work.step(s, &self.r, &self.fs),
            7 => {
                let _ = s.save_to(&target(&self.fs), &stamp());
                Vec::new()
            }
            8 => return self.close(),
            _ => self.work.resolve(s, &self.fs),
        };
        self.apply(events)
    }

    /// A close as a host makes it: with the pen down the close waits, and the pen is lifted, or
    /// "Close anyway" (when nothing waits behind the stroke being drawn); what is pending commits
    /// first, so the barrier holds nothing (the rig cannot see the map between a barrier's
    /// commits: `close_barrier_terminates_with_an_open_stroke` sweeps faults through a barrier
    /// that holds strokes). Then the map is opened again.
    fn close(&mut self) -> Result<(), String> {
        let s = self.session.as_mut().ok_or("no session")?;
        let mut events = self.work.settle(s, &self.fs);
        let open = self.work.drawing.as_ref().map(|d| d.stroke.tx()).filter(|tx| s.state(*tx) == Some(TxState::Open));
        // Work admitted behind the stroke being drawn waits for its pen-up.
        let behind = open.is_some_and(|tx| s.pending().skip_while(|(t, _)| *t != tx).nth(1).is_some());
        let anyway = self.rng.below(3) == 0 && !behind;
        if !anyway && open.is_some() {
            let before = hash(s);
            match s.close(Some(&target(&self.fs)), &stamp()) {
                Err(e) if e.message().english() == CLOSE_WAITS_FOR_PEN_UP && hash(s) == before => {}
                other => return Err(self.fail(format!("a close with the pen down waits for pen-up, changing nothing: {other:?}"))),
            }
            events.extend(self.work.pen_up(s, &self.fs));
            if !self.fs.is_crashed() {
                events.extend(self.work.settle(s, &self.fs));
            }
        }
        // (With writes apart, a disk that keeps failing may leave edits waiting: no close then.)
        if self.fs.is_crashed() || self.work.apart && s.pending().any(|(_, state)| state != TxState::Open) {
            return self.apply(events);
        }
        let closed = if anyway {
            self.work.drawing = None;
            s.close_anyway(Some(&target(&self.fs)), &stamp())
        } else {
            s.close(Some(&target(&self.fs)), &stamp())
        };
        if let (Err(_), Some(tx)) = (&closed, open) {
            // Refused before it cancelled the stroke (a tombstone waits): the pen is up all the same.
            let _ = s.withdraw(tx);
        }
        self.apply(events)?;
        let s = self.session.as_mut().ok_or("no session")?;
        let Ok(closed) = closed else {
            // Refused (a withdrawal not recorded yet) or cancelled by a fault: editing resumes,
            // and what the barrier settled is reported by the next settle.
            let events = self.work.settle(s, &self.fs);
            return self.apply(events);
        };
        if !closed.settled.is_empty() {
            return Err(self.fail(format!("the barrier of a close with nothing pending settles nothing: {:?}", closed.settled)));
        }
        match self.reopen() {
            // A fault armed in the reopening: the kill point's power cut follows.
            Err(_) if self.faulted() => {
                self.session = None;
                Ok(())
            }
            result => result,
        }
    }

    /// Opens the map again after a close or a crash: recovered from the folder, judged, and its
    /// offered strokes decided; or, the folder holding no map, from the user's file.
    fn reopen(&mut self) -> Result<(), String> {
        self.session = None;
        self.work.restart();
        if open(&owned(&self.dir)).map_err(|e| format!("open: {e}"))?.is_some() {
            let (s, rec) = Session::recover(owned(&self.dir), Some(look(WORLD_LOOK)), options()).map_err(|e| format!("recover: {e}"))?;
            let mut s = s.with_packs([test_pack(), development_pack().unwrap()]).with_dependents(self.followers.clone());
            // The land and the follower that follows it are recovered together or not at all.
            if let Some(map) = s.map()
                && !map.objects().iter().any(|o| o.name() == followed(map))
            {
                return Err(self.fail("the recovered follower does not follow the recovered land".into()));
            }
            let unconfirmed: Vec<u64> = rec.unconfirmed.iter().map(|u| u.command.get()).collect();
            let (before_unconfirmed, before_retried) = (self.model.unconfirmed, self.model.retried);
            if let Err(e) = self.model.check(&self.r, &mut s, rec.last, &unconfirmed) {
                return Err(self.fail(e));
            }
            self.report.unconfirmed += self.model.unconfirmed - before_unconfirmed;
            self.report.retried += self.model.retried - before_retried;
            if let Err(e) = self.check_strokes(&s, &rec.strokes) {
                return Err(self.fail(e));
            }
            s.set_writes_apart(self.work.apart).unwrap();
            let events = self.work.decide(&mut s);
            self.session = Some(s);
            return self.apply(events);
        }
        // The folder holds no map: a close finished, so no kept stroke may be unfinished.
        if let Some((tx, _)) = self.tracks.iter().find(|(_, t)| t.kept && t.fate == Fate::Unfinished) {
            return Err(self.fail(format!("the folder was cleared while stroke t{tx}, kept at its seal, was unfinished")));
        }
        self.tracks.clear();
        let bytes = read_file(&self.fs.dir("user"), USER_FILE)?.ok_or_else(|| self.fail("a cleared folder without the user's file".into()))?;
        let s = Session::from_bundle(&bytes, Some(look(WORLD_LOOK)), &BundleLimits::default()).map_err(|e| format!("the user's file: {e}"))?;
        if hash(&s) != self.model.hash() {
            return Err(self.fail("the user's file of a closed map holds every committed edit and stroke".into()));
        }
        let mut s = s.with_packs([test_pack(), development_pack().unwrap()]).with_dependents(self.followers.clone());
        let report = s.attach(owned(&self.dir), options()).map_err(|e| format!("attach: {e}"))?;
        let reported: Vec<u64> = report.unconfirmed.iter().map(|u| u.command.get()).collect();
        if let Some(c) = self.model.commits.iter().find(|c| !c.acked && !reported.contains(&c.command)) {
            let e = format!("command {} of a close that never returned is not reported as unconfirmed on reopening", c.command);
            return Err(self.fail(e));
        }
        for c in self.model.commits.iter_mut().filter(|c| !c.acked) {
            c.acked = true;
            self.model.unconfirmed += 1;
        }
        s.set_writes_apart(self.work.apart).unwrap();
        self.session = Some(s);
        Ok(())
    }

    /// The strokes a recovery offers against their fates (the section's docs); afterwards only
    /// the offered ones are tracked, unfinished and kept: every other is settled for good, and its
    /// transaction id may be used again.
    fn check_strokes(&mut self, s: &Session, offered: &[TxId]) -> Result<(), String> {
        let listed: Vec<TxId> = s.recovered_strokes().iter().map(|r| r.tx).collect();
        if listed != offered {
            return Err(format!("the session lists {listed:?}, the recovery offers {offered:?}"));
        }
        if let Some(r) = s.recovered_strokes().iter().find(|r| r.mismatch.is_some()) {
            return Err(format!("stroke t{} is a mismatch with its own brushes loaded: {:?}", r.tx.get(), r.mismatch));
        }
        let is_offered = |tx: u64| offered.iter().any(|o| o.get() == tx);
        for (tx, t) in &self.tracks {
            let recovered = |c: u64| self.model.commits.iter().any(|m| m.command == c);
            match t.fate {
                Fate::Committed(c) if recovered(c) => {
                    if is_offered(*tx) {
                        return Err(format!("stroke t{tx} is recovered as command {c} and offered again"));
                    }
                }
                Fate::Committed(_) | Fate::Unfinished => {
                    if t.kept && !is_offered(*tx) {
                        return Err(format!("stroke t{tx} was kept at its seal ({:?}) and is neither recovered nor offered", t.fate));
                    }
                }
                Fate::Ended { durable: true } => {
                    if is_offered(*tx) {
                        return Err(format!("stroke t{tx} ended durably and is offered again"));
                    }
                }
                Fate::Ended { durable: false } => {}
            }
        }
        if let Some(o) = offered.iter().find(|o| !self.tracks.contains_key(&o.get())) {
            return Err(format!("stroke t{} is offered but was never sealed", o.get()));
        }
        self.report.offered += offered.len();
        self.tracks.retain(|tx, _| is_offered(*tx));
        for t in self.tracks.values_mut() {
            t.kept = true;
            t.fate = Fate::Unfinished;
        }
        Ok(())
    }

    /// With writes apart, a write that ran and was never given back may hold a commit: the model
    /// learns of it, unacknowledged, as the process dies.
    fn unreturned(&mut self) {
        let (Some(Out::Done(done, ..)), Some(s)) = (self.work.out.take(), self.session.as_mut()) else { return };
        let settled = s.finish_write(done).unwrap();
        let events: Vec<Event> = settled.into_iter().flat_map(|x| self.work.report(s, x, false)).collect();
        self.apply(events).unwrap();
    }

    /// The power is cut: the session is gone, with what was not synced. A stroke being drawn was
    /// never sealed, so it must never be offered.
    fn crash(&mut self) {
        self.unreturned();
        if self.session.is_some()
            && let Some(d) = &self.work.drawing
        {
            self.tracks.entry(d.stroke.tx().get()).or_insert(Track { kept: false, fate: Fate::Ended { durable: true }, request: None });
        }
        self.work.restart();
        self.session = None;
        let outcome = if self.rng.below(2) == 0 {
            fantasymapcraft_testkit::memfs::Outcome::LoseUnsynced
        } else {
            fantasymapcraft_testkit::memfs::Outcome::Seeded(self.rng.next_u64())
        };
        self.fs.reboot_with(outcome);
        self.report.kills += 1;
    }

    /// A kill point: a fault armed a few operations into a random procedure; if it fired as an
    /// error, half the time a resolve first; then a power cut and a recovery (itself sometimes
    /// crashed and retried), judged.
    fn kill(&mut self) -> Result<(), String> {
        let which = self.rng.below(10);
        // (With writes apart a procedure is a step or two of a write, so it does less.)
        let at = self.fs.ops() + self.rng.below(if self.work.apart { 5 } else { 48 });
        let fault = random_fault(&mut self.rng);
        self.fired_seen = self.fs.fired().len();
        self.fs.inject(at, fault);
        if self.session.is_some() {
            self.procedure(which)?;
        }
        let fired = self.faulted();
        self.report.faults += usize::from(fired);
        if fired && !self.fs.is_crashed() && self.rng.below(2) == 0 && self.session.is_some() {
            let s = self.session.as_mut().ok_or("no session")?;
            let events = self.work.resolve(s, &self.fs);
            self.apply(events)?;
        }
        self.crash();
        if self.rng.below(3) == 0 {
            // A crash in the recovery itself, then a clean one.
            self.fs.inject(self.fs.ops() + self.rng.below(40), Fault::Crash);
            let _ = self.reopen();
            self.crash();
        }
        let reopened = self.reopen();
        self.fired_seen = self.fs.fired().len();
        reopened.and_then(|()| self.oracle.take().map_or(Ok(()), Err))
    }
}

fn run_strokes(seed: u64, steps: usize, kills: usize, apart: bool) -> Result<StrokeReport, String> {
    let mut rig = if apart { StrokeRig::apart(seed, true) } else { StrokeRig::new(seed) };
    let every = (steps / kills.max(1)).max(1) as u64;
    for step in 0..steps {
        let which = rig.rng.below(10);
        let k = rig.rng.below(every) == 0;
        let result = if k { rig.kill() } else { rig.procedure(which) };
        result
            .and_then(|()| rig.oracle.take().map_or(Ok(()), Err))
            .map_err(|e| format!("seed {seed}, step {step}: {e} (reproduce with FMC_KILL_SEED={seed})"))?;
    }
    rig.kill().map_err(|e| format!("seed {seed}, the last kill: {e} (reproduce with FMC_KILL_SEED={seed})"))?;
    rig.report.followed = rig.followers.plans.load(std::sync::atomic::Ordering::SeqCst);
    Ok(rig.report)
}

/// HP-11's kill test with strokes on the real document (§4 row 11): per seed, 120 procedures of
/// the stroke workload (strokes sealed, left open, withdrawn, failed, sealed as requests and
/// retried by invocation, restored or discarded after recoveries) with edits, saves, closes and
/// resolves, and 10 kill points inside them, under both reboot models; every recovery judged
/// (the section's docs). A follower of the land is the edits' dependent (R5 AD1a): every
/// recovered map has it following the recovered land, the edit and what it wrote together or
/// not at all.
#[test]
fn kill_test_with_strokes() {
    stroke_kills(false);
}

/// [`kill_test_with_strokes`] with writes apart (#328 3c-2b): taking a write, running it and giving
/// it back are steps of their own between the others, and some writes are lost before or after they
/// ran. A stroke counts as kept, a commit as acknowledged and a tombstone as durable only once the
/// write that has it was given back.
#[test]
fn kill_test_with_writes_apart() {
    stroke_kills(true);
}

fn stroke_kills(apart: bool) {
    let (seeds, coverage) = seeds("FMC_KILL_SEEDS", 4);
    let mut total = StrokeReport::default();
    for seed in seeds {
        let report = with_deadline(limit(120), &format!("engine stroke kill test, seed {seed}"), move || run_strokes(seed, 120, 10, apart))
            .unwrap_or_else(|e| panic!("{e}"));
        total.add(&report);
    }
    eprintln!("engine stroke kill test (apart: {apart}): {total:?}");
    if coverage {
        assert!(
            total.faults > 0
                && total.offered > 0
                && total.committed > 0
                && total.failed > 0
                && total.ended > 0
                && (apart || total.retried > 0)
                && total.followed > 0,
            "faults fired, strokes were offered, committed, failed and ended, invocations retried, and the land's follower followed: {total:?}"
        );
    }
}

/// The fixed script of [`kill_test_at_every_step_between_seal_and_commit`]: a fill and strokes
/// sealed (a new mark group, marks on it, land on the fill, a whole request), the fill withdrawn
/// (the land stroke fails), the marks on the group withdrawn, what is left committed, and new land
/// sealed and left uncommitted.
fn sealed_script(rig: &mut StrokeRig) -> Result<(), String> {
    let pen = |target| (start(target, "solid-rough", Mode::Add, None, Device::Pen), Tool::Pen);
    rig.work.fill(rig.session.as_mut().ok_or("no session")?, &rig.r);
    let starts = |rig: &mut StrokeRig, which: usize| -> Option<(StrokeStart, Tool)> {
        Some(match which {
            0 => pen(new_marks()),
            1 => pen(StrokeTarget::Object(rig.work.groups.first()?.1)),
            2 => (start(StrokeTarget::Object(rig.work.fills.first()?.1), "land-rough", Mode::Add, Some(Seed(3)), Device::Mouse), Tool::Mouse),
            _ => (start(new_land(), "land-rough", Mode::Add, None, Device::Mouse), Tool::Mouse),
        })
    };
    for which in 0..3 {
        let Some((start, tool)) = starts(rig, which) else { continue };
        let s = rig.session.as_mut().ok_or("no session")?;
        let Some(mut d) = rig.work.begin(s, start, tool) else { continue };
        rig.work.feed(s, &mut d);
        let mut events = rig.work.lift(s, d, &rig.fs);
        if rig.work.apart {
            // The first seal's write is out while the others are sealed.
            events.extend(rig.work.pace(s, &rig.fs, TakeWrite::Requests));
        }
        rig.apply(events)?;
    }
    let s = rig.session.as_mut().ok_or("no session")?;
    let events = rig.work.request(s, &rig.r, &rig.fs);
    rig.apply(events)?;
    let s = rig.session.as_mut().ok_or("no session")?;
    if let Some(&(fill, _)) = rig.work.fills.first() {
        let _ = s.withdraw(fill);
        rig.work.fills.clear();
    }
    if let Some(&(live, stroke)) = rig.work.strokes.get(1)
        && s.withdraw(live).is_ok()
    {
        rig.work.strokes.remove(1);
        let durable = rig.work.recorded(s, &stroke);
        rig.apply(vec![Event::Ended { stroke, durable, failed: false }])?;
    }
    let s = rig.session.as_mut().ok_or("no session")?;
    let events = rig.work.settle(s, &rig.fs);
    rig.apply(events)?;
    if let Some((start, tool)) = starts(rig, 3) {
        let s = rig.session.as_mut().ok_or("no session")?;
        if let Some(mut d) = rig.work.begin(s, start, tool) {
            rig.work.feed(s, &mut d);
            let mut events = rig.work.lift(s, d, &rig.fs);
            if rig.work.apart {
                // Its seal's write: taken, run and given back.
                events.extend((0..3).flat_map(|_| rig.work.pace(s, &rig.fs, TakeWrite::Requests)));
            }
            rig.apply(events)?;
        }
    }
    Ok(())
}

/// Killed between seal and commit at every step: [`sealed_script`] with each fault at each of its
/// file operations, then a power cut (both reboot models) and a recovery, judged as the kill test
/// judges it. Also with no fault: every sealed stroke still pending is offered.
#[test]
fn kill_test_at_every_step_between_seal_and_commit() {
    script_kills(&|| StrokeRig::new(1));
}

/// [`kill_test_at_every_step_between_seal_and_commit`] with writes apart (#328 3c-2b), from the
/// pen-up to the adoption of every write: the first seal's write is out while the others are made.
#[test]
fn kill_test_at_every_step_from_pen_up_to_adoption() {
    script_kills(&|| StrokeRig::apart(1, false));
}

fn script_kills(rig: &dyn Fn() -> StrokeRig) {
    let ops = {
        let mut rig = rig();
        let start = rig.fs.ops();
        sealed_script(&mut rig).unwrap();
        assert!(rig.report.failed == 1 && rig.report.committed == 2 && rig.report.ended == 2, "the script as written: {:?}", rig.report);
        rig.crash();
        rig.reopen().unwrap();
        assert_eq!(rig.report.offered, 1, "the new land, sealed and not committed, is offered");
        rig.fs.ops() - start
    };
    let mut offered = 0;
    for step in 0..ops {
        for fault in super::faults() {
            for lose in [true, false] {
                let mut rig = rig();
                rig.fired_seen = rig.fs.fired().len();
                rig.fs.inject(rig.fs.ops() + step, fault.clone());
                let case = format!("{fault:?} at step {step}, losing unsynced {lose}");
                sealed_script(&mut rig).unwrap_or_else(|e| panic!("{case}: {e}"));
                rig.unreturned();
                rig.session = None;
                rig.work.restart();
                let outcome = if lose { fantasymapcraft_testkit::memfs::Outcome::LoseUnsynced } else { fantasymapcraft_testkit::memfs::Outcome::Seeded(step) };
                rig.fs.reboot_with(outcome);
                rig.reopen().and_then(|()| rig.oracle.take().map_or(Ok(()), Err)).unwrap_or_else(|e| panic!("{case}: {e}"));
                offered += rig.report.offered;
            }
        }
    }
    assert!(offered > 0, "recoveries offered strokes caught between seal and commit");
}

/// The most steps a child takes: more than it can take before it is killed.
const CHILD_STEPS: u64 = 3000;

/// The script a stroke child runs, and the parent replays: continue the folder (or start one
/// with the land square), decide the strokes it offers, then the workload from `seed`, telling
/// `say` what was acknowledged as it was: `started`; `initial <hash>`; before each step `step
/// ends` or `step keeps` (whether it may end sealed strokes); `sealed <tx>` for an envelope
/// synced; `ended <tx>` for a tombstone synced; `ack <command> <hash> <stroke tx or 0>` for each
/// commit returned; after each step `pending <tx>…`, the sealed strokes then unfinished. The
/// replay stops once it has acknowledged a command at or past `until`.
fn stroke_child_script(dir: impl Fn() -> OwnedDir, seed: u64, until: u64, say: &mut dyn FnMut(&str)) -> Result<(), String> {
    let r = registry();
    let mut s = match open(&dir()).map_err(|e| e.to_string())? {
        Some(_) => Session::recover(dir(), Some(look(WORLD_LOOK)), options()).map_err(|e| e.to_string())?.0,
        None => {
            let mut s = world_session().0;
            s.attach(dir(), options()).map_err(|e| e.to_string())?;
            s
        }
    }
    .with_packs([test_pack(), development_pack().map_err(|e| e.to_string())?]);
    say("started");
    say(&format!("initial {}", hex(hash(&s))));
    let pending = |s: &Session, work: &Workload| {
        let mut line = "pending".to_string();
        for tx in s.recovered_strokes().iter().map(|r| r.tx).chain(work.kept(s)) {
            line.push_str(&format!(" {}", tx.get()));
        }
        line
    };
    let mut work = Workload::new(seed, &format!("c{seed}-"));
    say(&pending(&s, &work));
    say("step ends");
    let mut events = work.decide(&mut s);
    for i in 0..=CHILD_STEPS {
        for e in events.drain(..) {
            let command = match e {
                Event::Sealed { tx, kept: true, .. } => {
                    say(&format!("sealed {}", tx.get()));
                    None
                }
                Event::Ended { stroke, durable: true, .. } => {
                    say(&format!("ended {}", stroke.get()));
                    None
                }
                Event::Settled { settled: Settled::Committed(c), stroke, hash: h, delivered: true, .. } => {
                    say(&format!("ack {} {} {}", c.command.get(), hex(h), stroke.map_or(0, |t| t.get())));
                    Some(c.command.get())
                }
                Event::Submitted { result: Ok(out), .. } if out.value["state"] == "committed" => {
                    let command = out.value["command"].as_u64().ok_or("a committed edit has a command id")?;
                    say(&format!("ack {command} {} 0", hex(hash(&s))));
                    Some(command)
                }
                _ => None,
            };
            if command.is_some_and(|c| c >= until) {
                return Ok(());
            }
        }
        say(&pending(&s, &work));
        if i == CHILD_STEPS {
            break;
        }
        let action = work.choose();
        say(if Workload::ends(action) { "step ends" } else { "step keeps" });
        events = work.run(action, &mut s, &r, &Native);
    }
    Ok(())
}

/// The child of [`kill_test_real_process_with_strokes`]: runs only when the parent starts this
/// test binary again with `FMC_ENGINE_STROKE_CHILD` set to its folder.
#[test]
fn kill_test_real_process_with_strokes_child() {
    let (Ok(root), Ok(seed)) = (std::env::var("FMC_ENGINE_STROKE_CHILD"), std::env::var("FMC_ENGINE_STROKE_CHILD_SEED")) else { return };
    let report = fantasymapcraft_testkit::kill::process::report;
    let seed: u64 = seed.parse().unwrap();
    let dir = || OwnedDir::new(Box::new(fantasymapcraft_platform::fs::NativeDir::open(&root).unwrap()));
    // The harness may print its own text before this line, on the same line: a line to lose.
    report("begin");
    match stroke_child_script(dir, seed, u64::MAX, &mut |line| report(line)) {
        Ok(()) => report("done"),
        Err(e) => report(&format!("error {e}")),
    }
}

/// `ack` lines: command, hash, stroke.
fn acks(lines: &[String]) -> Vec<(u64, String, u64)> {
    lines
        .iter()
        .filter_map(|l| l.strip_prefix("ack "))
        .filter_map(|l| {
            let mut parts = l.split(' ');
            Some((parts.next()?.parse().ok()?, parts.next()?.to_string(), parts.next()?.parse().ok()?))
        })
        .collect()
}

/// The transactions of every line `<word> <tx>…`.
fn txs_of(lines: &[String], word: &str) -> BTreeSet<u64> {
    lines.iter().filter_map(|l| l.strip_prefix(word)?.strip_prefix(' ')).flat_map(|l| l.split(' ').filter_map(|t| t.parse().ok())).collect()
}

/// HP-11's test with strokes and a real process (§4 row 11): a child draws, seals, withdraws,
/// commits and restores strokes on a native recovery folder and is killed at a random moment; the
/// parent recovers the folder the child left and replays the same script on a copy of the folder
/// the child started from. Every command the child acknowledged is recovered, with the replay's
/// map at the recovered command; a stroke recovered as committed is not offered; every stroke the
/// child reported sealed and still unfinished, at its last complete step, is offered unless that
/// step committed it or the step in flight could end it; none it reported ended is; and every
/// offered stroke was sealed by the child or offered to it, but for the one being sealed when it
/// was killed.
#[test]
fn kill_test_real_process_with_strokes() {
    use fantasymapcraft_testkit::kill::process::{ChildRun, kill_child, no_child_starts, snapshot, temp_folder};
    let (seeds, coverage) = seeds("FMC_KILL_PROCESS_SEEDS", 2);
    let (mut editing, mut caught) = (0, 0);
    let exe = std::env::current_exe().unwrap();
    let test = format!("{}::kill_test_real_process_with_strokes_child", module_path!().split_once("::").map_or("", |(_, m)| m));
    for seed in seeds {
        let (exe, test) = (exe.clone(), test.clone());
        let report = with_deadline(limit(180), &format!("engine stroke process kill test, seed {seed}"), move || {
            let root = temp_folder("engine-stroke-kill", seed, &["recovery"]).unwrap();
            let path = root.0.join("recovery");
            let native = || OwnedDir::new(Box::new(fantasymapcraft_platform::fs::NativeDir::open(&path).unwrap()));
            let mut rng = Rng(seed);
            let (mut editing, mut caught) = (0, 0);
            for round in 0..6 {
                let child_seed = rng.next_u64();
                let fs = MemFs::new();
                snapshot(&path, &fs, "copy").unwrap();
                let env = [("FMC_ENGINE_STROKE_CHILD", path.display().to_string()), ("FMC_ENGINE_STROKE_CHILD_SEED", child_seed.to_string())];
                let ChildRun { lines, errors, ended, finished } = kill_child(&exe, &test, &env, &mut rng, Duration::from_millis(400)).unwrap();
                let case = format!("seed {seed}, round {round}");
                assert!(!lines.iter().any(|l| l.starts_with("error")), "{case}: the child failed: {lines:?}\n{errors}");
                assert!(!ended || finished, "{case}: the child ended without finishing (did --exact {test} match?)\n{errors}");
                let started = lines.iter().any(|l| l == "started");
                let acked = acks(&lines);
                editing += usize::from(!ended && started && !acked.is_empty());
                if open(&native()).unwrap_or_else(|e| panic!("{case}: reading the folder: {e}")).is_none() {
                    // Killed while starting, before its folder held a map.
                    let before = open(&owned(&fs.dir("copy"))).unwrap_or_else(|e| panic!("{case}: reading the snapshot: {e}"));
                    assert!(before.is_none() && !ended && !started && acked.is_empty(), "{case}: a child that started left no map: {lines:?}");
                    continue;
                }
                // No child of this binary (the other process kill test's) may start while this
                // process holds the folder's lock: it would keep it held past `drop(s)` until its
                // exec, and the next round's child or recovery could be refused it (issue 191).
                // The session is dropped at once, so the other test's children wait only for this.
                let no_children = no_child_starts();
                let (s, rec) = Session::recover(native(), Some(look(WORLD_LOOK)), options()).unwrap_or_else(|e| panic!("{case}: recovery: {e}"));
                let recovered = hex(hash(&s));
                drop(s);
                drop(no_children);
                let replay_dir = fs.dir("copy");
                let mut replayed = Vec::new();
                stroke_child_script(|| owned(&replay_dir), child_seed, rec.last, &mut |l| replayed.push(l.to_string())).unwrap();
                let initial = replayed.iter().find_map(|l| l.strip_prefix("initial ")).unwrap_or("none").to_string();
                let replay_acks = acks(&replayed);
                assert!(acked.len() <= replay_acks.len() && acked.iter().zip(&replay_acks).all(|(a, b)| a == b), "{case}: the replay is the child's script");
                assert!(acked.last().is_none_or(|(c, ..)| *c <= rec.last), "{case}: every acknowledged command is recovered");
                let want = replay_acks.iter().rev().find(|(c, ..)| *c <= rec.last).map_or(&initial, |(_, h, _)| h);
                assert_eq!(&recovered, want, "{case}: the recovered map is the replay's at command {}", rec.last);

                let offered: BTreeSet<u64> = rec.strokes.iter().map(|t| t.get()).collect();
                let committed: BTreeSet<u64> = replay_acks.iter().filter(|(c, _, t)| *c <= rec.last && *t != 0).map(|(.., t)| *t).collect();
                let ended_durably = txs_of(&lines, "ended");
                // The last complete step's unfinished strokes, with what the step in flight sealed.
                let last = lines.iter().rposition(|l| l.starts_with("pending"));
                let in_flight = last.map_or(&lines[..0], |i| &lines[i + 1..]);
                let mut unfinished = last.map_or_else(BTreeSet::new, |i| txs_of(&lines[i..=i], "pending"));
                unfinished.extend(txs_of(in_flight, "sealed"));
                let may_end = in_flight.iter().any(|l| l == "step ends");
                // What the child was offered when it started: the replay's first `pending` line.
                let offered_at_start =
                    replayed.iter().find(|l| l.starts_with("pending")).map_or_else(BTreeSet::new, |l| txs_of(std::slice::from_ref(l), "pending"));
                let known: BTreeSet<u64> = txs_of(&lines, "sealed").into_iter().chain(txs_of(&lines, "pending")).chain(offered_at_start).collect();
                for t in &offered {
                    assert!(!committed.contains(t), "{case}: stroke t{t} is recovered as committed and offered again");
                    assert!(!ended_durably.contains(t), "{case}: stroke t{t} ended durably and is offered again");
                }
                if !may_end {
                    for t in unfinished.iter().filter(|t| !committed.contains(*t) && !ended_durably.contains(*t)) {
                        assert!(offered.contains(t), "{case}: stroke t{t}, sealed and unfinished, is neither recovered nor offered: {lines:?}");
                    }
                }
                assert!(offered.iter().filter(|t| !known.contains(*t)).count() <= 1, "{case}: offered {offered:?}, sealed {known:?}");
                caught += usize::from(!offered.is_empty());
            }
            eprintln!("engine stroke process kill test, seed {seed}: {editing} children killed while editing, {caught} recoveries offered strokes");
            (editing, caught)
        });
        editing += report.0;
        caught += report.1;
    }
    if coverage {
        assert!(editing > 0 && caught > 0, "children were killed while editing ({editing}), and recoveries offered strokes ({caught})");
    }
}

/// `brush.stroke` parameters onto object `target` with `brush`, by mouse.
fn request_onto(target: ObjectId, brush: &str, samples: &[Sample]) -> Value {
    let samples: Vec<Value> = samples.iter().map(|s| json!({ "t_ms": s.t_ms, "x": s.x, "y": s.y })).collect();
    json!({ "target": target.raw(), "brush": { "id": brush, "version": 1 }, "mode": "add",
        "input": { "device": "mouse", "samples": samples }, "default_scale": 0.5 })
}

/// Invariant C with strokes (§4 row 11; architecture §10.1): after a crash, retrying every
/// committed `brush.stroke` request (also ones only the checkpoint remembers, their segments
/// retired by rotation) returns its original result and command and applies nothing, and
/// `invocation.status` says committed; of the requests pending at the crash, the withdrawn and the
/// failed one are never offered and the unfinished one always is; a retry of it is refused while
/// it waits; restored, it commits once, and its retries, also after another crash, apply nothing.
#[test]
fn invariant_c_exactly_once_with_strokes() {
    let r = registry();
    let fs = MemFs::new();
    let dir = fs.dir("recovery");
    let mut s = durable(&dir);
    let mut committed = Vec::new();
    for i in 0..30 {
        let id = InvocationId::new(format!("stroke-{i}")).unwrap();
        let params = request(&gesture(20, 10.0 + 8.0 * f64::from(i), 300.0, 0.0, Tool::Pen));
        let out = submit(&r, &mut s, &id, "brush.stroke", params.clone()).unwrap();
        assert_eq!(out.value["state"], "committed", "{}", out.value);
        committed.push((id, params, out.value));
        if i % 6 == 0 {
            seal(&mut s, start(new_marks(), "solid-rough", Mode::Add, None, Device::Pen), &gesture(20, 40.0, 320.0 + f64::from(i), 0.1, Tool::Pen));
            assert!(all_committed(&s.settle()));
        }
    }
    let at = |id: &str, params: &Value, s: &mut Session| crate::admit_as(&r, s, Some(&InvocationId::new(id).unwrap()), "brush.stroke", params.clone()).unwrap();
    let unfinished_params = request(&gesture(20, 50.0, 350.0, 0.0, Tool::Pen));
    let unfinished = at("unfinished", &unfinished_params, &mut s);
    let withdrawn = at("withdrawn", &request(&gesture(20, 60.0, 360.0, 0.0, Tool::Pen)), &mut s);
    s.withdraw(withdrawn.tx).unwrap();
    let fill = crate::admit(&r, &mut s, "land.fill_polygon", json!({ "rings": [[[600.0, 600.0], [700.0, 600.0], [600.0, 700.0]]] })).unwrap();
    let failed = at("failed", &request_onto(object(&fill.value), "land-rough", &gesture(30, 610.0, 610.0, 0.1, Tool::Mouse)), &mut s);
    s.withdraw(fill.tx).unwrap();
    assert_eq!(s.state(failed.tx), Some(TxState::Failed));
    assert!(s.undurable_decisions().is_empty(), "both tombstones are durable");
    crash(&fs, s);

    let (mut s, recovered) = reopen(&dir, true);
    assert_eq!(recovered.strokes, vec![unfinished.tx], "exactly the unfinished request; never the withdrawn or the failed one");
    let first_listed = open(&owned(&dir)).unwrap().unwrap().head.watermark.get();
    assert!(committed[0].2["command"].as_u64().unwrap() <= first_listed, "some requests are only in the checkpoint");
    let before = hash(&s);
    let retry_all = |s: &mut Session| {
        for (id, params, original) in &committed {
            let again = submit(&r, s, id, "brush.stroke", params.clone()).unwrap();
            assert_eq!(&again.value, original, "a retry of {id} returns its original result");
            let command = fantasymapcraft_base::CommandId::new(original["command"].as_u64().unwrap()).unwrap();
            assert_eq!(s.invocation_status(id), fantasymapcraft_engine::InvocationStatus::Committed(command));
        }
    };
    retry_all(&mut s);
    assert_eq!(hash(&s), before, "retries applied nothing");
    let id = InvocationId::new("unfinished").unwrap();
    assert!(matches!(submit(&r, &mut s, &id, "brush.stroke", unfinished_params.clone()), Err(ToolError::Failed(_))), "refused while it waits");
    assert_eq!(hash(&s), before, "and not applied");

    s.restore_stroke(unfinished.tx, &ui()).unwrap();
    let settled = s.settle();
    let [Settled::Committed(c)] = settled.as_slice() else { panic!("the restored request commits once: {settled:?}") };
    let restored = hash(&s);
    assert_ne!(restored, before);
    let again = submit(&r, &mut s, &id, "brush.stroke", unfinished_params.clone()).unwrap();
    assert_eq!((again.value["command"].as_u64(), hash(&s)), (Some(c.command.get()), restored), "a retry returns its command and applies nothing");

    crash(&fs, s);
    let (mut s, recovered) = reopen(&dir, true);
    assert!(recovered.strokes.is_empty() && hash(&s) == restored, "after another crash nothing is offered and the map is the same");
    retry_all(&mut s);
    let again = submit(&r, &mut s, &id, "brush.stroke", unfinished_params).unwrap();
    assert_eq!((again.value["command"].as_u64(), hash(&s)), (Some(c.command.get()), restored));
}

/// The close barrier's work: three edits committed, then pending behind them sealed strokes (a
/// new mark group, marks on it, land on the square), a whole request, an edit, and a stroke being
/// drawn. The session, the open stroke, and the pending transactions in admission order.
fn barrier_scene(dir: &MemDir) -> (Session, StrokeSession, Vec<TxId>) {
    let r = registry();
    let mut s = durable(dir);
    for i in 0..3 {
        crate::call(&r, &mut s, "layer.add", json!({ "core": "world.water", "name": format!("Before {i}") })).unwrap();
    }
    let pen = |target, seed| start(target, "solid-rough", Mode::Add, seed, Device::Pen);
    let (group, v) = seal(&mut s, pen(new_marks(), Some(Seed(5))), &gesture(20, 40.0, 300.0, 0.0, Tool::Pen));
    let (marks, _) = seal(&mut s, pen(StrokeTarget::Object(object(&v)), None), &gesture(20, 50.0, 320.0, 0.1, Tool::Pen));
    let land = square(&s);
    let (add, _) = seal(&mut s, start(StrokeTarget::Object(land), "land-rough", Mode::Add, None, Device::Mouse), &gesture(30, 230.0, 120.0, 0.0, Tool::Mouse));
    let req =
        crate::admit_as(&r, &mut s, Some(&InvocationId::new("barrier").unwrap()), "brush.stroke", request(&gesture(20, 60.0, 340.0, 0.0, Tool::Pen))).unwrap();
    let edit = crate::admit(&r, &mut s, "layer.add", json!({ "core": "world.water", "name": "Behind" })).unwrap();
    let mut drawing = StrokeSession::begin(&mut s, pen(new_marks(), None), &ui()).unwrap();
    drawing.push(&mut s, &gesture(20, 70.0, 360.0, 0.0, Tool::Pen)).unwrap();
    let txs = vec![group, marks, add, req.tx, edit.tx, drawing.tx()];
    (s, drawing, txs)
}

/// The committed map after each prefix of [`barrier_scene`]'s work, with the pen lifted.
fn barrier_prefixes() -> Vec<Hash> {
    let fs = MemFs::new();
    let (mut s, mut drawing, txs) = barrier_scene(&fs.dir("recovery"));
    let mut prefix = vec![hash(&s)];
    drawing.push(&mut s, &later(gesture(10, 80.0, 380.0, 0.0, Tool::Pen), 1000.0)).unwrap();
    drawing.seal(&mut s).unwrap();
    while let Some(settled) = s.commit_next() {
        let Settled::Committed(c) = settled else { panic!("{settled:?}") };
        assert_eq!(c.tx, txs[prefix.len() - 1], "in admission order");
        prefix.push(hash(&s));
    }
    assert_eq!(prefix.len(), txs.len() + 1);
    assert!(prefix.iter().collect::<BTreeSet<_>>().len() == prefix.len(), "each step changes the map");
    prefix
}

/// Which of [`barrier_scene`]'s transactions are strokes (all but the edit).
const BARRIER_STROKES: [usize; 5] = [0, 1, 2, 3, 5];

/// Closes as a host does: with the pen down the close waits (refused, nothing changed), then the
/// pen is lifted and it closes; or "Close anyway". Whether the lifted stroke's envelope was kept.
fn close_at_pen_up(s: &mut Session, mut drawing: StrokeSession, anyway: bool, fs: &MemFs) -> (Result<Closed, ToolError>, bool) {
    if anyway {
        return (s.close_anyway(Some(&target(fs)), &stamp()), false);
    }
    let before = hash(s);
    let refused = s.close(Some(&target(fs)), &stamp());
    assert!(matches!(&refused, Err(e) if e.message().english() == CLOSE_WAITS_FOR_PEN_UP), "{refused:?}");
    assert_eq!(hash(s), before, "a waiting close changes nothing");
    let fired = fs.fired().len();
    let _ = drawing.push(s, &later(gesture(10, 80.0, 380.0, 0.0, Tool::Pen), 1000.0));
    let tx = drawing.tx();
    let kept = match drawing.seal(s) {
        Ok(sealed) => sealed.value.get("warnings").is_none() && fs.fired().len() == fired && !fs.is_crashed(),
        Err(_) => {
            let _ = s.withdraw(tx);
            false
        }
    };
    (s.close(Some(&target(fs)), &stamp()), kept)
}

/// Row 8 and architecture §10.1's `close_barrier_terminates`: a close with a stroke being drawn and
/// sealed work behind it waits for pen-up (or "Close anyway"), then commits exactly the work
/// admitted before it, in admission order, saves it and clears the folder. With each fault at each
/// step of it, then a power cut, nothing is lost: the folder recovers the map after a prefix of
/// that work holding everything the close returned (each recovered commit it did not return is
/// listed unconfirmed), and offers exactly the sealed strokes after the prefix (never the stroke
/// "Close anyway" cancelled); or the folder is cleared and the file holds all of it. A close the
/// fault cancelled resumes editing: what it committed is reported once, in order, and a new
/// stroke is admitted.
#[test]
fn close_barrier_terminates_with_an_open_stroke() {
    let prefix = barrier_prefixes();
    let (mut cut_short, mut resumed) = (0, 0);
    for anyway in [false, true] {
        // The barrier: the open stroke is cancelled by "Close anyway", lifted otherwise.
        let n = if anyway { prefix.len() - 2 } else { prefix.len() - 1 };
        let steps = {
            let fs = MemFs::new();
            let dir = fs.dir("recovery");
            let (mut s, drawing, txs) = barrier_scene(&dir);
            let begin = fs.ops();
            let (closed, _) = close_at_pen_up(&mut s, drawing, anyway, &fs);
            let closed = closed.unwrap();
            let settled: Vec<TxId> = closed.settled.iter().map(|x| x.tx()).collect();
            assert!(
                closed.settled.iter().all(|x| matches!(x, Settled::Committed(_))) && settled == txs[..n],
                "exactly the work before the close, in order: {closed:?}"
            );
            assert!(closed.recovery == Recovery::Cleared && open(&owned(&dir)).unwrap().is_none(), "{closed:?}");
            let file = Session::from_bundle(&user_file(&fs).unwrap(), Some(look(WORLD_LOOK)), &BundleLimits::default()).unwrap();
            assert_eq!(hash(&file), prefix[n], "the file holds all of it");
            fs.ops() - begin
        };
        for step in 0..steps {
            for fault in super::faults() {
                let case = format!("anyway {anyway}, {fault:?} at step {step}");
                let fs = MemFs::new();
                let dir = fs.dir("recovery");
                let (mut s, drawing, txs) = barrier_scene(&dir);
                let fired = fs.fired().len();
                fs.inject(fs.ops() + step, fault.clone());
                let (closed, lifted_kept) = close_at_pen_up(&mut s, drawing, anyway, &fs);
                let mut acked = 0;
                match &closed {
                    Ok(c) if !fs.is_crashed() => {
                        assert!(c.settled.iter().all(|x| matches!(x, Settled::Committed(_))), "{case}: {c:?}");
                        acked = c.settled.len();
                    }
                    Err(_) if !fs.is_crashed() && fs.fired().len() > fired => {
                        // Cancelled: editing resumes, and what the barrier committed is reported
                        // now, once, in order.
                        assert!(s.map().is_some(), "{case}: the map stays open");
                        let settled = s.settle();
                        let committed: Vec<TxId> = settled.iter().filter_map(|x| if let Settled::Committed(c) = x { Some(c.tx) } else { None }).collect();
                        assert_eq!(committed, txs[..committed.len()], "{case}: in admission order, each once: {settled:?}");
                        assert!(s.settle().iter().all(|x| !matches!(x, Settled::Committed(_))), "{case}: reported once");
                        acked = if fs.is_crashed() { 0 } else { committed.len() };
                        if s.save_state() == SaveState::Saved {
                            let again = StrokeSession::begin(&mut s, start(new_marks(), "solid-rough", Mode::Add, None, Device::Pen), &ui());
                            again.unwrap_or_else(|e| panic!("{case}: a stroke is admitted after the close was cancelled: {e:?}")).cancel(&mut s).unwrap();
                            resumed += 1;
                        }
                    }
                    _ => {}
                }
                drop(s);
                fs.reboot_with(if step % 2 == 0 {
                    fantasymapcraft_testkit::memfs::Outcome::LoseUnsynced
                } else {
                    fantasymapcraft_testkit::memfs::Outcome::Seeded(step)
                });
                if open(&owned(&dir)).unwrap_or_else(|e| panic!("{case}: the folder opens: {e}")).is_none() {
                    assert!(closed.is_ok(), "{case}: only a close that saved clears the folder");
                    let file = Session::from_bundle(&user_file(&fs).unwrap(), Some(look(WORLD_LOOK)), &BundleLimits::default()).unwrap();
                    assert_eq!(hash(&file), prefix[n], "{case}: the file holds all of the barrier's work");
                    continue;
                }
                let (s, rec) = reopen(&dir, true);
                let k = prefix
                    .iter()
                    .position(|h| *h == hash(&s))
                    .unwrap_or_else(|| panic!("{case}: the recovered map is the map after a prefix of the barrier's work"));
                assert!(acked <= k && k <= n, "{case}: {k} recovered, {acked} returned, {n} in the barrier");
                for tx in &txs[acked..k] {
                    assert!(
                        rec.unconfirmed.iter().any(|u| u.tx == Some(*tx)),
                        "{case}: {tx:?} recovered, never returned, is listed unconfirmed: {:?}",
                        rec.unconfirmed
                    );
                }
                for i in BARRIER_STROKES {
                    let is_offered = rec.strokes.contains(&txs[i]);
                    if i < k || (anyway && i == 5) {
                        assert!(!is_offered, "{case}: stroke {i} is recovered (or was never sealed) and not offered");
                    } else if i < 5 || lifted_kept {
                        assert!(is_offered, "{case}: stroke {i}, sealed and not recovered, is offered: {:?}", rec.strokes);
                    }
                }
                cut_short += usize::from(k < n);
            }
        }
    }
    assert!(cut_short > 0 && resumed > 0, "some faults cut the barrier short ({cut_short}), and some cancelled closes resumed ({resumed})");
}

/// Row 8: a close the disk cancels (its final save fails) resumes editing and admission: what the
/// barrier committed is reported by the next settle, once and in admission order; an edit and a
/// stroke are admitted and commit; and the next close saves all of it.
#[test]
fn close_barrier_cancelled_resumes_editing_and_admission() {
    let fs = MemFs::new();
    let (mut s, mut drawing, txs) = barrier_scene(&fs.dir("recovery"));
    drawing.push(&mut s, &later(gesture(10, 80.0, 380.0, 0.0, Tool::Pen), 1000.0)).unwrap();
    drawing.seal(&mut s).unwrap();
    let all = *barrier_prefixes().last().unwrap();
    // The user's file is on a disk that refuses the save.
    let user = MemFs::new();
    let refusing = ReplaceTarget { dir: Box::new(user.dir("user")), name: Name::new(USER_FILE).unwrap() };
    user.inject(user.ops(), Fault::DiskFull);
    let cancelled = s.close(Some(&refusing), &stamp());
    assert!(matches!(cancelled, Err(ToolError::NotSaved { .. })), "{cancelled:?}");
    assert!(s.map().is_some() && s.is_durable(), "editing resumes");
    let settled = s.settle();
    let committed: Vec<TxId> = settled.iter().filter_map(|x| if let Settled::Committed(c) = x { Some(c.tx) } else { None }).collect();
    assert_eq!(committed, txs, "what the barrier committed is reported in admission order: {settled:?}");
    assert_eq!(hash(&s), all, "the map a close that was not cancelled commits");
    assert!(s.settle().is_empty(), "and only once");

    let r = registry();
    crate::call(&r, &mut s, "layer.add", json!({ "core": "world.water", "name": "After" })).unwrap();
    seal(&mut s, start(new_marks(), "solid-rough", Mode::Add, None, Device::Pen), &gesture(20, 90.0, 400.0, 0.0, Tool::Pen));
    assert!(all_committed(&s.settle()), "admission resumed");
    let last = hash(&s);
    assert_ne!(last, all);
    let closed = s.close(Some(&target(&fs)), &stamp()).unwrap();
    assert!(closed.recovery == Recovery::Cleared, "{closed:?}");
    let file = Session::from_bundle(&user_file(&fs).unwrap(), Some(look(WORLD_LOOK)), &BundleLimits::default()).unwrap();
    assert_eq!(hash(&file), last, "the next close saved all of it");
}

/// A stroke restored after commits that took new ids recovers again (#130; found by
/// `kill_test_with_strokes`): the ids reserved when it was drawn are below the ones taken since,
/// which a recovery could not give again, so it is restored with new ids, and a stroke that
/// paints on the group it makes is restored onto that group; the next recovery replays both.
#[test]
fn a_stroke_restored_after_later_commits_is_recovered_again() {
    let fs = MemFs::new();
    let dir = fs.dir("recovery");
    let mut s = durable(&dir);
    let pen = |target| start(target, "solid-rough", Mode::Add, None, Device::Pen);
    let (group, v) = seal(&mut s, pen(new_marks()), &gesture(20, 10.0, 300.0, 0.0, Tool::Pen));
    let (marks, _) = seal(&mut s, pen(StrokeTarget::Object(object(&v))), &gesture(20, 20.0, 310.0, 0.1, Tool::Pen));
    crash(&fs, s);
    let (mut s, rec) = reopen(&dir, true);
    assert_eq!(rec.strokes, vec![group, marks]);
    seal(&mut s, pen(new_marks()), &gesture(20, 40.0, 340.0, 0.0, Tool::Pen));
    assert!(all_committed(&s.settle()));
    let before = hash(&s);
    s.restore_stroke(group, &ui()).unwrap();
    s.restore_stroke(marks, &ui()).unwrap_or_else(|e| panic!("the marks are restored onto the restored group: {e:?}"));
    let settled = s.settle();
    assert!(settled.len() == 2 && all_committed(&settled), "{settled:?}");
    let h = hash(&s);
    assert_ne!(h, before);
    crash(&fs, s);
    let recovered = Session::recover(owned(&dir), Some(look(WORLD_LOOK)), options());
    let (s, rec) = recovered.unwrap_or_else(|e| panic!("the folder recovers after the restored strokes committed: {e:?}"));
    assert_eq!(hash(&s), h, "with the restored strokes");
    assert!(rec.strokes.is_empty(), "each committed once");
}

/// A stroke restored after an edit whose dependents took ids (R5 AD1a): their block lies past
/// the ids the stroke reserved when it was drawn, so it takes new ids, its own dependents a new
/// block, and the next recovery replays it all. (`tools/it::durability` has the edit that takes
/// no id of its own, whose dependents' block alone is past the stroke's ids.)
#[test]
fn a_stroke_overtaken_by_an_edit_with_dependents_is_restored_with_new_ids_and_recovered_again() {
    let r = registry();
    let fs = MemFs::new();
    let dir = fs.dir("recovery");
    let followers = std::sync::Arc::new(Followers { spawn: 2, ..Followers::default() });
    let mut s = durable_following(&dir, &followers);
    let mouse = gesture(40, 400.0, 400.0, 0.1, Tool::Mouse);
    let (stroke, _) = seal(&mut s, start(new_land(), "land-rough", Mode::Add, None, Device::Mouse), &mouse);
    crash(&fs, s);
    let (s, rec) = reopen(&dir, true);
    assert_eq!(rec.strokes, vec![stroke]);
    let mut s = s.with_dependents(followers.clone());
    crate::call(&r, &mut s, "land.fill_polygon", json!({ "rings": [[[600, 600], [620, 600], [620, 620], [600, 620]]] })).unwrap();
    let spawned = |s: &Session| s.map().unwrap().objects().iter().filter(|o| o.name() == "spawned").count();
    assert_eq!(spawned(&s), 2, "the edit's dependents took ids");
    s.restore_stroke(stroke, &ui()).unwrap();
    assert!(all_committed(&s.settle()));
    assert_eq!(spawned(&s), 4, "and so did the restored stroke's");
    let map = s.map().unwrap();
    assert!(map.objects().iter().any(|o| o.name() == followed(map)));
    let h = hash(&s);
    crash(&fs, s);
    let recovered = Session::recover(owned(&dir), Some(look(WORLD_LOOK)), options());
    let (s, rec) = recovered.unwrap_or_else(|e| panic!("the folder recovers after the restored stroke committed: {e:?}"));
    assert!(hash(&s) == h && rec.strokes.is_empty(), "with the restored stroke and its dependents, committed once");
}

/// A stroke restored after a rotation recovers again (#130, review of #132): the rotation's
/// checkpoint records an id floor past the ids reserved for the strokes a recovery offers, even
/// when the edits before it took no ids, so a stroke restored after it takes new ids, and the next
/// recovery replays it.
#[test]
fn a_stroke_restored_after_a_rotation_through_edits_that_take_no_ids_is_recovered_again() {
    let r = registry();
    let fs = MemFs::new();
    let dir = fs.dir("recovery");
    let mut s = durable(&dir);
    let (stroke, _) = seal(&mut s, start(new_marks(), "solid-rough", Mode::Add, None, Device::Pen), &gesture(20, 10.0, 300.0, 0.0, Tool::Pen));
    crash(&fs, s);
    let (mut s, rec) = reopen(&dir, true);
    assert_eq!(rec.strokes, vec![stroke]);
    let watermark = open(&owned(&dir)).unwrap().unwrap().head.watermark;
    for i in 0..30 {
        crate::call(&r, &mut s, "layer.set_visible", json!({ "core": "world.water", "on": i % 2 == 0 })).unwrap();
    }
    assert!(open(&owned(&dir)).unwrap().unwrap().head.watermark > watermark, "the journal rotated");
    s.restore_stroke(stroke, &ui()).unwrap();
    assert!(all_committed(&s.settle()));
    let h = hash(&s);
    crash(&fs, s);
    let recovered = Session::recover(owned(&dir), Some(look(WORLD_LOOK)), options());
    let (s, rec) = recovered.unwrap_or_else(|e| panic!("the folder recovers after the restored stroke committed: {e:?}"));
    assert!(hash(&s) == h && rec.strokes.is_empty(), "with the restored stroke, committed once");
}

/// A stroke restored with new ids keeps the strokes that paint on what it made restorable across
/// another crash (#130, review of #132): the redirect from the ids it was drawn with to the new
/// ones is journalled and synced at its restore (before it commits), and kept through rotations
/// while a stroke that paints on it waits.
#[test]
fn a_stroke_painting_on_a_restored_stroke_given_new_ids_is_restored_after_another_crash() {
    let r = registry();
    let fs = MemFs::new();
    let dir = fs.dir("recovery");
    let mut s = durable(&dir);
    let pen = |target| start(target, "solid-rough", Mode::Add, None, Device::Pen);
    let (group, v) = seal(&mut s, pen(new_marks()), &gesture(20, 10.0, 300.0, 0.0, Tool::Pen));
    let (marks, _) = seal(&mut s, pen(StrokeTarget::Object(object(&v))), &gesture(20, 20.0, 310.0, 0.1, Tool::Pen));
    crash(&fs, s);
    let (mut s, _) = reopen(&dir, true);
    seal(&mut s, pen(new_marks()), &gesture(20, 40.0, 340.0, 0.0, Tool::Pen));
    assert!(all_committed(&s.settle()));
    s.restore_stroke(group, &ui()).unwrap();
    assert!(all_committed(&s.settle()));
    crash(&fs, s);

    let (mut s, rec) = reopen(&dir, true);
    assert_eq!(rec.strokes, vec![marks]);
    // Rotations while it waits keep the redirect.
    let watermark = open(&owned(&dir)).unwrap().unwrap().head.watermark;
    for i in 0..30 {
        crate::call(&r, &mut s, "layer.set_visible", json!({ "core": "world.water", "on": i % 2 == 0 })).unwrap();
    }
    assert!(open(&owned(&dir)).unwrap().unwrap().head.watermark > watermark, "the journal rotated");
    crash(&fs, s);
    let (mut s, _) = reopen(&dir, true);
    s.restore_stroke(marks, &ui()).unwrap_or_else(|e| panic!("the marks are restored onto the group restored before the crash: {e:?}"));
    assert!(all_committed(&s.settle()));
    let h = hash(&s);
    crash(&fs, s);
    let (s, rec) = reopen(&dir, true);
    assert!(hash(&s) == h && rec.strokes.is_empty());
}

/// A stroke sealed onto what a restored stroke is making, before that one commits, stays
/// restorable after a crash (#130, verification of #132): the restored stroke's new ids, and the
/// redirect to them, are journalled at its restore, before any stroke can be sealed onto it, and a
/// recovery restores it with the same ids again.
#[test]
fn a_stroke_sealed_onto_a_pending_restored_stroke_given_new_ids_is_restored_after_a_crash() {
    let r = registry();
    let fs = MemFs::new();
    let dir = fs.dir("recovery");
    let mut s = durable(&dir);
    let pen = |target| start(target, "solid-rough", Mode::Add, None, Device::Pen);
    let (group, _) = seal(&mut s, pen(new_marks()), &gesture(20, 10.0, 300.0, 0.0, Tool::Pen));
    crash(&fs, s);
    let (mut s, _) = reopen(&dir, true);
    crate::call(&r, &mut s, "layer.add", json!({ "core": "world.water", "name": "Takes ids" })).unwrap();
    let restored = s.restore_stroke(group, &ui()).unwrap();
    let made = object(&restored.value);
    let (marks, _) = seal(&mut s, pen(StrokeTarget::Object(made)), &gesture(20, 20.0, 310.0, 0.1, Tool::Pen));
    crash(&fs, s);

    let (mut s, rec) = reopen(&dir, true);
    assert_eq!(rec.strokes, vec![group, marks]);
    let again = s.restore_stroke(group, &ui()).unwrap();
    assert_eq!(object(&again.value), made, "restored with the ids it was restored with before the crash");
    s.restore_stroke(marks, &ui()).unwrap_or_else(|e| panic!("the marks are restored onto the restored group: {e:?}"));
    assert!(all_committed(&s.settle()));
    let h = hash(&s);
    crash(&fs, s);
    let (s, rec) = reopen(&dir, true);
    assert!(hash(&s) == h && rec.strokes.is_empty());
}

/// A restore whose new ids meet a fault at any step of their journalling (#133): the write fails
/// (a full disk, a short write), the sync fails, or the power is cut (in the write, torn, or at the
/// sync; rebooted losing what was not synced, or keeping some of it by a seed). A refused restore
/// left nothing pending and changed nothing, and the stroke is still offered; once the writer is
/// resolved, a retry restores it, alone pending. A
/// restore that returned had its new ids and alias synced: after a crash, it and a stroke sealed
/// onto what it makes restore together, it with the same ids; so do they after rotations and
/// another crash, and once committed a recovery offers neither.
#[test]
fn a_restore_whose_new_ids_meet_a_fault_is_refused_whole_and_restorable_after() {
    let r = registry();
    let pen = |target| start(target, "solid-rough", Mode::Add, None, Device::Pen);
    // A recovered stroke whose restore takes new ids (an edit took ids past its reservation),
    // with the disk at the restore.
    let ready = || {
        let fs = MemFs::new();
        let dir = fs.dir("recovery");
        let mut s = durable(&dir);
        let (group, _) = seal(&mut s, pen(new_marks()), &gesture(20, 10.0, 300.0, 0.0, Tool::Pen));
        crash(&fs, s);
        let (mut s, _) = reopen(&dir, true);
        crate::call(&r, &mut s, "layer.add", json!({ "core": "world.water", "name": "Takes ids" })).unwrap();
        (fs, dir, s, group)
    };
    // The operations an unfaulted restore does: the sweep faults each.
    let span = {
        let (fs, _dir, mut s, group) = ready();
        let before = fs.ops();
        s.restore_stroke(group, &ui()).unwrap();
        fs.ops() - before
    };
    assert!(span > 0, "the restore writes its new ids");
    let (mut refused, mut crashed) = (0, 0);
    // A power cut reboots losing what was not synced, or keeping each pending change or not by a
    // seed: a `REKEYED` group written but not synced may then survive whole or torn.
    let reboots = [Outcome::LoseUnsynced, Outcome::Seeded(1), Outcome::Seeded(2), Outcome::Seeded(3), Outcome::Seeded(4)];
    let faults = [Fault::DiskFull, Fault::PartialWrite { keep: 1 }, Fault::SyncFails, Fault::Crash, Fault::TornWrite { keep: 1 }];
    for fault in faults {
        let mut hit = 0;
        for (at, reboot) in (0..span).flat_map(|at| reboots.map(|o| (at, o))) {
            let case = format!("{fault:?} at operation {at} of the restore, rebooted {reboot:?}");
            let (fs, dir, mut s, group) = ready();
            let (pending, before) = (s.pending().count(), hash(&s));
            fs.inject(fs.ops() + at, fault.clone());
            let restored = s.restore_stroke(group, &ui());
            if fs.fired().is_empty() {
                // No operation of the restore from `at` on is one the fault applies to.
                continue;
            }
            if !fs.is_crashed() && reboot != Outcome::LoseUnsynced {
                // The reboot outcomes vary only a power cut.
                continue;
            }
            hit += 1;
            let restored = if fs.is_crashed() {
                // The power was cut during the restore: refused, and the stroke is offered again.
                assert!(restored.is_err(), "{case}: a restore whose new ids were not synced is refused");
                crashed += 1;
                drop(s);
                fs.reboot_with(reboot);
                let (again, rec) = reopen(&dir, true);
                s = again;
                assert_eq!(rec.strokes, vec![group], "{case}: offered again after the crash");
                s.restore_stroke(group, &ui()).unwrap_or_else(|e| panic!("{case}: restorable after the crash: {e:?}"))
            } else {
                match restored {
                    Ok(a) => a,
                    Err(e) => {
                        refused += 1;
                        assert!(matches!(e, ToolError::NotSaved { .. }), "{case}: refused as not saved: {e:?}");
                        assert!(s.recovered_strokes().iter().any(|o| o.tx == group), "{case}: still offered");
                        assert_eq!((s.pending().count(), hash(&s)), (pending, before), "{case}: nothing left pending or changed");
                        s.resolve().unwrap_or_else(|e| panic!("{case}: the writer resolves: {e:?}"));
                        let a = s.restore_stroke(group, &ui()).unwrap_or_else(|e| panic!("{case}: a retry restores it: {e:?}"));
                        assert_eq!(s.pending().count(), pending + 1, "{case}: the retry alone is pending");
                        a
                    }
                }
            };
            if s.save_state() != SaveState::Saved {
                s.resolve().unwrap_or_else(|e| panic!("{case}: the writer resolves after the restore: {e:?}"));
            }
            let made = object(&restored.value);
            let (marks, _) = seal(&mut s, pen(StrokeTarget::Object(made)), &gesture(20, 20.0, 310.0, 0.1, Tool::Pen));
            crash(&fs, s);

            // A recovery restores the group with the ids its restore journalled, and the marks onto it.
            let copy = copy_folder(&dir);
            let (mut c, rec) = reopen(&copy.dir("recovery"), true);
            assert_eq!(rec.strokes, vec![group, marks], "{case}: both offered");
            let again = c.restore_stroke(group, &ui()).unwrap_or_else(|e| panic!("{case}: the group is restored again: {e:?}"));
            assert_eq!(object(&again.value), made, "{case}: with the ids its restore journalled");
            c.restore_stroke(marks, &ui()).unwrap_or_else(|e| panic!("{case}: the marks are restored onto it: {e:?}"));
            assert!(all_committed(&c.settle()), "{case}: both commit");
            drop(c);
            // So does one after rotations while both wait (which may pass those ids: the group then
            // takes newer ones, and the marks follow the alias).
            let (mut s, _) = reopen(&dir, true);
            let watermark = open(&owned(&dir)).unwrap().unwrap().head.watermark;
            for i in 0..30 {
                crate::call(&r, &mut s, "layer.set_visible", json!({ "core": "world.water", "on": i % 2 == 0 })).unwrap();
            }
            assert!(open(&owned(&dir)).unwrap().unwrap().head.watermark > watermark, "{case}: the journal rotated");
            crash(&fs, s);
            let (mut s, rec) = reopen(&dir, true);
            assert_eq!(rec.strokes, vec![group, marks], "{case}: both offered after the rotations");
            s.restore_stroke(group, &ui()).unwrap_or_else(|e| panic!("{case}: the group is restored after the rotations: {e:?}"));
            s.restore_stroke(marks, &ui()).unwrap_or_else(|e| panic!("{case}: the marks are restored after the rotations: {e:?}"));
            assert!(all_committed(&s.settle()), "{case}: both commit after the rotations");
            let h = hash(&s);
            crash(&fs, s);
            let (s, rec) = reopen(&dir, true);
            assert!(hash(&s) == h && rec.strokes.is_empty(), "{case}: recovered as committed, none offered");
        }
        assert!(hit > 0, "{fault:?} met no operation of the restore");
    }
    assert!(refused > 0 && crashed > 0, "the sweep refused ({refused}) and crashed ({crashed}) restores");
}

/// A copy of recovery folder `dir`, in a file system of its own.
fn copy_folder(dir: &MemDir) -> MemFs {
    use fantasymapcraft_base::io::DirCap;
    let copy = MemFs::new();
    for entry in dir.list().unwrap() {
        if let Some(bytes) = read_file(dir, entry.name.as_str()).unwrap() {
            copy.plant("recovery", &entry.name, &bytes);
        }
    }
    copy
}

/// Every stroke a recovery offers can be restored (#130): per seed, a random sequence of strokes
/// sealed (new mark groups, and marks onto groups that strokes being drawn, sealed or restored
/// make), restores in any order (refused ones included), commits, edits that take ids, and
/// crashes. After every crash, a copy of the folder restores every offered stroke, in the order
/// offered, and commits them all.
#[test]
fn every_offered_stroke_is_restorable_after_random_restores_seals_commits_and_crashes() {
    let r = registry();
    let (seeds, _) = seeds("FMC_KILL_SEEDS", 16);
    let pen = |target| start(target, "solid-rough", Mode::Add, None, Device::Pen);
    let (mut checked, mut restored) = (0, 0);
    for seed in seeds {
        let mut rng = Rng(seed);
        let fs = MemFs::new();
        let dir = fs.dir("recovery");
        let mut s = durable(&dir);
        let mut groups: Vec<ObjectId> = Vec::new();
        for step in 0..40 {
            let case = format!("seed {seed}, step {step} (reproduce with FMC_KILL_SEED={seed})");
            let at = (rng.below(500) as f64, rng.below(500) as f64);
            match rng.below(8) {
                0 | 1 => {
                    let (_, v) = seal(&mut s, pen(new_marks()), &gesture(20, at.0, at.1, 0.0, Tool::Pen));
                    groups.push(object(&v));
                }
                2 | 3 if !groups.is_empty() => {
                    let group = groups[rng.below(groups.len() as u64) as usize];
                    seal(&mut s, pen(StrokeTarget::Object(group)), &gesture(20, at.0, at.1, 0.1, Tool::Pen));
                }
                4 => {
                    let offered = s.recovered_strokes();
                    if !offered.is_empty() {
                        let tx = offered[rng.below(offered.len() as u64) as usize].tx;
                        if let Ok(a) = s.restore_stroke(tx, &ui()) {
                            restored += 1;
                            if let Some(made) = a.value["ids"]["object"].as_u64().and_then(ObjectId::from_raw) {
                                groups.push(made);
                            }
                        }
                    }
                }
                5 => assert!(s.settle().iter().all(|x| matches!(x, Settled::Committed(_))), "{case}: nothing fails"),
                6 => {
                    crate::call(&r, &mut s, "layer.add", json!({ "core": "world.water", "name": format!("Takes ids {step}") })).unwrap();
                }
                _ => {
                    crash(&fs, s);
                    groups.clear();
                    let copy = copy_folder(&dir);
                    let (mut c, rec) = reopen(&copy.dir("recovery"), true);
                    for tx in &rec.strokes {
                        c.restore_stroke(*tx, &ui()).unwrap_or_else(|e| panic!("{case}: offered stroke t{} is not restorable: {e:?}", tx.get()));
                    }
                    assert!(c.settle().iter().all(|x| matches!(x, Settled::Committed(_))), "{case}: the restored strokes commit");
                    checked += rec.strokes.len();
                    s = reopen(&dir, true).0;
                }
            }
        }
    }
    assert!(checked > 0 && restored > 0, "offered strokes were checked ({checked}) and restored ({restored})");
}

/// R2: `close_discard` refuses without deleting the recovery folder while recovered strokes still
/// wait for Restore or Discard, even after the committed map was saved.
#[test]
fn close_discard_refuses_while_recovered_strokes_wait() {
    let fs = MemFs::new();
    let dir = fs.dir("recovery");
    let mut s = durable(&dir);
    let (stroke, _) = seal(&mut s, start(new_marks(), "solid-rough", Mode::Add, None, Device::Pen), &gesture(20, 10.0, 300.0, 0.0, Tool::Pen));
    crash(&fs, s);

    let (mut s, recovered) = reopen(&dir, true);
    assert_eq!(recovered.strokes, vec![stroke]);
    s.save_to(&target(&fs), &stamp()).unwrap();
    assert!(s.close_discard().is_err(), "clean close_discard refuses while recovered strokes wait");
    assert!(s.map().is_some(), "map stays open");
    assert_eq!(s.recovered_strokes().len(), 1, "recovered stroke still offered");
    drop(s);
    fs.reboot();
    let (mut s, again) = reopen(&dir, true);
    assert_eq!(again.strokes, vec![stroke], "recovery folder still holds the waiting stroke");
    // Explicit `close_discard_anyway` ("Don't save") drops waiting strokes and clears recovery.
    let closed = s.close_discard_anyway().unwrap();
    assert!(closed.recovery == Recovery::Cleared && closed.discarded, "{closed:?}");
    assert!(s.map().is_none() && open(&owned(&dir)).unwrap().is_none(), "recovery folder cleared");
}

pub(super) fn encoding_strokes(s: &mut Session) {
    for i in 0..40 {
        let mode = if i % 2 == 0 { Mode::Add } else { Mode::Remove };
        seal(s, start(StrokeTarget::Object(square(s)), "land-rough", mode, None, Device::Mouse), &gesture(40, 230.0, 120.0, i as f64 / 80.0, Tool::Mouse));
        assert!(s.settle().iter().all(|x| matches!(x, Settled::Committed(_))));
    }
}

#[test]
fn a_bundle_admission_frees_history_beside_mandatory_stroke_memory() {
    let (mut s, _) = world_session();
    s = s.with_packs([test_pack(), development_pack().unwrap()]);
    let r = registry();
    for i in 0..80 {
        crate::call(&r, &mut s, "map.set_title", json!({"title": format!("Title {i}")})).unwrap();
    }
    let land = square(&s);
    let mut stroke = StrokeSession::begin(&mut s, start(StrokeTarget::Object(land), "land-rough", Mode::Add, None, Device::Mouse), &ui()).unwrap();
    stroke.push(&mut s, &gesture(40, 230.0, 120.0, 0.1, Tool::Mouse)).unwrap();
    let before = s.measure_memory().accounts;
    assert!(before.derived > 0);
    assert!(before.history > 0);
    let snapshot = s.save_snapshot().unwrap();
    let need = s.measure_memory().accounts.reserved;
    drop(snapshot);
    let budget = before.held() - before.history + need;
    s.set_memory_limits(fantasymapcraft_engine::MemoryLimits { budget, history_cap: budget, ..s.memory_limits() }).unwrap();
    let steps = s.history().len();
    let fs = MemFs::new();
    let saved = s.save_to(&target(&fs), &stamp()).unwrap();
    let dropped = steps - s.history().len();
    assert!(dropped > 0);
    assert_eq!(saved.notices.iter().filter(|n| n.key().contains("History")).count(), dropped);
    stroke.cancel(&mut s).unwrap();
}

/// A stroke sealed with its brush `land-own` from pack `own` ([`own_pack`]), then the power cut:
/// the file system, the recovery folder and the stroke's transaction.
fn sealed_with_own() -> (MemFs, MemDir, TxId) {
    let fs = MemFs::new();
    let dir = fs.dir("recovery");
    let mut s = world_session().0.with_packs([test_pack(), development_pack().unwrap(), own_pack()]);
    s.attach(owned(&dir), options()).unwrap();
    let (tx, _) = seal(&mut s, start(new_land(), "land-own", Mode::Add, None, Device::Mouse), &gesture(40, 400.0, 400.0, 0.1, Tool::Mouse));
    crash(&fs, s);
    (fs, dir, tx)
}

/// A pack of our own, `own`, holding the land brush `land-own`.
fn own_pack() -> fantasymapcraft_pack::Pack {
    crate::looks::brush_pack("own", &[("land-own", crate::looks::land_brush("land-own", 1, 6.0))])
}

/// The folder recovered with `packs` loaded.
fn reopen_with(dir: &MemDir, packs: Vec<fantasymapcraft_pack::Pack>) -> (Session, Recovered) {
    let (s, recovered) = Session::recover(owned(dir), Some(look(WORLD_LOOK)), options()).unwrap();
    (s.with_packs(packs), recovered)
}

/// Codex review of CO2a a1, finding 1: a stroke sealed with its brush from one pack, recovered
/// with that pack still loaded and another holding the same brush file byte for byte (whose key
/// is less, so it is the one a new stroke's envelope would name): the brush has not changed, and
/// the stroke restores.
#[test]
fn a_stroke_restores_beside_an_equal_copy_of_its_brush_in_another_pack() {
    let (_fs, dir, tx) = sealed_with_own();
    let copy = crate::looks::brush_pack("a-copy", &[("land-own", crate::looks::land_brush("land-own", 1, 6.0))]);
    let (mut s, recovered) = reopen_with(&dir, vec![test_pack(), development_pack().unwrap(), own_pack(), copy]);
    assert_eq!(recovered.strokes, vec![tx]);
    let offered = s.recovered_strokes();
    assert!(offered[0].mismatch.is_none(), "an equal copy changes nothing: {:?}", offered[0].mismatch.as_ref().map(Explain::message));
    let before = hash(&s);
    s.restore_stroke(tx, &ui()).unwrap();
    assert!(all_committed(&s.settle()));
    assert_ne!(hash(&s), before, "restored");
}

/// Sonnet review of CO2a a1, finding 3: recovered beside a pack that defines its brush
/// differently, a stroke is offered with the reason, its Restore refused and nothing changed or
/// discarded; recovered again with that pack removed, it restores.
#[test]
fn a_stroke_recovered_beside_a_rival_pack_waits_until_that_pack_is_removed() {
    let (fs, dir, tx) = sealed_with_own();
    let rival = crate::looks::brush_pack("rival", &[("land-own", crate::looks::land_brush("land-own", 1, 9.0))]);
    let (mut s, recovered) = reopen_with(&dir, vec![test_pack(), development_pack().unwrap(), own_pack(), rival]);
    assert_eq!(recovered.strokes, vec![tx]);
    let why = s.recovered_strokes()[0].mismatch.clone().expect("offered with a reason");
    let why = why.english();
    assert!(why.contains("differently") && why.contains("own 1") && why.contains("rival 1"), "{why}");
    let before = hash(&s);
    assert!(matches!(s.restore_stroke(tx, &ui()), Err(ToolError::Failed(_))), "refused, not applied");
    assert!(s.settle().is_empty());
    assert_eq!(hash(&s), before, "nothing changed");
    assert_eq!(s.recovered_strokes().len(), 1, "still offered");
    crash(&fs, s);

    let (mut s, recovered) = reopen_with(&dir, vec![test_pack(), development_pack().unwrap(), own_pack()]);
    assert_eq!(recovered.strokes, vec![tx], "nothing was discarded");
    assert!(s.recovered_strokes()[0].mismatch.is_none());
    s.restore_stroke(tx, &ui()).unwrap();
    assert!(all_committed(&s.settle()));
    assert_ne!(hash(&s), before, "restored");
}
