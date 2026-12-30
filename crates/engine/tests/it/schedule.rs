//! The scheduler (P1 PR 8): one worker and many, stale results, a burst of strokes, derived
//! looks against fresh derivations, the overload ladder, and the three brushes `Ready`.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use fantasymapcraft_base::{Mu, ObjectId, Parallel, Sample, Tool, TxId};
use fantasymapcraft_brush::IncrementalChain;
use fantasymapcraft_brush_model::{BrushId, BrushRef, Device, Mode, Outline, Painted, Ribbon};
use fantasymapcraft_derive::{Brushes, mark_group_ink};
use fantasymapcraft_doc::{CoreKind, MapKind, PaintedKind, Payload};
use fantasymapcraft_engine::looks::{development, development_pack};
use fantasymapcraft_engine::{
    BrushEvaluator, Drawing, ObjectLook, Painting, Session, Settled, Status, StrokeContext, StrokeEvaluator, StrokeSession, StrokeStart, StrokeTarget, TailTag,
    ToolError, TxState, WorkBudget, WorkTrace, apply_entry,
};
use fantasymapcraft_geom::BooleanBudget;
use fantasymapcraft_region::tail::TailResult;
use fantasymapcraft_region::{EdgeBudget, Lod, derive as derive_edge, edge_styles};
use fantasymapcraft_region::{WaterBudget, WaterLine, water_line};
use serde_json::{Value, json};

use crate::{call, call_text, registry, world_session};

mod finals;
mod lanes;

/// Runs the jobs on `0` threads at once, each taking the next index.
struct Threads(usize);

impl Parallel for Threads {
    fn for_each_index(&self, n: usize, job: &(dyn Fn(usize) + Sync)) {
        let next = AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 0..self.0 {
                s.spawn(|| {
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        if i >= n {
                            break;
                        }
                        job(i);
                    }
                });
            }
        });
    }
}

/// Runs the jobs one by one, last first.
struct Backwards;

impl Parallel for Backwards {
    fn for_each_index(&self, n: usize, job: &(dyn Fn(usize) + Sync)) {
        for i in (0..n).rev() {
            job(i);
        }
    }
}

/// [`world_session`] in the development look (it has a water line) with the development pack.
fn session() -> Session {
    let (s, _) = world_session();
    s.with_look(development(MapKind::World).unwrap()).with_packs([crate::test_pack(), development_pack().unwrap()])
}

fn brush(id: &str) -> BrushRef {
    BrushRef { id: BrushId::new(id).unwrap(), version: 1 }
}

fn sin_cos(turns: f64) -> (f64, f64) {
    fantasymapcraft_base::canon::canon_sin_cos(turns)
}

/// A wavy mouse gesture of `n` samples 8 ms apart from (`x`, `y`) heading `turns`, at half a map
/// unit per pixel.
fn gesture(n: usize, x: f64, y: f64, turns: f64) -> Vec<Sample> {
    let (s, c) = sin_cos(turns);
    (0..n)
        .map(|i| {
            let t = i as f64;
            let wave = 3.0 * sin_cos(t / 60.0).0;
            Sample {
                t_ms: 8.0 * t,
                x: x + c * 1.5 * t - s * wave,
                y: y + s * 1.5 * t + c * wave,
                scale: 0.5,
                pressure: None,
                tilt: None,
                twist: None,
                tool: Tool::Mouse,
            }
        })
        .collect()
}

fn ui() -> fantasymapcraft_engine::Authority {
    fantasymapcraft_engine::Authority::without_files(fantasymapcraft_engine::Caller::Ui)
}

fn new_land() -> StrokeTarget {
    StrokeTarget::New { kind: PaintedKind::Region, core: CoreKind::WorldLand, layer: None }
}

fn new_marks() -> StrokeTarget {
    StrokeTarget::New { kind: PaintedKind::MarkGroup, core: CoreKind::WorldLand, layer: None }
}

/// The land square of [`world_session`].
fn square(s: &Session) -> ObjectId {
    s.map().unwrap().layer(CoreKind::WorldLand).unwrap().nodes[0].objects()[0]
}

/// The tail shown after a batch, with its revision.
type Shown = Option<(u64, Arc<TailResult>)>;

const BUDGET: WorkBudget = WorkBudget { max_jobs: 3, backlog: 64 };

/// Draws `samples` in batches of 6 and seals, running the scheduler on `p` after every batch when
/// given; returns the stroke's transaction and the tail shown after each batch.
fn draw(s: &mut Session, target: StrokeTarget, id: &str, mode: Mode, samples: &[Sample], p: Option<&dyn Parallel>) -> (TxId, Vec<Shown>) {
    let start = StrokeStart { target, brush: brush(id), mode, device: Device::Mouse, seed: None, roughness: None };
    let mut stroke = StrokeSession::begin(s, start, &ui()).unwrap();
    let mut tails = Vec::new();
    for chunk in samples.chunks(6) {
        let tail = stroke.push(s, chunk).unwrap();
        if let Some(p) = p {
            s.work(p, BUDGET).unwrap();
            let revision = tail.open().unwrap().revision;
            tails.push(s.open_tail(TailTag { tx: tail.tx, revision }));
        }
    }
    let tx = stroke.tx();
    stroke.seal(s).unwrap();
    (tx, tails)
}

/// Three threads, for other modules' tests.
pub struct Threads3;

impl Parallel for Threads3 {
    fn for_each_index(&self, n: usize, job: &(dyn Fn(usize) + Sync)) {
        Threads(3).for_each_index(n, job);
    }
}

/// Runs the scheduler on three threads until nothing waits.
pub fn until_idle_pub(s: &mut Session) {
    until_idle(s, &Threads(3));
}

/// Runs the scheduler until nothing waits.
fn until_idle(s: &mut Session, p: &dyn Parallel) {
    for _ in 0..500 {
        let r = s.work(p, WorkBudget { max_jobs: 8, backlog: 1024 }).unwrap();
        if r.backlog == 0 && r.ran == [0, 0, 0] && !r.overload.is_simplified() {
            return;
        }
    }
    panic!("the scheduler did not come to rest");
}

fn committed_object(settled: &[Settled], tx: TxId) -> ObjectId {
    let Some(Settled::Committed(c)) = settled.iter().find(|x| x.tx() == tx) else { panic!("{settled:?}") };
    ObjectId::from_raw(c.outcome.value["ids"]["object"].as_u64().unwrap()).unwrap()
}

fn painted(s: &Session, id: ObjectId) -> (PaintedKind, Painted) {
    match s.view().0.unwrap().object(id).unwrap().payload() {
        Payload::Painted { kind, painted } => (*kind, painted.clone()),
        _ => panic!("not painted"),
    }
}

/// Every painted object's look is of its current revision and equals a fresh derivation: a land
/// object's outline is its stack applied afresh, entry by entry, its edge and water line derived
/// afresh from it; a mark group's ink composed afresh.
fn assert_looks_are_fresh(s: &Session) {
    let map = s.view().0.unwrap();
    let limits = map.meta().limits;
    let min_feature = Mu(map.meta().min_feature_mu);
    let pack = development_pack().unwrap();
    let recipe = |b: &BrushRef| pack.brush(b.id.as_str()).filter(|r| r.version == b.version);
    let water = WaterLine::new(Mu(1.5), Mu(0.15)).unwrap();
    let mut seen = 0;
    for id in map.layer(CoreKind::WorldLand).unwrap().nodes.iter().flat_map(|n| n.objects().to_vec()) {
        let object = map.object(id).unwrap();
        let (kind, painted) = painted(s, id);
        let look: &ObjectLook = s.look_of(id).unwrap_or_else(|| panic!("no look for {id:?}"));
        assert_eq!(look.object.generation(), object.generation(), "the look is of the object as it stands");
        assert!(!look.simplified);
        match (kind, &look.drawing) {
            (PaintedKind::Region, Drawing::Region { detailed, water: line, .. }) => {
                let mut outline = Outline::empty();
                for entry in &painted.entries {
                    let r = match &**entry {
                        fantasymapcraft_brush_model::EntryContent::Ribbon(r) => recipe(&r.brush),
                        fantasymapcraft_brush_model::EntryContent::Polygon(_) => None,
                    };
                    outline = apply_entry(&outline, entry, r, min_feature, &limits).unwrap().outline;
                }
                assert_eq!(outline.to_region(), painted.outline.to_region(), "the stored outline is its stack applied afresh");
                let (styles, _) = edge_styles(&painted, recipe).unwrap();
                let fresh = derive_edge(&painted.outline, &styles, Lod::FULL, &limits, &EdgeBudget::default(), None).unwrap();
                assert!(detailed.rings().eq(fresh.rings()), "the edge equals a fresh derivation");
                let fresh_line = water_line(&fresh.region_in(None), &water, &limits, &WaterBudget::default()).unwrap();
                assert_eq!(*line.as_ref().unwrap().line, fresh_line, "the water line equals a fresh derivation");
            }
            (PaintedKind::MarkGroup, Drawing::Ink { paths, .. }) => {
                let brushes = Brushes { packs: &[std::sync::Arc::new(pack.clone())], pinned: &[], edge_lod: Lod::FULL, compose: BooleanBudget::default() };
                let paper = map.paper().map_or(map.meta().seed, |p| p.seed);
                let fresh = mark_group_ink(&painted, &brushes, paper, min_feature, &limits).unwrap();
                assert_eq!(**paths, fresh.paths, "the ink equals a fresh composition");
            }
            (kind, drawing) => panic!("{kind:?} drawn as {drawing:?}"),
        }
        seen += 1;
    }
    assert!(seen > 1);
}

/// What a session came to: its map, its looks, the tails it showed and its counters.
type Outcome = (String, Vec<(ObjectId, ObjectLook)>, Vec<Shown>, WorkTrace);

/// Land (on the square and new), erasing land, and marks of both mark brushes, with the
/// scheduler running on `p` while they are drawn.
fn scenario(p: &dyn Parallel) -> Outcome {
    let mut s = session();
    let land = square(&s);
    let mut tails = Vec::new();
    let (_, t) = draw(&mut s, StrokeTarget::Object(land), "land-rough", Mode::Add, &gesture(60, 230.0, 120.0, 0.0), Some(p));
    tails.extend(t);
    let (island, _) = draw(&mut s, new_land(), "land-rough", Mode::Add, &gesture(50, 400.0, 400.0, 0.1), Some(p));
    let (marks, _) = draw(&mut s, new_marks(), "dry", Mode::Add, &gesture(40, 60.0, 60.0, 0.3), Some(p));
    s.work(p, BUDGET).unwrap();
    let settled = s.settle();
    let (island, marks) = (committed_object(&settled, island), committed_object(&settled, marks));
    draw(&mut s, StrokeTarget::Object(marks), "solid-rough", Mode::Add, &gesture(40, 50.0, 80.0, 0.2), Some(p));
    let (_, t) = draw(&mut s, StrokeTarget::Object(land), "land-rough", Mode::Remove, &gesture(50, 128.0, -10.0, 0.25), Some(p));
    tails.extend(t);
    draw(&mut s, StrokeTarget::Object(island), "land-rough", Mode::Add, &gesture(40, 430.0, 380.0, 0.4), Some(p));
    until_idle(&mut s, p);
    s.settle();
    until_idle(&mut s, p);
    // Deep edits (P1b-T3's commands): the square's stroke under the eraser deleted, the island's
    // first stroke reshaped under the later one, each derived; and two refused (a brush no pack
    // has, and a polygon fill reshaped), which change nothing.
    let r = crate::edit::hook_registry();
    let stroke = |s: &Session, object: ObjectId, index: usize| crate::edit::painted(s, object).entries[index].id().raw();
    let fill = stroke(&s, land, 0);
    let (eraser_under, under) = (stroke(&s, land, 1), stroke(&s, island, 0));
    call(&r, &mut s, "stroke.delete", json!({ "object": land.raw(), "stroke": eraser_under })).unwrap();
    until_idle(&mut s, p);
    call(&r, &mut s, "stroke.reshape", json!({ "object": island.raw(), "stroke": under, "offset": [2.0, 0.0] })).unwrap();
    let unknown = json!({ "object": island.raw(), "stroke": under, "brush": { "id": "no-such-brush", "version": 1 } });
    assert!(call(&r, &mut s, "stroke.restyle", unknown).is_err(), "a brush no pack has");
    assert!(
        call(&r, &mut s, "stroke.reshape", json!({ "object": land.raw(), "stroke": fill, "offset": [2.0, 0.0] })).is_err(),
        "a polygon fill is not reshaped"
    );
    until_idle(&mut s, p);
    assert_looks_are_fresh(&s);
    let looks = s
        .view()
        .0
        .unwrap()
        .layer(CoreKind::WorldLand)
        .unwrap()
        .nodes
        .iter()
        .flat_map(|n| n.objects().to_vec())
        .map(|id| (id, s.look_of(id).unwrap().clone()))
        .collect();
    (s.map().unwrap().semantic_hash().to_string(), looks, tails, s.work_trace())
}

#[test]
fn one_and_many_workers_give_identical_results() {
    let one = scenario(&Threads(1));
    assert!(one.2.iter().any(Option::is_some), "the open land stroke's tail was shown");
    assert!(
        one.1.iter().any(|(_, l)| matches!(l.drawing, Drawing::Ink { .. }))
            && one.1.iter().any(|(_, l)| matches!(&l.drawing, Drawing::Region { water: Some(_), .. }))
    );
    for p in [&Threads(4) as &dyn Parallel, &Backwards] {
        let many = scenario(p);
        assert_eq!(many.0, one.0, "the map");
        // Revisions (generations) are per session; a look is compared by what it was derived from.
        let same = |a: &(ObjectId, ObjectLook), b: &(ObjectId, ObjectLook)| {
            a.0 == b.0 && a.1.object.content() == b.1.object.content() && a.1.drawing == b.1.drawing && a.1.simplified == b.1.simplified
        };
        assert!(many.1.len() == one.1.len() && many.1.iter().zip(&one.1).all(|(a, b)| same(a, b)), "the looks: marks, land edges and water lines");
        assert!(many.2 == one.2, "the tails shown");
        assert_eq!(many.3, one.3, "the counters");
    }
}

#[test]
fn a_stale_result_never_publishes_and_the_later_revision_wins() {
    let r = registry();
    let p = Threads(3);
    let mut s = session();
    let land = square(&s);
    let (island, _) = draw(&mut s, new_land(), "land-rough", Mode::Add, &gesture(50, 400.0, 400.0, 0.1), None);
    let island = committed_object(&s.settle(), island);
    until_idle(&mut s, &p);
    // A stroke on the square waits for its stored result; behind it, an agent's stroke on the
    // island is computed on arrival, so the island's look is due.
    draw(&mut s, StrokeTarget::Object(land), "land-rough", Mode::Add, &gesture(40, 230.0, 60.0, 0.0), None);
    let samples: Vec<Value> = gesture(30, 420.0, 390.0, 0.3).iter().map(|x| json!({ "t_ms": x.t_ms, "x": x.x, "y": x.y, "scale": 0.5 })).collect();
    let params =
        json!({ "target": island.raw(), "brush": { "id": "land-rough", "version": 1 }, "mode": "add", "input": { "device": "mouse", "samples": samples } });
    crate::admit(&r, &mut s, "brush.stroke", params).unwrap();
    let before = s.view().0.unwrap().object(island).unwrap().generation();
    // One call computes both. Publishing the square's stroke rebases the island's behind it, a
    // new revision of the island: the look computed from the one before is dropped, not shown.
    let report = s.work(&p, WorkBudget { max_jobs: 8, backlog: 1024 }).unwrap();
    assert_eq!(report.ran, [0, 1, 1], "{report:?}");
    let after = s.view().0.unwrap().object(island).unwrap().generation();
    assert_ne!(before, after);
    assert_eq!(report.stale, 1, "{report:?}");
    assert!(s.look_of(island).is_none_or(|l| l.object.generation() != before), "a look of the dropped revision is never shown");
    until_idle(&mut s, &p);
    assert_eq!(s.look_of(island).unwrap().object.generation(), after, "the later revision wins");
    s.settle();
    until_idle(&mut s, &p);
    assert_looks_are_fresh(&s);
}

/// [`BrushEvaluator`], counting the stored results it computes.
#[derive(Debug, Default)]
struct Counting(AtomicUsize);

impl StrokeEvaluator for Counting {
    fn versions(&self) -> Vec<(&'static str, u32)> {
        BrushEvaluator.versions()
    }

    fn wet_chain(&self, cx: &StrokeContext<'_>) -> Result<IncrementalChain, ToolError> {
        BrushEvaluator.wet_chain(cx)
    }

    fn paint(&self, kind: PaintedKind, before: Option<&Painted>, ribbon: Ribbon, cx: &StrokeContext<'_>) -> Result<Painting, ToolError> {
        self.0.fetch_add(1, Ordering::Relaxed);
        BrushEvaluator.paint(kind, before, ribbon, cx)
    }
}

/// P1b-M1c (F1): what the scheduler keeps alive is counted once, when it is made, so the calls
/// of `Session::work` while a land stroke is drawn count nothing on the calling thread (each tail
/// result and its worker's edge are counted in the job that made them, here on other threads),
/// however large the coast: only the first, which sets the tail up over the object beneath it.
#[test]
fn the_frames_of_a_land_stroke_count_nothing_the_scheduler_holds() {
    let mut s = session();
    let land = square(&s);
    until_idle(&mut s, &Threads(2));
    let start =
        StrokeStart { target: StrokeTarget::Object(land), brush: brush("land-rough"), mode: Mode::Add, device: Device::Mouse, seed: None, roughness: None };
    let mut stroke = StrokeSession::begin(&mut s, start, &ui()).unwrap();
    let mut per_call = Vec::new();
    for batch in gesture(60, 20.0, 236.0, 0.25).chunks(4) {
        let tail = stroke.push(&mut s, batch).unwrap();
        let before = s.scheduler_counted();
        let report = s.work(&Threads(2), BUDGET).unwrap();
        assert_eq!(report.ran[fantasymapcraft_engine::Class::Open as usize], 1, "the tail ran in every call");
        per_call.push(s.scheduler_counted() - before);
        s.open_tail(TailTag { tx: tail.tx, revision: tail.open().unwrap().revision });
    }
    stroke.seal(&mut s).unwrap();
    assert!(per_call[0] > 0, "setting the tail up counted nothing: {per_call:?}");
    assert!(per_call[1..].iter().all(|&n| n == 0), "the calls after the first counted again what the scheduler holds: {per_call:?}");
}

/// [`BrushEvaluator`], counting the land stored results it was given a cell index for.
#[derive(Debug, Default)]
struct InCells(AtomicUsize);

impl StrokeEvaluator for InCells {
    fn versions(&self) -> Vec<(&'static str, u32)> {
        BrushEvaluator.versions()
    }

    fn wet_chain(&self, cx: &StrokeContext<'_>) -> Result<IncrementalChain, ToolError> {
        BrushEvaluator.wet_chain(cx)
    }

    fn paint(&self, kind: PaintedKind, before: Option<&Painted>, ribbon: Ribbon, cx: &StrokeContext<'_>) -> Result<Painting, ToolError> {
        BrushEvaluator.paint(kind, before, ribbon, cx)
    }

    fn paint_in(
        &self,
        kind: PaintedKind,
        before: Option<&Painted>,
        ribbon: Ribbon,
        cx: &StrokeContext<'_>,
        cells: &mut Option<fantasymapcraft_brush_model::outline::OutlineCells>,
    ) -> Result<Painting, ToolError> {
        if cells.is_some() {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
        BrushEvaluator.paint_in(kind, before, ribbon, cx, cells)
    }
}

/// P1b-M1c (F4): a land stroke whose tail ran commits its stored result in the cell index the
/// tail's worker kept (`region::stack_apply_in`), not over the whole ring, and the map is the one
/// the same strokes give committed without any index (over the whole ring), bit for bit.
#[test]
fn a_land_strokes_stored_result_is_applied_in_the_index_its_tail_kept() {
    let strokes = |s: &mut Session, p: Option<&dyn Parallel>| {
        let land = square(s);
        for i in 0..4 {
            let mode = if i == 2 { Mode::Remove } else { Mode::Add };
            draw(s, StrokeTarget::Object(land), "land-rough", mode, &gesture(30, 20.0 + 11.0 * i as f64, 236.0, 0.25), p);
            s.settle();
        }
    };
    let in_cells = Arc::new(InCells::default());
    let mut s = session().with_stroke_evaluator(in_cells.clone());
    strokes(&mut s, Some(&Threads(2)));
    assert_eq!(in_cells.0.load(Ordering::Relaxed), 4, "each stroke was applied in its tail's index");
    let mut reference = session();
    strokes(&mut reference, None);
    assert_eq!(s.map().unwrap().semantic_hash(), reference.map().unwrap().semantic_hash(), "the cells gave another map than the whole ring");
}

/// Twenty strokes drawn back to back, alternately land on the square and dry marks on new
/// groups, sealed without waiting; their transactions in order.
fn burst(s: &mut Session, counting: Option<&Counting>) -> Vec<TxId> {
    let land = square(s);
    let mut txs = Vec::new();
    for i in 0..20 {
        let f = i as f64;
        let (target, id) = if i % 2 == 0 { (StrokeTarget::Object(land), "land-rough") } else { (new_marks(), "dry") };
        let mode = if i % 6 == 4 { Mode::Remove } else { Mode::Add };
        // Land crosses the square's lower edge; marks lie inside it.
        let samples = if i % 2 == 0 { gesture(30, 20.0 + 11.0 * f, 236.0, 0.25 - f / 80.0) } else { gesture(30, 40.0 + 9.0 * f, 30.0 + 9.0 * f, f / 20.0) };
        let (tx, _) = draw(s, target, id, mode, &samples, None);
        assert_eq!(s.state(tx), Some(TxState::Sealed));
        assert!(s.is_evaluating(tx), "a seal does not wait for the stored result");
        if let Some(c) = counting {
            assert_eq!(c.0.load(Ordering::Relaxed), 0, "nothing was evaluated while the strokes were drawn");
        }
        txs.push(tx);
    }
    txs
}

#[test]
fn a_burst_of_twenty_strokes_commits_in_admission_order_without_waiting() {
    let counting = Arc::new(Counting::default());
    let mut s = session().with_stroke_evaluator(counting.clone());
    let txs = burst(&mut s, Some(&counting));
    assert!(s.commit_ready().is_empty(), "nothing is ready before the workers ran");
    let mut committed = Vec::new();
    let p = Threads(4);
    for _ in 0..200 {
        s.work(&p, WorkBudget::default()).unwrap();
        committed.extend(s.commit_ready());
        if s.pending().count() == 0 {
            break;
        }
    }
    let order: Vec<TxId> = committed.iter().map(Settled::tx).collect();
    assert_eq!(order, txs, "commits follow admission");
    let commands: Vec<u64> = committed.iter().map(|c| if let Settled::Committed(c) = c { c.command.get() } else { panic!("{c:?}") }).collect();
    assert!(commands.windows(2).all(|w| w[1] == w[0] + 1), "{commands:?}");
    assert_eq!(counting.0.load(Ordering::Relaxed), 20, "each stored result was computed once");
    // The same burst committed by `settle` alone, which computes on the session's thread.
    let mut reference = session();
    burst(&mut reference, None);
    reference.settle();
    assert_eq!(s.map().unwrap().semantic_hash(), reference.map().unwrap().semantic_hash());
}

/// `brush.stroke`'s parameters for a Land-rough mouse stroke of `n` samples from (`x`, `y`), a
/// step of (`dx`, `dy`) apart, on `target` or a new land object.
fn land_line(target: Option<ObjectId>, mode: &str, (x, y): (f64, f64), (dx, dy): (f64, f64), n: usize) -> Value {
    let samples: Vec<Value> = (0..n).map(|i| json!({ "t_ms": 8.0 * i as f64, "x": x + dx * i as f64, "y": y + dy * i as f64, "scale": 0.5 })).collect();
    let mut p = json!({ "brush": { "id": "land-rough", "version": 1 }, "mode": mode, "input": { "device": "mouse", "samples": samples } });
    match target {
        Some(id) => p["target"] = json!(id.raw()),
        None => p["new"] = json!({ "kind": "region", "core": "world.land" }),
    }
    p
}

/// Land object `id`'s edge against a fresh derivation of its outline as it stands, drawn without a
/// water line: its rings and validation cache; its stats.
fn assert_land_edge_is_fresh(s: &Session, id: ObjectId, when: &str) -> fantasymapcraft_region::EdgeStats {
    let map = s.view().0.unwrap();
    let pack = development_pack().unwrap();
    let (_, painted) = painted(s, id);
    let look = s.look_of(id).unwrap_or_else(|| panic!("{when}: no look"));
    assert_eq!(look.object.generation(), map.object(id).unwrap().generation(), "{when}: the look is of the object as it stands");
    let Drawing::Region { detailed, water: None, .. } = &look.drawing else { panic!("{when}: {:?}", look.drawing) };
    let (styles, _) = edge_styles(&painted, |b: &BrushRef| pack.brush(b.id.as_str()).filter(|r| r.version == b.version)).unwrap();
    let fresh = derive_edge(&painted.outline, &styles, Lod::FULL, &map.meta().limits, &EdgeBudget::default(), None).unwrap();
    assert!(detailed.rings().eq(fresh.rings()), "{when}: the edge differs from a fresh derivation");
    assert!(detailed.cache == fresh.cache, "{when}: the validation cache differs from a fresh derivation");
    detailed.stats
}

/// Land object `id`'s look against a fresh derivation of its outline as it stands: the edge's
/// rings and validation cache, and the water line; its stats.
fn assert_land_look_is_fresh(s: &Session, id: ObjectId, when: &str) -> fantasymapcraft_region::EdgeStats {
    let map = s.view().0.unwrap();
    let limits = map.meta().limits;
    let pack = development_pack().unwrap();
    let (_, painted) = painted(s, id);
    let look = s.look_of(id).unwrap_or_else(|| panic!("{when}: no look"));
    assert_eq!(look.object.generation(), map.object(id).unwrap().generation(), "{when}: the look is of the object as it stands");
    let Drawing::Region { detailed, water, .. } = &look.drawing else { panic!("{when}: {:?}", look.drawing) };
    let (styles, _) = edge_styles(&painted, |b: &BrushRef| pack.brush(b.id.as_str()).filter(|r| r.version == b.version)).unwrap();
    let fresh = derive_edge(&painted.outline, &styles, Lod::FULL, &limits, &EdgeBudget::default(), None).unwrap();
    assert!(detailed.rings().eq(fresh.rings()), "{when}: the edge differs from a fresh derivation");
    assert!(detailed.cache == fresh.cache, "{when}: the validation cache differs from a fresh derivation");
    let line = water_line(&fresh.region_in(None), &WaterLine::new(Mu(1.5), Mu(0.15)).unwrap(), &limits, &WaterBudget::default()).unwrap();
    assert_eq!(*water.as_ref().unwrap().line, line, "{when}: the water line differs from a fresh one");
    detailed.stats
}

#[test]
fn an_incremental_land_edge_equals_a_fresh_one_at_a_narrow_inlet_through_edits_undo_and_redo() {
    let r = registry();
    let p = Threads(3);
    let mut s = session();
    // A U of three strokes: an inlet 0.3 map units wide, whose facing rough edges validation
    // must reduce.
    let out = call(&r, &mut s, "brush.stroke", land_line(None, "add", (300.0, 300.0), (1.5, 0.0), 60)).unwrap();
    let id = ObjectId::from_raw(out.value["ids"]["object"].as_u64().unwrap()).unwrap();
    call(&r, &mut s, "brush.stroke", land_line(Some(id), "add", (300.0, 320.3), (1.5, 0.0), 60)).unwrap();
    call(&r, &mut s, "brush.stroke", land_line(Some(id), "add", (380.0, 280.0), (0.0, 1.5), 40)).unwrap();
    until_idle(&mut s, &p);
    let first = assert_land_look_is_fresh(&s, id, "the inlet");
    assert!(first.reduced_cells > 0, "the fixture reduces factors at the inlet: {first:?}");
    // Edits in the same area, each derived before the next: closing the inlet's mouth into a
    // narrow lake, and cutting across it.
    let edits = [land_line(Some(id), "add", (304.0, 285.0), (0.0, 1.5), 34), land_line(Some(id), "remove", (340.0, 290.0), (0.4, 1.0), 30)];
    let mut reused = 0;
    let mut reductions = vec![first.reduced_cells];
    for (n, edit) in edits.into_iter().enumerate() {
        call(&r, &mut s, "brush.stroke", edit).unwrap();
        until_idle(&mut s, &p);
        let st = assert_land_look_is_fresh(&s, id, &format!("edit {n}"));
        reused += usize::from(!st.fresh);
        reductions.push(st.reduced_cells);
    }
    for (n, step) in ["history.undo", "history.undo", "history.redo", "history.redo"].into_iter().enumerate() {
        call(&r, &mut s, step, json!({})).unwrap();
        until_idle(&mut s, &p);
        let st = assert_land_look_is_fresh(&s, id, &format!("{step} {n}"));
        reused += usize::from(!st.fresh);
        reductions.push(st.reduced_cells);
    }
    assert!(reused >= 4, "the edge was derived from the previous one's cache: {reused} of 6");
    assert!(reductions.windows(2).any(|w| w[0] != w[1]), "the edits changed the reduced factors: {reductions:?}");
}

#[test]
fn an_incremental_land_edge_equals_a_fresh_one_after_deep_edits_and_settling() {
    // Deep edits (P1b-O5b), then settling through `painted.settle` (P1b-T4): the settle, deep edits
    // over the settled base, and undo and redo across the settle, on one worker and on three.
    use crate::edit::{crossing_strokes, hook, hook_registry};
    for p in [Threads(1), Threads(3)] {
        let r = hook_registry();
        let mut s = session();
        let id = crossing_strokes(&r, &mut s);
        // A far stroke, so that a replay's quantum shifts can land away from the edited body.
        call(&r, &mut s, "brush.stroke", land_line(Some(id), "add", (520.0, 560.0), (1.5, -0.3), 60)).unwrap();
        until_idle(&mut s, &p);
        assert_land_look_is_fresh(&s, id, "the stack");
        let n = crate::edit::painted(&s, id).entries.len();
        let (mut reused, mut apart) = (0, 0);
        let edits = [(1, "delete", 0), (2, "reshape", 3 << 10), (1, "widen", 40), (3, "restyle", 0), (n - 2, "reshape", -(2 << 10)), (0, "delete", 0)];
        for (k, edit, by) in edits {
            let out = hook(&r, &mut s, id, k, edit, by).unwrap();
            apart += usize::from(out.value["changed_areas"].as_u64().unwrap() > 1);
            until_idle(&mut s, &p);
            reused += usize::from(!assert_land_look_is_fresh(&s, id, &format!("{edit} {k}")).fresh);
        }
        for (n, step) in ["history.undo", "history.undo", "history.redo", "history.undo", "history.redo", "history.redo"].into_iter().enumerate() {
            call(&r, &mut s, step, json!({})).unwrap();
            until_idle(&mut s, &p);
            reused += usize::from(!assert_land_look_is_fresh(&s, id, &format!("{step} {n}")).fresh);
        }
        assert!(apart > 0, "a deep edit changed the outline in areas apart");
        assert!(reused >= 10, "the edge was derived from the previous one's cache: {reused} of 12");
        // Settled but the latest three: the owners renamed, the stored outline kept.
        let before = crate::edit::painted(&s, id);
        let out = call(&r, &mut s, "painted.settle", json!({ "object": id.raw(), "keep_latest": 3 })).unwrap();
        assert_eq!(out.value["settled"], json!(before.entries.len() - 3), "{}", out.value);
        until_idle(&mut s, &p);
        after_settle(&s, id);
        assert_land_look_is_fresh(&s, id, "settled");
        // Deep edits over the settled base, then undo and redo across the settle.
        let mut after = 0;
        for (k, edit, by) in [(1, "reshape", 2 << 10), (0, "delete", 0)] {
            hook(&r, &mut s, id, k, edit, by).unwrap();
            until_idle(&mut s, &p);
            after += usize::from(!assert_land_look_is_fresh(&s, id, &format!("settled, {edit} {k}")).fresh);
        }
        for (n, step) in ["history.undo", "history.undo", "history.undo", "history.redo", "history.redo", "history.redo"].into_iter().enumerate() {
            call(&r, &mut s, step, json!({})).unwrap();
            until_idle(&mut s, &p);
            after += usize::from(!assert_land_look_is_fresh(&s, id, &format!("across the settle, {step} {n}")).fresh);
        }
        assert!(after >= 6, "the edge across the settle was derived from the previous one's cache: {after} of 8");
    }
}

/// The land object `id` has a settled base.
fn after_settle(s: &Session, id: ObjectId) {
    assert!(crate::edit::painted(s, id).base.is_some(), "a base after settling");
}

#[test]
fn the_overload_ladder_reaches_simplified_and_recovers() {
    let r = registry();
    let p = Threads(2);
    let mut s = session();
    let land = square(&s);
    // Many objects to draw at once, on one job per call: the backlog outgrows its budget.
    for i in 0..8 {
        let f = f64::from(i);
        for (target, id) in [(json!({ "new": { "kind": "mark_group", "core": "world.land" } }), "dry"), (json!({ "target": land.raw() }), "land-rough")] {
            let samples: Vec<Value> =
                gesture(20, 30.0 + 25.0 * f, 40.0 + 20.0 * f, f / 8.0).iter().map(|x| json!({ "t_ms": x.t_ms, "x": x.x, "y": x.y, "scale": 0.5 })).collect();
            let mut params = json!({ "brush": { "id": id, "version": 1 }, "mode": "add", "input": { "device": "mouse", "samples": samples } });
            if let (Value::Object(p), Value::Object(t)) = (&mut params, target) {
                p.extend(t);
            }
            call(&r, &mut s, "brush.stroke", params).unwrap();
        }
    }
    let tight = WorkBudget { max_jobs: 1, backlog: 2 };
    let mut highest = s.overload();
    let mut simplified_look = false;
    for _ in 0..6 {
        let report = s.work(&p, tight).unwrap();
        highest = highest.max(report.overload);
        simplified_look |=
            s.view().0.unwrap().layer(CoreKind::WorldLand).unwrap().nodes[0].objects().iter().any(|id| s.look_of(*id).is_some_and(|l| l.simplified));
    }
    assert!(highest.is_simplified(), "{highest:?}");
    assert!(highest.notice().unwrap().english().contains("simplified"));
    assert!(simplified_look, "a look was drawn plainer while overloaded");
    assert!(s.work_trace().simplified_calls > 0);
    // With room again the ladder comes down, and every look is derived again in full.
    until_idle(&mut s, &p);
    assert!(!s.overload().is_simplified());
    assert_looks_are_fresh(&s);
}

#[test]
fn brush_stroke_is_ready_for_the_three_brushes_through_cli_and_mcp() {
    let r = registry();
    assert_eq!(r.get("brush.stroke").unwrap().status, Status::Ready);
    let samples: Vec<Value> = gesture(40, 30.0, 300.0, 0.1).iter().map(|x| json!({ "t_ms": x.t_ms, "x": x.x, "y": x.y, "scale": 0.5 })).collect();
    for (id, kind) in [("solid-rough", "mark_group"), ("dry", "mark_group"), ("land-rough", "region")] {
        let params = json!({ "new": { "kind": kind, "core": "world.land" }, "brush": { "id": id, "version": 1 }, "mode": "add", "input": { "device": "mouse", "samples": samples } });
        let mut cli = session();
        let out = call_text(&r, &mut cli, "brush.stroke", &params.to_string()).unwrap();
        let mut mcp = session();
        let agent = call(&r, &mut mcp, "brush.stroke", params).unwrap();
        for (s, out) in [(&mut cli, out), (&mut mcp, agent)] {
            assert_eq!(out.status, Status::Ready, "{id}");
            assert_eq!(out.value["changes"][0]["change"], "created", "{id}: {}", out.value);
            let object = ObjectId::from_raw(out.value["ids"]["object"].as_u64().unwrap()).unwrap();
            let (k, painted) = painted(s, object);
            assert_eq!(k == PaintedKind::Region, kind == "region");
            assert_eq!(painted.outline.is_empty(), kind != "region", "land has an outline, marks none");
            until_idle(s, &Threads(2));
            assert!(!matches!(s.look_of(object).unwrap().drawing, Drawing::Refused { .. }), "{id} is drawn");
            // The preview draws it with its brush: nothing is reported undrawn.
            let preview = call(&r, s, "render.preview", json!({ "max_side": 64 })).unwrap();
            let notices: Vec<String> = preview.notices.iter().map(|m| m.english()).collect();
            assert!(notices.iter().all(|n| !n.contains("not drawn") && !n.contains("plain")), "{id}: {notices:?}");
        }
    }
}

/// A land object of `n` × `n` small square islands, one polygon fill owning every edge.
fn archipelago(n: i64) -> fantasymapcraft_doc::ObjectContent {
    use fantasymapcraft_brush_model::outline::OwnerInterval;
    use fantasymapcraft_brush_model::{Entry, Owner, OwnerSpan, PolygonEntry};
    use fantasymapcraft_geom::{GridPoint, MultiPolygon, Polygon, Ring};
    let limits = fantasymapcraft_base::Limits::default();
    let (side, pitch) = (2 << 10, 4 << 10);
    let polygons: Vec<Polygon> = (0..n * n)
        .map(|k| {
            let (x, y) = (-(n * pitch) / 2 + (k % n) * pitch, -(n * pitch) / 2 + (k / n) * pitch);
            let ring = Ring::new([(x, y), (x + side, y), (x + side, y + side), (x, y + side)].map(|(x, y)| GridPoint::new(x, y)), &limits).unwrap();
            Polygon::new(ring, [])
        })
        .collect();
    let body = MultiPolygon::new(polygons);
    let entry = ObjectId::from_raw(900_000).unwrap();
    let mut segment = 0u32;
    let spans = body
        .rings()
        .map(|r| {
            r.points()
                .iter()
                .map(|&from| {
                    segment += 1;
                    OwnerSpan { from, interval: OwnerInterval { owner: Owner::Entry(entry), segment: segment - 1, t: [0.0, 1.0] } }
                })
                .collect()
        })
        .collect();
    let outline = Outline::new(body.clone(), spans).unwrap();
    let fill = PolygonEntry { id: entry, brush: brush("land.fill"), seed: fantasymapcraft_base::Seed(3), mode: Mode::Add, body, tips: None };
    let painted = Painted { base: None, entries: vec![Entry::polygon(fill).unwrap()], outline };
    fantasymapcraft_doc::ObjectContent::new("Archipelago", Payload::Painted { kind: PaintedKind::Region, painted })
}

/// A stroke whose records would pass the session's edit limit is refused with the reason when it
/// is staged, inline or by the scheduler, and nothing is applied. Since P1b-D3b a stroke on an
/// existing object writes the chunks it changed, not the object, so the limit here is below what
/// one stroke's chunk patch takes (the edit's header and a few hundred bytes), on an object past
/// one journal record; the default, a group's payload, is refused by the same check.
#[test]
fn land_past_the_edit_limit_is_refused_with_the_reason_on_both_routes() {
    let r = registry();
    let mut bk = fantasymapcraft_doc::Bookkeeping::default();
    let map = crate::new_map(MapKind::World, &mut bk);
    let content = archipelago(200);
    assert!(serde_json::to_vec(&content).unwrap().len() > fantasymapcraft_journal::MAX_PAYLOAD, "the object is past one record");
    let limit = fantasymapcraft_engine::EDIT_HEADER + 256;
    let (map, coast) = crate::add(&map, CoreKind::WorldLand, content, &mut bk);
    let mut s =
        Session::with_map(map, Some(development(MapKind::World).unwrap())).unwrap().with_packs([development_pack().unwrap()]).with_edit_limit(limit).unwrap();
    let before = s.map().unwrap().semantic_hash();
    let samples: Vec<Value> = gesture(20, 10.0, 10.0, 0.1).iter().map(|x| json!({ "t_ms": x.t_ms, "x": x.x, "y": x.y, "scale": 0.5 })).collect();
    let params =
        json!({ "target": coast.raw(), "brush": { "id": "land-rough", "version": 1 }, "mode": "add", "input": { "device": "mouse", "samples": samples } });
    let too_large = |e: &ToolError| fantasymapcraft_base::Explain::message(e).english().contains("too large to store in one edit");
    let e = call(&r, &mut s, "brush.stroke", params).unwrap_err();
    assert!(too_large(&e.error), "{:?}", e.error);
    // Painted by hand: the stroke fails at its commit, with the same reason.
    let (tx, _) = draw(&mut s, StrokeTarget::Object(coast), "land-rough", Mode::Add, &gesture(20, 10.0, 10.0, 0.1), None);
    let settled = s.settle();
    assert!(matches!(settled.as_slice(), [Settled::Failed { tx: t, error }] if *t == tx && too_large(error)), "{settled:?}");
    assert_eq!(s.map().unwrap().semantic_hash(), before, "nothing applied");
}

/// Whether every part of `a` lies in `b`.
fn covers(b: &fantasymapcraft_geom::MultiPolygon, a: &fantasymapcraft_geom::MultiPolygon) -> bool {
    use fantasymapcraft_geom::{BoolOp, boolean};
    boolean(a, b, BoolOp::Difference, &fantasymapcraft_base::Limits::default(), &BooleanBudget::default()).unwrap().is_empty()
}

#[test]
fn an_open_tail_is_recomputed_when_the_land_beneath_it_changes_with_no_new_samples() {
    let p = Threads(2);
    let mut s = session();
    let land = square(&s);
    // Stroke A, sealed on the square, waits for its stored result.
    let (a, _) = draw(&mut s, StrokeTarget::Object(land), "land-rough", Mode::Add, &gesture(40, 230.0, 60.0, 0.0), None);
    assert!(s.is_evaluating(a));
    // Stroke B, open on the same square, elsewhere on it.
    let start =
        StrokeStart { target: StrokeTarget::Object(land), brush: brush("land-rough"), mode: Mode::Add, device: Device::Mouse, seed: None, roughness: None };
    let mut b = StrokeSession::begin(&mut s, start, &ui()).unwrap();
    let mut tag = None;
    for chunk in gesture(30, 40.0, 150.0, 0.25).chunks(6) {
        let out = b.push(&mut s, chunk).unwrap();
        tag = Some(TailTag { tx: out.tx, revision: out.open().unwrap().revision });
    }
    let tag = tag.unwrap();
    // One call computes B's tail over the square without A, then publishes A's outline.
    let report = s.work(&p, WorkBudget { max_jobs: 8, backlog: 1024 }).unwrap();
    assert_eq!(report.ran[..2], [1, 1], "{report:?}");
    assert!(!s.is_evaluating(a));
    let after_a = painted(&s, land).1.outline.to_region();
    // The tail over the outline as it was is never shown again; with no new sample, the next call
    // computes it over the outline as it is.
    let shown = s.open_tail(tag);
    assert!(shown.as_ref().is_none_or(|(_, t)| covers(&t.outline.to_region(), &after_a)), "a tail over the old outline is shown");
    s.work(&p, WorkBudget { max_jobs: 8, backlog: 1024 }).unwrap();
    let (_, t) = s.open_tail(tag).expect("the tail is computed again");
    assert!(covers(&t.outline.to_region(), &after_a), "the tail is over the outline with A");
    b.cancel(&mut s).unwrap();
}

/// CO2 plan §2.1, Codex verify of CO2a a1: an open tail made before the packs changed is never
/// shown after, even before the next [`Session::work`]: its base's other strokes' edges were made
/// with the recipes then resolved. The next call computes it again.
#[test]
fn an_open_tail_made_before_the_packs_changed_is_not_shown_after() {
    let p = Threads(2);
    let mut s = session();
    let land = square(&s);
    let start =
        StrokeStart { target: StrokeTarget::Object(land), brush: brush("land-rough"), mode: Mode::Add, device: Device::Mouse, seed: None, roughness: None };
    let mut b = StrokeSession::begin(&mut s, start, &ui()).unwrap();
    let mut tag = None;
    for chunk in gesture(30, 40.0, 150.0, 0.25).chunks(6) {
        let out = b.push(&mut s, chunk).unwrap();
        tag = Some(TailTag { tx: out.tx, revision: out.open().unwrap().revision });
    }
    let tag = tag.unwrap();
    s.work(&p, WorkBudget { max_jobs: 8, backlog: 1024 }).unwrap();
    assert!(s.open_tail(tag).is_some(), "the tail is computed");
    // Another pack loaded: the brush inputs change, the open stroke goes on.
    let mut s = s.with_packs([crate::test_pack(), development_pack().unwrap(), land_pack("steady", "land-steady", 40.0)]);
    assert!(s.open_tail(tag).is_none(), "a tail of the inputs before is shown");
    s.work(&p, WorkBudget { max_jobs: 8, backlog: 1024 }).unwrap();
    assert!(s.open_tail(tag).is_some(), "the tail is computed again");
    b.cancel(&mut s).unwrap();
}

/// `brush.stroke`'s parameters for a Dry mouse stroke along [`gesture`], on `target` or a new
/// mark group.
fn dry(target: Option<ObjectId>, mode: &str, samples: &[Sample]) -> Value {
    let samples: Vec<Value> = samples.iter().map(|x| json!({ "t_ms": x.t_ms, "x": x.x, "y": x.y, "scale": 0.5 })).collect();
    let mut p = json!({ "brush": { "id": "dry", "version": 1 }, "mode": mode, "input": { "device": "mouse", "samples": samples } });
    match target {
        Some(id) => p["target"] = json!(id.raw()),
        None => p["new"] = json!({ "kind": "mark_group", "core": "world.land" }),
    }
    p
}

fn object_of(out: &fantasymapcraft_engine::Outcome) -> ObjectId {
    ObjectId::from_raw(out.value["ids"]["object"].as_u64().unwrap()).unwrap()
}

/// Twelve textured mark groups in `s`, in id order.
fn groups(s: &mut Session) -> Vec<ObjectId> {
    let r = registry();
    (0..12).map(|i| object_of(&call(&r, s, "brush.stroke", dry(None, "add", &gesture(40, 20.0 + 15.0 * f64::from(i), 40.0, 0.1))).unwrap())).collect()
}

#[test]
fn evicted_looks_say_so_and_are_derived_again_only_on_demand_when_they_fit() {
    use fantasymapcraft_engine::{LookState, MemoryLimits};
    let p = Threads(2);
    let mut s = session();
    let ids = groups(&mut s);
    until_idle(&mut s, &p);
    assert!(ids.iter().all(|id| s.look_state(*id) == Some(LookState::Ready)));
    let all = s.memory().derived;
    // Room for about a third of them: the oldest are evicted, and each says so.
    let roomy = s.memory_limits();
    let tight = MemoryLimits { derived_cap: all / 3, ..roomy };
    s.set_memory_limits(tight).unwrap();
    until_idle(&mut s, &p);
    assert!(s.memory().derived <= tight.derived_cap, "{} > {}", s.memory().derived, tight.derived_cap);
    let evicted: Vec<ObjectId> = ids.iter().copied().filter(|id| s.look_state(*id) == Some(LookState::Evicted)).collect();
    assert!(!evicted.is_empty() && evicted.iter().all(|id| s.look_of(*id).is_none()));
    // At rest: nothing is derived again, demanded or not, while there is no room.
    let (shown, hidden) = (evicted[0], *evicted.last().unwrap());
    s.request_looks([shown]);
    let again = s.work(&p, WorkBudget::default()).unwrap();
    assert_eq!(again.ran, [0, 0, 0], "no rebuild without room");
    assert_eq!(s.look_state(shown), Some(LookState::Evicted), "the state says why it is not drawn");
    // Room again: the demanded one is derived, the others stay evicted until they change.
    s.set_memory_limits(roomy).unwrap();
    until_idle(&mut s, &p);
    assert_eq!(s.look_state(shown), Some(LookState::Ready));
    assert!(s.look_of(shown).is_some_and(|l| matches!(l.drawing, Drawing::Ink { .. })));
    if hidden != shown {
        assert_eq!(s.look_state(hidden), Some(LookState::Evicted), "no eager rebuild of an undemanded look");
    }
    // A change brings an evicted one back, demanded or not.
    call(&registry(), &mut s, "brush.stroke", dry(Some(hidden), "add", &gesture(10, 30.0, 90.0, 0.0))).unwrap();
    until_idle(&mut s, &p);
    assert_eq!(s.look_state(hidden), Some(LookState::Ready));
}

/// With other packs a look is another, so one evicted for want of room is due again without being asked for, though its object is as it
/// was; the same packs again are no reason.
#[test]
fn evicted_looks_are_due_again_with_other_packs() {
    use fantasymapcraft_engine::{LookState, MemoryLimits};
    let p = Threads(2);
    let mut s = session();
    let ids = groups(&mut s);
    until_idle(&mut s, &p);
    let roomy = s.memory_limits();
    s.set_memory_limits(MemoryLimits { derived_cap: 1, ..roomy }).unwrap();
    until_idle(&mut s, &p);
    s.set_memory_limits(roomy).unwrap();
    let all = |s: &Session, state: LookState| ids.iter().all(|id| s.look_state(*id) == Some(state));
    let ours = s.packs().to_vec();
    s.set_packs(ours.iter().cloned()).unwrap();
    until_idle(&mut s, &p);
    assert!(all(&s, LookState::Evicted));
    let more = fantasymapcraft_engine::looks::shores_pack().unwrap();
    assert!(ours.iter().all(|p| p.key() != more.key()));
    s.set_packs(ours.iter().cloned().chain([std::sync::Arc::new(more)])).unwrap();
    until_idle(&mut s, &p);
    assert!(all(&s, LookState::Ready));
    // One there is of the packs before is not told as the look with these.
    s.set_packs(ours).unwrap();
    assert!(all(&s, LookState::Stale) && ids.iter().all(|id| s.look_of(*id).is_some()));
    until_idle(&mut s, &p);
    assert!(all(&s, LookState::Ready));
}

#[test]
fn looks_give_way_to_surfaces() {
    use fantasymapcraft_engine::LookState;
    let p = Threads(2);
    let mut s = session();
    let ids = groups(&mut s);
    until_idle(&mut s, &p);
    let before = s.measure_memory().accounts;
    let all = before.derived;
    assert!(all > 0 && ids.iter().all(|id| s.look_state(*id) == Some(LookState::Ready)));
    // Surfaces that leave the looks about a third of what they hold, and history all of its own.
    let surfaces = s.memory_limits().budget - (before.held() - all) - all / 3;
    s.set_surface_bytes(surfaces);
    let report = s.measure_memory();
    assert!(report.dropped.is_empty(), "history fits beside the surfaces");
    assert_eq!(report.accounts.history, before.history);
    assert_eq!(report.accounts.surfaces, surfaces, "the surfaces are never evicted");
    assert!(s.memory().derived <= all / 3, "the looks give way: {} > {}", s.memory().derived, all / 3);
    assert!(ids.iter().any(|id| s.look_state(*id) == Some(LookState::Evicted)), "and say so");
}

#[test]
fn an_open_tail_without_room_pauses_says_simplified_and_recovers_when_room_returns() {
    use fantasymapcraft_engine::MemoryLimits;
    let p = Threads(2);
    let mut s = session();
    let land = square(&s);
    until_idle(&mut s, &p);
    let roomy = s.memory_limits();
    let tight = MemoryLimits { derived_cap: 64 << 10, ..roomy };
    s.set_memory_limits(tight).unwrap();
    let start =
        StrokeStart { target: StrokeTarget::Object(land), brush: brush("land-rough"), mode: Mode::Add, device: Device::Mouse, seed: None, roughness: None };
    let mut stroke = StrokeSession::begin(&mut s, start, &ui()).unwrap();
    let mut tag = None;
    for chunk in gesture(30, 230.0, 120.0, 0.0).chunks(6) {
        let out = stroke.push(&mut s, chunk).unwrap();
        tag = Some(TailTag { tx: out.tx, revision: out.open().unwrap().revision });
        s.work(&p, WorkBudget::default()).unwrap();
        assert!(s.memory().derived <= tight.derived_cap, "within the cap: {}", s.memory().derived);
        assert!(s.open_tail(tag.unwrap()).is_none(), "the tail is paused: drawn by its plain edge");
        assert!(s.overload().notice().is_some_and(|m| m.english().contains("simplified")), "and said so");
    }
    assert!(s.work_trace().paused > 0);
    // Room again: the tail is computed, and the ladder comes down.
    s.set_memory_limits(roomy).unwrap();
    s.work(&p, WorkBudget::default()).unwrap();
    assert!(s.open_tail(tag.unwrap()).is_some(), "the tail resumes with no new sample");
    for _ in 0..8 {
        s.work(&p, WorkBudget::default()).unwrap();
    }
    assert!(!s.overload().is_simplified());
    assert!(s.memory().derived <= roomy.derived_cap);
    stroke.cancel(&mut s).unwrap();
}

#[test]
fn an_open_land_tail_is_charged_and_holds_at_most_two_results_without_a_display() {
    let p = Threads(2);
    let mut s = session();
    let land = square(&s);
    until_idle(&mut s, &p);
    let looks = s.memory().derived;
    let start =
        StrokeStart { target: StrokeTarget::Object(land), brush: brush("land-rough"), mode: Mode::Add, device: Device::Mouse, seed: None, roughness: None };
    let mut stroke = StrokeSession::begin(&mut s, start, &ui()).unwrap();
    // Drawn, and computed after every batch, with nothing ever shown.
    for chunk in gesture(30, 230.0, 120.0, 0.0).chunks(6) {
        stroke.push(&mut s, chunk).unwrap();
        s.work(&p, WorkBudget::default()).unwrap();
    }
    assert!(s.memory().derived > looks, "the open tail is charged: {} vs {looks}", s.memory().derived);
    // The pen held still: every empty batch is a new revision, computed, still never shown. The
    // worker is charged what it holds (#74), whose buffers may still grow by capacity: what is
    // kept beside it is what must not grow.
    let mut still = |n: usize, s: &mut Session| {
        let (mut beside, mut worker) = (0, 0);
        for _ in 0..n {
            stroke.push(s, &[]).unwrap();
            let report = s.work(&p, WorkBudget::default()).unwrap();
            assert_eq!(report.ran[0], 1, "each revision is computed");
            beside = s.memory().derived - report.open_worker;
            worker = report.open_worker;
        }
        (beside, worker)
    };
    let (settled, worker_settled) = still(4, &mut s);
    let (later, worker_later) = still(40, &mut s);
    assert!(later <= settled, "undisplayed results are not kept: {later} after 40 more, {settled} before");
    // And the worker itself, under a still pen, grows at most by a buffer's capacity once.
    assert!(worker_later <= worker_settled + 4096, "the worker grows under a still pen: {worker_later} after 40 more, {worker_settled} before");
    stroke.cancel(&mut s).unwrap();
}

#[test]
fn a_fully_erased_group_stays_empty_when_simplified_and_after_recovery() {
    let r = registry();
    let p = Threads(2);
    let mut s = session();
    // Other groups to draw, so the backlog outgrows a tight budget; the erased group last.
    groups(&mut s);
    let path = gesture(40, 60.0, 120.0, 0.05);
    let erased = object_of(&call(&r, &mut s, "brush.stroke", dry(None, "add", &path)).unwrap());
    call(&r, &mut s, "brush.stroke", dry(Some(erased), "remove", &path)).unwrap();
    let tight = WorkBudget { max_jobs: 1, backlog: 2 };
    let mut simplified = None;
    for _ in 0..40 {
        s.work(&p, tight).unwrap();
        if let Some(l) = s.look_of(erased).filter(|l| l.simplified) {
            simplified = Some(l.drawing.clone());
            break;
        }
    }
    let Some(Drawing::Bodies { body }) = simplified else { panic!("the erased group was not drawn simplified: {simplified:?}") };
    assert!(body.is_empty(), "the eraser is kept in the simplified drawing");
    until_idle(&mut s, &p);
    let look = s.look_of(erased).unwrap();
    assert!(!look.simplified);
    let Drawing::Ink { paths, .. } = &look.drawing else { panic!("{:?}", look.drawing) };
    assert!(paths.iter().all(|p| p.shape.is_empty()), "the full drawing is empty too");
}

#[test]
fn a_stale_look_does_not_charge_the_old_object_history_already_holds() {
    let r = registry();
    let p = Threads(2);
    let mut bk = fantasymapcraft_doc::Bookkeeping::default();
    let map = crate::new_map(MapKind::World, &mut bk);
    let (map, coast) = crate::add(&map, CoreKind::WorldLand, archipelago(30), &mut bk);
    let mut s = Session::with_map(map, Some(development(MapKind::World).unwrap())).unwrap().with_packs([development_pack().unwrap()]);
    until_idle(&mut s, &p);
    let before = s.measure_memory().accounts.derived;
    let old = Arc::clone(s.map().unwrap().object(coast).unwrap());
    // An edit commits: history keeps the old object, and the look, not derived again yet, too.
    let samples: Vec<Value> = gesture(10, 10.0, 10.0, 0.1).iter().map(|x| json!({ "t_ms": x.t_ms, "x": x.x, "y": x.y, "scale": 0.5 })).collect();
    call(
        &r,
        &mut s,
        "brush.stroke",
        json!({ "target": coast.raw(), "brush": { "id": "land-rough", "version": 1 }, "mode": "add", "input": { "device": "mouse", "samples": samples } }),
    )
    .unwrap();
    assert!(!Arc::ptr_eq(&old, s.map().unwrap().object(coast).unwrap()));
    assert_eq!(s.look_state(coast), Some(fantasymapcraft_engine::LookState::Stale));
    let after = s.measure_memory().accounts.derived;
    // The object (its node, outline index and chunks) is far larger than its look's drawing:
    // charged to the scheduler, it would show.
    let old_bytes = crate::object_bytes(&old);
    assert!(before < old_bytes, "the current object is the map's: {before} vs {old_bytes}");
    assert!(after < old_bytes, "the old object is history's: {after} vs {old_bytes}");
}

/// A Land-rough stroke open on the square, fed `batches` of a long gesture with the scheduler
/// run after each; the pen then held still until its newest revision is computed.
fn open_land(s: &mut Session, p: &dyn Parallel, batch: usize) -> (StrokeSession, TailTag) {
    let land = square(s);
    let start =
        StrokeStart { target: StrokeTarget::Object(land), brush: brush("land-rough"), mode: Mode::Add, device: Device::Mouse, seed: None, roughness: None };
    let mut stroke = StrokeSession::begin(s, start, &ui()).unwrap();
    let mut tag = None;
    for chunk in gesture(120, 230.0, 120.0, 0.05).chunks(batch) {
        let out = stroke.push(s, chunk).unwrap();
        tag = Some(TailTag { tx: out.tx, revision: out.open().unwrap().revision });
        s.work(p, WorkBudget::default()).unwrap();
    }
    s.work(p, WorkBudget::default()).unwrap();
    (stroke, tag.unwrap())
}

#[test]
fn the_tail_workers_charge_grows_with_the_stroke_it_has_been_fed() {
    let p = Threads(1);
    // The same stroke fed in many batches (its worker made at the first) and in one; the
    // worker's own charge after each call.
    let worker = |batch: usize| {
        let mut s = session();
        until_idle(&mut s, &p);
        let land = square(&s);
        let start =
            StrokeStart { target: StrokeTarget::Object(land), brush: brush("land-rough"), mode: Mode::Add, device: Device::Mouse, seed: None, roughness: None };
        let mut stroke = StrokeSession::begin(&mut s, start, &ui()).unwrap();
        let mut charges = Vec::new();
        for chunk in gesture(120, 230.0, 120.0, 0.05).chunks(batch) {
            stroke.push(&mut s, chunk).unwrap();
            charges.push(s.work(&p, WorkBudget::default()).unwrap().open_worker);
        }
        stroke.cancel(&mut s).unwrap();
        charges
    };
    let (grown, whole) = (worker(6), worker(120));
    assert!(grown.windows(2).all(|w| w[0] <= w[1]) && grown.first() < grown.last(), "it grows: {grown:?}");
    // It is charged what it holds (#74): fed in batches, at least what one made for the whole stroke
    // holds (the same last result's cache and preview; buffers only grow), and among it the cell
    // index of the land its preview edits (P1b-O4b).
    assert!(grown.last() >= whole.last(), "fed in batches it holds less: {grown:?} against {whole:?}");
    assert!(grown.last().zip(whole.last()).is_some_and(|(g, w)| *g <= 2 * w), "fed in batches it holds more than twice as much: {grown:?} against {whole:?}");
    let s = session();
    let (_, square_painted) = painted(&s, square(&s));
    let index = fantasymapcraft_region::region_cells(&square_painted.outline, &fantasymapcraft_base::Limits::default()).unwrap().heap_bytes();
    assert!(whole.last().is_some_and(|&w| w >= index), "the worker's cell index is charged: {whole:?} against {index}");
}

#[test]
fn a_computed_tail_pauses_when_the_room_shrinks_under_a_still_pen_and_resumes() {
    use fantasymapcraft_engine::MemoryLimits;
    let p = Threads(2);
    let mut s = session();
    until_idle(&mut s, &p);
    let (stroke, tag) = open_land(&mut s, &p, 6);
    assert!(s.open_tail(tag).is_some(), "computed with room");
    let roomy = s.memory_limits();
    let tight = MemoryLimits { derived_cap: 64 << 10, ..roomy };
    s.set_memory_limits(tight).unwrap();
    // No new sample: the worker and results it holds no longer fit, so they are released.
    s.work(&p, WorkBudget::default()).unwrap();
    assert!(s.memory().derived <= tight.derived_cap, "{} > {}", s.memory().derived, tight.derived_cap);
    assert!(s.open_tail(tag).is_none() && s.overload().notice().is_some());
    s.set_memory_limits(roomy).unwrap();
    s.work(&p, WorkBudget::default()).unwrap();
    assert!(s.open_tail(tag).is_some(), "resumed from the revision fed, with no new sample");
    stroke.cancel(&mut s).unwrap();
}

#[test]
fn a_sealed_stroke_whose_reservation_does_not_fit_stays_pending_until_room_or_its_commit() {
    use fantasymapcraft_engine::MemoryLimits;
    let p = Threads(2);
    let mut s = session();
    let land = square(&s);
    until_idle(&mut s, &p);
    let roomy = s.memory_limits();
    s.set_memory_limits(MemoryLimits { derived_cap: 16 << 10, ..roomy }).unwrap();
    let (a, _) = draw(&mut s, StrokeTarget::Object(land), "land-rough", Mode::Add, &gesture(40, 230.0, 60.0, 0.0), None);
    let (b, _) = draw(&mut s, new_marks(), "dry", Mode::Add, &gesture(40, 60.0, 60.0, 0.3), None);
    let report = s.work(&p, WorkBudget::default()).unwrap();
    assert_eq!(report.ran[1], 0, "no stored result starts past the room");
    assert!(s.is_evaluating(a) && s.is_evaluating(b) && s.commit_ready().is_empty());
    assert!(s.overload().notice().is_some(), "said so");
    // Room again: computed by the workers and committed in order.
    s.set_memory_limits(roomy).unwrap();
    for _ in 0..4 {
        s.work(&p, WorkBudget::default()).unwrap();
    }
    let order: Vec<TxId> = s.commit_ready().iter().map(Settled::tx).collect();
    assert_eq!(order, vec![a, b]);
}

#[test]
fn evicting_a_look_whose_object_the_open_tail_holds_keeps_the_charge_exact() {
    use fantasymapcraft_engine::MemoryLimits;
    let p = Threads(2);
    let mut s = session();
    until_idle(&mut s, &p);
    let land = square(&s);
    let (stroke, _) = open_land(&mut s, &p, 6);
    assert_eq!(s.look_state(land), Some(fantasymapcraft_engine::LookState::Ready));
    // Room for everything but the square's look, which shares the square with the open tail.
    let all = s.memory().derived;
    s.set_memory_limits(MemoryLimits { derived_cap: all - 1, ..s.memory_limits() }).unwrap();
    s.work(&p, WorkBudget::default()).unwrap();
    assert_eq!(s.look_state(land), Some(fantasymapcraft_engine::LookState::Evicted));
    // Right after the eviction, before anything counts afresh: the square, still held by the
    // tail, is still charged.
    assert_eq!(s.memory().derived, s.scheduler_charge(), "the eviction took away what the tail still holds");
    stroke.cancel(&mut s).unwrap();
}

#[test]
fn a_demanded_look_recovers_after_every_one_of_many_evictions() {
    use fantasymapcraft_engine::{LookState, MemoryLimits};
    let p = Threads(2);
    let mut s = session();
    let ids = groups(&mut s);
    until_idle(&mut s, &p);
    let roomy = s.memory_limits();
    // No room for any look.
    let tight = MemoryLimits { derived_cap: 1, ..roomy };
    let shown = ids[0];
    s.request_looks([shown]);
    for cycle in 0..5 {
        s.set_memory_limits(tight).unwrap();
        until_idle(&mut s, &p);
        assert_eq!(s.look_state(shown), Some(LookState::Evicted), "cycle {cycle}: evicted");
        s.set_memory_limits(roomy).unwrap();
        until_idle(&mut s, &p);
        assert_eq!(s.look_state(shown), Some(LookState::Ready), "cycle {cycle}: it comes back");
    }
}

#[test]
fn a_new_land_tails_charge_follows_its_provisional_tail_before_anything_is_stable() {
    let p = Threads(1);
    // One fast first batch: nothing of the chain is stable yet, all of it is the provisional
    // tail; short, then long.
    let charge = |reach: f64| {
        let mut s = session();
        until_idle(&mut s, &p);
        let base = s.memory().derived;
        let start = StrokeStart { target: new_land(), brush: brush("land-rough"), mode: Mode::Add, device: Device::Mouse, seed: None, roughness: None };
        let mut stroke = StrokeSession::begin(&mut s, start, &ui()).unwrap();
        let samples: Vec<Sample> = (0..4)
            .map(|i| {
                let t = f64::from(i);
                Sample { t_ms: 8.0 * t, x: 400.0 + reach * t / 3.0, y: 400.0, scale: 0.5, pressure: None, tilt: None, twist: None, tool: Tool::Mouse }
            })
            .collect();
        let out = stroke.push(&mut s, &samples).unwrap();
        assert!(out.open().unwrap().stable.is_empty(), "nothing stable yet");
        s.work(&p, WorkBudget::default()).unwrap();
        let charged = s.memory().derived - base;
        stroke.cancel(&mut s).unwrap();
        charged
    };
    let (short, long) = (charge(5.0), charge(300.0));
    assert!(long > short * 2, "the provisional tail is reserved for: {long} vs {short}");
}

/// [`session`] with its land square's west side a fine zigzag of `n` vertices, far from the
/// strokes of [`open_land`]: an outline whose vertices, not its length, make it large.
fn dense_session(n: i64) -> Session {
    use fantasymapcraft_geom::{GridPoint, MultiPolygon, Polygon, Ring};
    let limits = fantasymapcraft_base::Limits::default();
    let side = 256 << 10;
    let mut points = vec![GridPoint::new(0, 0), GridPoint::new(side, 0), GridPoint::new(side, side), GridPoint::new(0, side)];
    points.extend((1..n).map(|i| GridPoint::new(if i % 2 == 0 { 0 } else { -8 }, side - side * i / n)));
    filled_session(MultiPolygon::new([Polygon::new(Ring::new(points, &limits).unwrap(), [])]), None)
}

/// A World session whose one land object is a polygon fill of `body`, its coast in `tips`.
fn filled_session(body: fantasymapcraft_geom::MultiPolygon, tips: Option<fantasymapcraft_brush_model::Tips>) -> Session {
    use fantasymapcraft_brush_model::outline::OwnerInterval;
    use fantasymapcraft_brush_model::{Entry, Owner, OwnerSpan, PolygonEntry};
    let mut bk = fantasymapcraft_doc::Bookkeeping::default();
    let map = crate::new_map(MapKind::World, &mut bk);
    let entry = bk.ids.allocate().unwrap();
    let spans = body
        .rings()
        .map(|r| {
            r.points()
                .iter()
                .enumerate()
                .map(|(i, &from)| OwnerSpan { from, interval: OwnerInterval { owner: Owner::Entry(entry), segment: i as u32, t: [0.0, 1.0] } })
                .collect()
        })
        .collect();
    let outline = Outline::new(body.clone(), spans).unwrap();
    let fill = PolygonEntry { id: entry, brush: brush("land.fill"), seed: fantasymapcraft_base::Seed(9), mode: Mode::Add, body, tips };
    let painted = Painted { base: None, entries: vec![Entry::polygon(fill).unwrap()], outline };
    let content = fantasymapcraft_doc::ObjectContent::new("Area", Payload::Painted { kind: PaintedKind::Region, painted });
    let (map, _) = crate::add(&map, CoreKind::WorldLand, content, &mut bk);
    Session::with_map(map, Some(development(MapKind::World).unwrap())).unwrap().with_packs([crate::test_pack(), development_pack().unwrap()])
}

#[test]
fn a_demanded_look_comes_back_when_a_cancelled_stroke_frees_its_room() {
    use fantasymapcraft_engine::{LookState, MemoryLimits};
    let p = Threads(2);
    // The tail is charged what its worker holds (#74), its land's cell index among it: land of many
    // vertices, so that the room the tail takes is more than the look's reservation.
    let mut s = dense_session(4096);
    until_idle(&mut s, &p);
    let land = square(&s);
    s.request_looks([land]);
    // An open stroke whose tail leaves no room for the square's look, which is evicted.
    let (stroke, _) = open_land(&mut s, &p, 6);
    let all = s.memory().derived;
    s.set_memory_limits(MemoryLimits { derived_cap: all - 1, ..s.memory_limits() }).unwrap();
    s.work(&p, WorkBudget::default()).unwrap();
    assert_eq!(s.look_state(land), Some(LookState::Evicted));
    // Cancelled: limits and demand as they were, the room it took is free again.
    stroke.cancel(&mut s).unwrap();
    s.request_looks([land]);
    until_idle(&mut s, &p);
    assert_eq!(s.look_state(land), Some(LookState::Ready), "the demanded look is derived again into the freed room");
}

#[test]
fn an_earlier_sealed_stroke_runs_before_a_still_preview_that_starves_it() {
    use fantasymapcraft_engine::MemoryLimits;
    let p = Threads(2);
    let a_samples = gesture(60, 230.0, 60.0, 0.0);
    let b_samples = gesture(12, 600.0, 600.0, 0.1);
    let tight = WorkBudget::default();
    // A's reservation, alone.
    let reservation = {
        let mut s = session();
        until_idle(&mut s, &p);
        let land = square(&s);
        draw(&mut s, StrokeTarget::Object(land), "land-rough", Mode::Add, &a_samples, None);
        s.work(&p, tight).unwrap().reserved
    };
    // B's preview held still, alone.
    let preview = {
        let mut s = session();
        until_idle(&mut s, &p);
        let base = s.memory().derived;
        let start = StrokeStart { target: new_land(), brush: brush("land-rough"), mode: Mode::Add, device: Device::Mouse, seed: None, roughness: None };
        let mut b = StrokeSession::begin(&mut s, start, &ui()).unwrap();
        for chunk in b_samples.chunks(6) {
            b.push(&mut s, chunk).unwrap();
            s.work(&p, tight).unwrap();
        }
        let held = s.memory().derived - base;
        b.cancel(&mut s).unwrap();
        held
    };
    assert!(reservation > preview, "the fixture: A needs more than B's preview holds ({reservation} vs {preview})");
    let mut s = session();
    until_idle(&mut s, &p);
    let land = square(&s);
    let roomy = s.memory_limits();
    // No room for A at all: it waits, while B's preview is computed.
    s.set_memory_limits(MemoryLimits { derived_cap: reservation - 1, ..roomy }).unwrap();
    let (a, _) = draw(&mut s, StrokeTarget::Object(land), "land-rough", Mode::Add, &a_samples, None);
    let start = StrokeStart { target: new_land(), brush: brush("land-rough"), mode: Mode::Add, device: Device::Mouse, seed: None, roughness: None };
    let mut b = StrokeSession::begin(&mut s, start, &ui()).unwrap();
    let mut tag = None;
    for chunk in b_samples.chunks(6) {
        let out = b.push(&mut s, chunk).unwrap();
        tag = Some(TailTag { tx: out.tx, revision: out.open().unwrap().revision });
        s.work(&p, tight).unwrap();
    }
    let tag = tag.unwrap();
    assert!(s.is_evaluating(a) && s.open_tail(tag).is_some(), "A waits, B's preview is shown");
    // Room for either alone, not both: A goes first, then B's preview comes back.
    s.set_memory_limits(MemoryLimits { derived_cap: reservation + preview - 1, ..roomy }).unwrap();
    let mut committed = Vec::new();
    let mut resumed_after = None;
    for call in 0..12 {
        s.work(&p, tight).unwrap();
        committed.extend(s.commit_ready().iter().map(Settled::tx));
        if !committed.is_empty() && resumed_after.is_none() && s.open_tail(tag).is_some() {
            resumed_after = Some(call);
        }
    }
    assert_eq!(committed, vec![a], "A is committed with B still open");
    assert!(resumed_after.is_some(), "B's preview resumes after A ran");
    b.cancel(&mut s).unwrap();
}

/// Runs every job on a thread of its own, all at once: no bound of its own.
struct Unbounded;

impl Parallel for Unbounded {
    fn for_each_index(&self, n: usize, job: &(dyn Fn(usize) + Sync)) {
        std::thread::scope(|s| {
            for i in 0..n {
                s.spawn(move || job(i));
            }
        });
    }
}

/// [`BrushEvaluator`], counting how many stored results are being computed at once at most. Each
/// call lingers until `expected` calls have begun (or a while has passed), so calls that may
/// overlap do.
#[derive(Debug)]
struct InFlight {
    now: AtomicUsize,
    peak: AtomicUsize,
    begun: AtomicUsize,
    expected: usize,
}

impl StrokeEvaluator for InFlight {
    fn versions(&self) -> Vec<(&'static str, u32)> {
        BrushEvaluator.versions()
    }

    fn wet_chain(&self, cx: &StrokeContext<'_>) -> Result<IncrementalChain, ToolError> {
        BrushEvaluator.wet_chain(cx)
    }

    fn paint(&self, kind: PaintedKind, before: Option<&Painted>, ribbon: Ribbon, cx: &StrokeContext<'_>) -> Result<Painting, ToolError> {
        let now = self.now.fetch_add(1, Ordering::SeqCst) + 1;
        self.peak.fetch_max(now, Ordering::SeqCst);
        self.begun.fetch_add(1, Ordering::SeqCst);
        for _ in 0..20_000 {
            if self.begun.load(Ordering::SeqCst) >= self.expected {
                break;
            }
            std::thread::yield_now();
        }
        let out = BrushEvaluator.paint(kind, before, ribbon, cx);
        self.now.fetch_sub(1, Ordering::SeqCst);
        out
    }
}

/// Eight Dry strokes, each on a new mark group, sealed and waiting.
fn eight_marks(s: &mut Session) -> Vec<TxId> {
    (0..8).map(|i| draw(s, new_marks(), "dry", Mode::Add, &gesture(30, 30.0 + 25.0 * f64::from(i), 40.0, 0.1), None).0).collect()
}

#[test]
fn workers_in_flight_never_exceed_the_bound() {
    let bound = std::num::NonZeroUsize::new(2).unwrap();
    let in_flight = Arc::new(InFlight { now: AtomicUsize::new(0), peak: AtomicUsize::new(0), begun: AtomicUsize::new(0), expected: 8 });
    let mut s = session().with_stroke_evaluator(in_flight.clone()).with_workers(bound);
    let txs = eight_marks(&mut s);
    // One call takes all eight, on a host that would run each on a thread of its own.
    let report = s.work(&Unbounded, WorkBudget { max_jobs: 8, backlog: 1024 }).unwrap();
    assert_eq!(report.ran[1], 8, "{report:?}");
    assert!(txs.iter().all(|t| !s.is_evaluating(*t)), "every stored result is in");
    let peak = in_flight.peak.load(Ordering::SeqCst);
    assert!((1..=bound.get()).contains(&peak), "at most {bound} at once, {peak} seen");
    // The bound changes no result.
    let mut reference = session();
    eight_marks(&mut reference);
    reference.settle();
    s.settle();
    assert_eq!(s.map().unwrap().semantic_hash(), reference.map().unwrap().semantic_hash());
}

#[test]
fn stale_queued_work_is_dropped_before_it_is_evaluated() {
    let counting = Arc::new(Counting::default());
    let p = Threads(2);
    let mut s = session().with_stroke_evaluator(counting.clone());
    let land = square(&s);
    // Two strokes on the square wait; the first is withdrawn before any work runs.
    let (a, _) = draw(&mut s, StrokeTarget::Object(land), "land-rough", Mode::Add, &gesture(40, 230.0, 60.0, 0.0), None);
    let (b, _) = draw(&mut s, StrokeTarget::Object(land), "land-rough", Mode::Add, &gesture(30, 230.0, 150.0, 0.0), None);
    s.withdraw(a).unwrap();
    until_idle(&mut s, &p);
    assert_eq!(counting.0.load(Ordering::Relaxed), 1, "the withdrawn stroke is never computed, and B only on its new base");
    assert_eq!(s.work_trace().stale, 0, "nothing computed was dropped");
    assert_eq!(s.settle().iter().map(Settled::tx).collect::<Vec<_>>(), [b]);
    // An open tail fed five times between calls: only its newest revision is computed.
    let start =
        StrokeStart { target: StrokeTarget::Object(land), brush: brush("land-rough"), mode: Mode::Add, device: Device::Mouse, seed: None, roughness: None };
    let mut stroke = StrokeSession::begin(&mut s, start, &ui()).unwrap();
    let mut tag = None;
    for chunk in gesture(30, 40.0, 150.0, 0.25).chunks(6) {
        let out = stroke.push(&mut s, chunk).unwrap();
        tag = Some(TailTag { tx: out.tx, revision: out.open().unwrap().revision });
    }
    let tag = tag.unwrap();
    assert!(tag.revision >= 5);
    let report = s.work(&p, WorkBudget { max_jobs: 8, backlog: 1024 }).unwrap();
    assert_eq!(report.ran[0], 1, "one tail job, not one per revision: {report:?}");
    assert_eq!(report.stale, 0, "{report:?}");
    assert_eq!(s.open_tail(tag).map(|(revision, _)| revision), Some(tag.revision), "of the newest revision");
    stroke.cancel(&mut s).unwrap();
}

/// P1b-O4b: the land object's cell index, kept from a stroke's worker for the object's next stroke,
/// is charged what it holds, and is the first to give way when the room is short: before any look.
#[test]
fn the_kept_cell_index_is_charged_and_gives_way_first() {
    use fantasymapcraft_engine::{LookState, MemoryLimits};
    let p = Threads(2);
    let mut s = dense_session(4096);
    until_idle(&mut s, &p);
    let land = square(&s);
    let looks = s.scheduler_charge();
    let (_, painted_land) = painted(&s, land);
    let fresh = fantasymapcraft_region::region_cells(&painted_land.outline, &fantasymapcraft_base::Limits::default()).unwrap().heap_bytes();
    let (stroke, _) = open_land(&mut s, &p, 6);
    stroke.cancel(&mut s).unwrap();
    let kept = s.scheduler_charge();
    assert!(kept >= looks + fresh / 2, "the kept index is charged: {kept} with it, {looks} without, a fresh one holds {fresh}");
    // One byte short: the index goes, the look stays.
    s.set_memory_limits(MemoryLimits { derived_cap: kept - 1, ..s.memory_limits() }).unwrap();
    s.work(&p, WorkBudget::default()).unwrap();
    assert_eq!(s.look_state(land), Some(LookState::Ready), "a look gave way before the index");
    assert!(s.scheduler_charge() < looks + fresh / 2, "the index was dropped: {} against {looks}", s.scheduler_charge());
}

/// Review of #167, P2-3: one land index at a time. The index kept from a stroke on one object is
/// dropped when a stroke on another begins, not held beside the new stroke's own.
#[test]
fn a_stroke_on_another_object_drops_the_kept_cell_index() {
    let p = Threads(2);
    let mut s = dense_session(4096);
    until_idle(&mut s, &p);
    let land = square(&s);
    let (_, painted_land) = painted(&s, land);
    let fresh = fantasymapcraft_region::region_cells(&painted_land.outline, &fantasymapcraft_base::Limits::default()).unwrap().heap_bytes();
    let looks = s.scheduler_charge();
    let (stroke, _) = open_land(&mut s, &p, 6);
    stroke.cancel(&mut s).unwrap();
    assert!(s.scheduler_charge() >= looks + fresh / 2, "the index is kept");
    // New land elsewhere: its worker is made, and the square's index goes.
    let start = StrokeStart { target: new_land(), brush: brush("land-rough"), mode: Mode::Add, device: Device::Mouse, seed: None, roughness: None };
    let mut other = StrokeSession::begin(&mut s, start, &ui()).unwrap();
    other.push(&mut s, &gesture(12, 600.0, 600.0, 0.0)).unwrap();
    let report = s.work(&p, WorkBudget::default()).unwrap();
    assert!(report.open_worker > 0, "the other stroke's worker is made");
    let beside = s.scheduler_charge().saturating_sub(report.open_worker);
    assert!(beside < looks + fresh / 2, "two land indexes held: {beside} beside the new worker, {looks} without the kept one");
    other.cancel(&mut s).unwrap();
}

/// Review of #167, N1: the room reserved for a worker that takes the object's kept cell index is
/// reserved less that index, so that index must not be evicted to make the room (the worker would
/// build one into a reservation that left it out). At caps around the one where the next stroke on
/// the object just fits, whenever its worker computes, what was held with the index and this call's
/// reservation fit the cap: the reservation and the index the worker holds or builds.
#[test]
fn a_kept_cell_index_is_not_evicted_for_the_worker_that_takes_it() {
    use fantasymapcraft_engine::MemoryLimits;
    let p = Threads(2);
    // A stroke on the square, ended: its index kept. Then the next stroke's first call, with room.
    let kept_then_next = |cap: Option<u64>| {
        let mut s = dense_session(4096);
        until_idle(&mut s, &p);
        let (stroke, _) = open_land(&mut s, &p, 6);
        stroke.cancel(&mut s).unwrap();
        let kept = s.scheduler_charge();
        if let Some(cap) = cap {
            s.set_memory_limits(MemoryLimits { derived_cap: cap, ..s.memory_limits() }).unwrap();
        }
        let land = square(&s);
        let start =
            StrokeStart { target: StrokeTarget::Object(land), brush: brush("land-rough"), mode: Mode::Add, device: Device::Mouse, seed: None, roughness: None };
        let mut next = StrokeSession::begin(&mut s, start, &ui()).unwrap();
        next.push(&mut s, &gesture(12, 230.0, 120.0, 0.05)).unwrap();
        let report = s.work(&p, WorkBudget::default()).unwrap();
        next.cancel(&mut s).unwrap();
        (kept, report)
    };
    let (kept, roomy) = kept_then_next(None);
    assert_eq!(roomy.ran[0], 1, "with room the next stroke computes");
    let fits = kept + roomy.reserved;
    let mut ran = 0;
    for quarter in 0..=12u64 {
        let cap = (fits + fits / 16 * 3).saturating_sub(fits / 16 * quarter);
        let (kept_here, report) = kept_then_next(Some(cap));
        assert_eq!(kept_here, kept, "the same index kept");
        if report.ran[0] > 0 {
            ran += 1;
            assert!(kept + report.reserved <= cap, "cap {cap}: the index ({kept} held with it) and {} reserved pass it", report.reserved);
        }
    }
    assert!(ran > 0 && ran < 13, "some caps fit the next stroke and some do not ({ran} of 13)");
}

/// P1b-O4c-c: the open tail's worker takes the committed edge from the land's look and derives its
/// first result from it, locally; every result is the one a worker made before any look gives
/// (it derives its first through the whole outline). The worker is charged what it holds alone: not
/// the edge, which it shares with its results and the look and the holding counts by address.
#[test]
fn the_tail_starts_from_the_looks_edge() {
    let (r, p) = (registry(), Threads(2));
    let tails = |looks_first: bool| {
        let mut s = session();
        // A long rough coast, committed; then a stroke across its far end.
        let out = call(&r, &mut s, "brush.stroke", land_line(None, "add", (100.0, 100.0), (1.5, 0.0), 400)).unwrap();
        let land = ObjectId::from_raw(out.value["ids"]["object"].as_u64().unwrap()).unwrap();
        if looks_first {
            until_idle(&mut s, &p);
        }
        let start =
            StrokeStart { target: StrokeTarget::Object(land), brush: brush("land-rough"), mode: Mode::Add, device: Device::Mouse, seed: None, roughness: None };
        let mut stroke = StrokeSession::begin(&mut s, start, &ui()).unwrap();
        let (mut shown, mut workers) = (Vec::new(), Vec::new());
        for chunk in gesture(60, 640.0, 40.0, 0.25).chunks(6) {
            let out = stroke.push(&mut s, chunk).unwrap();
            let report = s.work(&p, WorkBudget { max_jobs: 8, backlog: 1024 }).unwrap();
            workers.push(report.open_worker);
            let tag = TailTag { tx: out.tx, revision: out.open().unwrap().revision };
            shown.push(s.open_tail(tag).unwrap());
        }
        stroke.cancel(&mut s).unwrap();
        (shown, workers)
    };
    let ((handed, workers), (whole, _)) = (tails(true), tails(false));
    assert_eq!(handed.len(), whole.len());
    let first = |t: &[(u64, Arc<TailResult>)]| t[0].1.detailed.stats;
    assert!(first(&whole).fresh && first(&whole).samples > 0, "with no look the first result is derived afresh: {:?}", first(&whole));
    let w = first(&handed).work;
    assert!(!first(&handed).fresh && w.whole.is_none(), "the first result is not derived from the look's edge: {w:?}");
    // Its displacements reused from the look's edge but near the change.
    assert!(w.displaced * 4 < first(&whole).work.displaced, "the first result displaced the coast again: {w:?} against {:?}", first(&whole).work);
    for ((ra, a), (rb, b)) in handed.iter().zip(&whole) {
        assert_eq!(ra, rb);
        assert!(a.outline == b.outline && a.detailed.rings().eq(b.detailed.rings()), "revision {ra} differs");
        assert!(a.detailed.cache == b.detailed.cache && a.detailed.stats.outcome() == b.detailed.stats.outcome(), "revision {ra}: the edge state differs");
    }
    // Not counted whole in the worker's own charge (it was before: #74's last cache).
    let mut state = 0u64;
    handed.last().unwrap().1.detailed.visit_shared(&mut |_, b| state += b);
    assert!(workers.iter().all(|&w| w < state), "the worker is charged its edge whole: {workers:?} against {state}");
}

/// A pack `pack` of one land brush `brush` at version 1: the development pack's `land-rough` with
/// a nib of `px` pixels (40 there). A pack reload that changes a recipe under the same brush
/// reference gives `land-rough` with another size.
fn land_pack(pack: &str, brush: &str, px: f64) -> fantasymapcraft_pack::Pack {
    let manifest = format!("format = 1\nid = \"{pack}\"\nversion = 1\nname = \"Land ({pack}, test)\"\nlicence = \"MIT OR Apache-2.0\"\nmodes = [\"world\"]\n");
    let land = format!(
        r#"
format = 1
id = "{brush}"
version = 1
name = "Land ({brush}, test)"
kind = "region"
compose = "unite"

[hand]

[hand.mouse]
speed_to_pressure = {{ points = [[0.0, 1.0], [1.0, 1.0]] }}
taper_in = {{ px = 24.0 }}
taper_out = {{ px = 24.0 }}

[body]
nib = "round"
size = {{ px = {px:.1} }}
min_size_ratio = 0.25
end_taper = {{ length = {{ px = 0.0 }} }}

[[edge]]
rough = {{ amp = {{ px = 4.0 }}, scale = {{ px = 28.0 }}, octaves = 4, style = "rocky" }}

[budget]
max_vertices_per_mu = 65536
max_cells = 1
max_instances = 0
"#
    );
    let path = format!("brushes/{brush}.toml");
    let files: [(&str, &[u8]); 2] = [("pack.toml", manifest.as_bytes()), (path.as_str(), land.as_bytes())];
    fantasymapcraft_pack::Pack::load(&files, &fantasymapcraft_pack::PackLimits::default()).unwrap()
}

/// Review of D146 PR 3, P1: a sealed land stroke's stored result computed under one recipe is never
/// staged under another. Sealed while the development `land-rough` is loaded, its stored result
/// waiting, then the packs reloaded with a wider `land-rough` under the same brush reference: its
/// commit computes it under the recipe now loaded, so its checkpoint is keyed by what made it. A
/// delete of a later entry, which starts from the checkpoints the appends left (beneath the
/// stroke only entries of another brush, whose keys the reload leaves as they were), then equals
/// the stack folded afresh with the packs now loaded.
#[test]
fn a_stroke_computed_before_a_pack_reload_is_computed_again_under_the_recipe_now_loaded() {
    let p = Threads(2);
    let r = registry();
    let steady = || land_pack("steady", "land-steady", 40.0);
    let mut s = session().with_packs([crate::test_pack(), steady(), development_pack().unwrap()]);
    let land = square(&s);
    // Two strokes of another brush, committed, the first deleted: a deep edit that replays the
    // stack and leaves a checkpoint above it.
    for (x, y) in [(230.0, 60.0), (220.0, 200.0)] {
        draw(&mut s, StrokeTarget::Object(land), "land-steady", Mode::Add, &gesture(40, x, y, 0.0), None);
        until_idle(&mut s, &p);
        s.settle();
    }
    let first = painted(&s, land).1.entries[1].id();
    call(&r, &mut s, "stroke.delete", json!({ "object": land.raw(), "stroke": first.raw() })).unwrap();
    // A `land-rough` stroke sealed under the development recipe, its stored result waiting.
    let (stroke, _) = draw(&mut s, StrokeTarget::Object(land), "land-rough", Mode::Add, &gesture(40, 200.0, 120.0, 0.1), None);
    assert!(s.is_evaluating(stroke), "its stored result waits");
    // The packs reloaded: `land-rough` 1 is now wider. Its commit computes what waits.
    // The wider pack in the development pack's place: beside it, two packs defining `land-rough` 1
    // differently would be refused (CO2 plan §2.1), not one of them chosen by load order.
    let mut s = s.with_packs([crate::test_pack(), steady(), land_pack("wider", "land-rough", 56.0)]);
    s.settle();
    assert!(painted(&s, land).1.outline == folded_afresh(&s, land), "the stroke was committed as computed under the recipe it was sealed with");
    // Two more land strokes, then the last deleted from the checkpoints the appends left.
    for (x, y) in [(210.0, 100.0), (240.0, 140.0)] {
        draw(&mut s, StrokeTarget::Object(land), "land-rough", Mode::Add, &gesture(30, x, y, 0.2), None);
        until_idle(&mut s, &p);
        s.settle();
    }
    let last = painted(&s, land).1.entries.last().unwrap().id();
    let out = call(&r, &mut s, "stroke.delete", json!({ "object": land.raw(), "stroke": last.raw() })).unwrap();
    assert!(out.value["from"].as_u64().unwrap() > 0, "the delete started from a checkpoint: {}", out.value);
    assert!(painted(&s, land).1.outline == folded_afresh(&s, land), "the delete is not the stack folded afresh with the packs now loaded");
}

/// The stack of land object `id` folded afresh, entry by entry, with the session's packs now.
fn folded_afresh(s: &Session, id: ObjectId) -> Outline {
    let p = painted(s, id).1;
    let meta = s.map().unwrap().meta().clone();
    let packs = s.packs().to_vec();
    p.entries.iter().fold(p.base.as_ref().map_or_else(Outline::empty, |b| b.outline.clone()), |o, e| {
        let recipe = match &**e {
            fantasymapcraft_brush_model::EntryContent::Ribbon(rb) => Some(fantasymapcraft_engine::brush_recipe(&packs, &[], &rb.brush).unwrap()),
            fantasymapcraft_brush_model::EntryContent::Polygon(_) => None,
        };
        apply_entry(&o, e, recipe, Mu(meta.min_feature_mu), &meta.limits).unwrap().outline
    })
}

/// Review of D146 PR 3, P1, the same for a deep edit: its replay made with the packs it read is
/// never published under packs reloaded since. A delete staged, its replay waiting, while the
/// development `land-rough` is loaded, then the packs reloaded with a wider one: its commit
/// replays it with the packs it read, sees they are not the packs now loaded, and replays it again
/// with them; the stack equals its fold afresh with them.
#[test]
fn a_deep_edit_replayed_before_a_pack_reload_is_replayed_again_with_the_packs_now_loaded() {
    let p = Threads(2);
    let r = registry();
    let mut s = session();
    let land = square(&s);
    for (x, y) in [(230.0, 60.0), (220.0, 200.0), (200.0, 120.0)] {
        draw(&mut s, StrokeTarget::Object(land), "land-rough", Mode::Add, &gesture(40, x, y, 0.0), None);
        until_idle(&mut s, &p);
        s.settle();
    }
    let first = painted(&s, land).1.entries[1].id();
    let admitted = crate::admit(&r, &mut s, "stroke.delete", json!({ "object": land.raw(), "stroke": first.raw() })).unwrap();
    assert!(s.edit_progress(admitted.tx).is_some(), "its replay waits, reading the development packs");
    // The wider pack in the development pack's place (two packs defining `land-rough` 1
    // differently are refused, CO2 plan §2.1).
    let mut s = s.with_packs([crate::test_pack(), land_pack("wider", "land-rough", 56.0)]);
    s.settle();
    assert_eq!(painted(&s, land).1.entries.len(), 3, "the delete committed");
    assert!(painted(&s, land).1.outline == folded_afresh(&s, land), "the delete was committed as replayed with the packs before the reload");
}

/// The deep edit of entry `stroke` of land object `land` admitted, its replay run by the scheduler
/// (`work`) or by its commit, and committed: its result.
fn deep_delete(s: &mut Session, land: ObjectId, stroke: ObjectId, work: Option<&dyn Parallel>) -> Value {
    let admitted = crate::admit(&registry(), s, "stroke.delete", json!({ "object": land.raw(), "stroke": stroke.raw() })).unwrap();
    if let Some(p) = work {
        for _ in 0..16 {
            if s.edit_progress(admitted.tx).is_none() {
                break;
            }
            s.work(p, WorkBudget::default()).unwrap();
        }
        assert!(s.edit_progress(admitted.tx).is_none(), "the scheduler ran the replay");
    }
    s.settle()
        .into_iter()
        .find_map(|x| match x {
            Settled::Committed(c) if c.tx == admitted.tx => Some(c.outcome.value),
            _ => None,
        })
        .unwrap()
}

/// The index the scheduler keeps is `land`'s, of its stored outline: what a fresh index of it holds.
fn assert_kept_index_is_fresh(s: &Session, land: ObjectId, when: &str) {
    let (object, kept) = s.kept_cells().unwrap_or_else(|| panic!("{when}: no index kept"));
    assert_eq!(object, land, "{when}: the index kept is another object's");
    let stored = painted(s, land).1.outline;
    assert!(*kept.outline() == stored, "{when}: the index kept describes another outline");
    let fresh = fantasymapcraft_region::region_cells(&stored, &fantasymapcraft_base::Limits::default()).unwrap();
    assert!(kept.index().contents() == fresh.index().contents(), "{when}: the index kept differs from a fresh one");
}

/// The square of [`session`] under strokes painted through their tails, so that the scheduler keeps
/// its cell index (P1b-M1c), the first deleted to start the checkpoints and more strokes after it,
/// whose appends feed them (D146 PR 4's tests).
fn painted_through_tails(p: &dyn Parallel) -> (Session, ObjectId) {
    let mut s = session();
    let land = square(&s);
    let strokes = |s: &mut Session, at: &[(f64, f64)]| {
        for &(x, y) in at {
            draw(s, StrokeTarget::Object(land), "land-rough", Mode::Add, &gesture(40, x, y, 0.0), Some(p));
            until_idle(s, p);
            s.settle();
        }
    };
    strokes(&mut s, &[(230.0, 60.0), (220.0, 200.0), (200.0, 120.0)]);
    let first = painted(&s, land).1.entries[1].id();
    deep_delete(&mut s, land, first, None);
    strokes(&mut s, &[(240.0, 140.0), (210.0, 100.0), (250.0, 30.0), (190.0, 230.0)]);
    (s, land)
}

/// D146 PR 4: a deep edit of a land object whose cell index the scheduler keeps (its strokes painted
/// through their tails) is replayed in that index, building none, and hands it back describing the
/// stack it gives: what a fresh index of it holds, kept for the object's next stroke or deep edit.
/// Run by the scheduler or by its commit alike. An edit cancelled before its replay keeps the
/// index, which it never edited, carried to the stored outline (review round 1, P3-5). One whose
/// result is made again (the packs reloaded under it) keeps none: the index it hands back describes
/// a stack that is not staged (review round 1, P2-1).
#[test]
fn a_deep_edit_replays_in_the_index_kept_for_its_object_and_hands_it_back() {
    let p = Threads(2);
    let (mut s, land) = painted_through_tails(&p);
    assert_kept_index_is_fresh(&s, land, "after the strokes");
    // Without the index, the replay builds one of its start: `indexed` is the coast's vertices.
    for (depth, work) in [(3, Some(&p as &dyn Parallel)), (2, None)] {
        let entries = painted(&s, land).1.entries;
        let stroke = entries[entries.len() - depth].id();
        let out = deep_delete(&mut s, land, stroke, work);
        let by = if work.is_some() { "the scheduler" } else { "its commit" };
        assert!(out["steps"].as_u64().unwrap() > 0, "{by}: the delete replays: {out}");
        assert_eq!(out["indexed"].as_u64(), Some(0), "{by}: the replay built an index: {out}");
        assert_kept_index_is_fresh(&s, land, by);
        assert!(painted(&s, land).1.outline == folded_afresh(&s, land), "{by}: the delete is not the stack folded afresh");
    }
    // Cancelled before its replay: the edit is withdrawn, the index kept, of the stored outline.
    let before = painted(&s, land).1;
    let stroke = before.entries[1].id();
    let admitted = crate::admit(&registry(), &mut s, "stroke.delete", json!({ "object": land.raw(), "stroke": stroke.raw() })).unwrap();
    s.edit_progress(admitted.tx).unwrap().cancel();
    s.work(&p, WorkBudget::default()).unwrap();
    s.settle();
    assert!(painted(&s, land).1 == before, "the cancelled edit changed the stack");
    assert_kept_index_is_fresh(&s, land, "after the cancel");
    let kept = s.kept_cells().unwrap().1.outline().clone();
    assert!(Arc::ptr_eq(kept.shared_index(), before.outline.shared_index()), "the index kept is not of the stored outline");
    // The packs reloaded under a waiting delete: replayed with the packs it read, its result is not
    // staged and it waits again; the index it hands back describes that result, and is not kept.
    let stroke = painted(&s, land).1.entries[2].id();
    let admitted = crate::admit(&registry(), &mut s, "stroke.delete", json!({ "object": land.raw(), "stroke": stroke.raw() })).unwrap();
    // The wider pack in the development pack's place (two packs defining `land-rough` 1
    // differently are refused, CO2 plan §2.1).
    let mut s = s.with_packs([crate::test_pack(), land_pack("wider", "land-rough", 56.0)]);
    assert!(s.kept_cells().is_some(), "the index is kept across the reload");
    s.work(&p, WorkBudget::default()).unwrap();
    assert!(s.edit_progress(admitted.tx).is_some(), "the delete replayed with the packs before the reload was staged");
    assert!(s.kept_cells().is_none(), "an index of a stack not staged is kept");
    s.settle();
    assert!(painted(&s, land).1.outline == folded_afresh(&s, land), "the delete is not the stack folded afresh with the packs now loaded");
}

/// #341: where the scheduler keeps no index for the land (its strokes made through `brush.stroke`,
/// as in session (g) and on a loaded coast), a deep edit builds one of its start and hands it back,
/// kept for the object as an index handed over is: describing its stored outline, holding what a
/// fresh index holds. The strokes after it are applied in it, and the next deep edit is handed it
/// and builds none. A deep edit of another object builds its own and never keeps it in place of
/// this one's, the object being painted. Run by the scheduler or by its commit alike.
#[test]
fn a_deep_edit_keeps_the_index_its_replay_built_but_never_in_place_of_another_objects() {
    let p = Threads(2);
    let r = registry();
    let strokes = |s: &mut Session, land: ObjectId, at: &[(f64, f64)]| {
        for &(x, y) in at {
            call(&r, s, "brush.stroke", land_line(Some(land), "add", (x, y), (1.5, 0.3), 40)).unwrap();
        }
    };
    for work in [Some(&p as &dyn Parallel), None] {
        let by = if work.is_some() { "the scheduler" } else { "its commit" };
        let mut s = session();
        let other = crate::edit::crossing_strokes(&r, &mut s);
        let land = square(&s);
        strokes(&mut s, land, &[(230.0, 60.0), (220.0, 200.0), (200.0, 120.0), (240.0, 140.0), (210.0, 100.0)]);
        assert!(s.kept_cells().is_none(), "strokes through `brush.stroke` keep no index");
        let entries = painted(&s, land).1.entries;
        let out = deep_delete(&mut s, land, entries[entries.len() - 3].id(), work);
        assert!(out["indexed"].as_u64().unwrap() > 0, "{by}: the first edit built its index: {out}");
        assert_kept_index_is_fresh(&s, land, &format!("{by}, the index built"));
        strokes(&mut s, land, &[(250.0, 30.0), (190.0, 230.0), (225.0, 170.0)]);
        let entries = painted(&s, land).1.entries;
        let out = deep_delete(&mut s, land, entries[entries.len() - 3].id(), work);
        assert_eq!(out["indexed"].as_u64(), Some(0), "{by}: the next edit built an index: {out}");
        assert_kept_index_is_fresh(&s, land, &format!("{by}, the index handed back"));
        assert!(painted(&s, land).1.outline == folded_afresh(&s, land), "{by}: the delete is not the stack folded afresh");
        let entries = painted(&s, other).1.entries;
        let out = deep_delete(&mut s, other, entries[2].id(), work);
        assert!(out["indexed"].as_u64().unwrap() > 0, "{by}: the other object's edit built its index: {out}");
        assert_kept_index_is_fresh(&s, land, &format!("{by}, after a deep edit of another object"));
        assert!(painted(&s, other).1.outline == folded_afresh(&s, other), "{by}: the other object's delete is not its stack folded afresh");
    }
}

/// Review of D146 PR 4, P3-3: the twin of
/// `a_kept_cell_index_is_not_evicted_for_the_worker_that_takes_it` for a deep edit. Admission
/// reserves a deep edit that takes the kept index less that index, so that index must not be evicted
/// to make the room (the edit would run without it, past what was reserved for it). At caps around
/// the one where the delete just fits, whenever the scheduler runs it, it runs in the index (builds
/// none), and the index and the call's reservation fit the cap.
#[test]
fn a_kept_cell_index_is_not_evicted_for_the_deep_edit_that_takes_it() {
    use fantasymapcraft_engine::MemoryLimits;
    let p = Threads(2);
    // The delete 3 deep after the strokes; what the scheduler holds then, the index with it.
    let run = |cap: Option<u64>| {
        let (mut s, land) = painted_through_tails(&p);
        let stroke = {
            let entries = painted(&s, land).1.entries;
            entries[entries.len() - 3].id()
        };
        let kept = s.scheduler_charge();
        if let Some(cap) = cap {
            s.set_memory_limits(MemoryLimits { derived_cap: cap, ..s.memory_limits() }).unwrap();
        }
        let admitted = crate::admit(&registry(), &mut s, "stroke.delete", json!({ "object": land.raw(), "stroke": stroke.raw() })).unwrap();
        let report = s.work(&p, WorkBudget::default()).unwrap();
        let ran = s.edit_progress(admitted.tx).is_none();
        let out = s.settle().into_iter().find_map(|x| match x {
            Settled::Committed(c) if c.tx == admitted.tx => Some(c.outcome.value),
            _ => None,
        });
        (kept, report, ran, out.unwrap())
    };
    let (kept, roomy, ran, _) = run(None);
    assert!(ran, "with room the scheduler runs the delete");
    let fits = kept + roomy.reserved;
    let mut runs = 0;
    for quarter in 0..=12u64 {
        let cap = (fits + fits / 16 * 3).saturating_sub(fits / 16 * quarter);
        let (kept_here, report, ran, out) = run(Some(cap));
        assert_eq!(kept_here, kept, "the same index kept");
        if ran {
            runs += 1;
            assert_eq!(out["indexed"].as_u64(), Some(0), "cap {cap}: the delete ran without the index kept for it: {out}");
            assert!(kept + report.reserved <= cap, "cap {cap}: the index ({kept} held with it) and {} reserved pass it", report.reserved);
        }
    }
    assert!(runs > 0 && runs < 13, "some caps fit the delete and some do not ({runs} of 13)");
}

/// #473: after an edit, a land look's room is reserved beside the look it is derived from, which
/// its eviction spares. With room for that reservation (twice the look) but not beside the stale
/// look as well, the look used to wait until the next edit, with nothing said: it is derived
/// afresh instead, within the room, and nothing is left waiting for room. The stale look is given
/// up inside the call that publishes the fresh one, so between calls the object always has a look.
#[test]
fn a_look_that_does_not_fit_beside_its_stale_one_is_derived_afresh() {
    use fantasymapcraft_engine::{LookState, MemoryLimits};
    let p = Threads(2);
    // The square's look after a stroke on it, the cap a multiple of what its look held before
    // (`None`: the engine's limits), with the waits for room counted and the look checked between
    // every call; and whether its cell factors were computed afresh.
    let after_a_stroke = |tenths: Option<u64>| {
        let mut s = dense_session(4096);
        let land = square(&s);
        // A first stroke in the same brush, so that the next one changes no edge style.
        call(&registry(), &mut s, "brush.stroke", land_line(Some(land), "add", (230.0, 60.0), (1.5, 0.3), 40)).unwrap();
        until_idle(&mut s, &p);
        // The land's look is all the scheduler holds.
        let look = s.scheduler_charge();
        let cap = tenths.map_or(s.memory_limits().derived_cap, |t| look * t / 10);
        s.set_memory_limits(MemoryLimits { derived_cap: cap, ..s.memory_limits() }).unwrap();
        call(&registry(), &mut s, "brush.stroke", land_line(Some(land), "add", (230.0, 120.0), (1.5, 0.3), 40)).unwrap();
        assert_eq!(s.look_state(land), Some(LookState::Stale), "the edit leaves the look to be derived again");
        let waits = s.waits_for_room();
        for _ in 0..8 {
            s.work(&p, WorkBudget::default()).unwrap();
            assert!(s.look_of(land).is_some(), "between calls the object has a look, stale or fresh");
        }
        assert_eq!(s.waits_for_room(), waits, "nothing was left waiting for room");
        assert_eq!(s.look_state(land), Some(LookState::Ready));
        assert!(s.memory().derived <= cap, "within the room: {} > {cap}", s.memory().derived);
        assert_land_look_is_fresh(&s, land, "after the stroke").fresh
    };
    // With room, the look is derived from the stale one; with room for twice the stale look (an
    // incremental derivation's reservation) but not three times, only afresh.
    assert!(!after_a_stroke(None), "with room the look is derived incrementally");
    assert!(after_a_stroke(Some(25)), "at two and a half looks an incremental derivation does not fit, and the look is derived afresh");
}

/// #485: a land look derived beside its stale look is reserved by the samples its derivation reads
/// around the change (the rings the change rewrote, those near it it reads whole, the stretch near
/// it, the rings' bookkeeping, what the new look holds that the stale one does not), no longer
/// twice the stale look. A stroke on an island off a dense coast rewrites only the island's ring:
/// at two and a half looks, where twice the stale look did not fit beside it (#473 derived it
/// afresh there), the look is derived from the stale one, within the room, with nothing left
/// waiting and nothing evicted. Drawn without a water line ([`crate::WORLD_LOOK`]): a look whose
/// water line the call derives takes the whole room (#508).
#[test]
fn a_look_whose_change_fits_beside_its_stale_one_is_derived_incrementally() {
    use fantasymapcraft_engine::{LookState, MemoryLimits};
    let p = Threads(2);
    // The square's look after a second stroke on an island off it, the cap a multiple of what its
    // look held before (`None`: the engine's limits); whether its cell factors were computed afresh.
    let after_a_stroke = |tenths: Option<u64>| {
        let mut s = dense_session(4096).with_look(crate::look(crate::WORLD_LOOK));
        let land = square(&s);
        // The island, in the same brush, so that the next stroke changes no edge style.
        call(&registry(), &mut s, "brush.stroke", land_line(Some(land), "add", (600.0, 60.0), (1.5, 0.3), 40)).unwrap();
        until_idle(&mut s, &p);
        let look = s.scheduler_charge();
        let cap = tenths.map_or(s.memory_limits().derived_cap, |t| look * t / 10);
        s.set_memory_limits(MemoryLimits { derived_cap: cap, ..s.memory_limits() }).unwrap();
        call(&registry(), &mut s, "brush.stroke", land_line(Some(land), "add", (600.0, 70.0), (1.5, 0.3), 40)).unwrap();
        assert_eq!(s.look_state(land), Some(LookState::Stale), "the edit leaves the look to be derived again");
        let (waits, evicted) = (s.waits_for_room(), s.work_trace().evicted);
        for _ in 0..8 {
            s.work(&p, WorkBudget::default()).unwrap();
            assert!(s.look_of(land).is_some(), "between calls the object has a look, stale or fresh");
        }
        assert_eq!(s.waits_for_room(), waits, "nothing was left waiting for room");
        assert_eq!(s.work_trace().evicted, evicted, "nothing was evicted");
        assert_eq!(s.look_state(land), Some(LookState::Ready));
        assert!(s.memory().derived <= cap, "within the room: {} > {cap}", s.memory().derived);
        assert_land_edge_is_fresh(&s, land, "after the stroke").fresh
    };
    assert!(!after_a_stroke(None), "with room the look is derived incrementally");
    assert!(!after_a_stroke(Some(25)), "at two and a half looks the look is still derived from the stale one");
}

/// #485: a land look whose local derivation made nothing has its next look admitted whole,
/// whatever its revision. Short strokes, each a small island of its own off the dense square (so
/// that a local attempt's room stays below the whole one), each landing between a look's local
/// attempt and its retry and none of which can be local beside the square's look (the first rough
/// owner changes the edge's field), would otherwise send every retry back to a local attempt that
/// makes nothing, and the look would stay stale while the edits come.
#[test]
fn edits_that_land_before_a_whole_retry_do_not_leave_the_look_stale() {
    let p = Threads(2);
    let mut s = dense_session(16_384).with_look(crate::look(crate::WORLD_LOOK));
    let land = square(&s);
    until_idle(&mut s, &p);
    let before = s.look_of(land).unwrap().object.generation();
    let mut derived = false;
    for k in 0..6 {
        let at = (600.0, 60.0 + 100.0 * k as f64);
        call(&registry(), &mut s, "brush.stroke", land_line(Some(land), "add", at, (1.5, 0.3), 8)).unwrap();
        s.work(&p, WorkBudget { max_jobs: 8, backlog: 1024 }).unwrap();
        derived |= s.look_of(land).is_some_and(|l| l.object.generation() != before);
    }
    assert!(s.work_trace().not_local >= 1, "no local attempt made nothing: the case does not test the retry");
    assert!(derived, "the look stayed stale while the edits came: {:?}", s.work_trace());
}

/// #484: when mandatory memory plus twice the previous look exceeds the room, a fresh derivation's
/// need (`hold::look(o, None)`) is tried before evicting. If it fits, the stale look is given up
/// inside the call that publishes the fresh one (never reported `Evicted`, and `look_of` stays
/// populated between calls); if neither fits, the look is still evicted and says so.
#[test]
fn a_look_whose_incremental_need_exceeds_the_room_tries_afresh_before_evicting() {
    use fantasymapcraft_engine::{LookState, MemoryLimits};
    use fantasymapcraft_region::Lod;
    let p = Threads(2);
    // Measure the fresh reservation of the edited land (no prior look), the prior look's charge,
    // and the incremental reservation with room, so the caps below are purely relational.
    let fresh_need = {
        let mut s = dense_session(4096);
        let land = square(&s);
        call(&registry(), &mut s, "brush.stroke", land_line(Some(land), "add", (230.0, 60.0), (1.5, 0.3), 40)).unwrap();
        call(&registry(), &mut s, "brush.stroke", land_line(Some(land), "add", (230.0, 120.0), (1.5, 0.3), 40)).unwrap();
        let report = s.work(&p, WorkBudget::default()).unwrap();
        assert_eq!(report.ran[2], 1, "fresh derivation ran");
        report.reserved
    };
    let setup = || {
        let mut s = dense_session(4096);
        let land = square(&s);
        call(&registry(), &mut s, "brush.stroke", land_line(Some(land), "add", (230.0, 60.0), (1.5, 0.3), 40)).unwrap();
        until_idle(&mut s, &p);
        let prev = s.scheduler_charge();
        (s, land, prev)
    };
    let (prev_look, inc_need) = {
        let (mut s, land, prev) = setup();
        call(&registry(), &mut s, "brush.stroke", land_line(Some(land), "add", (230.0, 120.0), (1.5, 0.3), 40)).unwrap();
        let report = s.work(&p, WorkBudget::default()).unwrap();
        assert_eq!(report.ran[2], 1, "incremental derivation ran with room");
        assert!(!assert_land_look_is_fresh(&s, land, "roomy incremental").fresh, "with room it is incremental");
        (prev, report.reserved)
    };
    assert!(
        inc_need > fresh_need && inc_need > prev_look,
        "precondition: incremental need ({inc_need}) exceeds fresh ({fresh_need}) and prior look ({prev_look})"
    );
    // Room strictly below the incremental need (so mandatory + 2P exceeds the room), yet wide
    // enough for a fresh derivation and the resulting look.
    let mid_cap = (fresh_need.max(prev_look) + inc_need) / 2;
    assert!(mid_cap < inc_need, "mid_cap ({mid_cap}) must be below incremental need ({inc_need})");

    // 1. After an edit (new generation): derived afresh in one call, never evicted, look_of stays
    // populated between calls.
    {
        let (mut s, land, _) = setup();
        s.set_memory_limits(MemoryLimits { derived_cap: mid_cap, ..s.memory_limits() }).unwrap();
        call(&registry(), &mut s, "brush.stroke", land_line(Some(land), "add", (230.0, 120.0), (1.5, 0.3), 40)).unwrap();
        assert_eq!(s.look_state(land), Some(LookState::Stale));
        let waits = s.waits_for_room();
        let evicted_before = s.work_trace().evicted;
        let first = s.work(&p, WorkBudget::default()).unwrap();
        assert_eq!(first.ran[2], 1, "derived afresh on the first call rather than evicting");
        assert!(s.look_of(land).is_some(), "between calls the object has a look");
        assert_ne!(s.look_state(land), Some(LookState::Evicted), "never reported Evicted");
        for _ in 0..4 {
            s.work(&p, WorkBudget::default()).unwrap();
            assert!(s.look_of(land).is_some(), "between calls the object keeps a look");
            assert_ne!(s.look_state(land), Some(LookState::Evicted), "never reported Evicted");
        }
        assert_eq!(s.work_trace().evicted, evicted_before, "no eviction recorded");
        assert_eq!(s.waits_for_room(), waits, "nothing left waiting for room");
        assert_eq!(s.look_state(land), Some(LookState::Ready));
        assert!(s.memory().derived <= mid_cap, "within the room: {} > {mid_cap}", s.memory().derived);
        assert!(assert_land_look_is_fresh(&s, land, "derived afresh under mid_cap").fresh, "derived afresh");
    }

    // 2. At the same generation (LOD change): before #484 this evicted and left the look Evicted
    // permanently; now it derives afresh and reaches Ready.
    {
        let (mut s, land, _) = setup();
        s.set_memory_limits(MemoryLimits { derived_cap: mid_cap, ..s.memory_limits() }).unwrap();
        let mut s = s.with_edge_lod(Lod { mu_per_px: 2.0 });
        let evicted_before = s.work_trace().evicted;
        let first = s.work(&p, WorkBudget::default()).unwrap();
        assert_eq!(first.ran[2], 1, "LOD change derived afresh rather than evicting");
        assert!(s.look_of(land).is_some(), "between calls the object has a look");
        assert_eq!(s.look_state(land), Some(LookState::Ready), "not Evicted on LOD change");
        assert_eq!(s.work_trace().evicted, evicted_before, "no eviction recorded on LOD change");
        assert!(s.memory().derived <= mid_cap, "within the room: {} > {mid_cap}", s.memory().derived);
    }

    // 3. When neither the incremental nor the fresh need fits: evicted and says so.
    {
        let (mut s, land, _) = setup();
        let tiny_cap = fresh_need / 2;
        s.set_memory_limits(MemoryLimits { derived_cap: tiny_cap, ..s.memory_limits() }).unwrap();
        call(&registry(), &mut s, "brush.stroke", land_line(Some(land), "add", (230.0, 120.0), (1.5, 0.3), 40)).unwrap();
        let evicted_before = s.work_trace().evicted;
        until_idle(&mut s, &p);
        assert_eq!(s.look_state(land), Some(LookState::Evicted), "evicted when neither fits");
        assert!(s.look_of(land).is_none(), "no look held when evicted");
        assert!(s.work_trace().evicted > evicted_before, "eviction counted");
        assert!(s.memory().derived <= tiny_cap, "within the room: {} > {tiny_cap}", s.memory().derived);
    }
}

/// A World look whose land has the development look's water line and a coast table: World
/// Parchment's ripples, HP-02's shallows and hatching (R5 CO1b, D187).
const COAST_LOOK: &str = r##"
id = "coast"
name = "Coast"
mode = "world"

[styles."world.land"]
fill = "#d8c49a"
water_line = { distance = 1.5, width = 0.15 }
coast = { smoothing = 0.5, ripples = { count = 3, first = 3.0, spacing = 3.0, growth = 1.2, fade = 0.5, pen = { width = 0.3, swell = 0.4, wobble = 0.3, breaks = 0.0 } }, shallows = { distance = 8.0, bands = 4, opacity = 0.6, colour = "#a8d3d6" }, hatching = { near = 2.0, far = 6.0, spacing = 1.0, jitter = 0.5, pen = { width = 0.25, swell = 0.3, wobble = 0.1, breaks = 0.0 } } }
"##;

/// [`session`] drawing in [`COAST_LOOK`], with coast treatments on.
fn coast_session() -> Session {
    session().with_look(crate::look(COAST_LOOK)).with_coast_treatments(true)
}

/// Land object `id`'s look in [`COAST_LOOK`]: see [`assert_coast_is_fresh_in`].
fn assert_coast_is_fresh(s: &Session, id: ObjectId, when: &str) {
    assert_coast_is_fresh_in(s, id, when, &crate::look(COAST_LOOK));
}

/// Land object `id`'s look in `look`: its edge and water line fresh, and its coast treatment,
/// every part its table asks for and every area drawn, the same as a fresh treatment of its edge
/// as it stands (the table and the map's seed, as an export makes it), its lines kept without
/// spines.
fn assert_coast_is_fresh_in(s: &Session, id: ObjectId, when: &str, in_look: &fantasymapcraft_pack::Look) {
    use fantasymapcraft_region::{TreatmentBudget, treat};
    assert_land_look_is_fresh(s, id, when);
    let look = s.look_of(id).unwrap();
    assert_eq!(look.coast_left_out, None, "{when}: the treatment was left out");
    let Drawing::Region { detailed, water: Some(set), .. } = &look.drawing else { panic!("{when}: {:?}", look.drawing) };
    let coast = &set.coast.as_ref().unwrap_or_else(|| panic!("{when}: no coast treatment")).treated;
    let map = s.view().0.unwrap();
    let table = in_look.styles.values().find_map(|s| s.coast).unwrap();
    let t = fantasymapcraft_derive::coast_treatment(&table, map.meta().seed).unwrap();
    let fresh = treat(&detailed.region_in(None), &t, Lod::FULL, &map.meta().limits, &TreatmentBudget::default()).unwrap();
    let asked = (table.ripples.map_or(0, |r| usize::from(r.count)), table.shallows.map_or(0, |s| usize::from(s.bands)), table.hatching.is_some());
    assert_eq!((coast.ripples.len(), coast.shallows.len(), coast.hatching.is_some()), asked, "{when}: every part drawn");
    assert!(coast.areas().map(|a| &**a).eq(fresh.areas().map(|a| &**a)), "{when}: the treatment differs from a fresh one");
    assert!(coast.ripples.iter().chain(&coast.hatching).all(|l| l.spine.is_empty()), "{when}: a line kept its spine");
}

/// R5 CO1b B2: `Session::work` gives a land look whose style has a coast table the treatment of
/// its edge, beside its water line, and the next revision's after a stroke across its coast; a
/// look without a coast table has none, and nothing is said.
#[test]
fn a_look_whose_style_has_a_coast_table_gets_its_treated_coast() {
    let p = Threads(3);
    let mut s = coast_session();
    let land = square(&s);
    until_idle(&mut s, &p);
    assert_coast_is_fresh(&s, land, "first");
    draw(&mut s, StrokeTarget::Object(land), "land-rough", Mode::Add, &gesture(60, 230.0, 120.0, 0.0), None);
    s.settle();
    until_idle(&mut s, &p);
    assert_coast_is_fresh(&s, land, "after a stroke across its coast");

    let mut plain = session();
    let land = square(&plain);
    until_idle(&mut plain, &p);
    let look = plain.look_of(land).unwrap();
    assert!(matches!(&look.drawing, Drawing::Region { water: Some(w), .. } if w.coast.is_none()), "{:?}", look.drawing);
    assert_eq!(look.coast_left_out, None);
}

/// R5 CO1b B2: a coast treatment that needs more than the room its meter is given is left out:
/// the look keeps its edge and its water line, its set has no treatment, and it says why. Its
/// object's next revision, with room again, has its treatment.
#[test]
fn a_coast_treatment_past_its_room_is_left_out_said_and_the_land_kept() {
    use fantasymapcraft_engine::MemoryLimits;
    let p = Threads(1);
    // What the land's look alone is reserved: the call's reservation in a look without a coast.
    let mut plain = session();
    let land = square(&plain);
    let without = plain.work(&p, WorkBudget::default()).unwrap();
    assert_eq!(without.ran[2], 1);
    // Room for that, and a few hundred of the treatment's steps.
    let mut s = coast_session();
    let defaults = s.memory_limits();
    s.set_memory_limits(MemoryLimits { derived_cap: without.reserved + (16 << 10), ..defaults }).unwrap();
    until_idle(&mut s, &p);
    assert_land_look_is_fresh(&s, land, "the treatment past its room");
    let look = s.look_of(land).unwrap();
    assert!(matches!(&look.drawing, Drawing::Region { water: Some(w), .. } if w.coast.is_none()), "{:?}", look.drawing);
    let said = look.coast_left_out.as_ref().expect("it says why");
    assert_eq!(said.key(), fantasymapcraft_engine::schedule::COAST_PAST_ITS_ROOM, "a translatable message: {said:?}");
    assert!(said.english().contains("coast treatment") && said.english().contains("memory"), "{said:?}");
    s.set_memory_limits(defaults).unwrap();
    draw(&mut s, StrokeTarget::Object(land), "land-rough", Mode::Add, &gesture(60, 230.0, 120.0, 0.0), None);
    s.settle();
    until_idle(&mut s, &p);
    assert_coast_is_fresh(&s, land, "with room again");
}

/// R5 CO1b B2 review: a land look whose own room and its treatment's estimate do not both fit
/// (a land of many strokes, on a room a little past its first look's) is given what is left for its
/// treatment on the route it takes, its previous treatment not counted twice, and keeps its
/// treatment stroke after stroke, never dropping it on one and bringing it back on the next.
#[test]
fn a_coast_treatment_on_a_tight_room_stays_through_strokes() {
    use fantasymapcraft_engine::MemoryLimits;
    let p = Threads(1);
    let mut s = coast_session();
    let land = square(&s);
    let first = s.work(&p, WorkBudget::default()).unwrap();
    assert_eq!(first.ran[2], 1, "the look derived afresh, its treatment with it");
    // Strokes whose ink makes the look's own room grow.
    for k in 0..40 {
        draw(&mut s, StrokeTarget::Object(land), "land-rough", Mode::Add, &gesture(40, 100.0 + 3.0 * f64::from(k), 100.0, 0.0), None);
        s.settle();
    }
    until_idle(&mut s, &p);
    assert_coast_is_fresh(&s, land, "first");
    let defaults = s.memory_limits();
    s.set_memory_limits(MemoryLimits { derived_cap: first.reserved + first.reserved / 4, ..defaults }).unwrap();
    for k in 0..4 {
        draw(&mut s, StrokeTarget::Object(land), "land-rough", Mode::Add, &gesture(40, 230.0, 100.0 + 15.0 * f64::from(k), 0.0), None);
        s.settle();
        until_idle(&mut s, &p);
        assert_coast_is_fresh(&s, land, &format!("after stroke {k}"));
    }
}

/// R5 CO1b B2 review: under the default limits, an ordinary island of 2,000 vertices in World
/// Parchment gets its treatment, first and after a stroke across its coast. Its grows' estimates
/// (every pair of grown segments whose bounds overlap) pass all the steps its ripples keep several
/// times over: a meter that held them against its room refused the treatment as past its memory.
#[test]
fn an_ordinary_island_gets_its_coast_treatment_under_the_default_limits() {
    let p = Threads(1);
    let parchment = crate::look(include_str!("../../../../packs/world-parchment/looks/parchment.toml"));
    assert!(parchment.styles.values().any(|s| s.coast.is_some() && s.water_line.is_some()), "World Parchment's land has a coast table");
    let mut s = session().with_look(parchment.clone()).with_coast_treatments(true);
    let ring: Vec<[f64; 2]> = (0..2000)
        .map(|i| {
            let turn = f64::from(i) / 2000.0;
            let r = 300.0 + 12.0 * sin_cos(turn * 17.0).0 + 5.0 * sin_cos(turn * 63.0).1;
            let (sin, cos) = sin_cos(turn);
            [r * cos, r * sin]
        })
        .collect();
    let out = call(&registry(), &mut s, "land.fill_polygon", json!({ "rings": [ring] })).unwrap();
    let land = ObjectId::from_raw(out.value["ids"]["object"].as_u64().unwrap()).unwrap();
    until_idle(&mut s, &p);
    assert_coast_is_fresh_in(&s, land, "first", &parchment);
    draw(&mut s, StrokeTarget::Object(land), "land-rough", Mode::Add, &gesture(40, 300.0, 0.0, 0.25), None);
    s.settle();
    until_idle(&mut s, &p);
    assert_coast_is_fresh_in(&s, land, "after a stroke across its coast", &parchment);
}

/// R5 CO1b B2: coast treatments are off unless the session asks for them (no host draws a look's
/// treatment yet). Off, a land look whose style has a coast table gets its water line alone, says
/// nothing, and its call reserves no more than the same look's without the table.
#[test]
fn without_coast_treatments_a_coast_table_gets_no_treatment_and_no_room() {
    let p = Threads(1);
    let mut off = session().with_look(crate::look(COAST_LOOK));
    assert!(!off.coast_treatments(), "off by default");
    let land = square(&off);
    let with_table = off.work(&p, WorkBudget::default()).unwrap();
    until_idle(&mut off, &p);
    assert_land_look_is_fresh(&off, land, "off");
    let look = off.look_of(land).unwrap();
    assert!(matches!(&look.drawing, Drawing::Region { water: Some(w), .. } if w.coast.is_none()), "{:?}", look.drawing);
    assert_eq!(look.coast_left_out, None, "nothing said");
    // The same look without its coast table, and the same look with treatments on.
    let plain_look = COAST_LOOK.lines().filter(|l| !l.starts_with("coast")).collect::<Vec<_>>().join("\n");
    let mut plain = session().with_look(crate::look(&plain_look));
    let without_table = plain.work(&p, WorkBudget::default()).unwrap();
    let mut on = coast_session();
    let treated = on.work(&p, WorkBudget::default()).unwrap();
    assert_eq!(with_table.reserved, without_table.reserved, "no room reserved for a treatment");
    assert!(treated.reserved > with_table.reserved, "on, the treatment's room is reserved");
}

/// [`dense_session`]'s square of 12,000 points in a look whose water line lies far out and is
/// thin, so its discs have many points: the line passes the point cap on such a coast, and fits on
/// an ordinary one (#609). With the development look's coast table, read only with treatments on.
fn line_past_its_cap() -> (Session, WaterLine) {
    let look = COAST_LOOK.replace("{ distance = 1.5, width = 0.15 }", "{ distance = 20.0, width = 0.01 }");
    assert_ne!(look, COAST_LOOK);
    (dense_session(12_000).with_look(crate::look(&look)), WaterLine::new(Mu(20.0), Mu(0.01)).unwrap())
}

/// Asserts that land `id`'s look is its edge, fresh, without the water line, which is said.
fn assert_no_line_and_said(s: &Session, id: ObjectId, line: &WaterLine, when: &str) {
    use fantasymapcraft_engine::LookState;
    assert_land_edge_is_fresh(s, id, when);
    let edge = match &s.look_of(id).unwrap().drawing {
        Drawing::Region { detailed, .. } => detailed.region_in(None),
        d => panic!("{when}: {d:?}"),
    };
    let why = water_line(&edge, line, &s.map().unwrap().meta().limits, &WaterBudget::default()).expect_err("the line fits");
    let said = s.look_of(id).unwrap().water_left_out.as_ref().unwrap_or_else(|| panic!("{when}: nothing said"));
    assert_eq!(said.why.key(), fantasymapcraft_engine::schedule::WATER_LINE_REFUSED, "{when}: a translatable message");
    assert!(said.why.english().contains(&fantasymapcraft_base::Explain::message(&why).english()), "{when}: {:?}", said.why);
    assert_eq!(s.look_state(id), Some(LookState::WithoutWaterLine), "{when}");
}

/// #609: a land whose water line passes its point cap keeps its rough edge, without the line, and
/// says so; nothing changed, no look is derived again; a change that makes the line fit gets it,
/// and the change undone loses it again, with the edge still there.
#[test]
fn a_refused_water_line_leaves_the_land_its_edge_and_is_tried_again_when_the_edge_changes() {
    use fantasymapcraft_engine::LookState;
    let r = registry();
    let p = Threads(2);
    let (mut s, line) = line_past_its_cap();
    let land = square(&s);
    until_idle(&mut s, &p);
    assert_no_line_and_said(&s, land, &line, "the dense coast");
    let derived = s.work_trace();
    for _ in 0..4 {
        assert_eq!(s.work(&p, BUDGET).unwrap().ran, [0, 0, 0], "derived again with nothing changed");
    }
    assert_eq!(s.work_trace().jobs, derived.jobs);
    // The dense side erased: a coast of few points.
    call(&r, &mut s, "brush.stroke", land_line(Some(land), "remove", (0.0, -40.0), (0.0, 8.0), 43)).unwrap();
    until_idle(&mut s, &p);
    let look = s.look_of(land).unwrap();
    let Drawing::Region { detailed, water: Some(set), .. } = &look.drawing else { panic!("no line on the short coast: {:?}", look.water_left_out) };
    let fresh = water_line(&detailed.region_in(None), &line, &s.map().unwrap().meta().limits, &WaterBudget::default()).unwrap();
    assert!(*set.line == fresh, "the line differs from a fresh one");
    assert_eq!((look.water_left_out.as_ref(), s.look_state(land)), (None, Some(LookState::Ready)));
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    until_idle(&mut s, &p);
    assert_no_line_and_said(&s, land, &line, "the dense coast again");
}

/// #609: a refused water line is not taken for one held back by the overload ladder, nor the other
/// way round: an edge changed while lines are held back says only that it is simplified, not why
/// the edge before it had no line, and the line is tried on that edge once the ladder is down.
#[test]
fn a_refused_water_line_held_back_by_the_ladder_is_tried_once_it_is_back() {
    use fantasymapcraft_engine::LookState;
    let r = registry();
    let p = Threads(1);
    let (mut s, line) = line_past_its_cap();
    let land = square(&s);
    until_idle(&mut s, &p);
    let tight = WorkBudget { max_jobs: 1, backlog: 0 };
    // Other lands keep a backlog, so the ladder stays up while the first land's looks are derived.
    for k in 0..6 {
        call(&r, &mut s, "brush.stroke", land_line(None, "add", (600.0 + 200.0 * f64::from(k), 600.0), (1.5, 0.3), 20)).unwrap();
    }
    s.work(&p, tight).unwrap();
    // The dense side erased a quarter at a time (lines are updated only every few calls), until a
    // look is held back.
    let quarter = |k: u32| land_line(Some(land), "remove", (0.0, -40.0 + 84.0 * f64::from(k)), (0.0, 8.0), 11);
    let mut erased = 0;
    let held = loop {
        assert!(erased < 4, "no look was held back");
        call(&r, &mut s, "brush.stroke", quarter(erased)).unwrap();
        erased += 1;
        s.work(&p, tight).unwrap();
        let look = s.look_of(land).unwrap();
        if look.simplified {
            break look.clone();
        }
    };
    let Drawing::Region { detailed: edge, water: None, .. } = &held.drawing else { panic!("{:?}", held.drawing) };
    assert_eq!((held.water_left_out.as_ref(), held.coast_left_out.as_ref()), (None, None), "said of an edge whose line was not tried");
    assert_ne!(s.look_state(land), Some(LookState::WithoutWaterLine));
    // The ladder down: the line is tried on that very edge, and made or refused as a fresh one is.
    until_idle(&mut s, &p);
    let look = s.look_of(land).unwrap();
    let Drawing::Region { detailed, water, .. } = &look.drawing else { panic!("{:?}", look.drawing) };
    assert!(!look.simplified && Arc::ptr_eq(detailed, edge), "not the held edge");
    match water_line(&edge.region_in(None), &line, &s.map().unwrap().meta().limits, &WaterBudget::default()) {
        Ok(fresh) => assert!(water.as_ref().is_some_and(|set| *set.line == fresh), "never tried: {:?}", look.water_left_out),
        Err(_) => assert_no_line_and_said(&s, land, &line, "the held edge"),
    }
    // The rest erased, the line fits.
    for k in erased..4 {
        call(&r, &mut s, "brush.stroke", quarter(k)).unwrap();
    }
    until_idle(&mut s, &p);
    let look = s.look_of(land).unwrap();
    let Drawing::Region { detailed, water: Some(set), .. } = &look.drawing else { panic!("never tried again: {:?}", look.water_left_out) };
    assert!(*set.line == water_line(&detailed.region_in(None), &line, &s.map().unwrap().meta().limits, &WaterBudget::default()).unwrap());
    assert_eq!(s.look_state(land), Some(LookState::Ready));
}

/// #609, with coast treatments on: a land without its water line has no treatment either and says
/// why; a stroke that leaves its edge as it was does not try the line again, so its look is
/// reserved no room for a treatment, as with treatments off.
#[test]
fn a_refused_water_line_takes_its_coast_treatment_with_it_and_is_not_tried_on_the_same_edge() {
    let r = registry();
    let p = Threads(1);
    let run = |treatments: bool| {
        let (s, line) = line_past_its_cap();
        let mut s = s.with_coast_treatments(treatments);
        let land = square(&s);
        let first = s.work(&p, BUDGET).unwrap();
        assert_eq!(first.ran, [0, 0, 1]);
        let before = painted(&s, land).1;
        call(&r, &mut s, "brush.stroke", land_line(Some(land), "add", (100.0, 100.0), (1.0, 0.0), 10)).unwrap();
        let after = painted(&s, land).1;
        assert!(before.outline == after.outline && before.entries.len() < after.entries.len(), "the stroke changed the outline");
        let second = s.work(&p, BUDGET).unwrap();
        assert_eq!(second.ran, [0, 0, 1]);
        assert_no_line_and_said(&s, land, &line, "after a stroke inland");
        let coast = s.look_of(land).unwrap().coast_left_out.as_ref().map(|m| m.key().to_owned());
        assert_eq!(coast.as_deref(), treatments.then_some(fantasymapcraft_engine::schedule::COAST_BESIDE_A_REFUSED_LINE));
        (first.reserved, second.reserved)
    };
    let (on, off) = (run(true), run(false));
    // (The look with treatments on holds one message more.)
    assert!(on.0 > off.0, "the first look reserved no room for its treatment");
    assert!(on.1.abs_diff(off.1) < (on.0 - off.0) / 8, "the line was tried again on the same edge: {on:?}, {off:?} with treatments off");
}

/// #609: a land whose rough edge itself is refused (a coast so long that its samples pass their
/// cap) has its whole look refused with the edge's reason, as before, and nothing is said of its
/// water line, which such a square's few points would fit.
#[test]
fn a_refused_edge_still_refuses_the_whole_look() {
    use fantasymapcraft_brush_model::{TipRun, Tips};
    use fantasymapcraft_geom::{GridPoint, MultiPolygon, Polygon, Ring};
    let p = Threads(1);
    let limits = fantasymapcraft_base::Limits::default();
    let pack = development_pack().unwrap();
    let recipe = |b: &BrushRef| pack.brush(b.id.as_str()).filter(|r| r.version == b.version);
    for (side_mu, refused) in [(256, false), (limits.max_extent_mu() - 10, true)] {
        let side = side_mu * 1024;
        let corners = [(0, 0), (side, 0), (side, side), (0, side)].map(|(x, y)| GridPoint::new(x, y));
        let body = MultiPolygon::new([Polygon::new(Ring::new(corners, &limits).unwrap(), [])]);
        let mut s = filled_session(body, Some(Tips { moved: [0; 2], draw_scale: 0.5, runs: vec![TipRun { first_segment: 0, brush: brush("land-rough") }] }));
        // Room for the look of the long coast: the estimate of it is past the default room.
        s.set_memory_limits(fantasymapcraft_engine::MemoryLimits { budget: u64::MAX / 4, derived_cap: u64::MAX / 4, ..s.memory_limits() }).unwrap();
        let land = square(&s);
        until_idle(&mut s, &p);
        let (_, painted) = painted(&s, land);
        let (styles, _) = edge_styles(&painted, recipe).unwrap();
        let edge = derive_edge(&painted.outline, &styles, Lod::FULL, &limits, &EdgeBudget::default(), None);
        assert_eq!(edge.is_err(), refused, "{side_mu} map units a side");
        let look = s.look_of(land).unwrap();
        match (&look.drawing, edge) {
            (Drawing::Region { detailed, water: Some(_), .. }, Ok(edge)) => assert!(detailed.rings().eq(edge.rings())),
            (Drawing::Refused { reason }, Err(e)) => assert_eq!(*reason, fantasymapcraft_base::Explain::message(&e).english()),
            (drawing, _) => panic!("{side_mu} map units a side: {drawing:?}"),
        }
        assert_eq!(look.water_left_out, None);
    }
}
