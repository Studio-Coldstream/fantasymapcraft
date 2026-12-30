//! Strokes as transactions (P1 PR 7): the lifecycle, the same result from every route, linked
//! parts, the per-stroke sample limit, undo and redo, the mouse path and the refusals.

use std::sync::Arc;

use fantasymapcraft_base::{Explain, Mu, ObjectId, Sample, Tool};
use fantasymapcraft_brush::{BodyBudget, Evaluator, IncrementalChain, Spine, body};
use fantasymapcraft_brush_model::ribbon::MAX_KNOTS_PER_PART;
use fantasymapcraft_brush_model::{BrushId, BrushRef, Device, EntryContent, Knot, Mode, Ribbon};
use fantasymapcraft_doc::{CoreKind, Map, PaintedKind, Payload};
use fantasymapcraft_engine::stroke::{CONTINUED, STROKE_SAMPLE_LIMIT};
use fantasymapcraft_engine::{
    Authority, BrushEvaluator, Caller, Painting, Publication, Refusal, Session, Settled, StrokeContext, StrokeEvaluator, StrokeEvent, StrokeSession,
    StrokeStart, StrokeTarget, ToolError, TxState,
};
use serde_json::{Value, json};

use crate::{call, call_text, registry, world_session};

/// [`world_session`] with the built-in development pack (its brushes) loaded too.
fn session() -> Session {
    let (s, _) = world_session();
    s.with_packs([crate::test_pack(), fantasymapcraft_engine::looks::development_pack().unwrap()])
}

fn solid() -> BrushRef {
    BrushRef { id: BrushId::new("solid-rough").unwrap(), version: 1 }
}

fn start(target: StrokeTarget, device: Device) -> StrokeStart {
    StrokeStart { target, brush: solid(), mode: Mode::Add, device, seed: None, roughness: None }
}

fn new_marks() -> StrokeTarget {
    StrokeTarget::New { kind: PaintedKind::MarkGroup, core: CoreKind::WorldLand, layer: None }
}

fn ui() -> Authority {
    Authority::without_files(Caller::Ui)
}

/// The sine of `turns`, canonically.
fn sin(turns: f64) -> f64 {
    fantasymapcraft_base::canon::canon_sin_cos(turns).0
}

/// A wavy gesture of `n` samples 8 ms apart from (`x`, 40), drawn at `scale`.
fn gesture(n: usize, x: f64, scale: f64, tool: Tool) -> Vec<Sample> {
    (0..n)
        .map(|i| {
            let t = i as f64;
            let pressure = (tool == Tool::Pen).then_some(0.5 + 0.4 * sin(t / 128.0) as f32);
            Sample { t_ms: 8.0 * t, x: x + 0.4 * t, y: 40.0 + 6.0 * sin(t / 90.0), scale, pressure, tilt: None, twist: None, tool }
        })
        .collect()
}

fn device_of(tool: Tool) -> Device {
    match tool {
        Tool::Mouse => Device::Mouse,
        Tool::Touch => Device::Touch,
        _ => Device::Pen,
    }
}

/// `brush.stroke`'s parameters for `samples`, as an agent sends them.
fn params(target: Value, samples: &[Sample], device: &str) -> Value {
    let samples: Vec<Value> = samples
        .iter()
        .map(|s| {
            let mut v = json!({ "t_ms": s.t_ms, "x": s.x, "y": s.y, "scale": s.scale });
            if let Some(p) = s.pressure {
                v["pressure"] = json!(p);
            }
            v
        })
        .collect();
    let mut p = json!({ "brush": { "id": "solid-rough", "version": 1 }, "mode": "add", "input": { "device": device, "samples": samples } });
    match target {
        Value::Number(id) => p["target"] = Value::Number(id),
        other => p["new"] = other,
    }
    p
}

fn new_marks_json() -> Value {
    json!({ "kind": "mark_group", "core": "world.land" })
}

/// Draws `samples` frame by frame in batches of `batch`, seals, and settles.
fn draw(s: &mut Session, target: StrokeTarget, samples: &[Sample], batch: usize) -> Vec<Settled> {
    let mut stroke = StrokeSession::begin(s, start(target, device_of(samples[0].tool)), &ui()).unwrap();
    for chunk in samples.chunks(batch) {
        stroke.push(s, chunk).unwrap();
    }
    stroke.seal(s).unwrap();
    s.settle()
}

fn hash(s: &Session) -> String {
    s.map().unwrap().semantic_hash().to_string()
}

/// The ribbons of mark group `id`, oldest first.
fn ribbons(map: &Map, id: ObjectId) -> Vec<Ribbon> {
    let Payload::Painted { painted, .. } = map.object(id).unwrap().payload() else { panic!("not painted") };
    painted.entries.iter().map(|e| if let EntryContent::Ribbon(r) = &**e { r.clone() } else { panic!("not a ribbon") }).collect()
}

fn object_of(settled: &[Settled]) -> ObjectId {
    let Some(Settled::Committed(c)) = settled.iter().find(|s| matches!(s, Settled::Committed(_))) else { panic!("{settled:?}") };
    ObjectId::from_raw(c.outcome.value["ids"]["object"].as_u64().unwrap()).unwrap()
}

#[test]
fn a_stroke_is_one_transaction_from_pen_down_to_commit() {
    let r = registry();
    let mut s = session();
    let before = hash(&s);
    let mut stroke = StrokeSession::begin(&mut s, start(new_marks(), Device::Mouse), &ui()).unwrap();
    assert_eq!(s.state(stroke.tx()), Some(TxState::Open));
    let samples = gesture(60, 10.0, 0.5, Tool::Mouse);
    for chunk in samples.chunks(7) {
        let tail = stroke.push(&mut s, chunk).unwrap();
        assert!(!tail.open().unwrap().tail.is_empty(), "the wet pass has a chain while the pen is down");
    }
    // An edit admitted while the pen is down waits behind the stroke and commits after it.
    let edit = crate::admit(&r, &mut s, "layer.add", json!({ "core": "world.water", "name": "Later" })).unwrap();
    assert!(s.settle().is_empty(), "nothing commits past an open stroke");
    assert_eq!(hash(&s), before);
    let tx = stroke.tx();
    stroke.seal(&mut s).unwrap();
    let settled = s.settle();
    let order: Vec<_> = settled.iter().map(Settled::tx).collect();
    assert_eq!(order, vec![tx, edit.tx], "admission order");
    assert_eq!(ribbons(s.map().unwrap(), object_of(&settled)).len(), 1, "one ribbon");
}

/// UT3: a pen put down stages nothing, so the view as drawn stays the one beneath it (a canvas
/// draws nothing again at pen-down) while `view` names the open stroke's; sealed (and, since #328
/// PR 3a, its stored result published), both agree.
#[test]
fn an_open_stroke_leaves_the_drawn_view_as_it_was() {
    let mut s = session();
    let before = s.view().1;
    let mut stroke = StrokeSession::begin(&mut s, start(new_marks(), Device::Mouse), &ui()).unwrap();
    stroke.push(&mut s, &gesture(30, 10.0, 0.5, Tool::Mouse)).unwrap();
    assert_ne!(s.view().1, before, "the open stroke has a view of its own");
    assert_eq!(s.drawn_view().1, before, "the view as drawn is the one beneath the open stroke");
    stroke.seal(&mut s).unwrap();
    s.work(&fantasymapcraft_derive::InOrder, fantasymapcraft_engine::WorkBudget::default()).unwrap();
    assert_eq!(s.drawn_view().1, s.view().1, "sealed, the stroke is drawn");
    assert_ne!(s.drawn_view().1, before);
}

/// #328 PR 3a: a sealed land stroke waiting for its stored result stages a placeholder that draws
/// nothing new, so the view as drawn stays the one beneath it until the result is published (a
/// canvas does not build that picture again while the scheduler computes the result off its
/// frame); published, the stroke is drawn.
#[test]
fn a_stroke_waiting_for_its_stored_result_leaves_the_drawn_view_as_it_was() {
    let mut s = session();
    let before = s.drawn_view().1;
    let land = StrokeTarget::New { kind: PaintedKind::Region, core: CoreKind::WorldLand, layer: None };
    let rough = BrushRef { id: BrushId::new("land-rough").unwrap(), version: 1 };
    let mut stroke = StrokeSession::begin(&mut s, StrokeStart { brush: rough, ..start(land, Device::Mouse) }, &ui()).unwrap();
    stroke.push(&mut s, &gesture(30, 10.0, 0.5, Tool::Mouse)).unwrap();
    let tx = stroke.tx();
    stroke.seal(&mut s).unwrap();
    assert!(s.is_evaluating(tx), "its stored result waits");
    assert_eq!(s.drawn_view().1, before, "the view as drawn is the one beneath the waiting stroke");
    s.work(&fantasymapcraft_derive::InOrder, fantasymapcraft_engine::WorkBudget::default()).unwrap();
    assert!(!s.is_evaluating(tx));
    assert_eq!(s.drawn_view().1, s.view().1, "its result published, the stroke is drawn");
    assert_ne!(s.drawn_view().1, before);
}

/// Fix round 1 (Ember 3): an edit ready above a stroke still waiting for its stored result is not
/// drawn before that result is in (its view, staged on the placeholder, would be built again);
/// both are drawn once it is.
#[test]
fn an_edit_ready_above_a_waiting_stroke_is_drawn_once_the_stroke_is_in() {
    let mut s = session();
    let before = s.drawn_view().1;
    let land = StrokeTarget::New { kind: PaintedKind::Region, core: CoreKind::WorldLand, layer: None };
    let rough = BrushRef { id: BrushId::new("land-rough").unwrap(), version: 1 };
    let mut stroke = StrokeSession::begin(&mut s, StrokeStart { brush: rough, ..start(land, Device::Mouse) }, &ui()).unwrap();
    stroke.push(&mut s, &gesture(30, 10.0, 0.5, Tool::Mouse)).unwrap();
    let tx = stroke.tx();
    stroke.seal(&mut s).unwrap();
    crate::admit(&registry(), &mut s, "layer.add", json!({ "core": "world.water", "name": "Later" })).unwrap();
    assert!(s.is_evaluating(tx));
    assert_eq!(s.drawn_view().1, before, "an edit above the waiting stroke was drawn before its result");
    s.work(&fantasymapcraft_derive::InOrder, fantasymapcraft_engine::WorkBudget::default()).unwrap();
    assert_eq!(s.drawn_view().1, s.view().1, "the result in, both are drawn");
}

#[test]
fn cancel_withdraws_only_the_open_stroke() {
    let mut s = session();
    let first = draw(&mut s, new_marks(), &gesture(30, 10.0, 0.5, Tool::Pen), 4);
    let object = object_of(&first);
    let after_first = hash(&s);
    // A second stroke sealed but not yet committed, then a third cancelled while open.
    let mut sealed = StrokeSession::begin(&mut s, start(StrokeTarget::Object(object), Device::Pen), &ui()).unwrap();
    sealed.push(&mut s, &gesture(30, 30.0, 0.5, Tool::Pen)).unwrap();
    sealed.seal(&mut s).unwrap();
    let mut open = StrokeSession::begin(&mut s, start(StrokeTarget::Object(object), Device::Pen), &ui()).unwrap();
    open.push(&mut s, &gesture(30, 60.0, 0.5, Tool::Pen)).unwrap();
    open.cancel(&mut s).unwrap();
    assert_eq!(hash(&s), after_first, "the committed map is unchanged by a cancel");
    s.settle();
    assert_eq!(ribbons(s.map().unwrap(), object).len(), 2, "the earlier sealed stroke still commits");
}

#[test]
fn every_route_gives_the_same_ribbon_and_map() {
    let r = registry();
    let samples = gesture(90, 10.0, 0.25, Tool::Mouse);
    let mut hashes = Vec::new();
    let mut knots = Vec::new();
    for batch in [1, 5, 90] {
        let mut s = session();
        let settled = draw(&mut s, new_marks(), &samples, batch);
        knots.push(ribbons(s.map().unwrap(), object_of(&settled)));
        hashes.push(hash(&s));
    }
    // The whole input sent at once: as the CLI's `run` sends text, and as MCP sends JSON.
    let p = params(new_marks_json(), &samples, "mouse");
    let mut cli = session();
    let out = call_text(&r, &mut cli, "brush.stroke", &p.to_string()).unwrap();
    assert!(out.value["knots"].as_u64().unwrap() > 10, "{}", out.value);
    let object = ObjectId::from_raw(out.value["ids"]["object"].as_u64().unwrap()).unwrap();
    knots.push(ribbons(cli.map().unwrap(), object));
    hashes.push(hash(&cli));
    let mut mcp = session();
    call(&r, &mut mcp, "brush.stroke", p).unwrap();
    hashes.push(hash(&mcp));
    assert!(hashes.windows(2).all(|w| w[0] == w[1]), "{hashes:?}");
    assert!(knots.windows(2).all(|w| w[0] == w[1]));
}

/// A synthetic gesture of `n` samples whose every sample is a knot of its own.
fn dense(n: usize) -> Vec<Sample> {
    (0..n)
        .map(|i| {
            let t = i as f64;
            Sample { t_ms: t, x: 5.0 + 0.05 * t, y: 30.0 + 2.0 * sin(t / 600.0), scale: 0.01, pressure: Some(0.8), tilt: None, twist: None, tool: Tool::Pen }
        })
        .collect()
}

#[test]
fn a_gesture_past_one_part_is_one_ribbon_of_linked_parts() {
    let r = registry();
    let samples = dense(2600);
    let mut s = session();
    let mut stroke = StrokeSession::begin(&mut s, start(new_marks(), Device::Synthetic), &ui()).unwrap();
    for chunk in samples.chunks(400) {
        stroke.push(&mut s, chunk).unwrap();
    }
    stroke.seal(&mut s).unwrap();
    let object = object_of(&s.settle());
    let all = ribbons(s.map().unwrap(), object);
    assert_eq!(all.len(), 1, "one ribbon, not one per part");
    let ribbon = &all[0];
    assert!(ribbon.parts.len() > 1 && ribbon.parts.iter().all(|p| p.knots.len() as u64 <= MAX_KNOTS_PER_PART), "{}", ribbon.parts.len());

    // Its body is the body of the same knots as one chain.
    let recipe = fantasymapcraft_engine::looks::development_pack().unwrap().brush("solid-rough").unwrap().clone();
    let map = s.map().unwrap();
    let limits = map.meta().limits;
    let min_feature = Mu(map.meta().min_feature_mu);
    let knots: Vec<Knot> = ribbon.knots().copied().collect();
    let evaluator = Evaluator::new(&recipe, ribbon.draw_scale, &ribbon.overrides, min_feature).unwrap();
    let budget = BodyBudget::of(&recipe.budget);
    let mut spine = Spine::new(evaluator.tolerance(), budget.max_chain_vertices, &limits).unwrap();
    spine.push(&knots).unwrap();
    let whole = body(&evaluator.chain(&spine, None).unwrap(), recipe.body.nib, evaluator.tolerance(), &limits, &budget).unwrap();
    let stored = fantasymapcraft_brush::ribbon_body(ribbon, &recipe, min_feature, None, &limits, &budget).unwrap();
    assert_eq!(stored, whole);

    // And it replays to the same map sent whole.
    let mut again = session();
    call(&r, &mut again, "brush.stroke", params(new_marks_json(), &samples, "synthetic")).unwrap();
    assert_eq!(hash(&again), hash(&s));
}

#[test]
fn a_gesture_past_the_sample_limit_continues_as_a_new_stroke() {
    let mut s = session();
    let limit = usize::try_from(STROKE_SAMPLE_LIMIT).unwrap();
    // Creeping slowly, so the Hand writes few knots for many samples.
    let samples: Vec<Sample> = (0..limit + 500)
        .map(|i| Sample { t_ms: i as f64, x: 5.0 + i as f64 / 65536.0, y: 5.0, scale: 1.0, pressure: Some(0.7), tilt: None, twist: None, tool: Tool::Pen })
        .collect();
    let mut stroke = StrokeSession::begin(&mut s, start(new_marks(), Device::Synthetic), &ui()).unwrap();
    let first = stroke.tx();
    let mut continued = Vec::new();
    for chunk in samples.chunks(8192) {
        let tail = stroke.push(&mut s, chunk).unwrap();
        continued.extend(tail.continued().map(|(sealed, next, m)| (sealed, next, m.english())));
    }
    assert_eq!(continued, vec![(first, stroke.tx(), CONTINUED.to_owned())]);
    assert_ne!(stroke.tx(), first);
    stroke.seal(&mut s).unwrap();
    let settled = s.settle();
    let second = settled.iter().filter_map(|x| if let Settled::Committed(c) = x { Some(c) } else { None }).nth(1).unwrap();
    assert!(second.outcome.notices.iter().any(|m| m.english() == CONTINUED), "the outcome says so");
    let all = ribbons(s.map().unwrap(), object_of(&settled));
    assert_eq!(all.len(), 2);
    let last = all[0].knots().last().unwrap();
    let next = all[1].knots().next().unwrap();
    assert_eq!((last.x, last.y), (next.x, next.y), "the second starts at the sample where the first was sealed");
}

#[test]
fn undo_and_redo_of_a_stroke_restore_each_semantic_hash() {
    let r = registry();
    let mut s = session();
    let object = object_of(&draw(&mut s, new_marks(), &gesture(40, 10.0, 0.5, Tool::Mouse), 3));
    let before = hash(&s);
    draw(&mut s, StrokeTarget::Object(object), &gesture(40, 40.0, 0.5, Tool::Mouse), 6);
    let after = hash(&s);
    assert_ne!(before, after);
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before, "undo restores the map before the stroke");
    call(&r, &mut s, "history.redo", json!({})).unwrap();
    assert_eq!(hash(&s), after, "redo restores it after");

    // While the pen is down, undo is refused, even with an edit queued behind the stroke.
    let stroke = StrokeSession::begin(&mut s, start(StrokeTarget::Object(object), Device::Mouse), &ui()).unwrap();
    crate::admit(&r, &mut s, "layer.add", json!({ "core": "world.water", "name": "Queued" })).unwrap();
    let err = call(&r, &mut s, "history.undo", json!({})).unwrap_err();
    assert_eq!(err.error, ToolError::StrokeOpen);
    stroke.cancel(&mut s).unwrap();
}

#[test]
fn a_mouse_stroke_stores_its_in_taper_and_draws_its_out_taper() {
    let mut s = session();
    let samples = gesture(200, 10.0, 0.5, Tool::Mouse);
    let smooth = StrokeStart { roughness: Some(0.0), ..start(new_marks(), Device::Mouse) };
    let mut stroke = StrokeSession::begin(&mut s, smooth, &ui()).unwrap();
    let mut finals: Vec<Knot> = Vec::new();
    for chunk in samples.chunks(3) {
        finals.extend(stroke.push(&mut s, chunk).unwrap().open().unwrap().final_knots.clone());
    }
    let sealed = stroke.seal(&mut s).unwrap();
    let object = object_of(&s.settle());
    let ribbon = ribbons(s.map().unwrap(), object).remove(0);
    let stored: Vec<Knot> = ribbon.knots().copied().collect();
    assert_eq!(&stored[..finals.len()], &finals[..], "no final knot changed as the stroke grew");
    let mid = stored[stored.len() / 2].pressure;
    assert!(stored[0].pressure < mid, "the in-taper is in the stored knots");
    assert!(u32::from(stored.last().unwrap().pressure) * 2 > u32::from(mid), "the out-taper is not written into them");

    // The body reflects the out-taper at the end; the same knots drawn with a pen do not.
    let recipe = fantasymapcraft_engine::looks::development_pack().unwrap().brush("solid-rough").unwrap().clone();
    let map = s.map().unwrap();
    let cx = |device| StrokeContext {
        recipe: &recipe,
        device,
        draw_scale: ribbon.draw_scale,
        limits: map.meta().limits,
        min_feature: Mu(map.meta().min_feature_mu),
        overrides: ribbon.overrides.clone(),
    };
    let whole = |device| {
        let cx = cx(device);
        let taper = cx.out_taper();
        let out = taper.as_ref().map(|t| t.as_out_taper());
        let mut chain = BrushEvaluator.wet_chain(&cx).unwrap();
        chain.push(&stored, out.as_ref()).unwrap();
        chain.finish(out.as_ref()).unwrap();
        chain.stable_vertices().to_vec()
    };
    let (mouse, pen) = (whole(Device::Mouse), whole(Device::Pen));
    assert_eq!(sealed.chain, mouse, "seal returns the flushed, finished chain");
    assert!(sealed.chain.iter().all(|v| v.roughness == 0.0), "the wet chain has the roughness the stroke was given");
    let end = mouse.last().unwrap().u;
    // Beyond the recipe's end taper (12 px) but within the mouse's out-taper (24 px).
    let px = ribbon.draw_scale * 1024.0;
    let window = |v: &&fantasymapcraft_brush::ChainVertex| (14.0 * px..22.0 * px).contains(&(end - v.u));
    let narrower = mouse.iter().filter(window).zip(pen.iter().filter(window)).all(|(m, p)| m.radius < p.radius);
    assert!(narrower && mouse.iter().filter(window).count() > 0);
    let far = |v: &&fantasymapcraft_brush::ChainVertex| end - v.u > 30.0 * px;
    assert!(mouse.iter().filter(far).zip(pen.iter().filter(far)).all(|(m, p)| m.radius == p.radius), "away from the end they agree");
}

fn refused(s: &mut Session, p: Value) -> Refusal {
    let r = registry();
    let before = hash(s);
    let err = call(&r, s, "brush.stroke", p).unwrap_err();
    assert!(!err.error.message().english().is_empty());
    assert_eq!(hash(s), before, "nothing applied");
    assert_eq!(s.pending().count(), 0, "nothing pending");
    err
}

#[test]
fn mark_brushes_on_land_tokens_unknown_brushes_and_bad_input_are_refused_before_anything_applies() {
    let mut s = session();
    let samples = gesture(10, 10.0, 0.5, Tool::Mouse);
    let land = s.map().unwrap().layer(CoreKind::WorldLand).unwrap().nodes[0].objects()[0];
    let e = refused(&mut s, params(json!(land.raw()), &samples, "mouse"));
    assert!(e.error.message().english().contains("land brush"), "{:?}", e.error);
    let e = refused(&mut s, params(json!({ "kind": "region", "core": "world.land" }), &samples, "mouse"));
    assert!(e.error.message().english().contains("land brush"));
    let mut p = params(new_marks_json(), &samples, "mouse");
    p["preview_token"] = json!("t");
    refused(&mut s, p);
    let mut p = params(new_marks_json(), &samples, "mouse");
    p["brush"]["id"] = json!("no-such-brush");
    refused(&mut s, p);
    let mut p = params(new_marks_json(), &samples, "mouse");
    p["brush"]["id"] = json!("land-rough");
    let e = refused(&mut s, p);
    assert!(e.error.message().english().contains("not marks"), "{:?}", e.error);
    // Off the map, going back in time, and more samples than one stroke takes.
    let mut p = params(new_marks_json(), &samples, "mouse");
    p["input"]["samples"][3]["x"] = json!(1.0e9);
    refused(&mut s, p);
    let mut p = params(new_marks_json(), &samples, "mouse");
    p["input"]["samples"][3]["t_ms"] = json!(-5.0);
    refused(&mut s, p);
    let many: Vec<Value> = (0..=STROKE_SAMPLE_LIMIT).map(|i| json!({ "t_ms": i, "x": 1, "y": 1, "scale": 1 })).collect();
    let mut p = params(new_marks_json(), &samples, "mouse");
    p["input"]["samples"] = json!(many);
    refused(&mut s, p);
    // A pen-down on land with a mark brush is refused too.
    let land_target = StrokeTarget::Object(land);
    assert!(StrokeSession::begin(&mut s, start(land_target, Device::Mouse), &ui()).is_err());
    assert_eq!(s.pending().count(), 0);
}

#[test]
fn a_result_computed_before_the_seal_is_dropped_after_it() {
    let mut s = session();
    let mut stroke = StrokeSession::begin(&mut s, start(new_marks(), Device::Pen), &ui()).unwrap();
    stroke.push(&mut s, &gesture(30, 10.0, 0.5, Tool::Pen)).unwrap();
    let tx = stroke.tx();
    // Computed while open: the open stroke's result has no patches.
    let stale = s.compute(tx).unwrap();
    stroke.seal(&mut s).unwrap();
    assert_eq!(s.publish(stale), Publication::Dropped, "its input moved on at the seal");
    let settled = s.settle();
    assert_eq!(ribbons(s.map().unwrap(), object_of(&settled)).len(), 1, "the sealed stroke is stored");
}

/// [`BrushEvaluator`] with a wet chain of at most `max_points` spine points.
#[derive(Debug)]
struct TightChain {
    max_points: u32,
}

impl StrokeEvaluator for TightChain {
    fn versions(&self) -> Vec<(&'static str, u32)> {
        BrushEvaluator.versions()
    }

    fn wet_chain(&self, cx: &StrokeContext<'_>) -> Result<IncrementalChain, ToolError> {
        let evaluator = Evaluator::new(cx.recipe, cx.draw_scale, &Default::default(), cx.min_feature).unwrap();
        let spine = Spine::new(evaluator.tolerance(), self.max_points, &cx.limits).unwrap();
        Ok(IncrementalChain::new(evaluator, spine))
    }

    fn paint(
        &self,
        kind: PaintedKind,
        before: Option<&fantasymapcraft_brush_model::Painted>,
        ribbon: Ribbon,
        cx: &StrokeContext<'_>,
    ) -> Result<Painting, ToolError> {
        BrushEvaluator.paint(kind, before, ribbon, cx)
    }
}

#[test]
fn a_batch_refused_by_the_wet_chain_leaves_the_stroke_as_it_was() {
    let samples = gesture(240, 10.0, 0.5, Tool::Pen);
    let (a, b) = samples.split_at(30);
    let retry = &b[..10];
    // How many spine points the stroke holds after `a` and `retry`, and after all of `b`.
    let points = |batches: &[&[Sample]]| {
        let mut s = session();
        let mut stroke = StrokeSession::begin(&mut s, start(new_marks(), Device::Pen), &ui()).unwrap();
        for batch in batches {
            stroke.push(&mut s, batch).unwrap();
        }
        stroke.chain().unwrap().spine().defined_points().len()
    };
    let (small, large) = (points(&[a, retry]), points(&[a, b]));
    let max_points = u32::try_from((small + large) / 2).unwrap();
    assert!(small + 16 < (small + large) / 2, "the budget leaves room for the retry's tail: {small} {large}");

    let mut s = session().with_stroke_evaluator(Arc::new(TightChain { max_points }));
    let mut stroke = StrokeSession::begin(&mut s, start(new_marks(), Device::Pen), &ui()).unwrap();
    stroke.push(&mut s, a).unwrap();
    let (knots, stable) = (stroke.knots().to_vec(), stroke.chain().unwrap().stable_vertices().to_vec());
    assert!(stroke.push(&mut s, b).is_err(), "the chain's budget refuses the batch");
    assert_eq!((stroke.knots(), stroke.chain().unwrap().stable_vertices()), (&knots[..], &stable[..]), "nothing was consumed");
    // Sent again, part of the batch is taken as if the refused one had never come.
    stroke.push(&mut s, retry).unwrap();
    stroke.seal(&mut s).unwrap();
    let object = object_of(&s.settle());
    let stored = ribbons(s.map().unwrap(), object).remove(0);

    let mut reference = session();
    let mut stroke = StrokeSession::begin(&mut reference, start(new_marks(), Device::Pen), &ui()).unwrap();
    stroke.push(&mut reference, a).unwrap();
    stroke.push(&mut reference, retry).unwrap();
    stroke.seal(&mut reference).unwrap();
    let object = object_of(&reference.settle());
    let expected = ribbons(reference.map().unwrap(), object).remove(0);
    assert_eq!(stored.knots().collect::<Vec<_>>(), expected.knots().collect::<Vec<_>>());
}

/// A pen creeping so slowly that the Hand writes few knots for many samples, from sample `from`.
fn creep(from: usize, n: usize) -> Vec<Sample> {
    (from..from + n)
        .map(|i| Sample {
            t_ms: i as f64,
            x: 5.0 + i as f64 / 65536.0,
            y: 5.0 + i as f64 / 262_144.0,
            scale: 1.0,
            pressure: Some(0.7),
            tilt: None,
            twist: None,
            tool: Tool::Pen,
        })
        .collect()
}

/// Draws `samples` in one push after `lead` samples, seals and settles; checks the push's events
/// are each crossing's output, its continuation, then the next stroke's, and that every sealed
/// stroke's outputs together are its stored knots.
fn continued_in_one_push(crossings: usize) {
    let limit = usize::try_from(STROKE_SAMPLE_LIMIT).unwrap();
    let lead = 1000;
    let all = creep(0, crossings * limit + 500);
    let mut s = session();
    let mut stroke = StrokeSession::begin(&mut s, start(new_marks(), Device::Synthetic), &ui()).unwrap();
    let first = stroke.tx();
    let lead_out = stroke.push(&mut s, &all[..lead]).unwrap().open().unwrap().clone();
    assert_eq!(lead_out.revision, 1, "a stroke's first output is its revision 1");
    let mut finals: Vec<Vec<Knot>> = vec![lead_out.final_knots];
    let tail = stroke.push(&mut s, &all[lead..]).unwrap();
    // Grew, Continued, Grew, …: one Continued per crossing, each between its two strokes' outputs.
    assert_eq!(tail.events.len(), 2 * crossings + 1);
    let mut tx = first;
    for (i, event) in tail.events.iter().enumerate() {
        match (i % 2, event) {
            (0, StrokeEvent::Grew(o)) => {
                assert_eq!(o.tx, tx);
                // The input's revision, for a worker's tail results: each call raises it, and a
                // continuation starts again.
                assert_eq!(o.revision, if i == 0 { 2 } else { 1 }, "event {i}");
                if i == 0 {
                    finals[0].extend_from_slice(&o.final_knots);
                } else {
                    finals.push(o.final_knots.clone());
                }
                if i + 1 < tail.events.len() {
                    assert!(o.provisional.is_empty() && o.tail.is_empty(), "a sealed stroke has no provisional tail");
                }
            }
            (1, StrokeEvent::Continued { sealed, next, message, chain }) => {
                assert_eq!((*sealed, message.english()), (tx, CONTINUED.to_owned()));
                let Some(StrokeEvent::Grew(o)) = tail.events.get(i - 1) else { panic!() };
                assert_eq!(o.stable.end + 1, chain.len(), "the sealed stroke's chain ends with its last output");
                tx = *next;
            }
            _ => panic!("event {i} out of order: {event:?}"),
        }
    }
    assert_eq!(tail.tx, tx);
    assert_eq!(stroke.tx(), tx);
    stroke.seal(&mut s).unwrap();
    let settled = s.settle();
    let stored = ribbons(s.map().unwrap(), object_of(&settled));
    assert_eq!(stored.len(), crossings + 1);
    for (i, (ribbon, finals)) in stored.iter().zip(&finals).enumerate() {
        let knots: Vec<Knot> = ribbon.knots().copied().collect();
        if i < crossings {
            assert_eq!(&knots, finals, "stroke {i}: its outputs are its stored knots");
        } else {
            assert!(knots.starts_with(finals), "the open stroke's outputs so far start its stored knots");
        }
    }
}

#[test]
fn a_push_past_the_limit_returns_the_sealed_strokes_output_and_the_continuation() {
    continued_in_one_push(1);
}

#[test]
fn a_push_past_the_limit_twice_returns_every_strokes_output_in_order() {
    continued_in_one_push(2);
}
