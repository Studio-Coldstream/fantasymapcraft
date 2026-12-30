//! #328 PR 3b2a: pins, no invalidation for room a bulk batch holds, the waiting final, why a
//! final is unmade. These set the room between a take's own fit and its fit once the bulk lane's
//! batch is home, or at a pin's edge, so they read the pick's room and a take's need as the pick
//! does (`Session::room`, `TailNeed`): unit tests, not `tests/it`.

use std::collections::BTreeSet;

use fantasymapcraft_base::{Parallel, Sample, Tool};
use fantasymapcraft_brush_model::{BrushId, BrushRef, Device, Mode};
use fantasymapcraft_derive::{CancelToken, NoProgress};
use fantasymapcraft_doc::MapKind;
use serde_json::json;

use super::super::FinalRefused;
use super::super::LookState;
use super::super::{Lane, WorkBatch, WorkBudget};
use super::*;
use crate::{Authority, Caller, Registry, StrokeSession, StrokeStart, StrokeTarget};

struct InOrder;
impl Parallel for InOrder {
    fn for_each_index(&self, n: usize, job: &(dyn Fn(usize) + Sync)) {
        for i in 0..n {
            job(i);
        }
    }
}

const BUDGET: WorkBudget = WorkBudget { max_jobs: 8, backlog: 1024 };

/// A session with two committed land objects, `a` and `b`, their looks derived, and wet tails on.
fn world() -> (Session, ObjectId, ObjectId) {
    let r = Registry::with_all_tools().unwrap();
    let mut s = Session::new().with_look(crate::looks::development(MapKind::World).unwrap()).with_packs([crate::looks::development_pack().unwrap()]);
    let authority = Authority::without_files(Caller::Cli);
    let invoke =
        |s: &mut Session, name: &str, params: serde_json::Value| r.invoke(s, name, params, &authority, &CancelToken::new(), &NoProgress).unwrap().value;
    invoke(&mut s, "map.new", json!({"kind": "world"}));
    let mut objects = Vec::new();
    for (x, y) in [(0.0, 0.0), (600.0, 600.0)] {
        let samples = json!([{"t_ms": 0.0, "x": x, "y": y, "scale": 0.5}, {"t_ms": 8.0, "x": x + 120.0, "y": y + 40.0, "scale": 0.5}]);
        let made = invoke(
            &mut s,
            "brush.stroke",
            json!({"brush": {"id": "land-rough", "version": 1}, "mode": "add", "new": {"kind": "region", "core": "world.land"}, "input": {"device": "mouse", "samples": samples}}),
        );
        objects.push(ObjectId::from_raw(made["ids"]["object"].as_u64().unwrap()).unwrap());
    }
    idle(&mut s);
    s.settle();
    idle(&mut s);
    s.set_wet_tails(true);
    (s, objects[0], objects[1])
}

fn idle(s: &mut Session) {
    for _ in 0..64 {
        if s.work(&InOrder, BUDGET).unwrap().backlog == 0 {
            return;
        }
    }
    panic!("the scheduler did not settle");
}

/// The samples of a stroke on the object drawn at (`x`, `y`) by [`world`].
fn samples(x: f64, y: f64) -> Vec<Sample> {
    (0..36)
        .map(|i| {
            let t = f64::from(i);
            Sample { t_ms: 8.0 * t, x: x + 40.0 + 2.0 * t, y: y + 30.0 + 0.5 * t, scale: 0.5, pressure: None, tilt: None, twist: None, tool: Tool::Mouse }
        })
        .collect()
}

/// A `land-rough` stroke on `object` (drawn at `at` by [`world`]), open, fed all but its last six
/// samples; with `warm`, its tail computed on the tail lane alone after each push.
fn stroke(s: &mut Session, object: ObjectId, at: (f64, f64), warm: bool) -> (StrokeSession, Vec<Sample>) {
    stroke_on(s, StrokeTarget::Object(object), at, warm)
}

/// [`stroke`] on `target`.
fn stroke_on(s: &mut Session, target: StrokeTarget, at: (f64, f64), warm: bool) -> (StrokeSession, Vec<Sample>) {
    let brush = BrushRef { id: BrushId::new("land-rough").unwrap(), version: 1 };
    let start = StrokeStart { target, brush, mode: Mode::Add, device: Device::Mouse, seed: None, roughness: None };
    let mut b = StrokeSession::begin(s, start, &Authority::without_files(Caller::Ui)).unwrap();
    let all = samples(at.0, at.1);
    let (rest, last) = all.split_at(all.len() - 6);
    for chunk in rest.chunks(6) {
        b.push(s, chunk).unwrap();
        if warm {
            tail_round(s);
        }
    }
    (b, last.to_vec())
}

fn take(s: &mut Session, lane: Lane) -> Option<WorkBatch> {
    s.take_work(lane, BUDGET).unwrap()
}

fn finish(s: &mut Session, batch: WorkBatch) {
    s.finish_work(batch.run(&InOrder)).unwrap();
}

fn tail_round(s: &mut Session) {
    if let Some(b) = take(s, Lane::Tail) {
        finish(s, b);
    }
}

/// Sets the derived cap so that a pick's room has `allowance`.
fn allow(s: &mut Session, allowance: u64) {
    let limits = s.memory_limits();
    let tables = s.scheduler_held().table_bytes().saturating_mul(2);
    s.set_memory_limits(crate::MemoryLimits { derived_cap: allowance + tables, ..limits }).unwrap();
    assert_eq!(s.room().allowance, allowance);
}

/// The look's bytes a tail take reserves beside its edge, as the takes read it.
fn look_beside(s: &Session, land: &super::super::OpenLand) -> Option<u64> {
    s.look_edge_of(land.setup.target, land.base.as_ref(), s.work.lod).and(land.setup.target).and_then(|t| s.work.look_held.get(&t)).map(Held::upper)
}

/// The open revision's local need, as `open_job` reads it (its worker home).
fn open_need(s: &Session) -> u64 {
    let open = s.work.open.as_ref().unwrap();
    assert!(open.worker.is_some());
    TailNeed::of(open, open.fed > open.computed, 0, look_beside(s, open)).need(true)
}

/// `tx`'s final's local need, as `take_final` reads it (its worker home).
fn final_need(s: &Session, tx: TxId) -> u64 {
    let f = &s.work.finals.map[&tx];
    assert!(f.land.worker.is_some());
    TailNeed::of(&f.land, true, 0, look_beside(s, &f.land)).need(true)
}

/// A stroke on `b` sealed with wet tails off, its worker's cell index kept for `b`, then its
/// stored result taken on the bulk lane, the index lent to it: the bulk hold, and the index's bytes.
fn bulk_hold(s: &mut Session, b: ObjectId) -> (WorkBatch, u64) {
    s.set_wet_tails(false);
    let (p, last) = stroke(s, b, (600.0, 600.0), true);
    let mut p = p;
    p.push(s, &last).unwrap();
    tail_round(s);
    p.seal(s).unwrap();
    s.set_wet_tails(true);
    let lent = s.kept_cells().filter(|(o, _)| *o == b).map(|(_, c)| c.heap_bytes()).expect("the index kept for b");
    let batch = take(s, Lane::Bulk).expect("the stored result is due");
    assert!(s.kept_cells().is_none(), "the index was not lent to the stored result");
    (batch, lent)
}

/// Part 2 and Ember 2: the open stroke's local revision, short only by the bulk lane's batch out
/// (its reservation and the index lent to it), is skipped: no pause, no edge released, its worker
/// kept and the revision still due; with the batch home it is taken, local.
#[test]
fn a_local_revision_short_only_by_a_bulk_hold_is_skipped_with_its_worker_kept() {
    let (mut s, a, b) = world();
    let limits = s.memory_limits();
    let (batch, lent) = bulk_hold(&mut s, b);
    let (mut q, last) = stroke(&mut s, a, (0.0, 0.0), true);
    q.push(&mut s, &last).unwrap();
    let open = s.work.open.as_ref().unwrap();
    assert!(open.worker.as_ref().is_some_and(TailWorker::derives_locally) && open.edge.is_some() && open.fed > open.computed);
    // The room between: it fits once the batch is home (its mandatory reservation and the index
    // lent to it), not beside it, nor beside it less its reservation alone.
    let room = s.room();
    let held = s.work.lanes.out(Lane::Bulk).unwrap().mandatory + lent;
    assert!(room.bulk_out >= held, "the bulk hold does not count the index lent to it");
    let allowance = room.mandatory(&s) - held + open_need(&s);
    allow(&mut s, allowance);
    let paused = s.work.trace.paused;
    let skips = s.lane_counts().tail_skips;
    assert!(take(&mut s, Lane::Tail).is_none(), "taken beside the bulk hold");
    let open = s.work.open.as_ref().unwrap();
    assert!(open.worker.is_some() && open.edge.is_some() && !open.paused, "the worker, its edge or its state were given up for a bulk hold");
    assert_eq!(s.work.trace.paused, paused);
    assert!(open.fed > open.computed, "the revision is no longer due");
    assert_eq!(s.lane_counts().tail_skips, skips + 1);
    finish(&mut s, batch);
    s.set_memory_limits(limits).unwrap();
    let tail = take(&mut s, Lane::Tail).expect("the revision is taken once the batch is home");
    assert!(s.work.open.as_ref().unwrap().lent_local, "taken whole after the hold");
    finish(&mut s, tail);
    q.seal(&mut s).unwrap();
}

/// A warm stroke on `a`, sealed beside the bulk hold on `b` (`before` run on the session first):
/// its final, due, local and blocking, and the room set so that it fits only once the batch is home.
fn waiting_setup(before: impl FnOnce(&mut Session)) -> (Session, WorkBatch, TxId, crate::MemoryLimits) {
    waiting_setup_then(before, |_| {})
}

/// [`waiting_setup`], `after` run on the session once the final's stroke is sealed, before the
/// room is set.
fn waiting_setup_then(before: impl FnOnce(&mut Session), after: impl FnOnce(&mut Session)) -> (Session, WorkBatch, TxId, crate::MemoryLimits) {
    let (mut s, a, b) = world();
    before(&mut s);
    let limits = s.memory_limits();
    let (batch, lent) = bulk_hold(&mut s, b);
    let (mut q, last) = stroke(&mut s, a, (0.0, 0.0), true);
    q.push(&mut s, &last).unwrap();
    tail_round(&mut s);
    let tx = q.tx();
    q.seal(&mut s).unwrap();
    after(&mut s);
    assert_eq!(s.final_state(tx), Some(FinalState::Due));
    assert!(s.final_blocks(tx));
    let room = s.room();
    let held = s.work.lanes.out(Lane::Bulk).unwrap().mandatory + lent;
    let allowance = room.mandatory(&s) - held + final_need(&s, tx);
    allow(&mut s, allowance);
    (s, batch, tx, limits)
}

/// Part 3: a final short only by the bulk hold waits, still due: nothing else changes, its stored
/// result stays held back, the tail lane takes no pick for it until the batch is home, and then it
/// is taken and published.
#[test]
fn a_final_short_only_by_a_bulk_hold_waits_due_then_publishes() {
    let (mut s, batch, tx, limits) = waiting_setup(|_| {});
    let looks: Vec<ObjectId> = s.work.looks.keys().copied().collect();
    let counts = s.lane_counts();
    assert!(take(&mut s, Lane::Tail).is_none(), "the final was taken beside the bulk hold");
    assert_eq!(s.final_state(tx), Some(FinalState::Due));
    assert!(s.work.finals.map[&tx].land.worker.is_some(), "the waiting final's worker was given up");
    assert!(s.final_blocks(tx), "a waiting final no longer holds back its stored result");
    assert!(s.is_evaluating(tx));
    assert_eq!(s.work.looks.keys().copied().collect::<Vec<_>>(), looks, "a wait evicted a look");
    let now = s.lane_counts();
    assert_eq!((now.finals_unmade_room, now.final_waits), (counts.finals_unmade_room, counts.final_waits + 1));
    // No pick for it while nothing it waits on changes.
    assert!(!s.finals_to_take());
    for _ in 0..3 {
        assert!(take(&mut s, Lane::Tail).is_none());
    }
    assert_eq!(s.lane_counts().final_waits, now.final_waits, "the waiting final was tried again each frame");
    finish(&mut s, batch);
    s.set_memory_limits(limits).unwrap();
    assert!(s.finals_to_take(), "the batch home, the final is not tried again");
    let tail = take(&mut s, Lane::Tail).expect("the final is taken once the batch is home");
    finish(&mut s, tail);
    assert_eq!(s.final_state(tx), Some(FinalState::Published));
}

/// Part 3: tried again with the bulk lane idle and still short, the final is unmade, as before:
/// a wait ends with the batch it waits for.
#[test]
fn a_final_still_short_with_the_bulk_lane_idle_is_unmade() {
    let (mut s, batch, tx, _) = waiting_setup(|_| {});
    assert!(take(&mut s, Lane::Tail).is_none());
    assert_eq!(s.final_state(tx), Some(FinalState::Due));
    let waits = s.lane_counts().final_waits;
    let allowance = s.room().allowance;
    finish(&mut s, batch);
    // Still too little room, the bulk lane idle.
    let short = allowance.min(s.room().mandatory(&s));
    allow(&mut s, short);
    assert!(take(&mut s, Lane::Tail).is_none());
    assert_eq!(s.final_state(tx), Some(FinalState::Unmade(FinalUnmade::Room)));
    assert_eq!(s.lane_counts().final_waits, waits, "a final waited with the bulk lane idle");
}

/// Part 3: a close with a waiting final finishes its barrier (the commit drops the final), and a
/// settle that drops one counts the drop. (A close leaves a new session, its counts with it.)
#[test]
fn close_with_a_waiting_final_finishes_and_counts_the_drop() {
    struct Still;
    impl fantasymapcraft_base::WallClock for Still {
        fn unix_ms(&self) -> i64 {
            1_800_000_000_000
        }
    }
    let stamp = fantasymapcraft_format::Stamp::new("fantasymapcraft-test", 0, 0).unwrap();
    let fs = fantasymapcraft_testkit::memfs::MemFs::new();
    let attach = |s: &mut Session| {
        let folder = fantasymapcraft_base::io::OwnedDir::new(Box::new(fs.dir("recovery")));
        s.attach(folder, crate::DurableOptions::new(stamp.clone(), Arc::new(Still))).unwrap();
    };
    for close in [true, false] {
        let (mut s, batch, tx, limits) = if close { waiting_setup(attach) } else { waiting_setup(|_| {}) };
        assert!(take(&mut s, Lane::Tail).is_none());
        assert_eq!(s.final_state(tx), Some(FinalState::Due));
        let dropped = s.lane_counts().finals_dropped_due;
        // The barrier settles what is pending, after the batch out is home.
        finish(&mut s, batch);
        s.set_memory_limits(limits).unwrap();
        let settled = if close { s.close(None, &stamp).expect("the close barrier finishes").settled } else { s.settle() };
        assert!(settled.iter().any(|x| x.tx() == tx && matches!(x, crate::Settled::Committed(_))), "{settled:?}");
        if !close {
            assert_eq!(s.lane_counts().finals_dropped_due, dropped + 1);
        }
    }
}

/// A land object filled as a polygon at (`x`, `y`), its look derived: a coast never drawn rough.
fn fill(s: &mut Session, x: f64, y: f64) -> ObjectId {
    fill_square(s, x, y, 300.0)
}

/// [`fill`], `side` long.
fn fill_square(s: &mut Session, x: f64, y: f64, side: f64) -> ObjectId {
    let before: BTreeSet<ObjectId> = s.map().unwrap().objects().iter().map(|o| o.id()).collect();
    let r = Registry::with_all_tools().unwrap();
    let ring = json!([[x, y], [x + side, y], [x + side, y + side], [x, y + side]]);
    r.invoke(s, "land.fill_polygon", json!({"rings": [ring]}), &Authority::without_files(Caller::Cli), &CancelToken::new(), &NoProgress).unwrap();
    idle(s);
    s.settle();
    idle(s);
    s.map().unwrap().objects().iter().map(|o| o.id()).find(|id| !before.contains(id)).expect("the fill made an object")
}

/// How a stroke reaches its seal in [`unmade_for`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Drawn {
    /// No tail computed: its final has no worker.
    Cold,
    /// Its tail computed after each push.
    Warm,
    /// Its one open revision taken and handed back unstarted after the seal: its final has the
    /// worker that take made, which computed nothing.
    Unrun,
    /// Warm, its final taken once local and made to miss: due again, whole next.
    Missed,
}

/// A stroke on `target` drawn as `drawn` and sealed, then its final tried with room for nothing
/// beyond what cannot be evicted: unmade for room, it is tried again once room frees and is
/// unmade again. What each counted and recorded.
fn unmade_for(
    target: impl FnOnce(&mut Session) -> (StrokeTarget, (f64, f64)),
    drawn: Drawn,
) -> (Vec<UnmadeWhy>, [u64; UnmadeWhy::COUNT], [u64; UnmadeWhy::COUNT]) {
    let (mut s, _, _) = world();
    let limits = s.memory_limits();
    let (target, at) = target(&mut s);
    let (mut q, last) = stroke_on(&mut s, target, at, drawn != Drawn::Cold && drawn != Drawn::Unrun);
    q.push(&mut s, &last).unwrap();
    let tx = q.tx();
    if drawn == Drawn::Unrun {
        let batch = take(&mut s, Lane::Tail).expect("the open revision is due");
        q.seal(&mut s).unwrap();
        s.finish_work(batch.unstarted()).unwrap();
    } else {
        q.seal(&mut s).unwrap();
    }
    if drawn == Drawn::Missed {
        s.set_tail_local_miss(true);
        let batch = take(&mut s, Lane::Tail).expect("the final is due");
        s.set_tail_local_miss(false);
        assert!(s.final_blocks(tx), "the final was not taken local");
        finish(&mut s, batch);
    }
    assert_eq!(s.final_state(tx), Some(FinalState::Due));
    let before = s.lane_counts().finals_unmade_room_by;
    let mandatory = s.room().mandatory(&s);
    allow(&mut s, mandatory);
    assert!(take(&mut s, Lane::Tail).is_none());
    assert_eq!(s.final_state(tx), Some(FinalState::Unmade(FinalUnmade::Room)));
    let first = s.lane_counts().finals_unmade_room_by;
    // Room frees, the final is retried (at a call's end), and is unmade again.
    s.set_memory_limits(limits).unwrap();
    idle_once(&mut s);
    assert_eq!(s.final_state(tx), Some(FinalState::Retry));
    let mandatory = s.room().mandatory(&s);
    allow(&mut s, mandatory);
    assert!(take(&mut s, Lane::Tail).is_none());
    assert_eq!(s.final_state(tx), Some(FinalState::Unmade(FinalUnmade::Room)));
    let records = s.take_unmade_records();
    assert_eq!(records.iter().map(|r| r.retry).collect::<Vec<_>>(), [false, true], "a retry is not recorded as one");
    assert!(records.iter().all(|r| r.tx == tx && r.need > 0 && r.mandatory + r.need > r.allowance), "{records:?}");
    let delta = |a: [u64; UnmadeWhy::COUNT]| {
        let mut d = a;
        for (d, b) in d.iter_mut().zip(before) {
            *d -= b;
        }
        d
    };
    (records.iter().map(|r| r.why).collect(), delta(first), delta(s.lane_counts().finals_unmade_room_by))
}

/// One scheduler call: at its end, what room freed for is retried.
fn idle_once(s: &mut Session) {
    s.work(&InOrder, BUDGET).unwrap();
}

/// Part 4: a final unmade for room says why its run was not local: each case raises its own entry
/// once and records it, and a retry unmade again raises nothing (it is recorded, as a retry; its
/// reason may differ, as the stored result may have taken its worker's index meanwhile).
#[test]
fn unmade_room_says_why() {
    let cases: [(&str, Drawn, UnmadeWhy); 5] = [
        ("new", Drawn::Cold, UnmadeWhy::NoWorkerNoHandedEdge),
        ("new", Drawn::Unrun, UnmadeWhy::WorkerNoEdge),
        ("fill", Drawn::Unrun, UnmadeWhy::EdgeNotApplicable),
        ("a", Drawn::Warm, UnmadeWhy::LocalDidNotFit),
        ("a", Drawn::Missed, UnmadeWhy::WholeNext),
    ];
    for (on, drawn, why) in cases {
        let target = |s: &mut Session| match on {
            "new" => (
                StrokeTarget::New { kind: fantasymapcraft_doc::PaintedKind::Region, core: fantasymapcraft_doc::CoreKind::WorldLand, layer: None },
                (1200.0, 1200.0),
            ),
            "fill" => (StrokeTarget::Object(fill(s, 1200.0, 0.0)), (1200.0, 0.0)),
            _ => {
                let a = s.map().unwrap().objects().iter().map(|o| o.id()).min().unwrap();
                (StrokeTarget::Object(a), (0.0, 0.0))
            }
        };
        let (records, first, last) = unmade_for(target, drawn);
        let mut expect = [0; UnmadeWhy::COUNT];
        expect[why.index()] = 1;
        assert_eq!(records.first(), Some(&why), "{on} {drawn:?}");
        assert_eq!((first, last), (expect, expect), "{on} {drawn:?}: counted otherwise, or again at its retry");
    }
}

/// A `land-rough` stroke painted and committed through the registry, making a new land object at
/// (`x`, `y`), its look not derived: the object.
fn land_undrawn(s: &mut Session, x: f64, y: f64) -> ObjectId {
    let r = Registry::with_all_tools().unwrap();
    let samples = json!([{"t_ms": 0.0, "x": x, "y": y, "scale": 0.5}, {"t_ms": 8.0, "x": x + 120.0, "y": y + 40.0, "scale": 0.5}]);
    let made = r
        .invoke(
            s,
            "brush.stroke",
            json!({"brush": {"id": "land-rough", "version": 1}, "mode": "add", "new": {"kind": "region", "core": "world.land"}, "input": {"device": "mouse", "samples": samples}}),
            &Authority::without_files(Caller::Cli),
            &CancelToken::new(),
            &NoProgress,
        )
        .unwrap()
        .value;
    s.settle();
    ObjectId::from_raw(made["ids"]["object"].as_u64().unwrap()).unwrap()
}

/// A stroke on `a` (drawn at the origin by [`world`]) committed with wet tails off, `a`'s look not
/// derived again.
fn committed_over(s: &mut Session, a: ObjectId) {
    s.set_wet_tails(false);
    let (mut p, last) = stroke(s, a, (0.0, 0.0), false);
    p.push(s, &last).unwrap();
    p.seal(s).unwrap();
    s.settle();
    s.set_wet_tails(true);
}

/// A stroke on `target` drawn as `drawn` and sealed, `change` run on the session, then its final
/// tried with room for nothing beyond what cannot be evicted: its unmade record.
fn unmade_after(
    target: impl FnOnce(&mut Session) -> (StrokeTarget, (f64, f64)),
    drawn: Drawn,
    change: impl FnOnce(&mut Session),
) -> super::super::UnmadeRecord {
    let (mut s, _, _) = world();
    let (target, at) = target(&mut s);
    let (mut q, last) = stroke_on(&mut s, target, at, drawn == Drawn::Warm);
    q.push(&mut s, &last).unwrap();
    let tx = q.tx();
    q.seal(&mut s).unwrap();
    change(&mut s);
    assert_eq!(s.final_state(tx), Some(FinalState::Due));
    let _ = s.take_unmade_records();
    let mandatory = s.room().mandatory(&s);
    allow(&mut s, mandatory);
    assert!(take(&mut s, Lane::Tail).is_none());
    assert_eq!(s.final_state(tx), Some(FinalState::Unmade(FinalUnmade::Room)));
    let records = s.take_unmade_records();
    assert_eq!(records.len(), 1, "{records:?}");
    records[0]
}

/// #592: an unmade final's record says what its target's look was at the take: what a new worker
/// would be handed, and each reason it is not (a case for each but ink or bodies, which a land
/// never has), as `look_edge_of` judges it, an eviction at the revision before counted as missing
/// (as `look_state` and `need_look` count it) and a look of the revision before as that, whatever
/// else is wrong with it. Only a handed look makes the final local at first; every other is a
/// final with no worker and no handed edge.
#[test]
fn an_unmade_record_says_what_its_targets_look_was_at_the_take() {
    let on_a = |s: &mut Session| {
        let a = s.map().unwrap().objects().iter().map(|o| o.id()).min().unwrap();
        (StrokeTarget::Object(a), (0.0, 0.0))
    };
    let a_of = |s: &Session| s.map().unwrap().objects().iter().map(|o| o.id()).min().unwrap();
    let with_look = |f: fn(&mut ObjectLook)| {
        move |s: &mut Session| {
            let a = a_of(s);
            f(s.work.looks.get_mut(&a).expect("a's look"));
        }
    };
    let new = |_: &mut Session| {
        (StrokeTarget::New { kind: fantasymapcraft_doc::PaintedKind::Region, core: fantasymapcraft_doc::CoreKind::WorldLand, layer: None }, (1200.0, 1200.0))
    };
    let cases: Vec<(&str, super::super::UnmadeRecord, LookAtTake)> = vec![
        ("warm", unmade_after(on_a, Drawn::Warm, |_| {}), LookAtTake::Handed),
        ("cold, its look current", unmade_after(on_a, Drawn::Cold, |_| {}), LookAtTake::Handed),
        ("a new object", unmade_after(new, Drawn::Cold, |_| {}), LookAtTake::NoObject),
        (
            "an object never drawn",
            unmade_after(
                |s: &mut Session| {
                    let c = land_undrawn(s, 1200.0, 1200.0);
                    assert_eq!(s.look_state(c), Some(LookState::Pending));
                    (StrokeTarget::Object(c), (1200.0, 1200.0))
                },
                Drawn::Cold,
                |_| {},
            ),
            LookAtTake::Missing,
        ),
        (
            "its look evicted",
            unmade_after(on_a, Drawn::Cold, |s: &mut Session| {
                let a = a_of(s);
                assert!(s.evict_look(a));
            }),
            LookAtTake::Evicted,
        ),
        (
            "its look evicted at the revision before",
            unmade_after(
                |s: &mut Session| {
                    let a = a_of(s);
                    assert!(s.evict_look(a));
                    committed_over(s, a);
                    assert_eq!(s.look_state(a), Some(LookState::Pending));
                    (StrokeTarget::Object(a), (0.0, 0.0))
                },
                Drawn::Cold,
                |_| {},
            ),
            LookAtTake::Missing,
        ),
        (
            "its look of the revision before",
            unmade_after(
                |s: &mut Session| {
                    let a = a_of(s);
                    committed_over(s, a);
                    assert_eq!(s.look_state(a), Some(LookState::Stale));
                    (StrokeTarget::Object(a), (0.0, 0.0))
                },
                Drawn::Cold,
                |_| {},
            ),
            LookAtTake::OtherRevision,
        ),
        (
            "its look of the revision before, and refused",
            unmade_after(
                |s: &mut Session| {
                    let a = a_of(s);
                    committed_over(s, a);
                    (StrokeTarget::Object(a), (0.0, 0.0))
                },
                Drawn::Cold,
                with_look(|l| l.drawing = Drawing::Refused { reason: String::new() }),
            ),
            LookAtTake::OtherRevision,
        ),
        ("its look of other brushes", unmade_after(on_a, Drawn::Cold, with_look(|l| l.brushes = BrushInputs::default())), LookAtTake::OtherBrushes),
        (
            "its look smooth",
            unmade_after(on_a, Drawn::Cold, with_look(|l| l.drawing = Drawing::Smooth { region: Arc::new(fantasymapcraft_geom::MultiPolygon::default()) })),
            LookAtTake::Smooth,
        ),
        (
            "its look at another level of detail",
            unmade_after(
                on_a,
                Drawn::Cold,
                with_look(|l| {
                    let Drawing::Region { lod_bits, .. } = &mut l.drawing else { panic!("a's look is not a rough edge") };
                    *lod_bits ^= 1;
                }),
            ),
            LookAtTake::OtherLod,
        ),
        ("its look refused", unmade_after(on_a, Drawn::Cold, with_look(|l| l.drawing = Drawing::Refused { reason: String::new() })), LookAtTake::Refused),
    ];
    for (case, record, look) in cases {
        assert_eq!(record.look, look, "{case}: {record:?}");
        // Only a handed look gives a final with no worker its local path.
        let why = if record.had_worker || look == LookAtTake::Handed { UnmadeWhy::LocalDidNotFit } else { UnmadeWhy::NoWorkerNoHandedEdge };
        assert_eq!(record.why, why, "{case}: {record:?}");
    }
}

/// A warm stroke on `b` committed with wet tails off: the cell index kept is `b`'s, its look
/// derived again.
fn keep_index(s: &mut Session, b: ObjectId) {
    s.set_wet_tails(false);
    let (mut p, last) = stroke(s, b, (600.0, 600.0), true);
    p.push(s, &last).unwrap();
    tail_round(s);
    p.seal(s).unwrap();
    idle(s);
    s.settle();
    idle(s);
    s.set_wet_tails(true);
    assert_eq!(kept_for(s), Some(b));
}

/// Room for nothing beyond what cannot be evicted, the pins included.
fn pressed(s: &mut Session) {
    let mandatory = s.room().mandatory(s);
    allow(s, mandatory);
}

fn has_look(s: &Session, id: ObjectId) -> bool {
    s.work.looks.contains_key(&id)
}

fn kept_for(s: &Session) -> Option<ObjectId> {
    s.kept_cells().map(|(o, _)| o)
}

/// What `lane`'s next take reserves with room to spare, taken on a copy of the session (as the
/// take reads it, its land made current first), and whether it was taken local.
fn reserved_by_take(s: &Session, lane: Lane) -> (u64, bool) {
    let mut c = s.clone();
    c.set_memory_limits(crate::MemoryLimits { derived_cap: u64::MAX / 4, budget: u64::MAX / 4, ..c.memory_limits() }).unwrap();
    let batch = take(&mut c, lane).expect("nothing was taken with room to spare");
    let local = c.work.open.as_ref().is_some_and(|o| o.lent_local) || c.work.finals.map.values().any(|f| f.local_run && f.state == FinalState::Out);
    drop(batch);
    (c.work.lanes.reserved().1, local)
}

/// Part 1 and Ember 1: what a stroke with a local path needs is spared by every eviction while
/// other looks are admitted under pressure: the open land's target look and the kept index (it
/// has no worker yet), its edge (it has one), and a due final's look and index.
#[test]
fn a_pinned_strokes_edge_look_and_index_survive_other_admissions() {
    // The open stroke, no worker yet: its target's look and the kept index.
    let (mut s, a, b) = world();
    let c = fill(&mut s, 1200.0, 0.0);
    keep_index(&mut s, b);
    let (q, _) = stroke(&mut s, b, (600.0, 600.0), false);
    let pins = s.pins_now();
    assert!(pins.looks == [b] && pins.index == Some(b), "{pins:?}");
    pressed(&mut s);
    s.evict_derived();
    assert!(!has_look(&s, a) && !has_look(&s, c), "no pressure: nothing was evicted");
    assert!(has_look(&s, b) && kept_for(&s) == Some(b), "evict_derived took what the open stroke pins");
    s.room_for(u64::MAX / 4, q.tx());
    assert!(has_look(&s, b) && kept_for(&s) == Some(b), "room_for took what the open stroke pins");
    // A look demanded again is derived only into free room: the pinned index does not give way.
    s.request_looks([a, b, c]);
    let unfit = s.work.unfit;
    if let Some(batch) = take(&mut s, Lane::Bulk) {
        finish(&mut s, batch);
    }
    assert!(has_look(&s, b) && kept_for(&s) == Some(b), "a demanded look took what the open stroke pins");
    assert!(!has_look(&s, a) && s.work.unfit > unfit, "the demanded look did not wait");
    q.cancel(&mut s).unwrap();

    // The open stroke with its worker: its edge.
    let (mut s, a, b) = world();
    let c = fill(&mut s, 1200.0, 0.0);
    let (q, _) = stroke(&mut s, b, (600.0, 600.0), true);
    assert!(s.pins_now().open_edge);
    pressed(&mut s);
    s.evict_derived();
    assert!(!has_look(&s, a) && !has_look(&s, c), "no pressure: nothing was evicted");
    assert!(s.work.open.as_ref().unwrap().edge.is_some(), "evict_derived released the pinned edge");
    s.room_for(u64::MAX / 4, q.tx());
    assert!(s.work.open.as_ref().unwrap().edge.is_some(), "room_for released the pinned edge");
    // Other looks admitted beside it (derived only where they fit) leave it too.
    s.request_looks([a, c]);
    if let Some(batch) = take(&mut s, Lane::Bulk) {
        finish(&mut s, batch);
    }
    assert!(s.work.open.as_ref().unwrap().edge.is_some(), "an admitted look released the pinned edge");
    q.cancel(&mut s).unwrap();

    // A due final, no worker: its target's look and the kept index.
    let (mut s, a, b) = world();
    let c = fill(&mut s, 1200.0, 0.0);
    keep_index(&mut s, b);
    let (mut q, last) = stroke(&mut s, b, (600.0, 600.0), false);
    q.push(&mut s, &last).unwrap();
    let tx = q.tx();
    q.seal(&mut s).unwrap();
    assert_eq!(s.final_state(tx), Some(FinalState::Due));
    let pins = s.pins_now();
    assert!(pins.strokes == [tx] && pins.looks == [b] && pins.index == Some(b), "{pins:?}");
    pressed(&mut s);
    s.evict_derived();
    assert!(!has_look(&s, a) && !has_look(&s, c), "no pressure: nothing was evicted");
    assert!(has_look(&s, b) && kept_for(&s) == Some(b), "evict_derived took what the due final pins");
    s.room_for(u64::MAX / 4, tx);
    assert!(has_look(&s, b) && kept_for(&s) == Some(b), "room_for took what the due final pins");
    // Older work (a deep edit computed at its commit is the oldest pending) is spared nothing.
    let older = TxId::new(1).unwrap();
    assert!(older < tx);
    s.room_for(u64::MAX / 4, older);
    assert!(!has_look(&s, b) && kept_for(&s).is_none(), "room_for for older work kept what a younger final pins");
}

/// Ember 6: a take handed the index its own pin keeps counts it once (in the pins), not again as
/// handed: with room for exactly that, the open revision is taken local.
#[test]
fn a_take_handed_its_pinned_index_counts_it_once() {
    let (mut s, _, b) = world();
    keep_index(&mut s, b);
    let (mut q, last) = stroke(&mut s, b, (600.0, 600.0), false);
    q.push(&mut s, &last).unwrap();
    assert_eq!(s.pins_now().index, Some(b));
    let (need, local) = reserved_by_take(&s, Lane::Tail);
    assert!(local);
    let allowance = s.room().mandatory(&s) + need;
    allow(&mut s, allowance);
    let batch = take(&mut s, Lane::Tail).expect("not taken: the handed index was counted twice");
    assert!(s.work.open.as_ref().unwrap().lent_local, "taken whole: the handed index was counted twice");
    finish(&mut s, batch);
    q.cancel(&mut s).unwrap();
}

/// A due final, no worker, on `a`, sealed before the open stroke on `b`, no worker either: both
/// pin their target's look, and the open stroke the kept index (`b`'s). The final's transaction
/// and the open stroke.
fn older_final_younger_open() -> (Session, TxId, StrokeSession, ObjectId, ObjectId) {
    let (mut s, a, b) = world();
    keep_index(&mut s, b);
    let (mut p, last) = stroke(&mut s, a, (0.0, 0.0), false);
    p.push(&mut s, &last).unwrap();
    let older = p.tx();
    p.seal(&mut s).unwrap();
    assert_eq!(s.final_state(older), Some(FinalState::Due));
    let (q, _) = stroke(&mut s, b, (600.0, 600.0), false);
    let pins = s.pins_now();
    assert!(pins.strokes == [older, q.tx()] && pins.looks == [a, b] && pins.index == Some(b), "{pins:?}");
    (s, older, q, a, b)
}

/// Part 1: the pins of a younger stroke yield to an older stroke's stored result: with room for
/// it only without them, it is admitted, and the younger stroke's pinned items may go.
#[test]
fn a_pin_yields_to_an_older_strokes_stored_result() {
    let (mut s, a, b) = world();
    // The older stroke's stored result, on `a` (no final: wet tails off at its seal).
    s.set_wet_tails(false);
    let (mut p, last) = stroke(&mut s, a, (0.0, 0.0), false);
    p.push(&mut s, &last).unwrap();
    let older = p.tx();
    p.seal(&mut s).unwrap();
    s.set_wet_tails(true);
    let (q, _) = stroke(&mut s, b, (600.0, 600.0), false);
    let room = s.room();
    assert!(room.pins.view().strokes == [q.tx()] && room.pins.bytes > 0, "{:?}", room.pins);
    let need = stored_need(s.pending.iter().find(|x| x.input.tx == older).and_then(|x| x.result.awaiting.as_ref()).unwrap());
    // Room for it beside what cannot be evicted only once the pins yield.
    let allowance = room.mandatory(&s) + need - 1;
    allow(&mut s, allowance);
    let batch = take(&mut s, Lane::Bulk).expect("the older stored result waited for a younger pin");
    assert!(s.is_evaluating(older));
    finish(&mut s, batch);
    q.cancel(&mut s).unwrap();
}

/// Ember 4: a final's take yields the pins of younger strokes as the stored results' do: with room
/// for its local run only without them, it is taken local, not whole.
#[test]
fn a_final_takes_room_a_younger_pin_yields() {
    let (mut s, older, q, _, _) = older_final_younger_open();
    let (need, local) = reserved_by_take(&s, Lane::Tail);
    assert!(local, "the final is not taken local with room to spare");
    let room = s.room();
    assert!(room.pins.bytes > s.pins_bytes(&s.pin_candidates()[..1]), "the younger stroke pins nothing");
    let allowance = room.mandatory(&s) + need - 1;
    allow(&mut s, allowance);
    let batch = take(&mut s, Lane::Tail).expect("the final was not taken");
    assert_eq!(s.final_state(older), Some(FinalState::Out));
    assert!(s.final_blocks(older), "taken whole: the younger pins did not yield to the final's local run");
    finish(&mut s, batch);
    q.cancel(&mut s).unwrap();
}

/// Part 1: pins that do not all fit the allowance beside the floor are cut youngest first: the
/// oldest stays pinned, and nothing is refused: the younger stroke draws on.
#[test]
fn pins_that_do_not_fit_yield_youngest_first_and_nothing_is_refused() {
    let (mut s, older, mut q, _, b) = older_final_younger_open();
    let (_, out_mandatory) = s.work.lanes.reserved();
    let floor = s.mandatory_charge() + out_mandatory;
    let candidates = s.pin_candidates();
    let first = s.pins_bytes(&candidates[..1]);
    assert!(first < s.pins_bytes(&candidates), "the younger stroke pins nothing more");
    allow(&mut s, floor + first);
    let pins = s.pins_now();
    assert!(pins.strokes == [older] && !pins.looks.contains(&b) && pins.index.is_none(), "{pins:?}");
    for chunk in samples(600.0, 600.0)[30..].chunks(2) {
        q.push(&mut s, chunk).expect("a push was refused for its pins");
        if let Some(batch) = take(&mut s, Lane::Tail) {
            finish(&mut s, batch);
        }
    }
    assert_eq!(s.state(q.tx()), Some(crate::TxState::Open));
    assert!(s.state(older).is_some(), "the older stroke was withdrawn");
    assert!(!matches!(s.final_state(older), Some(FinalState::Refused(_))));
    q.seal(&mut s).unwrap();
}

/// Part 1: after every pick of a run under pressure, what the scheduler holds and what the
/// batches out reserved stay within the allowance: the pins are counted in what cannot be
/// evicted, the handed index once.
#[test]
fn pins_never_admit_past_the_allowance() {
    let (mut s, older, mut q, _, _) = older_final_younger_open();
    let mandatory = s.room().mandatory(&s);
    allow(&mut s, mandatory + mandatory / 3);
    // Against the allowance the pick started with (a worker made at take grows the union's table,
    // which the next pick's allowance leaves out).
    let check = |s: &Session, allowance: u64, at: &str| {
        let held = s.scheduler_held().upper() + s.work.lanes.reserved().0;
        assert!(held <= allowance, "{at}: {held} held and reserved past the allowance {allowance}");
    };
    let mut out: Vec<WorkBatch> = Vec::new();
    for (i, chunk) in samples(600.0, 600.0)[30..].chunks(2).enumerate() {
        q.push(&mut s, chunk).unwrap();
        for lane in [Lane::Tail, Lane::Bulk] {
            let allowance = s.room().allowance;
            if let Some(batch) = take(&mut s, lane) {
                check(&s, allowance, &format!("push {i}, {lane:?}"));
                out.push(batch);
            }
        }
        // Each batch home a step later, so the next pick runs beside it.
        if i % 2 == 1 {
            for batch in out.drain(..) {
                finish(&mut s, batch);
            }
        }
    }
    for batch in out.drain(..) {
        finish(&mut s, batch);
    }
    let tx = q.tx();
    q.seal(&mut s).unwrap();
    for _ in 0..16 {
        for lane in [Lane::Tail, Lane::Bulk] {
            let allowance = s.room().allowance;
            if let Some(batch) = take(&mut s, lane) {
                check(&s, allowance, "sealed");
                finish(&mut s, batch);
            }
        }
    }
    assert!(s.final_state(older).is_some() || s.state(older).is_none());
    let _ = tx;

    // A take beside the pins, at every allowance from what cannot be evicted but the pins up: it is
    // admitted only where its reservation fits beside what cannot be evicted, the pins counted
    // (pins never yield to looks, nor to the stroke's own revision).
    let (mut s, _, b) = world();
    keep_index(&mut s, b);
    let r = Registry::with_all_tools().unwrap();
    let ring = json!([[1200.0, 0.0], [1500.0, 0.0], [1500.0, 300.0], [1200.0, 300.0]]);
    r.invoke(&mut s, "land.fill_polygon", json!({"rings": [ring]}), &Authority::without_files(Caller::Cli), &CancelToken::new(), &NoProgress).unwrap();
    s.settle();
    let (mut q, last) = stroke(&mut s, b, (600.0, 600.0), false);
    q.push(&mut s, &last).unwrap();
    let room = s.room();
    assert!(room.pins.bytes > 0);
    // Each lane's take: a look beside the pins (bulk), the open revision whose own look and index
    // are pinned (tail).
    for lane in [Lane::Bulk, Lane::Tail] {
        // What the take reserves with room to spare.
        let need = {
            let mut c = s.clone();
            c.set_memory_limits(crate::MemoryLimits { derived_cap: u64::MAX / 4, budget: u64::MAX / 4, ..c.memory_limits() }).unwrap();
            let batch = take(&mut c, lane).expect("nothing is due");
            let need = c.work.lanes.reserved().0;
            drop(batch);
            need
        };
        let low = s.mandatory_charge() + s.work.lanes.reserved().1;
        let high = low + room.pins.bytes + 2 * need;
        let mut taken = 0;
        for k in 0..=128 {
            let mut c = s.clone();
            let allowance = low + (high - low) * k / 128;
            allow(&mut c, allowance);
            // What cannot be evicted as the pick starts: the mandatory charge, the batches out's
            // reservations and the pins.
            let floor = c.mandatory_charge() + c.work.lanes.reserved().1 + c.room().pins.bytes;
            if take(&mut c, lane).is_some() {
                taken += 1;
                let reserved = c.work.lanes.reserved().0;
                assert!(floor + reserved <= allowance, "{lane:?} admitted past the allowance {allowance}: {floor} unevictable and {reserved} reserved");
            }
        }
        assert!(taken > 0, "{lane:?}: nothing was admitted at any allowance");
    }
    q.cancel(&mut s).unwrap();
}

/// Part 1: a pin ends with the state that made it: published, unmade, refused, withdrawn,
/// committed, over a base no longer beneath the stroke, and wet tails off. Each time the pins name
/// nothing of the stroke and an eviction can free its look.
#[test]
fn pins_end_with_their_state() {
    for case in ["publish", "unmade", "refused", "withdraw", "commit", "rebase", "wet tails off"] {
        let (mut s, _, b) = world();
        let limits = s.memory_limits();
        if case == "rebase" {
            // An earlier stroke on `b`, its stored result not computed yet.
            s.set_wet_tails(false);
            let (mut p, last) = stroke(&mut s, b, (600.0, 600.0), false);
            p.push(&mut s, &last).unwrap();
            p.seal(&mut s).unwrap();
            s.set_wet_tails(true);
        }
        let (mut q, last) = stroke(&mut s, b, (600.0, 600.0), false);
        q.push(&mut s, &last).unwrap();
        let tx = q.tx();
        q.seal(&mut s).unwrap();
        assert!(s.pins_now().strokes.contains(&tx), "{case}: not pinned to begin with");
        match case {
            "publish" => {
                let batch = take(&mut s, Lane::Tail).unwrap();
                finish(&mut s, batch);
                assert_eq!(s.final_state(tx), Some(FinalState::Published));
            }
            "unmade" => {
                pressed(&mut s);
                let short = s.room().mandatory(&s);
                let pinned = s.room().pins.bytes;
                allow(&mut s, short.saturating_sub(pinned));
                let _ = take(&mut s, Lane::Tail);
                assert_eq!(s.final_state(tx), Some(FinalState::Unmade(FinalUnmade::Room)));
                s.set_memory_limits(limits).unwrap();
            }
            "refused" => {
                s.set_tail_edge_budget(Some(fantasymapcraft_region::EdgeBudget { max_samples: 1, ..fantasymapcraft_region::EdgeBudget::default() }));
                for _ in 0..4 {
                    if let Some(batch) = take(&mut s, Lane::Tail) {
                        finish(&mut s, batch);
                    }
                }
                s.set_tail_edge_budget(None);
                assert!(matches!(s.final_state(tx), Some(FinalState::Refused(_))), "{:?}", s.final_state(tx));
            }
            "withdraw" => {
                s.withdraw(tx).unwrap();
            }
            "commit" => {
                assert!(s.settle().iter().any(|x| x.tx() == tx));
            }
            "rebase" => {
                // The earlier stroke commits: the object beneath the final changes.
                assert!(s.commit_next().is_some_and(|x| x.tx() != tx));
            }
            _ => s.set_wet_tails(false),
        }
        assert!(!s.pins_now().strokes.contains(&tx), "{case}: the pin outlived its state");
        if case == "rebase" || case == "commit" {
            continue;
        }
        pressed(&mut s);
        s.evict_derived();
        assert!(!has_look(&s, b), "{case}: an eviction could not free the look");
    }
}

/// Spark 2: a final given up (lost past the limit) keeps nothing of its last take: not a retry,
/// nothing lent, nothing to yield on a return that will not come.
#[test]
fn a_final_given_up_keeps_nothing_of_its_last_take() {
    let (mut s, a, _) = world();
    let (mut q, last) = stroke(&mut s, a, (0.0, 0.0), true);
    q.push(&mut s, &last).unwrap();
    let tx = q.tx();
    q.seal(&mut s).unwrap();
    let batch = take(&mut s, Lane::Tail).expect("the final is due");
    let f = s.work.finals.map.get_mut(&tx).unwrap();
    assert_eq!(f.state, FinalState::Out);
    (f.retried, f.land.lent_local, f.land.yield_on_return) = (true, true, true);
    s.give_up(super::super::lanes::Lent::Final(tx));
    drop(batch);
    let f = &s.work.finals.map[&tx];
    assert_eq!(f.state, FinalState::Unmade(FinalUnmade::Lost));
    assert!(!f.retried && !f.land.lent && !f.land.lent_local && !f.land.yield_on_return && !f.local_run, "the given-up final kept its last take's state");
}

/// A new land object as a stroke's target.
fn new_land() -> StrokeTarget {
    StrokeTarget::New { kind: fantasymapcraft_doc::PaintedKind::Region, core: fantasymapcraft_doc::CoreKind::WorldLand, layer: None }
}

/// Review (Codex P2, Ember 3, Opus 2a-b): a waiting final is not tried again while what it waits
/// on is unchanged, even when a younger open stroke's uncomputed input keeps the tail lane busy;
/// the open revision is held back meanwhile, and a younger final does not take its room.
#[test]
fn a_waiting_final_is_not_tried_again_and_holds_back_younger_work() {
    // A younger final (a new object, drawn cold), then a younger open stroke fed but never
    // computed: both there before the room is set.
    let younger = std::cell::Cell::new(None);
    let open = std::cell::RefCell::new(None);
    let (mut s, batch, tx, limits) = waiting_setup_then(
        |_| {},
        |s| {
            let (mut p, last) = stroke_on(s, new_land(), (1200.0, 1200.0), false);
            p.push(s, &last).unwrap();
            younger.set(Some(p.tx()));
            p.seal(s).unwrap();
            let (mut q, last) = stroke_on(s, new_land(), (1500.0, 1500.0), false);
            q.push(s, &last).unwrap();
            *open.borrow_mut() = Some(q);
        },
    );
    let (younger, q) = (younger.get().unwrap(), open.into_inner().unwrap());
    let state = |s: &Session| (s.final_state(tx), s.final_state(younger), s.work.open.as_ref().map(|o| (o.fed, o.computed, o.lent)));
    assert_eq!(s.final_state(younger), Some(FinalState::Due));
    assert!(take(&mut s, Lane::Tail).is_none(), "taken beside the bulk hold: {:?}", state(&s));
    let waits = s.lane_counts().final_waits;
    assert!(s.work.finals.map[&tx].waited_at.is_some(), "the final did not wait: {:?}", state(&s));
    for _ in 0..3 {
        assert!(take(&mut s, Lane::Tail).is_none(), "a take beside the waiting final: {:?}", state(&s));
        let open = s.work.open.as_ref().unwrap();
        assert!(open.fed > open.computed && !open.lent, "the open revision was not held back");
    }
    assert_eq!(s.lane_counts().final_waits, waits, "the waiting final was tried again with nothing it waits on changed");
    assert_eq!((s.final_state(tx), s.final_state(younger)), (Some(FinalState::Due), Some(FinalState::Due)));
    finish(&mut s, batch);
    s.set_memory_limits(limits).unwrap();
    q.cancel(&mut s).unwrap();
}

/// Review (Ember 4, 8): a paused open land pins nothing: an eviction can free its target's look
/// and the kept index.
#[test]
fn a_paused_open_stroke_pins_nothing() {
    let (mut s, _, b) = world();
    keep_index(&mut s, b);
    let (mut q, last) = stroke(&mut s, b, (600.0, 600.0), false);
    q.push(&mut s, &last).unwrap();
    assert!(s.pins_now().strokes.contains(&q.tx()));
    pressed(&mut s);
    assert!(take(&mut s, Lane::Tail).is_none());
    assert!(s.work.open.as_ref().unwrap().paused, "not paused");
    assert!(!s.pins_now().strokes.contains(&q.tx()), "a paused open stroke still pins");
    pressed(&mut s);
    s.evict_derived();
    assert!(!has_look(&s, b) && kept_for(&s).is_none(), "an eviction could not free what a paused stroke pinned");
    q.cancel(&mut s).unwrap();
}

/// Review (Ember 5): a waiting final made again by a rebase no longer waits nor holds back its
/// stored result; a retried final refused is no longer a retry.
#[test]
fn a_rebased_or_refused_final_keeps_nothing_of_its_wait_or_retry() {
    let (mut s, batch, tx, limits) = waiting_setup(|_| {});
    assert!(take(&mut s, Lane::Tail).is_none());
    assert!(s.work.finals.map[&tx].waited_at.is_some() && s.final_blocks(tx));
    // The object beneath it moves on (as an earlier stroke's commit would move it).
    s.work.finals.map.get_mut(&tx).unwrap().land.base = None;
    let map = s.map().cloned();
    s.rebase_final(tx, map.as_ref(), None);
    let f = &s.work.finals.map[&tx];
    assert!(f.waited_at.is_none() && !s.final_blocks(tx), "a rebased final still waits or holds back its stored result");
    finish(&mut s, batch);
    s.set_memory_limits(limits).unwrap();

    let (mut s, a, _) = world();
    let (mut q, last) = stroke(&mut s, a, (0.0, 0.0), false);
    q.push(&mut s, &last).unwrap();
    let tx = q.tx();
    q.seal(&mut s).unwrap();
    let f = s.work.finals.map.get_mut(&tx).unwrap();
    assert!(f.land.worker.is_none());
    (f.state, f.retried) = (FinalState::Retry, true);
    // Refused as a take whose worker cannot be made is (`tail_worker` failing).
    let mut room = s.room();
    assert!(s.refuse_final(tx, &mut room).is_none());
    let f = &s.work.finals.map[&tx];
    assert_eq!(f.state, FinalState::Refused(FinalRefused::Other));
    assert!(!f.retried, "a refused final is still a retry");
}

/// Review (Opus 2c-d): a pinned look due again (drawn simplified) is never given up to be derived
/// afresh, nor evicted as too large, at any allowance: its job waits for the pin to end.
#[test]
fn a_pinned_look_due_again_is_never_given_up_or_evicted() {
    let (mut s, _, b) = world();
    let (q, _) = stroke(&mut s, b, (600.0, 600.0), false);
    s.work.looks.get_mut(&b).unwrap().simplified = true;
    assert!(s.pins_now().looks.contains(&b));
    let need = {
        let mut c = s.clone();
        c.set_memory_limits(crate::MemoryLimits { derived_cap: u64::MAX / 4, budget: u64::MAX / 4, ..c.memory_limits() }).unwrap();
        let batch = take(&mut c, Lane::Bulk).expect("the look is due");
        let need = c.work.lanes.reserved().0;
        drop(batch);
        need
    };
    // From the floor with the pins kept (below it they are cut, and spare nothing).
    let low = s.room().mandatory(&s);
    let high = low + 2 * need;
    for k in 0..=128 {
        let mut c = s.clone();
        let allowance = low + (high - low) * k / 128;
        allow(&mut c, allowance);
        assert!(c.pins_now().looks.contains(&b));
        let batch = take(&mut c, Lane::Bulk);
        assert!(has_look(&c, b), "allowance {allowance}: the pinned look was given up or evicted");
        drop(batch);
    }
    q.cancel(&mut s).unwrap();
}

/// Ember 8: `Session::evict_look`, the budgets program's hook, is not spared by the pins.
#[test]
fn evict_look_is_not_spared_by_the_pins() {
    let (mut s, _, b) = world();
    let (q, _) = stroke(&mut s, b, (600.0, 600.0), false);
    assert!(s.pins_now().looks.contains(&b));
    assert!(s.evict_look(b) && !has_look(&s, b));
    q.cancel(&mut s).unwrap();
}

/// Review (Ember 1): a take admitted only where what eviction could not free leaves room: a look
/// lent to a batch out is neither evictable nor mandatory, and an open revision beside it pauses
/// rather than going past the allowance.
#[test]
fn a_take_beside_a_lent_look_is_not_admitted_past_the_allowance() {
    let (mut s, a, _) = world();
    let c = fill(&mut s, 1200.0, 0.0);
    // `c`'s look due again, derived from the look it has: lent to the bulk batch out.
    s.work.looks.get_mut(&c).unwrap().simplified = true;
    let bulk = {
        let limits = s.memory_limits();
        s.set_memory_limits(crate::MemoryLimits { derived_cap: u64::MAX / 4, budget: u64::MAX / 4, ..limits }).unwrap();
        let batch = take(&mut s, Lane::Bulk).expect("the look is due");
        s.set_memory_limits(limits).unwrap();
        batch
    };
    assert!(s.work.lanes.look_lent(c));
    let lent = s.work.look_held[&c].upper();
    let (mut q, last) = stroke(&mut s, a, (0.0, 0.0), true);
    q.push(&mut s, &last).unwrap();
    let low = s.mandatory_charge() + s.work.lanes.reserved().1;
    let out = s.work.lanes.reserved();
    let (taken_need, _) = reserved_by_take(&s, Lane::Tail);
    let need = taken_need.saturating_sub(out.1);
    assert!(need > 0, "the open revision reserved nothing: {out:?}, {taken_need}");
    let high = low + lent + 2 * need;
    // In the pick's own terms (a batch record's bookkeeping, added at the take, is of the lent
    // look's order here): what is held once its evictions are done, and every reservation.
    let mut taken = 0;
    for k in 0..=2048 {
        let mut c = s.clone();
        let allowance = low + (high - low) * k / 2048;
        allow(&mut c, allowance);
        let mut room = c.room();
        if c.open_job(&mut room).is_some() {
            taken += 1;
            assert!(room.held() <= room.allowance, "admitted past the allowance {allowance}: {} held and reserved ({lent} lent)", room.held());
        }
    }
    assert!(taken > 0);
    drop(bulk);
    q.cancel(&mut s).unwrap();
}

/// Sweeps the allowance over `[floor, floor + 2 × the take's need]` on copies of `s`, taking on
/// the tail lane at each; checks every completed take: what is held once it is out (the batch's
/// record and its table with it) and every reservation within the allowance. How many were
/// taken.
fn completed_takes_within(s: &Session, what: &str) -> usize {
    let floor = s.room().mandatory(s);
    let (taken, _) = reserved_by_take(s, Lane::Tail);
    let need = taken.saturating_sub(s.work.lanes.reserved().1);
    assert!(need > 0, "{what}: the take reserved nothing");
    let mut count = 0;
    for k in 0..=512 {
        let mut c = s.clone();
        let allowance = floor + 2 * need * k / 512;
        allow(&mut c, allowance);
        if let Some(batch) = take(&mut c, Lane::Tail) {
            count += 1;
            let held = c.room().held();
            assert!(held <= allowance, "{what}: taken past the allowance {allowance}: {held} held and reserved");
            drop(batch);
        }
    }
    count
}

/// Verify round (Codex 1, Ember 1): a take whose worker is made in the pick (cold: the look's edge
/// and the kept index handed) stays within the allowance once it is out, on the open path and on
/// a final's: the worker made is held as it is, and only what it still needs is reserved.
#[test]
fn a_cold_take_stays_within_the_allowance_once_out() {
    // The open stroke, no worker yet.
    let (mut s, _, b) = world();
    keep_index(&mut s, b);
    let (mut q, last) = stroke(&mut s, b, (600.0, 600.0), false);
    q.push(&mut s, &last).unwrap();
    assert!(s.work.open.as_ref().unwrap().worker.is_none());
    assert!(completed_takes_within(&s, "the open revision") > 0);
    q.cancel(&mut s).unwrap();

    // A due final, no worker.
    let (mut s, _, b) = world();
    keep_index(&mut s, b);
    let (mut q, last) = stroke(&mut s, b, (600.0, 600.0), false);
    q.push(&mut s, &last).unwrap();
    let tx = q.tx();
    q.seal(&mut s).unwrap();
    assert_eq!(s.final_state(tx), Some(FinalState::Due));
    assert!(s.work.finals.map[&tx].land.worker.is_none());
    assert!(completed_takes_within(&s, "the final") > 0);
}

/// Verify round (Codex 2): a warm open take beside a look lent to the bulk batch out stays within
/// the allowance once out, the batch's record counted.
#[test]
fn a_take_beside_a_lent_look_stays_within_the_allowance_once_out() {
    let (mut s, a, _) = world();
    let c = fill(&mut s, 1200.0, 0.0);
    s.work.looks.get_mut(&c).unwrap().simplified = true;
    let bulk = {
        let limits = s.memory_limits();
        s.set_memory_limits(crate::MemoryLimits { derived_cap: u64::MAX / 4, budget: u64::MAX / 4, ..limits }).unwrap();
        let batch = take(&mut s, Lane::Bulk).expect("the look is due");
        s.set_memory_limits(limits).unwrap();
        batch
    };
    assert!(s.work.lanes.look_lent(c));
    let (mut q, last) = stroke(&mut s, a, (0.0, 0.0), true);
    q.push(&mut s, &last).unwrap();
    assert!(completed_takes_within(&s, "the open revision beside a lent look") > 0);
    drop(bulk);
    q.cancel(&mut s).unwrap();
}

#[test]
fn a_revision_not_due_needs_no_take_memory() {
    let (mut s, a, _) = world();
    let (q, _) = stroke(&mut s, a, (0.0, 0.0), true);
    let land = s.work.open.as_ref().unwrap();
    let need = TailNeed::of(land, false, 0, None);
    assert!(need.record_table > 0);
    assert_eq!(need.need(true), 0);
    assert_eq!(need.need(false), 0);
    q.cancel(&mut s).unwrap();
}

// ---- the warm look (#592) ----

/// What the warm take of a copy of `s` reserves, with room to spare: `None` when it takes nothing.
fn warm_need(s: &Session) -> Option<u64> {
    let mut c = s.clone();
    c.set_memory_limits(crate::MemoryLimits { derived_cap: u64::MAX / 4, budget: u64::MAX / 4, ..c.memory_limits() }).unwrap();
    let batch = c.take_warm_look()?;
    let need = c.work.lanes.reserved().0;
    drop(batch);
    Some(need)
}

/// A warm stroke on `object` (drawn at `at` by [`world`]), its final published and its stored result in, not yet committed.
fn published_on(s: &mut Session, object: ObjectId, at: (f64, f64)) -> TxId {
    let (mut q, last) = stroke(s, object, at, true);
    q.push(s, &last).unwrap();
    tail_round(s);
    let tx = q.tx();
    q.seal(s).unwrap();
    tail_round(s);
    assert_eq!(s.final_state(tx), Some(FinalState::Published));
    let batch = take(s, Lane::Bulk).expect("the stored result is due");
    finish(s, batch);
    assert!(!s.is_evaluating(tx));
    tx
}

/// [`published_on`], committed, its land's look evicted before the commit: the request is open.
fn warm_due_on(s: &mut Session, object: ObjectId, at: (f64, f64)) {
    let tx = published_on(s, object, at);
    s.evict_look(object);
    assert!(s.commit_ready().iter().any(|x| x.tx() == tx && matches!(x, crate::Settled::Committed(_))));
    assert!(!has_look(s, object) && s.work.warm.is_some());
}

/// A short stroke on `a`, sealed before any tail take: its transaction.
fn short_on(s: &mut Session, a: ObjectId) -> TxId {
    let (mut q, last) = stroke(s, a, (0.0, 0.0), false);
    q.push(s, &last).unwrap();
    let tx = q.tx();
    q.seal(s).unwrap();
    tx
}

/// #592: the look of a land that does not fit beside its stroke's published final is evicted, and
/// counted; the commit, which releases the final, asks for it again, with nothing else pending;
/// handed back, it gives the next short stroke's final its edge.
#[test]
fn a_look_evicted_beside_a_published_final_is_asked_for_at_the_commit() {
    let (mut s, a, _) = world();
    let limits = s.memory_limits();
    let tx = published_on(&mut s, a, (0.0, 0.0));
    // Room for the look once the final has gone, not beside it.
    let (after, need) = {
        let mut c = s.clone();
        c.commit_ready();
        c.evict_look(a);
        (c.room().mandatory(&c), warm_need(&c).expect("the commit asked for no look"))
    };
    let beside = s.room().mandatory(&s);
    assert!(beside > after, "the published final holds nothing");
    // The count is of what the commit releases: a claimed final, kept past it, is not counted.
    for claimed in [false, true] {
        let mut c = s.clone();
        let unfit = c.lane_counts().looks_unfit_beside_finals;
        assert!(!claimed || c.claim_sealed_tail(tx));
        // What it alone keeps alive, read on an unclaimed copy.
        let freed = s.clone().finals_freed(a);
        assert!(freed > 0, "the final alone keeps nothing");
        let short = c.room().mandatory(&c) + need - freed / 2;
        allow(&mut c, short);
        assert!(take(&mut c, Lane::Bulk).is_none() && !has_look(&c, a), "the look was not evicted");
        assert_eq!(c.lane_counts().looks_unfit_beside_finals - unfit, u64::from(!claimed), "claimed: {claimed}");
    }
    allow(&mut s, after + need + (beside - after) / 2);
    let unfit = s.lane_counts().looks_unfit_beside_finals;
    assert!(take(&mut s, Lane::Bulk).is_none(), "the look was taken beside the final");
    assert!(!has_look(&s, a), "the look was not evicted");
    assert_eq!(s.lane_counts().looks_unfit_beside_finals, unfit + 1);
    assert!(s.commit_ready().iter().any(|x| x.tx() == tx && matches!(x, crate::Settled::Committed(_))));
    assert!(s.pending().next().is_none());
    allow(&mut s, after + need + (beside - after) / 2);
    let warm = s.take_warm_look().expect("the land's look is not asked for after the commit");
    finish(&mut s, warm);
    assert!(has_look(&s, a));
    assert!(s.take_warm_look().is_none() && s.work.warm.is_none(), "asked for again once published");
    s.set_memory_limits(limits).unwrap();
    let next = short_on(&mut s, a);
    let tail = take(&mut s, Lane::Tail).expect("the final is due");
    assert!(s.work.finals.map[&next].local_run, "the next short stroke's final had no edge");
    finish(&mut s, tail);
    assert_eq!(s.final_state(next), Some(FinalState::Published));
}

/// #592: under an open pen the warm take takes that land's look and nothing else that is due:
/// not another land's look, not a sealed stroke's stored result.
#[test]
fn the_warm_look_is_the_only_job_taken_under_the_pen() {
    let (mut s, a, b) = world();
    warm_due_on(&mut s, b, (600.0, 600.0));
    s.evict_look(a);
    // Due to any bulk take, as a look never derived is.
    s.work.evicted.clear();
    let other = {
        let (mut p, last) = stroke(&mut s, a, (0.0, 0.0), false);
        p.push(&mut s, &last).unwrap();
        let tx = p.tx();
        p.seal(&mut s).unwrap();
        tx
    };
    // Its final, which goes before the look.
    while s.final_state(other).is_some_and(|f| matches!(f, FinalState::Due | FinalState::Retry)) {
        tail_round(&mut s);
    }
    let (q, _) = stroke(&mut s, b, (600.0, 600.0), false);
    let warm = s.take_warm_look().expect("the look is not taken under the pen");
    let out = s.work.lanes.out(Lane::Bulk).unwrap();
    assert!(matches!(&out.lent[..], [super::super::lanes::Lent::Look { object, .. }] if object.id() == b), "{} jobs, or not that look", out.lent.len());
    finish(&mut s, warm);
    assert!(has_look(&s, b) && !has_look(&s, a));
    assert!(s.is_evaluating(other), "the sealed stroke's stored result was computed under the pen");
    assert!(s.take_warm_look().is_none(), "more bulk work moved under the pen");
    // The open stroke, begun without it, has its edge at its next take.
    let tail = take(&mut s, Lane::Tail).expect("the open revision is due");
    assert!(s.work.open.as_ref().unwrap().lent_local, "the stroke got no edge from the look");
    finish(&mut s, tail);
    q.cancel(&mut s).unwrap();
}

/// #592: a stroke sealed while its land's look is out, its whole run past the room, waits for the
/// look instead of going unmade, and then runs locally; its open revision was skipped, not paused.
#[test]
fn a_stroke_begun_before_the_warm_look_is_home_waits_for_its_edge() {
    let (mut s, a, _) = world();
    let limits = s.memory_limits();
    warm_due_on(&mut s, a, (0.0, 0.0));
    let warm = s.take_warm_look().expect("the look is due");
    let (mut q, last) = stroke(&mut s, a, (0.0, 0.0), false);
    pressed(&mut s);
    let skips = s.lane_counts().tail_skips;
    assert!(take(&mut s, Lane::Tail).is_none(), "a whole revision was taken past the room");
    assert!(!s.work.open.as_ref().unwrap().paused, "the open land was paused though its look is on its way");
    assert_eq!(s.lane_counts().tail_skips, skips + 1);
    q.push(&mut s, &last).unwrap();
    let tx = q.tx();
    q.seal(&mut s).unwrap();
    pressed(&mut s);
    let waits = s.lane_counts().final_waits;
    assert!(take(&mut s, Lane::Tail).is_none());
    assert_eq!(s.final_state(tx), Some(FinalState::Due), "the final did not wait for its land's look");
    assert_eq!(s.lane_counts().final_waits, waits + 1);
    s.set_memory_limits(limits).unwrap();
    finish(&mut s, warm);
    let tail = take(&mut s, Lane::Tail).expect("the final is tried again once the look is home");
    assert!(s.work.finals.map[&tx].local_run, "the final got no edge from the look");
    finish(&mut s, tail);
    assert_eq!(s.final_state(tx), Some(FinalState::Published));
}

/// #592: whatever the room, the warm look evicts no look the host asked for (`request_looks`), and is
/// admitted only within the allowance; a look nothing needs gives way.
#[test]
fn the_warm_look_evicts_no_look_the_host_asked_for() {
    let (mut s, a, b) = world();
    let shown = fill(&mut s, 1200.0, 0.0);
    let spare = fill(&mut s, 1800.0, 0.0);
    s.request_looks([b, shown]);
    warm_due_on(&mut s, a, (0.0, 0.0));
    let need = warm_need(&s).expect("the look is due");
    let low = s.room().mandatory(&s);
    let high = low + need + [b, shown, spare].iter().filter_map(|l| s.work.look_held.get(l)).map(|h| 2 * h.upper()).sum::<u64>();
    let (mut taken, mut waited, mut gave_way) = (0, 0, 0);
    for k in 0..=256 {
        let mut c = s.clone();
        allow(&mut c, low + (high - low) * k / 256);
        let batch = c.take_warm_look();
        assert!(has_look(&c, b) && has_look(&c, shown), "a look the host asked for was evicted");
        match &batch {
            Some(_) => {
                taken += 1;
                gave_way += usize::from(!has_look(&c, spare));
                assert!(c.room().held() <= c.room().allowance, "admitted past the allowance");
            }
            None => {
                waited += 1;
                assert!(has_look(&c, spare), "a look was evicted for one that then waited");
                assert!(c.work.warm.is_some(), "the request was forgotten while it waits");
            }
        }
    }
    assert!(taken > 0 && waited > 0 && gave_way > 0, "{taken} taken, {waited} waited, {gave_way} over a look that gave way");
}

/// #592: with wet tails off a commit asks for no look, and turning them off forgets the one asked.
#[test]
fn with_wet_tails_off_no_look_is_asked_for() {
    let (mut s, a, _) = world();
    s.set_wet_tails(false);
    short_on(&mut s, a);
    let batch = take(&mut s, Lane::Bulk).expect("the stored result is due");
    finish(&mut s, batch);
    s.evict_look(a);
    s.commit_ready();
    assert!(s.pending().next().is_none() && !has_look(&s, a));
    assert!(s.take_warm_look().is_none() && s.work.warm.is_none());
    s.set_wet_tails(true);
    warm_due_on(&mut s, a, (0.0, 0.0));
    s.set_wet_tails(false);
    assert!(s.take_warm_look().is_none() && s.work.warm.is_none());
}

/// Review of #592: a new land's stroke committed with its final still due (dropped at the commit)
/// has its land's look asked for, the land known from what the stroke commits.
#[test]
fn a_new_lands_look_is_asked_for_though_its_final_was_dropped() {
    let (mut s, _, _) = world();
    let before: BTreeSet<ObjectId> = s.map().unwrap().objects().iter().map(|o| o.id()).collect();
    let (mut q, last) = stroke_on(&mut s, new_land(), (1200.0, 0.0), false);
    q.push(&mut s, &last).unwrap();
    let tx = q.tx();
    q.seal(&mut s).unwrap();
    assert_eq!(s.final_state(tx), Some(FinalState::Due));
    let dropped = s.lane_counts().finals_dropped_due;
    assert!(s.settle().iter().any(|x| x.tx() == tx && matches!(x, crate::Settled::Committed(_))));
    assert_eq!(s.lane_counts().finals_dropped_due, dropped + 1, "the final was not dropped at the commit");
    let land = s.map().unwrap().objects().iter().map(|o| o.id()).find(|id| !before.contains(id)).expect("the stroke made a land");
    assert!(!has_look(&s, land));
    let warm = s.take_warm_look().expect("the new land's look is not asked for");
    finish(&mut s, warm);
    assert!(has_look(&s, land) && s.work.warm.is_none());
}

/// Review of #592: a warm look short only by a look the host asked for is taken once the host no
/// longer asks for that one, with no other work in between; until then no call picks for it again.
#[test]
fn a_warm_look_blocked_by_a_demanded_look_is_taken_once_the_demand_goes() {
    let (mut s, a, b) = world();
    warm_due_on(&mut s, a, (0.0, 0.0));
    s.request_looks([b]);
    let need = warm_need(&s).expect("the look is due");
    let allowance = s.room().mandatory(&s) + need + s.work.look_held[&b].upper() / 2;
    allow(&mut s, allowance);
    let picks = s.waits_for_room();
    assert!(s.take_warm_look().is_none() && has_look(&s, b));
    assert_eq!(s.waits_for_room(), picks + 1);
    for _ in 0..3 {
        assert!(s.take_warm_look().is_none());
    }
    assert_eq!(s.waits_for_room(), picks + 1, "picked again with nothing changed");
    s.request_looks([]);
    let warm = s.take_warm_look().expect("not tried again once the host no longer asks for the look in its way");
    finish(&mut s, warm);
    assert!(has_look(&s, a));
}

/// Review of #592 (Ember 5): while a warm look waits for room, the open stroke's tail batches coming
/// and going make no call pick for it again; room freed does.
#[test]
fn tail_batches_make_no_pick_for_a_waiting_warm_look() {
    let (mut s, a, _) = world();
    let limits = s.memory_limits();
    warm_due_on(&mut s, a, (0.0, 0.0));
    let need = warm_need(&s).expect("the look is due");
    // One byte short with every other look gone: the tail's batches only add to what is held.
    let allowance = s.room().mandatory(&s) + need - 1;
    allow(&mut s, allowance);
    let (picks, taken) = (s.waits_for_room(), s.lane_counts().taken[0]);
    assert!(s.take_warm_look().is_none());
    let (mut q, _) = stroke(&mut s, a, (0.0, 0.0), false);
    for sample in &samples(0.0, 0.0)[30..] {
        q.push(&mut s, std::slice::from_ref(sample)).unwrap();
        let tail = take(&mut s, Lane::Tail);
        assert!(s.take_warm_look().is_none());
        if let Some(tail) = tail {
            finish(&mut s, tail);
        }
        assert!(s.take_warm_look().is_none());
    }
    assert!(s.lane_counts().taken[0] >= taken + 3, "the tail lane took {} batches", s.lane_counts().taken[0] - taken);
    // The first try, and one more once the pen went down.
    assert!(s.waits_for_room() <= picks + 2, "{} picks for the waiting look", s.waits_for_room() - picks);
    s.set_memory_limits(limits).unwrap();
    q.cancel(&mut s).unwrap();
    let warm = s.take_warm_look().expect("not tried again once there is room");
    finish(&mut s, warm);
    assert!(has_look(&s, a));
}

/// #592: a warm batch cancelled before it ran is asked for still, and taken again.
#[test]
fn a_cancelled_warm_look_is_taken_again() {
    let (mut s, a, _) = world();
    warm_due_on(&mut s, a, (0.0, 0.0));
    let warm = s.take_warm_look().expect("the look is due");
    s.cancel_work(warm.token()).unwrap();
    finish(&mut s, warm);
    assert!(!has_look(&s, a), "the cancelled look was derived");
    let warm = s.take_warm_look().expect("the request went with its cancelled batch");
    finish(&mut s, warm);
    assert!(has_look(&s, a) && s.work.warm.is_none());
}

/// #592: a warm look lost until it is given up ends refused, its request with it; a final that
/// waited for it ends then too.
#[test]
fn a_warm_look_given_up_ends_its_request_and_the_final_that_waited() {
    let (mut s, a, _) = world();
    warm_due_on(&mut s, a, (0.0, 0.0));
    let (mut q, last) = stroke(&mut s, a, (0.0, 0.0), false);
    for _ in 1..crate::LOST_LIMIT {
        drop(s.take_warm_look().expect("a lost look is not taken again"));
    }
    let warm = s.take_warm_look().expect("a lost look is not taken again");
    q.push(&mut s, &last).unwrap();
    let tx = q.tx();
    q.seal(&mut s).unwrap();
    pressed(&mut s);
    assert!(take(&mut s, Lane::Tail).is_none());
    assert_eq!(s.final_state(tx), Some(FinalState::Due), "the final did not wait for its land's look");
    drop(warm);
    assert!(s.take_warm_look().is_none() && s.work.warm.is_none(), "a look given up is asked for still");
    assert!(matches!(s.look_of(a).map(|l| &l.drawing), Some(Drawing::Refused { .. })));
    assert!(take(&mut s, Lane::Tail).is_none());
    assert_eq!(s.final_state(tx), Some(FinalState::Unmade(FinalUnmade::Room)), "the final waits for a look that will not come");
}

/// #592: the land gone before its look was taken (its stroke undone, or its one stroke deleted),
/// the request goes, with nothing taken.
#[test]
fn a_warm_look_whose_land_is_gone_is_no_longer_asked_for() {
    let r = Registry::with_all_tools().unwrap();
    for undone in [true, false] {
        let (mut s, _, _) = world();
        let (mut q, last) = stroke_on(&mut s, new_land(), (1200.0, 0.0), false);
        q.push(&mut s, &last).unwrap();
        q.seal(&mut s).unwrap();
        s.settle();
        assert!(s.work.warm.is_some());
        let newest = s.map().unwrap().objects().iter().max_by_key(|o| o.id()).cloned().unwrap();
        let (name, params) = if undone {
            ("history.undo", json!({}))
        } else {
            let fantasymapcraft_doc::Payload::Painted { painted, .. } = newest.payload() else { panic!("not painted") };
            ("stroke.delete", json!({"object": newest.id().raw(), "stroke": painted.entries[0].id().raw()}))
        };
        r.invoke(&mut s, name, params, &Authority::without_files(Caller::Cli), &CancelToken::new(), &NoProgress).unwrap();
        assert!(s.take_warm_look().is_none() && s.work.warm.is_none(), "undone: {undone}: the look of a land gone is asked for still");
        assert_eq!(s.waits_for_room(), 0);
    }
}

/// Review of #592 (Ember 6): a warm look's finish leaves the overload ladder where it is, whatever an
/// ordinary pick before it left behind: here one that could not fit a sealed stroke, its batch lost
/// and its strokes withdrawn since.
#[test]
fn a_warm_look_moves_no_step_of_the_overload_ladder() {
    let (mut s, a, b) = world();
    let c = fill(&mut s, 1200.0, 0.0);
    warm_due_on(&mut s, a, (0.0, 0.0));
    let limits = s.memory_limits();
    let mut strokes = Vec::new();
    for (land, at) in [(b, (600.0, 600.0)), (c, (1200.0, 0.0))] {
        // Cold, so no local final holds its stored result back.
        s.evict_look(land);
        let (mut q, last) = stroke(&mut s, land, at, false);
        q.push(&mut s, &last).unwrap();
        strokes.push(q.tx());
        q.seal(&mut s).unwrap();
    }
    // Room for the first stored result, not for both.
    let (both, _) = reserved_by_take(&s, Lane::Bulk);
    let allowance = s.room().mandatory(&s) + both - 1;
    allow(&mut s, allowance);
    let batch = take(&mut s, Lane::Bulk).expect("the first stored result fits");
    assert!(s.work.squeezed, "the second stored result fitted");
    drop(batch);
    for tx in strokes.into_iter().rev() {
        s.withdraw(tx).unwrap();
    }
    s.set_memory_limits(limits).unwrap();
    assert_eq!(s.overload(), Overload::Normal);
    let warm = s.take_warm_look().expect("the look is due");
    finish(&mut s, warm);
    assert_eq!(s.overload(), Overload::Normal, "the warm look's finish read an ordinary pick's flag");
    // Nor the tail lane's: a stroke begun while a warm look is out, its tail with no room.
    let (mut s, a, b) = world();
    warm_due_on(&mut s, a, (0.0, 0.0));
    let warm = s.take_warm_look().expect("the look is due");
    pressed(&mut s);
    let (_q, _) = stroke(&mut s, b, (600.0, 600.0), false);
    assert!(take(&mut s, Lane::Tail).is_none() && s.work.tail_squeezed, "the tail fitted");
    // That take moved the ladder itself: set back, so that only the finish can move it again.
    s.work.overload = Overload::Normal;
    finish(&mut s, warm);
    assert_eq!(s.overload(), Overload::Normal, "the warm look's finish read a tail take's flag");
}

/// A World look whose land has a water line and, with `coast`, a coast treatment.
fn look_with(water: bool, coast: bool) -> fantasymapcraft_pack::Look {
    let mut text = String::from("id = \"coast\"\nname = \"Coast\"\nmode = \"world\"\n[styles.\"world.land\"]\nfill = \"#d8c49a\"\n");
    if water {
        text.push_str("water_line = { distance = 1.5, width = 0.15 }\n");
    }
    if coast {
        text.push_str("coast = { smoothing = 0.5, shallows = { distance = 8.0, bands = 4, opacity = 0.6, colour = \"#a8d3d6\" } }\n");
    }
    fantasymapcraft_pack::read_look(text.as_bytes(), &fantasymapcraft_pack::PackLimits::default()).unwrap()
}

/// Review of #592 (Codex, the fix round): a warm look that found the room short is tried again once
/// the look drawn in or the coast treatments are others, with nothing else changed, and once only
/// for each; here a look without a water line, which derives the change locally, in less room.
#[test]
fn a_waiting_warm_look_is_tried_again_when_the_style_it_is_drawn_in_changes() {
    let (s, ..) = world();
    let mut s = s.with_look(look_with(true, true)).with_coast_treatments(true);
    // A land whose outline is long beside the stroke, its stale look kept: what a local derivation
    // starts from.
    let a = fill_square(&mut s, 1200.0, 0.0, 900.0);
    published_on(&mut s, a, (1200.0, 0.0));
    s.commit_ready();
    assert!(has_look(&s, a) && s.work.warm.is_some());
    let plain = look_with(false, false);
    let local = warm_need(&s.clone().with_look(plain.clone())).expect("the look is due");
    let beside = s.work.look_held[&a].upper() + local;
    let afresh = hold::look(s.map().unwrap().object(a).unwrap(), None);
    assert!(beside < afresh, "{beside} beside the stale look, {afresh} afresh: no room between them");
    // Room for the local derivation beside its stale look, not for a whole one.
    let allowance = s.room().mandatory(&s) + (beside + afresh) / 2;
    allow(&mut s, allowance);
    let picks = s.waits_for_room();
    for _ in 0..3 {
        assert!(s.take_warm_look().is_none(), "the look fitted with its water line");
    }
    assert_eq!(s.waits_for_room(), picks + 1);
    let mut s = s.with_coast_treatments(false);
    for _ in 0..3 {
        assert!(s.take_warm_look().is_none());
    }
    assert_eq!(s.waits_for_room(), picks + 2, "not tried once, and once only, with the treatments off");
    let mut s = s.with_look(plain);
    let warm = s.take_warm_look().expect("not tried again in a look that needs less");
    finish(&mut s, warm);
    assert!(s.work.warm.is_none());
}

/// Review of #592 (Codex, the fix round): a warm look's coast treatment is given the room its
/// admission leaves beside a look the host asked for, so the land's look is taken wherever it fits
/// without one; and a room read again makes no pick that then takes nothing.
#[test]
fn a_warm_looks_treatment_gets_the_room_its_admission_leaves() {
    let (s, a, b) = world();
    let mut s = s.with_look(look_with(true, true)).with_coast_treatments(true);
    warm_due_on(&mut s, a, (0.0, 0.0));
    s.request_looks([b]);
    let bare = warm_need(&s.clone().with_coast_treatments(false)).expect("the look is due");
    let whole = warm_need(&s).expect("the look is due");
    assert!(whole > bare, "no treatment was reserved");
    let kept = s.room().mandatory(&s) + s.work.look_held[&b].upper();
    let mut waiting = s.clone();
    allow(&mut waiting, kept + bare / 2);
    assert!(waiting.take_warm_look().is_none());
    let picks = waiting.waits_for_room();
    let mut less = 0;
    for k in 0..=64 {
        let room = kept + bare / 2 + (whole - bare / 2) * k / 64;
        let mut c = waiting.clone();
        allow(&mut c, room);
        let batch = c.take_warm_look();
        assert!(has_look(&c, b), "a look the host asked for was evicted");
        match &batch {
            Some(_) => {
                assert!(c.room().held() <= room, "admitted past the allowance");
                less += usize::from(c.work.lanes.reserved().0 < whole);
            }
            None => {
                assert!(room < kept + bare, "refused where the look fits with less of its treatment");
                assert_eq!(c.waits_for_room(), picks, "a pick was made that took nothing");
            }
        }
    }
    assert!(less > 0, "every look taken had its whole treatment");
}

/// #609, with #592: a land whose water line is refused has its edge at the next stroke: its warm
/// look ends the request, and the next short stroke's final is made from it, locally, where a whole
/// run has no room; the record of one without room says the look was handed.
#[test]
fn a_final_is_made_from_the_edge_of_a_look_whose_water_line_is_refused() {
    let (s, ..) = world();
    let far = "id = \"far\"\nname = \"Far\"\nmode = \"world\"\n[styles.\"world.land\"]\nfill = \"#d8c49a\"\nwater_line = { distance = 60.0, width = 0.01 }\n";
    let mut s = s.with_look(fantasymapcraft_pack::read_look(far.as_bytes(), &fantasymapcraft_pack::PackLimits::default()).unwrap());
    // A land whose top side is a fine zigzag: too many points for the line's cap.
    let before: BTreeSet<ObjectId> = s.map().unwrap().objects().iter().map(|o| o.id()).collect();
    let mut ring = vec![json!([1200.0, 0.0]), json!([1500.0, 0.0]), json!([1500.0, 300.0])];
    ring.extend((1..8000).map(|i| json!([1500.0 - 300.0 * f64::from(i) / 8000.0, if i % 2 == 0 { 300.0 } else { 300.1 }])));
    ring.push(json!([1200.0, 300.0]));
    let r = Registry::with_all_tools().unwrap();
    r.invoke(&mut s, "land.fill_polygon", json!({"rings": [ring]}), &Authority::without_files(Caller::Cli), &CancelToken::new(), &NoProgress).unwrap();
    idle(&mut s);
    s.settle();
    let land = s.map().unwrap().objects().iter().map(|o| o.id()).find(|id| !before.contains(id)).unwrap();
    // A rough stroke across its coast, its look warmed at the commit.
    warm_due_on(&mut s, land, (1200.0, -30.0));
    let warm = s.take_warm_look().expect("the look is due");
    finish(&mut s, warm);
    assert_eq!(s.look_state(land), Some(LookState::WithoutWaterLine), "{:?}", s.look_of(land).map(|l| &l.drawing));
    assert!(s.work.warm.is_none() && s.take_warm_look().is_none(), "asked for still");
    let Some(Drawing::Region { detailed, water: None, .. }) = s.look_of(land).map(|l| l.drawing.clone()) else { panic!("no edge") };
    let (mut q, last) = stroke(&mut s, land, (1200.0, -30.0), false);
    q.push(&mut s, &last).unwrap();
    let tx = q.tx();
    q.seal(&mut s).unwrap();
    let base = s.map().unwrap().object(land).cloned();
    assert!(s.look_edge_of(Some(land), base.as_ref(), s.work.lod).is_some_and(|e| Arc::ptr_eq(&e, &detailed)), "another edge is handed");
    let mut short = s.clone();
    pressed(&mut short);
    assert!(take(&mut short, Lane::Tail).is_none());
    assert_eq!(short.take_unmade_records().first().map(|r| r.look), Some(LookAtTake::Handed));
    let tail = take(&mut s, Lane::Tail).expect("the final is due");
    assert!(s.work.finals.map[&tx].local_run, "the final got no edge from the look");
    finish(&mut s, tail);
    assert_eq!(s.final_state(tx), Some(FinalState::Published));
}

/// #472: a demanded look gives the kept cell index way only when that makes its room. Evicted and demanded with
/// room one byte short of its need beside everything held but the index, it stays evicted and the index stays
/// kept: dropped for nothing (as the 250k coast's look, as large as the whole room, had it), every later stroke on
/// the object committed without one.
#[test]
fn a_demanded_look_too_large_even_without_the_kept_index_leaves_it() {
    let (mut s, a, _) = world();
    let (mut p, last) = stroke(&mut s, a, (0.0, 0.0), true);
    p.push(&mut s, &last).unwrap();
    tail_round(&mut s);
    p.cancel(&mut s).unwrap();
    let index = |s: &Session| s.kept_cells().filter(|(o, _)| *o == a).map(|(_, c)| c.heap_bytes());
    let kept = index(&s).expect("the index kept for a");
    assert!(s.evict_look(a));
    s.request_looks([a]);
    let object = s.view().0.and_then(|m| m.object(a)).cloned().unwrap();
    let need = hold::look(&object, None);
    let held = s.room().held();
    assert!(need > kept, "a look ({need} bytes) larger than the index ({kept})");
    allow(&mut s, held - kept + need - 1);
    s.work(&InOrder, BUDGET).unwrap();
    assert_eq!(s.look_state(a), Some(LookState::Evicted), "the look does not fit");
    assert_eq!(index(&s), Some(kept), "the index was dropped for a look it could not make room for");
}
