//! Writes apart ([`super::apart`]) where a test needs the engine's insides: the backlog's cap made
//! small, a request the writer refuses, an edit refused as it is submitted. The rest is in
//! `tests/it/durability/writing.rs`.

use fantasymapcraft_base::io::OwnedDir;
use fantasymapcraft_base::{Message, ObjectId, Sample, Tool, TxId};
use fantasymapcraft_brush_model::{BrushId, BrushRef, Device, Mode};
use fantasymapcraft_derive::{CancelToken, InOrder, NoProgress};
use fantasymapcraft_doc::{CoreKind, Map, MapKind, PaintedKind};
use fantasymapcraft_format::Patch;
use fantasymapcraft_testkit::memfs::{Fault, MemFs};
use serde_json::json;

use super::apart::{Apart, Owed, TakeWrite};
use super::{DurableOptions, STROKE_RESERVE, SaveState};
use crate::dependents::{Candidate, Dependents, IdBlock, PlanAt, Planned, Reason, Work};
use crate::{Authority, Caller, Registry, Session, Settled, StrokeEvent, StrokeSession, StrokeStart, StrokeTarget, ToolError, WorkBudget};

struct Still;

impl fantasymapcraft_base::WallClock for Still {
    fn unix_ms(&self) -> i64 {
        1_800_000_000_000
    }
}

fn options() -> DurableOptions {
    DurableOptions::new(fantasymapcraft_format::Stamp::new("fantasymapcraft-test", 0, 0).unwrap(), std::sync::Arc::new(Still))
}

fn folder(fs: &MemFs) -> OwnedDir {
    OwnedDir::new(Box::new(fs.dir("recovery")))
}

fn ui() -> Authority {
    Authority::without_files(Caller::Ui)
}

fn invoke(s: &mut Session, name: &str, params: serde_json::Value) {
    Registry::with_all_tools().unwrap().invoke(s, name, params, &ui(), &CancelToken::new(), &NoProgress).unwrap();
}

/// A world map with the development brushes, in a recovery folder of `fs`.
fn durable(fs: &MemFs) -> Session {
    let mut s = Session::new().with_look(crate::looks::development(MapKind::World).unwrap()).with_packs([crate::looks::development_pack().unwrap()]);
    invoke(&mut s, "map.new", json!({ "kind": "world" }));
    s.attach(folder(fs), options()).unwrap();
    s
}

fn reopen(fs: &MemFs) -> (Session, Vec<TxId>) {
    let (s, rec) = Session::recover(folder(fs), Some(crate::looks::development(MapKind::World).unwrap()), options()).unwrap();
    (s.with_packs([crate::looks::development_pack().unwrap()]), rec.strokes)
}

fn begin(s: &mut Session, onto: Option<ObjectId>) -> Result<StrokeSession, ToolError> {
    let target = onto.map_or(StrokeTarget::New { kind: PaintedKind::MarkGroup, core: CoreKind::WorldLand, layer: None }, StrokeTarget::Object);
    let brush = BrushRef { id: BrushId::new("solid-rough").unwrap(), version: 1 };
    StrokeSession::begin(s, StrokeStart { target, brush, mode: Mode::Add, device: Device::Synthetic, seed: None, roughness: None }, &ui())
}

/// `n` samples from (`x`, 5), `repeats` reported at each time.
fn samples(n: u32, x: f64, repeats: u32) -> Vec<Sample> {
    (0..n)
        .map(|i| {
            let t = f64::from(i / repeats);
            let x = x + t * if repeats == 1 { 1.5 } else { 1.0 / 65536.0 };
            Sample { t_ms: 8.0 * t, x, y: 5.0, scale: 0.5, pressure: Some(0.7), tilt: None, twist: None, tool: Tool::Pen }
        })
        .collect()
}

/// Draws a short stroke and lifts the pen; its transaction and the mark group it paints.
fn draw(s: &mut Session, onto: Option<ObjectId>, x: f64) -> (TxId, ObjectId) {
    let mut pen = begin(s, onto).unwrap();
    pen.push(s, &samples(20, x, 1)).unwrap();
    let tx = pen.tx();
    let sealed = pen.seal(s).unwrap();
    assert!(sealed.value.get("warnings").is_none(), "{}", sealed.value);
    (tx, onto.or_else(|| ObjectId::from_raw(sealed.value["ids"]["object"].as_u64()?)).unwrap())
}

fn results(s: &mut Session) {
    while s.work(&InOrder, WorkBudget { max_jobs: 256, backlog: 4096 }).unwrap().ran != [0; 3] {}
}

fn drain(s: &mut Session) -> Vec<Settled> {
    let mut settled = Vec::new();
    loop {
        results(s);
        let Some(write) = s.take_write(TakeWrite::Ready).write else { return settled };
        settled.extend(s.finish_write(write.run()).unwrap());
    }
}

fn apart(s: &mut Session) -> &mut Apart {
    &mut s.journal.0.as_mut().unwrap().apart
}

/// Dependents that refuse every edit as its commit is prepared.
#[derive(Debug)]
struct Refusing;

impl Dependents for Refusing {
    fn discover(&self, _: &Map, _: &Map, _: &[std::sync::Arc<fantasymapcraft_pack::Pack>], _: &mut Work) -> Result<Vec<Candidate>, ToolError> {
        Err(ToolError::internal("refused at preparation"))
    }
    fn plan(&self, _: &PlanAt<'_>, _: &Candidate, _: IdBlock, _: &mut Work) -> Planned {
        Planned::NotAdapted { reason: Reason::Budget, detail: None }
    }
    fn leave(&self, _: &Map, _: ObjectId, _: Reason) -> Result<Vec<Patch>, ToolError> {
        Ok(Vec::new())
    }
    fn not_adapted(&self, _: &Map, _: ObjectId, _: Reason, _: Option<&Message>) -> (serde_json::Value, Message) {
        (json!({}), Message::new("Refused."))
    }
    fn binding(&self, _: &Map, _: &[std::sync::Arc<fantasymapcraft_pack::Pack>]) -> [u8; 32] {
        [0; 32]
    }
}

/// An edit refused as its commit is prepared, or by the journal as it is submitted, beside its own
/// seal in the same write: its tombstone is not forgotten, though the books do not have the seal yet.
#[test]
fn a_stroke_whose_commit_is_refused_beside_its_waiting_seal_is_not_offered() {
    for prepared in [false, true] {
        let fs = MemFs::new();
        let mut s = durable(&fs);
        if !prepared {
            s = s.with_dependents(std::sync::Arc::new(Refusing));
        }
        s.set_writes_apart(true).unwrap();
        let (tx, _) = draw(&mut s, None, 10.0);
        results(&mut s);
        if prepared {
            s.edit_limit = 1;
        }
        let write = s.take_write(TakeWrite::Ready).write.expect("its seal goes out");
        let settled = s.settle();
        assert!(matches!(&settled[..], [Settled::Failed { tx: t, .. }] if *t == tx), "prepared {prepared}: {settled:?}");
        assert_eq!(s.save_state(), SaveState::Saving, "its tombstone waits");
        assert!(s.finish_write(write.run()).unwrap().is_empty());
        assert!(drain(&mut s).is_empty());
        assert_eq!(s.save_state(), SaveState::Saved);
        drop(s);
        fs.reboot();
        assert!(reopen(&fs).1.is_empty(), "prepared {prepared}");
    }
}

/// Should the writer ever refuse a restored stroke's new ids (no input makes it), nothing passes
/// them: what came before goes out, all behind waits with its edits, a crash offers the stroke
/// under its old ids, and a resolve writes everything in order. A refused seal holds up nothing.
#[test]
fn a_refused_rekeyed_holds_back_everything_behind_it() {
    for retry in [true, false] {
        let fs = MemFs::new();
        let mut s = durable(&fs);
        let (group, _) = draw(&mut s, None, 10.0);
        drop(s);
        fs.reboot();
        let (mut s, offered) = reopen(&fs);
        assert_eq!(offered, vec![group]);
        invoke(&mut s, "layer.add", json!({ "core": "world.water", "name": "Takes ids" }));
        s.set_writes_apart(true).unwrap();
        let (before, _) = draw(&mut s, None, 100.0);
        let restored = s.restore_stroke(group, &ui()).unwrap();
        let made = ObjectId::from_raw(restored.value["ids"]["object"].as_u64().unwrap()).unwrap();
        let (behind, _) = draw(&mut s, Some(made), 20.0);
        results(&mut s);
        apart(&mut s).refuses = Some(|r| matches!(r, Owed::Rekeyed(..)));
        let taken = s.take_write(TakeWrite::Ready);
        assert_eq!(taken.notices.len(), 1, "{:?}", taken.notices);
        assert!(s.finish_write(taken.write.expect("what came before").run()).unwrap().is_empty(), "no commit passes either");
        assert!(matches!(s.save_state(), SaveState::NotSaved(_)) && s.take_write(TakeWrite::Ready).write.is_none());
        assert!(begin(&mut s, None).is_err(), "edits are refused");
        assert_eq!(s.pending().count(), 3, "and none failed");
        if retry {
            apart(&mut s).refuses = None;
            s.resolve().unwrap();
            let settled = drain(&mut s);
            assert!(settled.len() == 3 && settled.iter().all(|x| matches!(x, Settled::Committed(_))), "{settled:?}");
        }
        let hash = s.map().unwrap().semantic_hash();
        drop(s);
        fs.reboot();
        let (mut s, offered) = reopen(&fs);
        if retry {
            assert!(offered.is_empty() && s.map().unwrap().semantic_hash() == hash);
        } else {
            assert_eq!(offered, vec![group, before], "nothing behind it reached the file ({behind:?} did not)");
            for tx in offered {
                s.restore_stroke(tx, &ui()).unwrap();
            }
        }
    }

    let fs = MemFs::new();
    let mut s = durable(&fs);
    s.set_writes_apart(true).unwrap();
    draw(&mut s, None, 10.0);
    apart(&mut s).refuses = Some(|r| matches!(r, Owed::Seal { .. }));
    results(&mut s);
    let taken = s.take_write(TakeWrite::Ready);
    assert_eq!(taken.notices.len(), 1, "it is not kept for recovery: {:?}", taken.notices);
    let settled = s.finish_write(taken.write.expect("its commit goes on").run()).unwrap();
    assert!(matches!(&settled[..], [Settled::Committed(_)]), "{settled:?}");
}

/// The cap holds through one long stroke, sent whole or in small batches while a write is held: it
/// goes on as new strokes while there is room for a whole one, and ends at the last sample that
/// fits. Nothing drawn is lost: each part is stored and kept for recovery.
#[test]
fn the_bound_holds_through_continuations() {
    let long = samples(600_000, 5.0, 16);
    let mut ended = Vec::new();
    for batch in [7001, long.len()] {
        let fs = MemFs::new();
        let mut s = durable(&fs);
        s.set_writes_apart(true).unwrap();
        let cap = 2 * STROKE_RESERVE + 100_000;
        apart(&mut s).cap = Some(cap);
        let (first, _) = draw(&mut s, None, 400.0);
        let held = s.take_write(TakeWrite::Requests).write.unwrap();
        let mut pen = begin(&mut s, None).unwrap();
        let (mut parts, mut over) = (vec![first], None);
        for chunk in long.chunks(batch) {
            let tail = pen.push(&mut s, chunk).unwrap();
            for event in &tail.events {
                match event {
                    StrokeEvent::Grew(_) => {}
                    StrokeEvent::Continued { sealed, .. } => parts.push(*sealed),
                    StrokeEvent::Ended { sealed, notices, .. } => {
                        assert_eq!(notices.len(), 1, "its input is kept: {notices:?}");
                        parts.push(*sealed);
                        over = Some(*sealed);
                    }
                }
            }
            assert!(apart(&mut s).held() <= cap, "the bound holds");
            if over.is_some() {
                break;
            }
        }
        assert_eq!(over, parts.last().copied(), "batches of {batch}: the stroke ended for want of room");
        assert!(parts.len() > 2, "batches of {batch}: after going on as a new one: {parts:?}");
        assert_eq!(s.pending().map(|(tx, _)| tx).collect::<Vec<_>>(), parts, "no stroke stays open");
        assert!(matches!(begin(&mut s, None), Err(ToolError::DiskBehind)), "no pen goes down");
        s.finish_write(held.run()).unwrap();
        let write = s.take_write(TakeWrite::Requests).write.unwrap();
        s.finish_write(write.run()).unwrap();
        assert_eq!((s.seal_room(), s.backlog_bytes()), (cap, 0), "decided seals leave the count");
        begin(&mut s, None).unwrap();
        drop(s);
        fs.reboot();
        assert_eq!(reopen(&fs).1, parts, "batches of {batch}: every part was kept");
        ended.push(parts.len());
    }
    assert!(ended[0] >= ended[1], "known sizes fit no fewer parts than reserved ones: {ended:?}");
}

/// A seal counts until it is decided: while it waits, is written and is in doubt; a failed write
/// does not empty the count, the restart does, whether or not it finds the seal. Only the cap
/// refuses a pen meanwhile, and one being drawn is counted as a whole stroke.
#[test]
fn seals_in_doubt_count_until_the_restart_decides() {
    for found in [true, false] {
        let fs = MemFs::new();
        let mut s = durable(&fs);
        s.set_writes_apart(true).unwrap();
        apart(&mut s).cap = Some(STROKE_RESERVE);
        let full = s.seal_room();
        draw(&mut s, None, 10.0);
        let room = s.seal_room();
        assert!(room < full);
        assert!(matches!(begin(&mut s, None), Err(ToolError::DiskBehind)));
        let write = s.take_write(TakeWrite::Requests).write.unwrap();
        assert_eq!(s.seal_room(), room, "while it is written");
        fs.inject(fs.ops(), if found { Fault::SyncFails } else { Fault::PartialWrite { keep: 9 } });
        s.finish_write(write.run()).unwrap();
        assert_eq!(s.seal_room(), room, "and in doubt");
        let taken = s.take_write(TakeWrite::Requests);
        assert!(taken.write.is_none());
        assert_eq!(taken.notices.len(), usize::from(!found), "a seal not found is said: {:?}", taken.notices);
        assert_eq!(s.seal_room(), full, "decided");
        let mut pen = begin(&mut s, None).unwrap();
        pen.push(&mut s, &samples(20, 60.0, 1)).unwrap();
        let request = json!({ "new": { "kind": "mark_group", "core": "world.land" }, "brush": { "id": "solid-rough", "version": 1 }, "mode": "add",
            "input": { "device": "pen", "samples": [{ "t_ms": 0.0, "x": 1.0, "y": 1.0, "pressure": 0.5 }, { "t_ms": 8.0, "x": 9.0, "y": 1.0, "pressure": 0.5 }] },
            "default_scale": 0.5 });
        let (r, ui, cancel) = (Registry::with_all_tools().unwrap(), ui(), CancelToken::new());
        let call = crate::Call { invocation: None, authority: &ui, cancel: &cancel, progress: &NoProgress };
        let refused = r.admit(&mut s, "brush.stroke", request, &call).map(drop).map_err(|e| e.error);
        assert!(matches!(refused, Err(ToolError::DiskBehind)), "a whole request beside the stroke being drawn: {refused:?}");
        pen.seal(&mut s).unwrap();
    }
}

/// Inline every seal is decided before its call returns: there is no backlog, and no cap to ask.
#[test]
fn inline_mode_has_no_backlog_to_refuse() {
    let fs = MemFs::new();
    let mut s = durable(&fs);
    apart(&mut s).cap = Some(0);
    for i in 0..3 {
        draw(&mut s, None, 10.0 + 40.0 * f64::from(i));
        assert_eq!((s.seal_room(), s.backlog_bytes()), (u64::MAX, 0));
    }
    assert_eq!(s.settle().len(), 3);
}
