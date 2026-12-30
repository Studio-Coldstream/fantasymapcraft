//! A stroke's stored result staged in its transaction: evaluated at once, or a placeholder the
//! scheduler's result replaces.

use std::collections::BTreeMap;
use std::sync::Arc;

use fantasymapcraft_base::{Message, Mu, ObjectId, Seed};
use fantasymapcraft_brush_model::{Outline, Painted, Recipe, Ribbon};
use fantasymapcraft_doc::{DocError, Map, ObjectContent, PaintedKind, Payload};
use fantasymapcraft_format::Patch;
use fantasymapcraft_stroke::HAND_VERSION;
use serde_json::{Value, json};

use super::{
    Awaiting, Eval, Other, Painting, StrokeContext, StrokeEvaluator, StrokeJob, StrokeTarget, check_record, name_of, painted_of, parts, record_bytes, resolve,
    same_others, same_target,
};
use crate::error::ToolError;
use crate::tool::Outcome;
use crate::tx::{Keys, Tx, core_of_object, node_shown, object_lock};

/// Stages a stroke in its transaction: checks it while it is open, and stages its stored result
/// once sealed (both routes, see the [module](super) docs): computed here for `Eval::Inline`, taken
/// from the scheduler's result for `Eval::Deferred` while the target it read stands, or else
/// staged as a placeholder that waits for one.
pub(crate) fn stage(tx: &mut Tx<'_>, job: &StrokeJob) -> Result<Outcome, ToolError> {
    let evaluator = tx.strokes.ok_or(ToolError::internal("A stroke was staged without an evaluator."))?;
    let start = &job.start;
    let map = tx.map()?.clone();
    let recipe = tx.new_brush_recipe(&start.brush)?.clone();
    let (kind, before) = resolve(&map, start, &recipe)?;
    if kind == PaintedKind::Region {
        tx.call_it(land_step(start.mode))?;
    }
    let Some(sealed) = &job.sealed else { return Ok(Outcome::value(json!({ "open": true }))) };
    let meta = map.meta();
    let cx = StrokeContext {
        recipe: &recipe,
        device: start.device,
        draw_scale: sealed.draw_scale,
        limits: meta.limits,
        min_feature: Mu(meta.min_feature_mu),
        overrides: start.overrides(),
    };
    let object = match start.target {
        StrokeTarget::Object(id) | StrokeTarget::Through(id) | StrokeTarget::Within(id) => id,
        StrokeTarget::New { .. } => tx.allocate()?,
    };
    let id = tx.allocate()?;
    let seed = match start.seed {
        Some(s) => s,
        None => tx.transaction_seed()?,
    };
    let lattice_pitch = recipe.lattice_pitch(sealed.draw_scale).map_err(|e| ToolError::from_explain(&e))?;
    let ribbon = Ribbon {
        id,
        brush: start.brush.clone(),
        seed,
        hand_version: HAND_VERSION,
        mode: start.mode,
        draw_scale: sealed.draw_scale,
        lattice_pitch,
        device: start.device,
        parts: parts(&sealed.knots),
        overrides: start.overrides(),
    };
    let parts_count = ribbon.parts.len();
    if tx.cancel().is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    let target = start.target.object().and_then(|id| map.object(id).cloned());
    let (others, stays) = match start.target {
        StrokeTarget::Through(id) => through(tx, (id, false), &ribbon, &recipe, &map)?,
        StrokeTarget::Within(id) => through(tx, (id, true), &ribbon, &recipe, &map)?,
        _ => (others(tx, evaluator, start.target, &ribbon, &map)?, 0),
    };
    // What the edit's records cost, all the objects it writes together with its header, as the
    // write counts them (`EditCost`).
    let mut cost = crate::EditCost::new();
    // What a body is made from now besides the ribbon: a result computed under anything else (a
    // pack reloaded since, with another recipe under the same brush) is computed again, never
    // staged, nor its checkpoint keyed, under this one (review of D146 PR 3, P1).
    let now = super::edit::body_context(Some(&recipe), Mu(meta.min_feature_mu), &meta.limits)?;
    // Whether the records were counted already (on the worker), or must be here; and what the
    // result's bodies were made from.
    let (painting, also, counted, context) = match &job.eval {
        Eval::Inline => {
            let also = others.iter().map(|o| paint_other(evaluator, o, &cx)).collect::<Result<Vec<_>, ToolError>>()?;
            (evaluator.paint(kind, before, ribbon, &cx)?, also, false, now)
        }
        Eval::Deferred(Some(e))
            if e.context == now
                && same_target(e.before.as_ref(), target.as_ref())
                && same_others(
                    &e.others.iter().map(|o| Arc::clone(&o.before)).collect::<Vec<_>>(),
                    &others.iter().map(|o| Arc::clone(&o.before)).collect::<Vec<_>>(),
                ) =>
        {
            cost.add_stored(e.record);
            for o in e.others.iter().filter(|o| writes(start.target, &o.painting)) {
                cost.add_stored(o.record);
            }
            check_record(cost.bytes(), tx.edit_limit())?;
            (e.painting.clone(), e.others.iter().map(|o| o.painting.clone()).collect(), true, e.context)
        }
        Eval::Deferred(_) => {
            let awaiting =
                Awaiting { object, kind, before: target, ribbon, recipe: recipe.clone(), limits: meta.limits, min_feature: Mu(meta.min_feature_mu), others };
            return placeholder(tx, job, awaiting, seed, parts_count, sealed.knots.len());
        }
    };
    // One through all land that leaves its own target as it was is written into what it changed alone.
    let own = writes(start.target, &painting) || !also.iter().any(|p: &Painting| writes(start.target, p));
    let Painting { painted, bounds, body, .. } = painting;
    let depth = if own { painted.entries.len() } else { 0 };
    if body.is_some() && own {
        tx.appended_land(object, context)?;
    }
    let change = match (start.target, before) {
        (StrokeTarget::New { core, layer, .. }, _) => {
            let content = ObjectContent::new(name_of(kind), Payload::Painted { kind, painted });
            let patch = Patch::ObjectInsert { core, layer, id: object, content };
            if !counted {
                check_record(cost.add_stored(record_bytes(&patch, crate::EDIT_LIMIT)).bytes(), tx.edit_limit())?;
            }
            tx.apply(patch)?;
            "created"
        }
        _ if !own => "unchanged",
        (_, old) => write_existing(tx, &map, object, kind, old, painted, (!counted).then_some(&mut cost))?,
    };
    let mut changes = vec![json!({ "object": object.raw(), "change": change })];
    for (o, painting) in others.iter().zip(also).filter(|(_, p)| writes(start.target, p)) {
        let id = o.before.id();
        let change = write_existing(tx, &map, id, o.kind, painted_of(&o.before), painting.painted, (!counted).then_some(&mut cost))?;
        changes.push(json!({ "object": id.raw(), "change": change }));
    }
    tx.report_id("object", object)?;
    tx.report_id("stroke", id)?;
    tx.report_seed(seed)?;
    let algorithms: serde_json::Map<String, Value> = evaluator.versions().into_iter().map(|(k, v)| (k.to_owned(), json!(v))).collect();
    let warnings: Vec<String> = job.notices.iter().map(Message::english).collect();
    let mut value = json!({
        "stroke": id.raw(),
        "hand_version": HAND_VERSION,
        "algorithms": algorithms,
        "base_view": tx.view().0,
        "changes": changes,
        "parts": parts_count,
        "knots": sealed.knots.len(),
        "warnings": warnings,
    });
    if let (Some(b), Value::Object(o)) = (bounds, &mut value) {
        o.insert("bounds".into(), crate::tools::rect_json(b));
    }
    let mut notices = job.notices.clone();
    if kind == PaintedKind::Region {
        advise(object, depth, &mut value, &mut notices);
    }
    if stays > 0 {
        value["stays"] = json!(stays);
        notices.push(Message::plural(
            "{n} piece of land under the stroke is locked or hidden, so it stays as it was.",
            "{n} pieces of land under the stroke are locked or hidden, so they stay as they were.",
            stays,
        ));
    }
    Ok(Outcome { value, image: None, notices, status: crate::tool::Status::Ready })
}

/// The depth warning's offer, for hosts without the action's control (the CLI and MCP).
pub const SETTLE_OFFER: &str = "To settle all but the latest 64 strokes, run `painted.settle` on object {object}.";

/// The depth warning and the automatic settle (D22, CONCEPT §2.11; `region::settle_advice`) for a
/// land object whose stack a stroke leaves `depth` deep: from 256 the warning, with the action
/// "Settle all but the latest 64" (`painted.settle`), at the budget (4,096) word that the oldest
/// strokes will be settled when the stroke commits ([`crate::Session`] admits that settle). In
/// `value` as `settle_advice`, and in `notices`.
pub(crate) fn advise(object: ObjectId, depth: usize, value: &mut Value, notices: &mut Vec<Message>) {
    let advice = fantasymapcraft_region::settle_advice(depth);
    let Some(message) = advice.message() else { return };
    let (settle, automatic) = match advice {
        fantasymapcraft_region::SettleAdvice::Warn { settle } => (settle, false),
        fantasymapcraft_region::SettleAdvice::Automatic { settle } => (settle, true),
        fantasymapcraft_region::SettleAdvice::None => return,
    };
    let keep = fantasymapcraft_region::SETTLE_KEEP;
    let mut advice_value = json!({
        "object": object.raw(),
        "strokes": depth,
        "settle": settle,
        "automatic": automatic,
        "message": message.english(),
    });
    if let (Some(action), Value::Object(a)) = (advice.action(), &mut advice_value) {
        a.insert(
            "action".into(),
            json!({ "label": action.english(), "command": crate::tools::settle::SETTLE, "params": { "object": object.raw(), "keep_latest": keep } }),
        );
    }
    if let Value::Object(o) = value {
        o.insert("settle_advice".into(), advice_value);
    }
    notices.push(message);
    if !automatic {
        notices.push(Message::new(SETTLE_OFFER).with("object", fantasymapcraft_base::Arg::Literal(object.raw().to_string())));
    }
}

/// The other objects a stroke writes ([`StrokeEvaluator::also`]), in id order: each a painted
/// object of the map beneath it that no lock keeps from changing (D54), painted with the stroke's
/// ribbon under an entry id of its own, derived from the stroke's (re-keyed at commit). A choice
/// made from the map makes the stroke read the whole map ([`Tx::read`]).
fn others(tx: &mut Tx<'_>, evaluator: &dyn StrokeEvaluator, target: StrokeTarget, ribbon: &Ribbon, map: &Map) -> Result<Vec<Other>, ToolError> {
    let target = target.object();
    let Some(mut ids) = evaluator.also(target, ribbon, map) else { return Ok(Vec::new()) };
    // Chosen from the map: read whole, conservatively, so a change anywhere beneath it chooses again.
    tx.read(&Keys::whole_map())?;
    ids.sort_unstable();
    ids.dedup();
    ids.retain(|id| Some(*id) != target);
    let mut out = Vec::with_capacity(ids.len());
    for (ordinal, id) in (1u64..).zip(ids) {
        let object = map.object(id).ok_or(crate::invalid!("also", "names an object this map does not have"))?;
        let Payload::Painted { kind, .. } = object.payload() else { return Err(crate::invalid!("also", "names an object that is not painted")) };
        if let Some(what) = object_lock(map, id) {
            return Err(ToolError::from_explain(&DocError::Locked { what }));
        }
        let ribbon = Ribbon { id: tx.provisional_id(ribbon.id, ordinal)?, ..ribbon.clone() };
        out.push(Other { kind: *kind, before: Arc::clone(object), ribbon });
    }
    Ok(out)
}

/// What History calls a stroke that adds land or takes it away.
fn land_step(mode: fantasymapcraft_brush_model::Mode) -> &'static str {
    match mode {
        fantasymapcraft_brush_model::Mode::Add => "Paint land",
        fantasymapcraft_brush_model::Mode::Remove => "Erase land",
    }
}

/// Whether a stroke on `target` writes what `painting` made of one of the objects it paints: one through all land only what it changed.
fn writes(target: StrokeTarget, painting: &Painting) -> bool {
    !target.is_through() || painting.changed.is_some()
}

/// How many pieces of land are looked at between two looks at whether the edit is given up.
const LOOKED: usize = 256;

/// The other land a stroke through land `target` paints ([`StrokeTarget::Through`]), in id order: every painted region of its core layer
/// that is shown and not locked and that the stroke's body may reach, each with a ribbon as [`others`] gives it; and how many that are
/// locked or hidden its body meets. `within`: of the user layer `target` lies in alone.
fn through(tx: &mut Tx<'_>, (target, within): (ObjectId, bool), ribbon: &Ribbon, recipe: &Recipe, map: &Map) -> Result<(Vec<Other>, u64), ToolError> {
    // Chosen from the map, as `others` does.
    tx.read(&Keys::whole_map())?;
    let Some(core) = core_of_object(map, target) else { return Ok((Vec::new(), 0)) };
    let Some(layer) = map.layer(core) else { return Ok((Vec::new(), 0)) };
    let Some(discs) = super::discs(ribbon, recipe, Mu(map.meta().min_feature_mu)) else { return Ok((Vec::new(), 0)) };
    let Some(reach) = super::bounds_of(&discs) else { return Ok((Vec::new(), 0)) };
    // Whether a layer's land may be painted, asked once a layer: a layer may hold thousands of pieces.
    let open: BTreeMap<_, _> = layer.nodes.iter().map(|n| (n.id, !layer.is_locked(n.id) && node_shown(layer, n))).collect();
    let own = layer.nodes.iter().find(|n| within && n.objects().contains(&target)).map(|n| n.id);
    let mut near = Vec::new();
    for (i, (node, object, painted)) in super::regions_in(map, core).enumerate() {
        if i % LOOKED == 0 && tx.cancel().is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        if object.id() != target && own.is_none_or(|own| own == node.id) && painted.outline.bounds().is_some_and(|b| b.intersects(&reach)) {
            near.push((object, painted, open.get(&node.id).is_some_and(|o| *o) && !object.locked()));
        }
    }
    near.sort_unstable_by_key(|(o, ..)| o.id());
    let (mut out, mut stays) = (Vec::new(), 0u64);
    let mut ordinal = 0u64;
    for (object, painted, open) in near {
        if tx.cancel().is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        if !open {
            stays += u64::from(super::meets(&painted.outline, &discs));
            continue;
        }
        if u64::try_from(painted.entries.len()).is_ok_and(|n| n >= fantasymapcraft_brush_model::painted::MAX_ENTRIES) {
            return Err(super::refused(super::STACK_FULL));
        }
        ordinal += 1;
        let ribbon = Ribbon { id: tx.provisional_id(ribbon.id, ordinal)?, ..ribbon.clone() };
        out.push(Other { kind: PaintedKind::Region, before: Arc::clone(object), ribbon });
    }
    Ok((out, stays))
}

fn paint_other(evaluator: &dyn StrokeEvaluator, o: &Other, cx: &StrokeContext<'_>) -> Result<Painting, ToolError> {
    let before = painted_of(&o.before).ok_or(ToolError::internal("A stroke read another object that is not painted."))?;
    evaluator.paint_also(o.kind, before, o.ribbon.clone(), cx)
}

/// Writes an existing object's new stack `painted` by what changed (`format::painted_patch`: the
/// new entries alone when the outline and base are unchanged, the chunks the outline changed and
/// its stack's new entries otherwise), or the object whole when no such patch is found (in parts
/// past one record); checked against the session's edit limit: added to `cost`, the edit's so
/// far, or counted on the worker when `None`. What changed, for the outcome.
fn write_existing(
    tx: &mut Tx<'_>,
    map: &Map,
    object: ObjectId,
    kind: PaintedKind,
    old: Option<&Painted>,
    painted: Painted,
    cost: Option<&mut crate::EditCost>,
) -> Result<&'static str, ToolError> {
    let before = map.object(object).ok_or(crate::invalid!("target", "is not an object of this map"))?;
    let appended = |keep: u32| old.is_some_and(|o| usize::try_from(keep).is_ok_and(|k| k == o.entries.len()));
    let (patch, change) = match old.and_then(|_| super::patch_of(before, &painted)) {
        Some(p @ Patch::StackEdit { keep, .. }) if appended(keep) => (p, "appended"),
        Some(p) => (p, "replaced"),
        None => (
            Patch::ObjectReplace { id: object, content: ObjectContent { payload: Payload::Painted { kind, painted }, ..before.content().clone() } },
            "replaced",
        ),
    };
    if let Some(cost) = cost {
        check_record(cost.add_stored(record_bytes(&patch, crate::EDIT_LIMIT)).bytes(), tx.edit_limit())?;
    }
    tx.apply(patch)?;
    Ok(change)
}

/// Stages a sealed stroke whose stored result is still being computed: its ids and seed, a new
/// object inserted empty (so a later stroke can target it), nothing else; the session waits for
/// `awaiting`'s result before it commits ([`Tx::await_evaluation`]).
fn placeholder(tx: &mut Tx<'_>, job: &StrokeJob, awaiting: Awaiting, seed: Seed, parts: usize, knots: usize) -> Result<Outcome, ToolError> {
    let (object, stroke, kind) = (awaiting.object, awaiting.ribbon.id, awaiting.kind);
    if let StrokeTarget::New { core, layer, .. } = job.start.target {
        let painted = Painted { base: None, entries: Vec::new(), outline: Outline::empty() };
        let content = ObjectContent::new(name_of(kind), Payload::Painted { kind, painted });
        tx.apply(Patch::ObjectInsert { core, layer, id: object, content })?;
    }
    tx.report_id("object", object)?;
    tx.report_id("stroke", stroke)?;
    tx.report_seed(seed)?;
    tx.await_evaluation(awaiting)?;
    let value = json!({ "stroke": stroke.raw(), "evaluating": true, "parts": parts, "knots": knots, "base_view": tx.view().0 });
    Ok(Outcome { value, image: None, notices: job.notices.clone(), status: crate::tool::Status::Ready })
}
