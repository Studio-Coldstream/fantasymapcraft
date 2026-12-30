//! The transaction clauses of architecture §3.6 with strokes (P1b-T1, p1b-plan §4): views and
//! order, tagged results, semantic dependencies, keeping results on an equal base, failure and
//! rebase, cancel, undo across committed, pending and `Committing` work, agent calls during a
//! stroke, and locks.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use fantasymapcraft_base::{Explain, InvocationId, Message, ObjectId, Parallel, Sample, Seed, Tool, TxId};
use fantasymapcraft_brush::IncrementalChain;
use fantasymapcraft_brush_model::{BrushId, BrushRef, Device, Mode, Painted, Ribbon};
use fantasymapcraft_doc::{Bookkeeping, CoreKind, MapKind, PaintedKind, Payload};
use fantasymapcraft_engine::looks::{development, development_pack};
use fantasymapcraft_engine::{
    BrushEvaluator, InvocationStatus, Painting, Publication, Session, Settled, StrokeContext, StrokeEvaluator, StrokeSession, StrokeStart, StrokeTarget,
    TailTag, ToolError, TxState, WorkBudget,
};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, MultiPolygon, boolean};
use serde_json::{Value, json};

use crate::{admit, admit_as, call, registry, world_session};

/// Runs the jobs one by one, in order.
struct Serial;

impl Parallel for Serial {
    fn for_each_index(&self, n: usize, job: &(dyn Fn(usize) + Sync)) {
        (0..n).for_each(job);
    }
}

/// [`world_session`] in the development look with the development pack (its brushes).
fn session() -> Session {
    let (s, _) = world_session();
    s.with_look(development(MapKind::World).unwrap()).with_packs([crate::test_pack(), development_pack().unwrap()])
}

/// The land square of [`world_session`], from (0, 0) to (256, 256).
fn square(s: &Session) -> ObjectId {
    s.map().unwrap().layer(CoreKind::WorldLand).unwrap().nodes[0].objects()[0]
}

fn ui() -> fantasymapcraft_engine::Authority {
    fantasymapcraft_engine::Authority::without_files(fantasymapcraft_engine::Caller::Ui)
}

fn sin_cos(turns: f64) -> (f64, f64) {
    fantasymapcraft_base::canon::canon_sin_cos(turns)
}

/// A wavy mouse gesture of `n` samples 8 ms apart from (`x`, `y`) heading `turns`.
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

/// A Land-rough stroke on `target`, seeded with `seed`.
fn land(target: StrokeTarget, seed: u64) -> StrokeStart {
    StrokeStart {
        target,
        brush: BrushRef { id: BrushId::new("land-rough").unwrap(), version: 1 },
        mode: Mode::Add,
        device: Device::Mouse,
        seed: Some(Seed(seed)),
        roughness: None,
    }
}

fn new_land() -> StrokeTarget {
    StrokeTarget::New { kind: PaintedKind::Region, core: CoreKind::WorldLand, layer: None }
}

/// Opens `start` and feeds it `samples`; the stroke is left open.
fn open(s: &mut Session, start: StrokeStart, samples: &[Sample]) -> (StrokeSession, TailTag) {
    let mut stroke = StrokeSession::begin(s, start, &ui()).unwrap();
    let mut tag = None;
    for chunk in samples.chunks(6) {
        let out = stroke.push(s, chunk).unwrap();
        tag = Some(TailTag { tx: out.tx, revision: out.open().unwrap().revision });
    }
    (stroke, tag.unwrap())
}

/// Draws `start` along `samples` and seals it: sealed, its stored result not computed yet.
fn draw(s: &mut Session, start: StrokeStart, samples: &[Sample]) -> TxId {
    let (stroke, _) = open(s, start, samples);
    let tx = stroke.tx();
    stroke.seal(s).unwrap();
    tx
}

/// Runs the scheduler until nothing waits.
fn until_idle(s: &mut Session) {
    for _ in 0..200 {
        let r = s.work(&Serial, WorkBudget { max_jobs: 8, backlog: 1024 }).unwrap();
        if r.backlog == 0 && r.ran == [0, 0, 0] {
            return;
        }
    }
    panic!("the scheduler did not come to rest");
}

fn painted(s: &Session, id: ObjectId) -> Painted {
    match s.view().0.unwrap().object(id).unwrap().payload() {
        Payload::Painted { painted, .. } => painted.clone(),
        _ => panic!("not painted"),
    }
}

fn committed_painted(s: &Session, id: ObjectId) -> Painted {
    match s.map().unwrap().object(id).unwrap().payload() {
        Payload::Painted { painted, .. } => painted.clone(),
        _ => panic!("not painted"),
    }
}

/// Whether every part of `a` lies in `b`.
fn covers(b: &MultiPolygon, a: &MultiPolygon) -> bool {
    boolean(a, b, BoolOp::Difference, &fantasymapcraft_base::Limits::default(), &BooleanBudget::default()).unwrap().is_empty()
}

fn txs(settled: &[Settled]) -> Vec<TxId> {
    settled.iter().map(Settled::tx).collect()
}

/// The object a committed stroke painted.
fn object_of(settled: &[Settled], tx: TxId) -> ObjectId {
    let Some(Settled::Committed(c)) = settled.iter().find(|x| x.tx() == tx) else { panic!("{settled:?}") };
    ObjectId::from_raw(c.outcome.value["ids"]["object"].as_u64().unwrap()).unwrap()
}

/// [`session`] with a second land object, an island apart from the square, committed.
fn with_island(evaluator: Option<Arc<dyn StrokeEvaluator>>) -> (Session, ObjectId) {
    let mut s = session();
    if let Some(e) = evaluator {
        s = s.with_stroke_evaluator(e);
    }
    let tx = draw(&mut s, land(new_land(), 3), &gesture(50, 400.0, 400.0, 0.1));
    let island = object_of(&s.settle(), tx);
    (s, island)
}

/// [`BrushEvaluator`], counting the stored results it computes and refusing ribbons of one seed.
#[derive(Debug)]
struct Counting {
    count: AtomicUsize,
    refuse: Option<Seed>,
}

impl Counting {
    fn new(refuse: Option<Seed>) -> Arc<Counting> {
        Arc::new(Counting { count: AtomicUsize::new(0), refuse })
    }

    fn count(&self) -> usize {
        self.count.load(Ordering::Relaxed)
    }
}

/// What [`Counting`] says when it refuses a ribbon.
const REFUSED: &str = "This stroke is refused for the test.";

impl StrokeEvaluator for Counting {
    fn versions(&self) -> Vec<(&'static str, u32)> {
        BrushEvaluator.versions()
    }

    fn wet_chain(&self, cx: &StrokeContext<'_>) -> Result<IncrementalChain, ToolError> {
        BrushEvaluator.wet_chain(cx)
    }

    fn paint(&self, kind: PaintedKind, before: Option<&Painted>, ribbon: Ribbon, cx: &StrokeContext<'_>) -> Result<Painting, ToolError> {
        self.count.fetch_add(1, Ordering::Relaxed);
        if Some(ribbon.seed) == self.refuse {
            return Err(ToolError::Failed(Message::new(REFUSED)));
        }
        BrushEvaluator.paint(kind, before, ribbon, cx)
    }
}

/// The square's outline after Land-rough strokes (each a seed and a path), each drawn and
/// committed alone in turn: what a stack of pending strokes must come to.
fn reference(strokes: &[(u64, &[Sample])]) -> MultiPolygon {
    let mut s = session();
    let sq = square(&s);
    for (seed, samples) in strokes {
        draw(&mut s, land(StrokeTarget::Object(sq), *seed), samples);
        s.settle();
    }
    committed_painted(&s, sq).outline.to_region()
}

#[test]
fn a_sealed_and_an_open_stroke_on_one_coast_stack_as_views_and_commit_in_order() {
    let mut s = session();
    let sq = square(&s);
    let committed = s.map().unwrap().semantic_hash();
    let (a_path, b_path) = (gesture(40, 230.0, 60.0, 0.0), gesture(30, 230.0, 180.0, 0.0));
    let a = draw(&mut s, land(StrokeTarget::Object(sq), 1), &a_path);
    let (b, tag) = open(&mut s, land(StrokeTarget::Object(sq), 2), &b_path);
    assert_eq!(s.pending().collect::<Vec<_>>(), [(a, TxState::Sealed), (b.tx(), TxState::Open)]);
    until_idle(&mut s);
    // A's stored result is its own view, beneath B's; the committed map has neither.
    let with_a = painted(&s, sq).outline.to_region();
    assert_eq!(s.map().unwrap().semantic_hash(), committed, "nothing pending is mixed into the committed map");
    assert!(!covers(&committed_painted(&s, sq).outline.to_region(), &with_a), "A's view differs from the committed square");
    let (_, tail) = s.open_tail(tag).expect("B's tail is computed");
    assert!(covers(&tail.outline.to_region(), &with_a), "B's tail stands on A's view, not the committed square");
    // Commits follow admission: A, ready, commits with B still open; B only once sealed.
    let mut order = txs(&s.commit_ready());
    assert_eq!(order, [a], "A commits; nothing behind the open stroke does");
    assert_eq!(s.state(b.tx()), Some(TxState::Open));
    let b_tx = b.tx();
    b.seal(&mut s).unwrap();
    order.extend(txs(&s.settle()));
    assert_eq!(order, [a, b_tx]);
    assert_eq!(committed_painted(&s, sq).outline.to_region(), reference(&[(1, &a_path), (2, &b_path)]), "A then B, as if drawn one after the other");
}

#[test]
fn a_result_on_the_view_of_a_withdrawn_stroke_is_dropped_for_each_object() {
    let (mut s, island) = with_island(None);
    let sq = square(&s);
    let (a_path, b_path, c_path) = (gesture(40, 230.0, 60.0, 0.0), gesture(30, 230.0, 180.0, 0.0), gesture(30, 420.0, 390.0, 0.3));
    let a = draw(&mut s, land(StrokeTarget::Object(sq), 1), &a_path);
    let b = draw(&mut s, land(StrokeTarget::Object(sq), 2), &b_path);
    let c = draw(&mut s, land(StrokeTarget::Object(island), 4), &c_path);
    until_idle(&mut s);
    assert!(![a, b, c].iter().any(|t| s.is_evaluating(*t)));
    // Results computed on the views above A, for the square and for the island.
    let (on_square, on_island) = (s.compute(b).unwrap(), s.compute(c).unwrap());
    let island_before = painted(&s, island);
    s.withdraw(a).unwrap();
    assert_eq!(s.publish(on_square), Publication::Dropped, "the square's result stood on A's view");
    assert_eq!(s.publish(on_island), Publication::Dropped, "the island's result stood on A's view too");
    // What B read changed, so its stored result is computed again; C's island did not change.
    assert!(s.is_evaluating(b), "B read the square with A");
    assert!(!s.is_evaluating(c), "C's stored result stands");
    assert_eq!(painted(&s, island), island_before);
    let settled = s.settle();
    assert_eq!(txs(&settled), [b, c]);
    assert_eq!(committed_painted(&s, sq).outline.to_region(), reference(&[(2, &b_path)]), "the square has B alone");
}

#[test]
fn a_stroke_on_another_object_is_not_recomputed_when_an_earlier_one_changes() {
    let counting = Counting::new(None);
    let (mut s, island) = with_island(Some(counting.clone()));
    // A makes new land in the same core layer (it writes the layer's objects); B paints the island.
    let a = draw(&mut s, land(new_land(), 1), &gesture(40, -300.0, -300.0, 0.0));
    let b = draw(&mut s, land(StrokeTarget::Object(island), 2), &gesture(30, 420.0, 390.0, 0.3));
    until_idle(&mut s);
    let (evaluated, island_now) = (counting.count(), painted(&s, island));
    // A changes its result twice: withdrawn, after it was computed.
    s.withdraw(a).unwrap();
    until_idle(&mut s);
    assert!(!s.is_evaluating(b));
    assert_eq!(counting.count(), evaluated, "B, which reads only its island, is not computed again");
    assert_eq!(painted(&s, island), island_now);
    assert_eq!(txs(&s.settle()), [b]);

    // An agent's stroke (computed on arrival) on the island, behind new land in the same layer:
    // the new land's stored result comes in, and the island's stroke is not computed again.
    let r = registry();
    let a = draw(&mut s, land(new_land(), 5), &gesture(40, -300.0, 300.0, 0.0));
    let samples: Vec<Value> = gesture(30, 410.0, 420.0, 0.6).iter().map(|x| json!({ "t_ms": x.t_ms, "x": x.x, "y": x.y, "scale": 0.5 })).collect();
    let agent = json!({ "target": island.raw(), "seed": 6, "brush": { "id": "land-rough", "version": 1 }, "mode": "add", "input": { "device": "mouse", "samples": samples } });
    let b = admit(&r, &mut s, "brush.stroke", agent).unwrap().tx;
    let before = counting.count();
    until_idle(&mut s);
    assert!(!s.is_evaluating(a));
    assert_eq!(counting.count(), before + 1, "only the new land's stored result was computed");
    assert_eq!(txs(&s.settle()), [a, b]);
}

#[test]
fn a_stroke_reading_a_changed_coast_is_recomputed() {
    let counting = Counting::new(None);
    let mut s = session().with_stroke_evaluator(counting.clone());
    let sq = square(&s);
    let (a_path, b_path) = (gesture(40, 230.0, 60.0, 0.0), gesture(30, 230.0, 100.0, 0.0));
    let a = draw(&mut s, land(StrokeTarget::Object(sq), 1), &a_path);
    let b = draw(&mut s, land(StrokeTarget::Object(sq), 2), &b_path);
    until_idle(&mut s);
    let evaluated = counting.count();
    s.withdraw(a).unwrap();
    assert!(s.is_evaluating(b), "B read the coast A changed");
    until_idle(&mut s);
    assert_eq!(counting.count(), evaluated + 1, "B is computed again, once");
    assert_eq!(txs(&s.settle()), [b]);
    assert_eq!(committed_painted(&s, sq).outline.to_region(), reference(&[(2, &b_path)]), "on the square without A");
}

#[test]
fn an_equal_canonical_result_keeps_the_later_strokes_results() {
    let counting = Counting::new(None);
    let (mut s, island) = with_island(Some(counting.clone()));
    let sq = square(&s);
    let a = draw(&mut s, land(StrokeTarget::Object(sq), 1), &gesture(40, 230.0, 60.0, 0.0));
    let b = draw(&mut s, land(StrokeTarget::Object(island), 2), &gesture(30, 420.0, 390.0, 0.3));
    until_idle(&mut s);
    let (evaluated, view) = (counting.count(), s.view().1);
    let on_b = s.compute(b).unwrap();
    // A commits with the result it was staged with: B's base view does not change.
    let Some(Settled::Committed(c)) = s.commit_next() else { panic!("A commits") };
    assert_eq!(c.tx, a);
    assert_eq!(s.view().1, view, "B's view is kept");
    assert_eq!(s.publish(on_b), Publication::Applied, "a result computed on it before A's commit still applies");
    assert!(!s.is_evaluating(b));
    assert_eq!(txs(&s.settle()), [b]);
    assert_eq!(counting.count(), evaluated, "nothing was computed again");
}

#[test]
fn an_earlier_stroke_that_fails_is_reported_and_the_later_one_rebased_and_committed() {
    let counting = Counting::new(Some(Seed(13)));
    let mut s = session().with_stroke_evaluator(counting.clone());
    let sq = square(&s);
    let b_path = gesture(30, 230.0, 100.0, 0.0);
    let a = draw(&mut s, land(StrokeTarget::Object(sq), 13), &gesture(40, 230.0, 60.0, 0.0));
    let b = draw(&mut s, land(StrokeTarget::Object(sq), 2), &b_path);
    let settled = s.settle();
    assert_eq!(txs(&settled), [a, b], "the failure is reported, in order, before the commit after it");
    let Settled::Failed { error, .. } = &settled[0] else { panic!("{settled:?}") };
    assert_eq!(error.message().english(), REFUSED, "with its reason");
    assert!(matches!(settled[1], Settled::Committed(_)), "B is never lost because A failed");
    assert_eq!(s.state(a), Some(TxState::Failed));
    assert_eq!(committed_painted(&s, sq).outline.to_region(), reference(&[(2, &b_path)]), "B was rebased onto the square without A");
}

#[test]
fn cancelling_the_open_stroke_commits_the_sealed_one_before_it() {
    let mut s = session();
    let sq = square(&s);
    let a_path = gesture(40, 230.0, 60.0, 0.0);
    let a = draw(&mut s, land(StrokeTarget::Object(sq), 1), &a_path);
    let (b, _) = open(&mut s, land(StrokeTarget::Object(sq), 2), &gesture(30, 230.0, 180.0, 0.0));
    let b_tx = b.tx();
    b.cancel(&mut s).unwrap();
    assert_eq!(s.state(b_tx), Some(TxState::Cancelled));
    assert_eq!(s.state(a), Some(TxState::Sealed), "the cancel took only the open stroke");
    assert_eq!(txs(&s.settle()), [a]);
    assert_eq!(committed_painted(&s, sq).outline.to_region(), reference(&[(1, &a_path)]));
}

/// Undoes, as the user does, through `history.undo`.
fn undo(s: &mut Session) -> Result<fantasymapcraft_engine::Outcome, fantasymapcraft_engine::Refusal> {
    let r = registry();
    let (authority, cancel) = (ui(), fantasymapcraft_derive::CancelToken::new());
    let call = fantasymapcraft_engine::Call { invocation: None, authority: &authority, cancel: &cancel, progress: &fantasymapcraft_derive::NoProgress };
    match r.admit(s, "history.undo", json!({}), &call)? {
        fantasymapcraft_engine::Admission::Done(o) => Ok(*o),
        fantasymapcraft_engine::Admission::Pending { admitted, .. } => {
            let settled = s.settle();
            match settled.iter().find(|x| x.tx() == admitted.tx) {
                Some(Settled::Committed(c)) => Ok(c.outcome.clone()),
                other => panic!("the undo did not commit: {other:?}"),
            }
        }
    }
}

#[test]
fn undo_with_one_committed_and_one_pending_stroke_withdraws_the_pending_one_first() {
    let mut s = session();
    let sq = square(&s);
    let start = s.map().unwrap().semantic_hash();
    let a = draw(&mut s, land(StrokeTarget::Object(sq), 1), &gesture(40, 230.0, 60.0, 0.0));
    s.settle();
    let after_a = s.map().unwrap().semantic_hash();
    let b = draw(&mut s, land(StrokeTarget::Object(sq), 2), &gesture(30, 230.0, 180.0, 0.0));
    let first = undo(&mut s).unwrap();
    assert_eq!(first.value["undone"], "withdrawn");
    assert_eq!(s.state(b), Some(TxState::Cancelled), "the pending stroke goes first");
    assert_eq!(s.map().unwrap().semantic_hash(), after_a, "the committed one stays");
    undo(&mut s).unwrap();
    assert_eq!(s.state(a), Some(TxState::Committed));
    assert_eq!(s.map().unwrap().semantic_hash(), start, "then the committed one is reverted");
}

#[test]
fn undo_of_a_committing_stroke_waits_for_its_outcome_then_reverts() {
    let mut s = session();
    let sq = square(&s);
    let start = s.map().unwrap().semantic_hash();
    let a = draw(&mut s, land(StrokeTarget::Object(sq), 1), &gesture(40, 230.0, 60.0, 0.0));
    // Handed to the writer: its stored result final, its command assigned; not withdrawable.
    assert_eq!(s.begin_commit(), Some(a));
    assert_eq!(s.state(a), Some(TxState::Committing));
    assert!(matches!(s.withdraw(a), Err(ToolError::NotPending { .. })));
    assert_eq!(s.map().unwrap().semantic_hash(), start, "not committed yet");
    // Undo waits for its outcome, then undoes it as a step.
    let outcome = undo(&mut s).unwrap();
    assert_eq!(s.state(a), Some(TxState::Committed));
    assert!(outcome.value.get("undone").is_some_and(|v| v != "withdrawn"), "{:?}", outcome.value);
    assert_eq!(s.map().unwrap().semantic_hash(), start, "reverted");
    assert_eq!(s.history().redo_steps().map(|step| step.tool).collect::<Vec<_>>(), [fantasymapcraft_engine::tools::brush::STROKE], "and offered for redo");
}

#[test]
fn undo_is_refused_while_a_stroke_is_open_even_with_pending_ones_beneath() {
    let mut s = session();
    let sq = square(&s);
    let a = draw(&mut s, land(StrokeTarget::Object(sq), 1), &gesture(40, 230.0, 60.0, 0.0));
    let (b, _) = open(&mut s, land(StrokeTarget::Object(sq), 2), &gesture(30, 230.0, 180.0, 0.0));
    let refusal = undo(&mut s).unwrap_err();
    assert_eq!(refusal.error, ToolError::StrokeOpen);
    assert_eq!(s.pending().collect::<Vec<_>>(), [(a, TxState::Sealed), (b.tx(), TxState::Open)], "nothing was withdrawn");
    b.cancel(&mut s).unwrap();
}

#[test]
fn a_withdrawn_stroke_offers_no_redo() {
    let r = registry();
    let mut s = session();
    let sq = square(&s);
    let a = draw(&mut s, land(StrokeTarget::Object(sq), 1), &gesture(40, 230.0, 60.0, 0.0));
    undo(&mut s).unwrap();
    assert_eq!(s.state(a), Some(TxState::Cancelled));
    let refusal = call(&r, &mut s, "history.redo", json!({})).unwrap_err();
    assert_eq!(refusal.error, ToolError::NothingToRedo, "its input is gone");
}

#[test]
fn an_agent_batch_during_a_stroke_reports_pending_then_still_pending_and_commits_after_it() {
    let r = registry();
    let mut s = session();
    let sq = square(&s);
    let (stroke, _) = open(&mut s, land(StrokeTarget::Object(sq), 1), &gesture(40, 230.0, 60.0, 0.0));
    // An agent's calls while the pen is down: admitted pending, behind the stroke.
    let ids = [InvocationId::new("agent-1").unwrap(), InvocationId::new("agent-2").unwrap()];
    let steps = [("layer.add", json!({ "core": "world.water", "name": "Shoals" })), ("layer.set_visible", json!({ "core": "world.water", "on": false }))];
    let mut batch = Vec::new();
    for (id, (name, params)) in ids.iter().zip(&steps) {
        let admitted = admit_as(&r, &mut s, Some(id), name, params.clone()).unwrap();
        assert_eq!(admitted.value["state"], "sealed", "pending, not failed");
        batch.push(admitted.tx);
    }
    // Asked again, it is still pending: never failed, never ahead of the stroke.
    for (id, (name, params)) in ids.iter().zip(&steps) {
        let refusal = crate::submit(&r, &mut s, id, name, params.clone()).unwrap_err();
        assert!(matches!(refusal.error, ToolError::StillPending { .. }), "{:?}", refusal.error);
        assert!(matches!(s.invocation_status(id), InvocationStatus::Pending(_)));
    }
    assert!(batch.iter().all(|t| s.state(*t) == Some(TxState::Sealed)));
    let stroke_tx = stroke.tx();
    stroke.seal(&mut s).unwrap();
    let mut commands = Vec::new();
    for (id, (name, params)) in ids.iter().zip(&steps) {
        let outcome = crate::submit(&r, &mut s, id, name, params.clone()).unwrap();
        commands.push(outcome.value["command"].as_u64().unwrap());
    }
    assert_eq!(s.state(stroke_tx), Some(TxState::Committed), "the stroke committed first");
    let stroke_command = s.history().undo_steps().find(|step| step.tool == fantasymapcraft_engine::tools::brush::STROKE).unwrap().command.get();
    assert!(commands.iter().all(|c| *c > stroke_command), "the batch commits after the stroke: {stroke_command} {commands:?}");
    assert!(commands.windows(2).all(|w| w[1] > w[0]), "in its own order: {commands:?}");
    assert!(ids.iter().all(|id| matches!(s.invocation_status(id), InvocationStatus::Committed(_))));
}

#[test]
fn an_edit_of_a_locked_object_or_layer_is_refused_before_it_applies() {
    let r = registry();
    let locked = |e: &ToolError| e.message().english().contains("locked");
    // A locked layer: the square's.
    let mut s = session();
    let sq = square(&s);
    let layer = s.map().unwrap().layer(CoreKind::WorldLand).unwrap().nodes[0].id.0.raw();
    call(&r, &mut s, "layer.set_locked", json!({ "layer": layer, "on": true })).unwrap();
    let before = s.map().unwrap().semantic_hash();
    let refused = StrokeSession::begin(&mut s, land(StrokeTarget::Object(sq), 1), &ui()).unwrap_err();
    assert!(locked(&refused), "refused at pen-down: {refused:?}");
    let refused = StrokeSession::begin(&mut s, land(new_land(), 1), &ui()).unwrap_err();
    assert!(locked(&refused), "new land goes into the locked layer: {refused:?}");
    let samples: Vec<Value> = gesture(30, 230.0, 60.0, 0.0).iter().map(|x| json!({ "t_ms": x.t_ms, "x": x.x, "y": x.y, "scale": 0.5 })).collect();
    let agent = json!({ "target": sq.raw(), "brush": { "id": "land-rough", "version": 1 }, "mode": "add", "input": { "device": "mouse", "samples": samples } });
    assert!(locked(&call(&r, &mut s, "brush.stroke", agent).unwrap_err().error));
    assert_eq!(s.pending().count(), 0);
    assert_eq!(s.map().unwrap().semantic_hash(), before, "nothing applied");

    // A lock still pending is the view a stroke begins on.
    let mut s = session();
    let sq = square(&s);
    admit(&r, &mut s, "layer.set_locked", json!({ "core": "world.land", "on": true })).unwrap();
    assert!(locked(&StrokeSession::begin(&mut s, land(StrokeTarget::Object(sq), 1), &ui()).unwrap_err()));

    // A locked object in an unlocked layer.
    let (_, map) = world_session();
    let mut content = map.object(sq).unwrap().content().clone();
    content.locked = true;
    let map = map.with_object(sq, content, &mut Bookkeeping::default()).unwrap();
    let mut s = Session::with_map(map, Some(development(MapKind::World).unwrap())).unwrap().with_packs([crate::test_pack(), development_pack().unwrap()]);
    let refused = StrokeSession::begin(&mut s, land(StrokeTarget::Object(sq), 1), &ui()).unwrap_err();
    assert!(refused.message().english().contains("object is locked"), "{refused:?}");
    // Other objects of the layer are not.
    let other = StrokeSession::begin(&mut s, land(new_land(), 1), &ui()).unwrap();
    other.cancel(&mut s).unwrap();
    // A gesture that would also paint the locked object is refused when it is sealed, before
    // anything of it applies.
    let both = Arc::new(Both { also: std::sync::atomic::AtomicU64::new(sq.raw()) });
    let mut s = s.with_stroke_evaluator(both);
    let before = s.view().0.unwrap().semantic_hash();
    let (stroke, _) = open(&mut s, land(new_land(), 1), &gesture(30, -300.0, -300.0, 0.0));
    let refused = stroke.seal(&mut s).unwrap_err();
    assert!(refused.message().english().contains("object is locked"), "{refused:?}");
    assert_eq!(s.pending().count(), 0);
    assert_eq!(s.view().0.unwrap().semantic_hash(), before);
}

/// `Committing` with a recovery folder: the journal takes other records between the hand-off and
/// the write.
mod durability {
    use std::sync::Arc;

    use fantasymapcraft_base::WallClock;
    use fantasymapcraft_base::io::OwnedDir;
    use fantasymapcraft_engine::{DurableOptions, Session, Settled, StrokeTarget, TxState};
    use fantasymapcraft_format::Stamp;
    use fantasymapcraft_testkit::memfs::{MemDir, MemFs};

    use super::{draw, gesture, land, open, session, square};

    #[derive(Debug)]
    struct Still;

    impl WallClock for Still {
        fn unix_ms(&self) -> i64 {
            1_800_000_000_000
        }
    }

    pub(super) fn options() -> DurableOptions {
        DurableOptions::new(Stamp::new("fantasymapcraft-test", 0, 0).unwrap(), Arc::new(Still))
    }

    pub(super) fn owned(dir: &MemDir) -> OwnedDir {
        OwnedDir::new(Box::new(dir.clone()))
    }

    #[test]
    fn a_stroke_sealed_while_another_is_committing_commits_after_it_and_both_recover() {
        let fs = MemFs::new();
        let dir = fs.dir("recovery");
        let mut s = session();
        s.attach(owned(&dir), options()).unwrap();
        let sq = square(&s);
        let a = draw(&mut s, land(StrokeTarget::Object(sq), 1), &gesture(40, 230.0, 60.0, 0.0));
        let (b, _) = open(&mut s, land(StrokeTarget::Object(sq), 2), &gesture(30, 230.0, 180.0, 0.0));
        assert_eq!(s.begin_commit(), Some(a));
        // B's seal journals its envelope while A waits to be written.
        let b_tx = b.tx();
        b.seal(&mut s).unwrap();
        assert_eq!(s.state(a), Some(TxState::Committing));
        let settled = s.settle();
        let commands: Vec<(fantasymapcraft_base::TxId, u64)> = settled
            .iter()
            .map(|x| match x {
                Settled::Committed(c) => (c.tx, c.command.get()),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(commands.iter().map(|c| c.0).collect::<Vec<_>>(), [a, b_tx]);
        assert!(commands[0].1 < commands[1].1, "{commands:?}");
        let expected = s.map().unwrap().semantic_hash();
        drop(s);
        fs.reboot();
        let (s, _) = Session::recover(owned(&dir), None, options()).unwrap();
        assert_eq!(s.map().unwrap().semantic_hash(), expected, "both recover");
        assert!(s.recovered_strokes().is_empty(), "neither is offered again");
    }
}

/// [`BrushEvaluator`] whose strokes on any object but `also` paint `also` too: one gesture over
/// two objects (HP-13 F4), as a group shove will.
#[derive(Debug)]
struct Both {
    also: std::sync::atomic::AtomicU64,
}

impl StrokeEvaluator for Both {
    fn versions(&self) -> Vec<(&'static str, u32)> {
        BrushEvaluator.versions()
    }

    fn wet_chain(&self, cx: &StrokeContext<'_>) -> Result<IncrementalChain, ToolError> {
        BrushEvaluator.wet_chain(cx)
    }

    fn paint(&self, kind: PaintedKind, before: Option<&Painted>, ribbon: Ribbon, cx: &StrokeContext<'_>) -> Result<Painting, ToolError> {
        BrushEvaluator.paint(kind, before, ribbon, cx)
    }

    fn also(&self, target: Option<ObjectId>, _: &Ribbon, _: &fantasymapcraft_doc::Map) -> Option<Vec<ObjectId>> {
        let also = ObjectId::from_raw(self.also.load(Ordering::Relaxed));
        Some(also.filter(|a| Some(*a) != target).into_iter().collect())
    }
}

/// [`with_island`] under [`Both`], painting the island too.
fn two_objects() -> (Session, ObjectId) {
    let both = Arc::new(Both { also: std::sync::atomic::AtomicU64::new(0) });
    let (s, island) = with_island(Some(both.clone()));
    both.also.store(island.raw(), Ordering::Relaxed);
    (s, island)
}

fn region(s: &Session, id: ObjectId) -> MultiPolygon {
    committed_painted(s, id).outline.to_region()
}

/// The Sea brush's stroke ([`StrokeTarget::Through`]): it takes away from every piece of land it crosses, whichever it names, as from each
/// alone; what it passes by, and what is locked or hidden, stays bit for bit, and that is said. One undo step; an agent's is the same.
#[test]
fn a_stroke_through_land_takes_away_from_all_it_crosses() {
    let r = registry();
    let mut s = session();
    let fill = |s: &mut Session, ring: Value, layer: Option<u64>| {
        let mut p = json!({ "rings": [ring] });
        if let Some(l) = layer {
            p["layer"] = json!(l);
        }
        let out = call(&r, s, "land.fill_polygon", p).unwrap().value;
        ObjectId::from_raw(out["ids"]["object"].as_u64().unwrap()).unwrap()
    };
    let square = |s: &mut Session, x: f64, layer: Option<u64>| fill(s, json!([[x, 0.0], [x + 80.0, 0.0], [x + 80.0, 200.0], [x, 200.0]]), layer);
    let layer =
        |s: &mut Session, name: &str| call(&r, s, "layer.add", json!({"core":"world.land","name":name})).unwrap().value["ids"]["layer"].as_u64().unwrap();
    // The map has a square already.
    let (a, b) = (self::square(&s), square(&mut s, 280.0, None));
    let (hidden, shut) = (layer(&mut s, "Hidden"), layer(&mut s, "Shut"));
    let c = square(&mut s, 380.0, Some(hidden));
    let locked = square(&mut s, 400.0, Some(shut));
    // The stroke ends in the bend of it, within its bounds, and does not cross it: the newest, and the one named.
    let past = fill(&mut s, json!([[540.0, 0.0], [560.0, 0.0], [560.0, 200.0], [480.0, 200.0], [480.0, 180.0], [540.0, 180.0]]), None);
    call(&r, &mut s, "layer.set_visible", json!({"layer":hidden,"on":false})).unwrap();
    call(&r, &mut s, "layer.set_locked", json!({"layer":shut,"on":true})).unwrap();

    let path: Vec<Sample> = gesture(60, -40.0, 100.0, 0.0).into_iter().enumerate().map(|(i, p)| Sample { x: -40.0 + 9.0 * i as f64, y: 100.0, ..p }).collect();
    let sea = |target| StrokeStart { mode: Mode::Remove, ..land(target, 7) };
    let before = s.clone();
    let start = s.map().unwrap().semantic_hash();
    let tx = draw(&mut s, sea(StrokeTarget::Through(past)), &path);
    let settled = s.settle();
    let Some(Settled::Committed(done)) = settled.iter().find(|x| x.tx() == tx) else { panic!("{settled:?}") };
    let (out, notices) = (&done.outcome.value, &done.outcome.notices);
    let changed: Vec<_> =
        out["changes"].as_array().unwrap().iter().map(|c| (c["object"].as_u64().unwrap(), c["change"].as_str().unwrap() != "unchanged")).collect();
    assert_eq!(changed, [(past.raw(), false), (a.raw(), true), (b.raw(), true)], "{out}");
    assert_eq!(out["stays"], json!(2));
    assert!(notices.iter().any(|n| n.english().contains("2 pieces of land") && n.english().contains("locked or hidden")), "{notices:?}");
    for id in [a, b] {
        let mut alone = before.clone();
        draw(&mut alone, sea(StrokeTarget::Object(id)), &path);
        alone.settle();
        assert_ne!(region(&s, id), region(&before, id));
        assert_eq!(region(&s, id), region(&alone, id), "as a stroke on it alone");
    }
    for id in [c, locked, past] {
        assert_eq!(committed_painted(&s, id), committed_painted(&before, id), "it stays as it was");
    }
    let taken = [a, b].map(|id| region(&s, id));
    let after = s.map().unwrap().semantic_hash();
    undo(&mut s).unwrap();
    assert_eq!(s.map().unwrap().semantic_hash(), start, "one step");

    // Of the layer of the one named alone: other layers' land stays, and is not told of.
    let mut w = before.clone();
    let other = call(&r, &mut w, "layer.add", json!({"core":"world.land","name":"Other"})).unwrap().value["ids"]["layer"].as_u64().unwrap();
    let there = square(&mut w, 200.0, Some(other));
    let (was, kept) = (committed_painted(&w, there), committed_painted(&w, c));
    let tx = draw(&mut w, sea(StrokeTarget::Within(past)), &path);
    let settled = w.settle();
    let Some(Settled::Committed(done)) = settled.iter().find(|x| x.tx() == tx) else { panic!("{settled:?}") };
    assert!(done.outcome.value.get("stays").is_none(), "{:?}", done.outcome.value);
    assert!(committed_painted(&w, there) == was && committed_painted(&w, c) == kept, "another layer's land stays");
    assert_eq!([a, b].map(|id| region(&w, id)), taken, "its own goes as through all");

    // A brush that only grazes the locked piece, its middle outside it and inside the hidden one, says of both that they stay.
    let grazing: Vec<Sample> = path.iter().enumerate().map(|(i, p)| Sample { x: 392.0, y: 20.0 + 2.0 * i as f64, ..*p }).collect();
    let mut g = before.clone();
    let tx = draw(&mut g, sea(StrokeTarget::Through(past)), &grazing);
    let settled = g.settle();
    let Some(Settled::Committed(done)) = settled.iter().find(|x| x.tx() == tx) else { panic!("{settled:?}") };
    assert_eq!(done.outcome.value["stays"], json!(2), "{:?}", done.outcome.value);
    assert_eq!(committed_painted(&g, locked), committed_painted(&before, locked));

    // Hidden land is not the land such a stroke is named for.
    let mut h = before.clone();
    let start_on_hidden = StrokeSession::begin(&mut h, sea(StrokeTarget::Through(c)), &ui());
    let why = start_on_hidden.map(|_| ()).unwrap_err().to_string();
    assert!(why.contains("hidden"), "{why}");
    assert_eq!(committed_painted(&h, c), committed_painted(&before, c));

    // An agent's, with a preview and without; and what is no such stroke is refused.
    let samples: Vec<Value> = path.iter().map(|p| json!({"t_ms":p.t_ms,"x":p.x,"y":p.y,"scale":p.scale})).collect();
    let stroke = json!({"target":past.raw(),"through":true,"mode":"remove","seed":7,"brush":{"id":"land-rough","version":1},"input":{"device":"mouse","samples":samples}});
    let mut s = before.clone();
    let shown = call(&r, &mut s, "brush.preview", stroke.clone()).unwrap();
    assert_eq!(shown.value["changes"], out["changes"]);
    call(&r, &mut s, "brush.stroke", with_token(&stroke, &shown)).unwrap();
    assert_eq!(s.map().unwrap().semantic_hash(), after);
    let mut adds = stroke.clone();
    adds["mode"] = json!("add");
    assert!(call(&r, &mut s, "brush.stroke", adds).unwrap_err().to_string().contains("`through`"));
}

#[test]
fn a_gesture_writing_two_objects_rebases_on_an_earlier_stroke_on_one_of_them() {
    let g_path = gesture(30, 230.0, 180.0, 0.0);
    // The reference: the gesture alone.
    let (mut alone, island) = two_objects();
    let sq = square(&alone);
    let start = alone.map().unwrap().semantic_hash();
    let g = draw(&mut alone, land(StrokeTarget::Object(sq), 2), &g_path);
    let settled = alone.settle();
    let Some(Settled::Committed(c)) = settled.iter().find(|x| x.tx() == g) else { panic!("{settled:?}") };
    let objects: Vec<u64> = c.outcome.value["changes"].as_array().unwrap().iter().map(|x| x["object"].as_u64().unwrap()).collect();
    assert_eq!(objects, [sq.raw(), island.raw()], "one transaction writes both");
    let island_before = {
        let (s, _) = two_objects();
        region(&s, island)
    };
    assert_ne!(region(&alone, island), island_before, "the island took the gesture");
    undo(&mut alone).unwrap();
    assert_eq!(alone.map().unwrap().semantic_hash(), start, "one undo step takes back both");

    // An earlier pending stroke on the square, the gesture on the square and the island behind it.
    let (mut s, island) = two_objects();
    let a = draw(&mut s, land(StrokeTarget::Object(sq), 1), &gesture(40, 230.0, 60.0, 0.0));
    let (stroke, _) = open(&mut s, land(StrokeTarget::Object(sq), 2), &g_path);
    let g = stroke.tx();
    stroke.seal(&mut s).unwrap();
    // The scheduler holds the gesture until the square's earlier stroke is in, then computes it on it.
    let first = s.work(&Serial, WorkBudget { max_jobs: 8, backlog: 1024 }).unwrap();
    assert_eq!(first.ran[1], 1, "the gesture waits for A: {first:?}");
    until_idle(&mut s);
    assert!(!s.is_evaluating(g));
    // A is withdrawn: the gesture read the square with A, so both its objects are computed again.
    s.withdraw(a).unwrap();
    assert!(s.is_evaluating(g), "rebased on the square without A");
    let stale = s.view().0.unwrap().object(island).unwrap().generation();
    until_idle(&mut s);
    assert_eq!(txs(&s.settle()), [g]);
    assert_eq!(region(&s, sq), region(&alone_again(&g_path), sq), "the square as if A had never been");
    assert_eq!(region(&s, island), region(&alone_again(&g_path), island), "the island as the gesture alone paints it");
    assert_ne!(s.map().unwrap().object(island).unwrap().generation(), stale);
}

/// The square and the island after the gesture along `path` alone, committed.
fn alone_again(path: &[Sample]) -> Session {
    let (mut s, _) = two_objects();
    let sq = square(&s);
    draw(&mut s, land(StrokeTarget::Object(sq), 2), path);
    s.settle();
    s
}

/// [`BrushEvaluator`] whose strokes paint `island` too while the land layer holds a third object:
/// what it paints depends on the map beneath it, not on its target alone (a discovery, HP-13 F4).
#[derive(Debug)]
struct Crowded {
    island: std::sync::atomic::AtomicU64,
}

impl StrokeEvaluator for Crowded {
    fn versions(&self) -> Vec<(&'static str, u32)> {
        BrushEvaluator.versions()
    }

    fn wet_chain(&self, cx: &StrokeContext<'_>) -> Result<IncrementalChain, ToolError> {
        BrushEvaluator.wet_chain(cx)
    }

    fn paint(&self, kind: PaintedKind, before: Option<&Painted>, ribbon: Ribbon, cx: &StrokeContext<'_>) -> Result<Painting, ToolError> {
        BrushEvaluator.paint(kind, before, ribbon, cx)
    }

    fn also(&self, target: Option<ObjectId>, _: &Ribbon, map: &fantasymapcraft_doc::Map) -> Option<Vec<ObjectId>> {
        let island = ObjectId::from_raw(self.island.load(Ordering::Relaxed)).filter(|i| Some(*i) != target);
        let land = map.layer(CoreKind::WorldLand).map_or(0, |c| c.nodes.iter().map(|n| n.objects().len()).sum::<usize>());
        Some(island.filter(|_| land > 2).into_iter().collect())
    }
}

#[test]
fn a_gesture_whose_other_objects_depend_on_an_earlier_stroke_chooses_them_again_when_it_is_withdrawn() {
    let crowded = Arc::new(Crowded { island: std::sync::atomic::AtomicU64::new(0) });
    let (mut s, island) = with_island(Some(crowded.clone()));
    crowded.island.store(island.raw(), Ordering::Relaxed);
    let sq = square(&s);
    let island_before = committed_painted(&s, island);
    // B makes new land elsewhere; the gesture on the square, behind it, then paints the island too.
    let b = draw(&mut s, land(new_land(), 1), &gesture(40, -300.0, -300.0, 0.0));
    let g = draw(&mut s, land(StrokeTarget::Object(sq), 2), &gesture(30, 230.0, 180.0, 0.0));
    until_idle(&mut s);
    assert_ne!(painted(&s, island), island_before, "with B beneath it, the gesture paints the island");
    // Withdrawing B changes neither the square nor the island, but what the gesture chose from.
    s.withdraw(b).unwrap();
    until_idle(&mut s);
    assert_eq!(painted(&s, island), island_before, "without B, the gesture leaves the island alone");
    assert_eq!(txs(&s.settle()), [g]);
    assert_eq!(committed_painted(&s, island), island_before);
}

#[test]
fn a_gesture_held_in_committing_counts_its_rekeyed_map_in_memory() {
    let (mut s, _) = two_objects();
    let sq = square(&s);
    let g = draw(&mut s, land(StrokeTarget::Object(sq), 2), &gesture(30, 230.0, 180.0, 0.0));
    until_idle(&mut s);
    let sealed = s.measure_memory();
    // Its other object's entry id is re-keyed at hand-off: the map it will write is a new one.
    assert_eq!(s.begin_commit(), Some(g));
    let committing = s.measure_memory();
    assert!(sealed.complete && committing.complete);
    assert!(committing.accounts.speculative > sealed.accounts.speculative, "the re-keyed map is held beside its view: {sealed:?} then {committing:?}");
    assert_eq!(txs(&s.settle()), [g]);
}

/// An agent's Land-rough stroke on `target` along `samples`, with no seed: `brush.stroke`'s and
/// `brush.preview`'s parameters.
fn agent_stroke(target: ObjectId, samples: &[Sample]) -> Value {
    let samples: Vec<Value> = samples.iter().map(|x| json!({ "t_ms": x.t_ms, "x": x.x, "y": x.y, "scale": 0.5 })).collect();
    json!({ "target": target.raw(), "brush": { "id": "land-rough", "version": 1 }, "mode": "add", "input": { "device": "mouse", "samples": samples } })
}

/// `params` with the token of `preview`.
fn with_token(params: &Value, preview: &fantasymapcraft_engine::Outcome) -> Value {
    let mut p = params.clone();
    p["preview_token"] = preview.value["preview_token"].clone();
    p
}

#[test]
fn a_preview_token_on_a_changed_base_returns_base_changed_at_admission_and_at_commit() {
    let r = registry();
    let mut s = session();
    let sq = square(&s);
    let stroke = agent_stroke(sq, &gesture(30, 230.0, 60.0, 0.0));
    let refused_at_admission = |s: &mut Session, preview: &fantasymapcraft_engine::Outcome| {
        let before = s.map().unwrap().semantic_hash();
        let refusal = admit(&r, s, "brush.stroke", with_token(&stroke, preview)).unwrap_err();
        assert_eq!(refusal.error, ToolError::BaseChanged);
        assert_eq!((s.pending().count(), s.map().unwrap().semantic_hash()), (0, before), "nothing admitted or applied");
    };

    // At admission: another stroke on the same coast committed since the preview.
    let preview = call(&r, &mut s, "brush.preview", stroke.clone()).unwrap();
    draw(&mut s, land(StrokeTarget::Object(sq), 1), &gesture(40, 230.0, 180.0, 0.0));
    s.settle();
    refused_at_admission(&mut s, &preview);
    // At admission: an edit that reads nothing the stroke reads took the ids the preview showed.
    let preview = call(&r, &mut s, "brush.preview", stroke.clone()).unwrap();
    call(&r, &mut s, "layer.add", json!({ "core": "world.water", "name": "Shoals" })).unwrap();
    refused_at_admission(&mut s, &preview);

    // Before it commits: the pending stroke on the same coast that its preview saw is withdrawn.
    let before = s.map().unwrap().semantic_hash();
    let a = draw(&mut s, land(StrokeTarget::Object(sq), 2), &gesture(40, 230.0, 180.0, 0.3));
    until_idle(&mut s);
    let preview = call(&r, &mut s, "brush.preview", stroke.clone()).unwrap();
    let b = admit(&r, &mut s, "brush.stroke", with_token(&stroke, &preview)).unwrap().tx;
    s.withdraw(a).unwrap();
    s.settle();
    assert_eq!((s.state(b), s.failure(b)), (Some(TxState::Failed), Some(&ToolError::BaseChanged)));
    assert_eq!(s.map().unwrap().semantic_hash(), before, "neither stroke applied");
    // On entering `Committing`: the look changed after it was admitted on its preview's base.
    let preview = call(&r, &mut s, "brush.preview", stroke.clone()).unwrap();
    let b = admit(&r, &mut s, "brush.stroke", with_token(&stroke, &preview)).unwrap().tx;
    assert_eq!(s.state(b), Some(TxState::Sealed), "admitted: its base is its preview's");
    let mut s = s.with_look(crate::look(crate::WORLD_LOOK));
    s.settle();
    assert_eq!((s.state(b), s.failure(b)), (Some(TxState::Failed), Some(&ToolError::BaseChanged)));
    assert_eq!(s.map().unwrap().semantic_hash(), before);

    // Previewed again on the base as it now is, it commits.
    let preview = call(&r, &mut s, "brush.preview", stroke.clone()).unwrap();
    let out = call(&r, &mut s, "brush.stroke", with_token(&stroke, &preview)).unwrap();
    assert_eq!(out.value["state"], "committed");
    assert_ne!(s.map().unwrap().semantic_hash(), before);
}

#[test]
fn a_preview_token_commits_what_its_preview_showed_when_only_what_it_does_not_read_changed() {
    let r = registry();
    let mut s = session();
    let sq = square(&s);
    let stroke = agent_stroke(sq, &gesture(30, 230.0, 60.0, 0.0));
    let preview = call(&r, &mut s, "brush.preview", stroke.clone()).unwrap();
    assert_eq!(s.pending().count(), 0, "a preview admits nothing");
    // What the preview showed: the stroke staged on its base with its seed and ids.
    let mut shown = s.clone();
    let mut seeded = stroke.clone();
    seeded["seed"] = preview.value["seed"].clone();
    call(&r, &mut shown, "brush.stroke", seeded).unwrap();
    // Since then, an edit of another core layer, which takes no ids, and a transaction id.
    call(&r, &mut s, "layer.set_visible", json!({ "core": "world.water", "on": false })).unwrap();
    let mut untokened = s.clone();

    let out = call(&r, &mut s, "brush.stroke", with_token(&stroke, &preview)).unwrap();
    assert_eq!(out.value["state"], "committed");
    for field in ["stroke", "ids", "seed", "changes", "bounds", "knots"] {
        assert_eq!(out.value[field], preview.value[field], "{field}: as previewed");
    }
    assert_eq!(committed_painted(&s, sq), committed_painted(&shown, sq), "the coast the preview's stroke gives");
    // Without the token the stroke takes its own transaction's seed, and paints another coast.
    let own = call(&r, &mut untokened, "brush.stroke", stroke).unwrap();
    assert_ne!(own.value["seed"], out.value["seed"]);
    assert_ne!(committed_painted(&untokened, sq), committed_painted(&s, sq));
}

/// The bound of a session's preview table, as a refusal states it.
fn unknown_preview() -> ToolError {
    ToolError::UnknownPreview { max: u32::try_from(fantasymapcraft_engine::tools::brush::MAX_PREVIEWS).unwrap() }
}

#[test]
fn a_preview_token_altered_anywhere_or_sent_with_another_stroke_is_refused() {
    let r = registry();
    let mut s = session();
    let sq = square(&s);
    let stroke = agent_stroke(sq, &gesture(30, 230.0, 60.0, 0.0));
    let preview = call(&r, &mut s, "brush.preview", stroke.clone()).unwrap();
    let token = preview.value["preview_token"].as_str().unwrap().to_owned();
    let before = s.map().unwrap().semantic_hash();
    let refused = |s: &mut Session, params: Value| {
        let error = admit(&r, s, "brush.stroke", params).unwrap_err().error;
        assert_eq!((s.pending().count(), s.map().unwrap().semantic_hash()), (0, before), "nothing admitted or applied: {error:?}");
        error
    };

    // Each character altered: not a token this session keeps.
    for i in 0..token.len() {
        let mut altered = token.clone().into_bytes();
        altered[i] = if altered[i] == b'0' { b'1' } else { b'0' };
        let mut params = stroke.clone();
        params["preview_token"] = json!(String::from_utf8(altered).unwrap());
        assert_eq!(refused(&mut s, params), unknown_preview(), "character {i}");
    }
    // The token with another request than the one previewed: other samples, or a seed of its own.
    let mut other = agent_stroke(sq, &gesture(30, 230.0, 180.0, 0.0));
    other["preview_token"] = json!(token);
    assert!(matches!(refused(&mut s, other), ToolError::BadParams { .. }));
    let mut seeded = with_token(&stroke, &preview);
    seeded["seed"] = json!(preview.value["seed"].as_u64().unwrap() ^ 1);
    assert!(matches!(refused(&mut s, seeded), ToolError::BadParams { .. }));
    // Another session's token for the same stroke on the same map.
    let mut elsewhere = session().with_nonce([0xa5; 16]);
    let theirs = call(&r, &mut elsewhere, "brush.preview", stroke.clone()).unwrap();
    assert_eq!(refused(&mut s, with_token(&stroke, &theirs)), unknown_preview());

    // Unaltered, it commits with its preview's seed; used again, its base has changed.
    let out = call(&r, &mut s, "brush.stroke", with_token(&stroke, &preview)).unwrap();
    assert_eq!((&out.value["state"], &out.value["seed"]), (&json!("committed"), &preview.value["seed"]));
    let again = admit(&r, &mut s, "brush.stroke", with_token(&stroke, &preview)).unwrap_err();
    assert_eq!(again.error, ToolError::BaseChanged);
}

#[test]
fn a_session_keeps_only_its_last_previews_and_refuses_an_older_token_as_unknown() {
    let r = registry();
    let mut s = session();
    let sq = square(&s);
    let stroke = agent_stroke(sq, &gesture(30, 230.0, 60.0, 0.0));
    let first = call(&r, &mut s, "brush.preview", stroke.clone()).unwrap();
    let second = call(&r, &mut s, "brush.preview", stroke.clone()).unwrap();
    for _ in 1..fantasymapcraft_engine::tools::brush::MAX_PREVIEWS {
        call(&r, &mut s, "brush.preview", stroke.clone()).unwrap();
    }
    // One preview past the bound: the oldest is dropped, the next oldest kept.
    assert_eq!(admit(&r, &mut s, "brush.stroke", with_token(&stroke, &first)).unwrap_err().error, unknown_preview());
    assert_eq!(s.pending().count(), 0);
    let out = call(&r, &mut s, "brush.stroke", with_token(&stroke, &second)).unwrap();
    assert_eq!(out.value["state"], "committed");
}

#[test]
fn a_preview_succeeding_or_failing_leaves_the_sessions_bookkeeping_as_it_was() {
    use fantasymapcraft_testkit::memfs::MemFs;

    let r = registry();
    let fs = MemFs::new();
    let dir = fs.dir("recovery");
    let mut s = session();
    s.attach(durability::owned(&dir), durability::options()).unwrap();
    let sq = square(&s);
    // A new region in a locked layer fails as it is staged.
    call(&r, &mut s, "layer.set_locked", json!({ "core": "world.water", "on": true })).unwrap();
    let mut locked = agent_stroke(sq, &gesture(30, -300.0, -300.0, 0.0));
    locked.as_object_mut().unwrap().remove("target");
    locked["new"] = json!({ "core": "world.water", "kind": "region" });
    let stroke = agent_stroke(sq, &gesture(30, 230.0, 60.0, 0.0));
    let twin = s.clone();
    let before = (fs.ops(), s.memory(), s.memory_known(), s.save_state(), s.view().1);

    for _ in 0..3 {
        call(&r, &mut s, "brush.preview", stroke.clone()).unwrap();
        call(&r, &mut s, "brush.preview", locked.clone()).unwrap_err();
    }
    assert_eq!((fs.ops(), s.memory(), s.memory_known(), s.save_state(), s.view().1), before, "nothing journalled, measured or viewed");

    // The same stroke on the session and on its twin from before the previews takes the same
    // ids and object generation: the previews took none of the session's.
    let mut twin = twin;
    let mut seeded = stroke.clone();
    seeded["seed"] = json!(7);
    let ours = call(&r, &mut s, "brush.stroke", seeded.clone()).unwrap();
    let theirs = call(&r, &mut twin, "brush.stroke", seeded).unwrap();
    assert_eq!(ours.value["ids"], theirs.value["ids"]);
    let generation = |s: &Session| s.map().unwrap().object(sq).unwrap().generation().get();
    assert_eq!(generation(&s), generation(&twin), "no generation issued by a preview");
}
