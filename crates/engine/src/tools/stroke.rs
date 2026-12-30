//! The deep-edit commands and the coast queries (P1b-T3; D66, D124): `stroke.delete`,
//! `stroke.restyle`, `stroke.reshape` change one land stroke under later ones; `stroke.at`,
//! `edge.at` and `painted.budget` say what owns the coast at a point, what its edge is, and how
//! full a land object's stack is.
//!
//! **One transaction, one undo step each** (rule 14). A deep edit stages what it reads and waits,
//! `Sealed`, for its replay (`stroke::edit_entry`, `region`'s exact ordered replay of the edited
//! stack): the scheduler runs it in admission order, its working memory reserved against the room
//! like a sealed stroke's, with progress and Cancel ([`crate::Session::edit_progress`]); a commit
//! that needs it runs it itself. Once replayed, the edit writes what changed as a chunk patch
//! (`format::PaintedEdit`: the stack from the edited entry up, the outline by what changed), and
//! hands the session the prefix checkpoints it brought up to the edited stack. Undo restores the
//! stack before, redo the result, neither replaying.
//!
//! **Refused before any work.** A lock on the object or its layer (D54); an object that is not
//! land, a stroke it does not hold; a restyle of a polygon fill or with nothing to change, a brush
//! that no pack has or that is not a land brush, an override out of range; a reshape with neither
//! or both of a redrawn input and an offset, an input `brush.stroke` would refuse, an offset that is
//! not finite or moves past the widest map. A body or boolean past its budget refuses at the replay,
//! with its reason; a cancellation withdraws the edit.

use std::sync::Arc;

use fantasymapcraft_base::{Limits, Mu, ObjectId, Seed};
use fantasymapcraft_brush_model::recipe::Kind;
use fantasymapcraft_brush_model::ribbon::MAX_ROUGHNESS;
use fantasymapcraft_brush_model::{BrushId, BrushRef, Entry, EntryContent, Outline, Owner, Painted, Ribbon};
use fantasymapcraft_doc::{DocError, Map, Object, PaintedKind, Payload};
use fantasymapcraft_format::Patch;
use fantasymapcraft_geom::GridPoint;
use fantasymapcraft_region::edge_styles;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use super::brush::{BrushParam, InputParam, checked_input};
use crate::error::ToolError;
use crate::stroke::deep::{DeepAwaiting, DeepDone, DeepJob};
use crate::stroke::{EntryEdit, condition, parts, patch_of};
use crate::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use crate::tx::{Authority, Key, Keys, ReadWriteSet, Tx, core_of_object, object_lock};

pub const DELETE: &str = "stroke.delete";
pub const RESTYLE: &str = "stroke.restyle";
pub const RESHAPE: &str = "stroke.reshape";
pub const AT: &str = "stroke.at";
pub const EDGE_AT: &str = "edge.at";
pub const BUDGET: &str = "painted.budget";

/// How far a point query looks for the coast by default, and at most, in map units.
pub const DEFAULT_REACH_MU: f64 = 4.0;
pub const MAX_REACH_MU: f64 = 1000.0;
/// The most an offset may move a stroke, in map units (the widest map's side).
pub const MAX_OFFSET_MU: f64 = 4_194_304.0;
/// The depth at which a stack's deep edits replay so far that the session warns (plan §3.3, P1b-O6
/// offers settling there).
pub const DEPTH_WARNING: usize = 256;

const LIMITS: ParamLimits = ParamLimits { max_bytes: 4096, max_depth: 3 };

pub const SPECS: &[ToolSpec] = &[
    ToolSpec {
        id: AT,
        title: "Stroke at a point",
        summary: "Says which land stroke owns the coast nearest a point: the object, the stroke, its place in the stack and how many strokes lie above it, its brush and mode, and the coast's segment and position along it.",
        beginner: "Find the stroke that made this coast.",
        area: Area::Stroke,
        modes: ModeSet::WORLD,
        effects: Effects::READ_ONLY,
        params: Params::of::<AtParams>(),
        limits: LIMITS,
        status: Status::Ready,
        deps: ReadWriteSet::reads_map,
        run: stroke_at,
    },
    ToolSpec {
        id: DELETE,
        title: "Delete a land stroke",
        summary: "Takes one land stroke out of its object's stack, also under later strokes: the coast is the stack replayed without it, as one undo step.",
        beginner: "Remove an earlier land stroke.",
        area: Area::Stroke,
        modes: ModeSet::WORLD,
        effects: Effects::EDITS,
        params: Params::of::<DeleteParams>(),
        limits: LIMITS,
        status: Status::Ready,
        deps: edit_deps,
        run: delete,
    },
    ToolSpec {
        id: RESHAPE,
        title: "Reshape a land stroke",
        summary: "Redraws one land stroke from new samples, or moves it by an offset, keeping its brush, seed, mode and place in the stack: the coast is the stack replayed with it, as one undo step.",
        beginner: "Redraw or move an earlier land stroke.",
        area: Area::Stroke,
        modes: ModeSet::WORLD,
        effects: Effects::EDITS,
        params: Params::of::<ReshapeParams>(),
        limits: ParamLimits { max_bytes: crate::tool::MAX_PARAM_BYTES, max_depth: 5 },
        status: Status::Ready,
        deps: edit_deps,
        run: reshape,
    },
    ToolSpec {
        id: RESTYLE,
        title: "Restyle a land stroke",
        summary: "Gives one land stroke another brush, seed, size or edge overrides, keeping its path and place in the stack: a change that keeps its body redraws only the coast it owns; one that changes it replays the stack, as one undo step.",
        beginner: "Change the look of an earlier land stroke.",
        area: Area::Stroke,
        modes: ModeSet::WORLD,
        effects: Effects::EDITS,
        params: Params::of::<RestyleParams>(),
        limits: LIMITS,
        status: Status::Ready,
        deps: edit_deps,
        run: restyle,
    },
];

pub const EDGE_SPECS: &[ToolSpec] = &[ToolSpec {
    id: EDGE_AT,
    title: "Coast edge at a point",
    summary: "Describes the stored coast edge nearest a point: its ends, the stroke that owns it there and its segment, and the rough edge style drawn along it.",
    beginner: "See the coast edge here.",
    area: Area::Edge,
    modes: ModeSet::WORLD,
    effects: Effects::READ_ONLY,
    params: Params::of::<AtParams>(),
    limits: LIMITS,
    status: Status::Ready,
    deps: ReadWriteSet::reads_map,
    run: edge_at,
}];

pub const PAINTED_SPECS: &[ToolSpec] = &[
    ToolSpec {
        id: BUDGET,
        title: "Painted object budget",
        summary: "Says how full a land object's stack is: its strokes against the most a stack holds and the depth past which deep edits warn, its coast's vertices against their limit, and its record's bytes against the edit limit.",
        beginner: "See how much room a land object has left.",
        area: Area::Painted,
        modes: ModeSet::WORLD,
        effects: Effects::READ_ONLY,
        params: Params::of::<BudgetParams>(),
        limits: LIMITS,
        status: Status::Ready,
        deps: ReadWriteSet::reads_map,
        run: budget,
    },
    super::settle::SPEC,
];

/// A land stroke: its object and the stroke's id (an entry of the object's stack).
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeleteParams {
    /// Painted object ID from object-list or object-at.
    pub object: u64,
    /// Stroke ID within that object's stack, from stroke-at.
    pub stroke: u64,
}

impl ParamType for DeleteParams {
    fn check(&self) -> Result<(), ToolError> {
        ids(self.object, self.stroke)
    }
}

/// `stroke.restyle`'s parameters: what changes, at least one.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RestyleParams {
    /// Painted object ID from object-list or object-at.
    pub object: u64,
    /// Stroke ID within that object's stack, from stroke-at.
    pub stroke: u64,
    /// Another land brush.
    #[serde(default)]
    pub brush: Option<BrushParam>,
    /// Another seed (the edge's noise).
    #[serde(default)]
    pub seed: Option<u64>,
    /// A factor on the brush's size, 1/64 to 64.
    #[serde(default)]
    pub size_scale: Option<f64>,
    /// How strong its rough edge is: 0 smooth, 1 as the brush has it, up to 4.
    #[serde(default)]
    pub roughness: Option<f64>,
    /// 0 to 1.
    #[serde(default)]
    pub softness: Option<f64>,
}

impl ParamType for RestyleParams {
    fn check(&self) -> Result<(), ToolError> {
        ids(self.object, self.stroke)?;
        if self.brush.is_none() && self.seed.is_none() && self.size_scale.is_none() && self.roughness.is_none() && self.softness.is_none() {
            return Err(crate::invalid!("brush", "or `seed`, `size_scale`, `roughness` or `softness` must be given: nothing would change"));
        }
        if let Some(b) = &self.brush {
            BrushId::new(b.id.clone()).map_err(|_| crate::invalid!("brush.id", "must be 1 to 64 of a-z, 0-9, '.', '_' and '-'"))?;
        }
        if self.size_scale.is_some_and(|s| !(s.is_finite() && (1.0 / 64.0..=64.0).contains(&s))) {
            return Err(crate::invalid!("size_scale", "must be a finite factor from 1/64 to 64"));
        }
        if self.roughness.is_some_and(|r| !(0.0..=MAX_ROUGHNESS).contains(&r)) {
            return Err(crate::invalid!("roughness", "must be a finite number from 0 to 4"));
        }
        if self.softness.is_some_and(|s| !(0.0..=1.0).contains(&s)) {
            return Err(crate::invalid!("softness", "must be a finite number from 0 to 1"));
        }
        Ok(())
    }
}

/// `stroke.reshape`'s parameters: the stroke redrawn from `input`, or moved by `offset`.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReshapeParams {
    /// Painted object ID from object-list or object-at.
    pub object: u64,
    /// Stroke ID within that object's stack, from stroke-at.
    pub stroke: u64,
    /// The stroke drawn again, as `brush.stroke` takes its input.
    #[serde(default)]
    pub input: Option<InputParam>,
    /// The scale of samples that give none, in map units per screen pixel.
    #[serde(default)]
    pub default_scale: Option<f64>,
    /// Or the stroke moved by `[dx, dy]` map units.
    #[serde(default)]
    pub offset: Option<[f64; 2]>,
}

impl ParamType for ReshapeParams {
    fn check(&self) -> Result<(), ToolError> {
        ids(self.object, self.stroke)?;
        match (&self.input, self.offset) {
            (Some(input), None) => checked_input(input, self.default_scale).map(|_| ()),
            (None, Some(d)) if d.iter().all(|v| v.is_finite() && v.abs() <= MAX_OFFSET_MU) => Ok(()),
            (None, Some(_)) => Err(crate::invalid!("offset", "must be two finite numbers of map units within the widest map")),
            _ => Err(crate::invalid!("input", "or `offset` must be given, not both")),
        }
    }
}

/// A point query: in map units, on one land object or any.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AtParams {
    /// Horizontal coordinate in map units, positive right.
    pub x: f64,
    /// Vertical coordinate in map units, positive down.
    pub y: f64,
    /// One land object to look in; every land object of the map when left out.
    #[serde(default)]
    pub object: Option<u64>,
    /// How far from the point to look for the coast, in map units (4 when left out, at most 1000).
    #[serde(default)]
    pub reach: Option<f64>,
}

impl ParamType for AtParams {
    fn check(&self) -> Result<(), ToolError> {
        if !(self.x.is_finite() && self.y.is_finite()) {
            return Err(crate::invalid!("x", "and `y` must be finite map units"));
        }
        if self.object == Some(0) {
            return Err(crate::invalid!("object", "must be an object id, which is never 0"));
        }
        if self.reach.is_some_and(|r| !(r.is_finite() && r > 0.0 && r <= MAX_REACH_MU)) {
            return Err(crate::invalid!("reach", "must be more than 0 and at most 1000 map units"));
        }
        Ok(())
    }
}

/// `painted.budget`'s parameters.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BudgetParams {
    /// Painted object ID from object-list or object-at.
    pub object: u64,
}

impl ParamType for BudgetParams {
    fn check(&self) -> Result<(), ToolError> {
        if self.object == 0 {
            return Err(crate::invalid!("object", "must be an object id, which is never 0"));
        }
        Ok(())
    }
}

fn ids(object: u64, stroke: u64) -> Result<(), ToolError> {
    if object == 0 {
        return Err(crate::invalid!("object", "must be an object id, which is never 0"));
    }
    if stroke == 0 {
        return Err(crate::invalid!("stroke", "must be a stroke id, which is never 0"));
    }
    Ok(())
}

/// Reads the object it edits and writes it and its core layer, as a stroke on it does.
pub(super) fn edit_deps(params: &Value, map: Option<&Map>) -> ReadWriteSet {
    let object = params.get("object").and_then(Value::as_u64).and_then(ObjectId::from_raw);
    match object.and_then(|id| map.and_then(|m| core_of_object(m, id)).map(|k| (id, k))) {
        Some((id, k)) => ReadWriteSet { reads: Keys::of([Key::Object(id)]), writes: Keys::of([Key::Core(k), Key::Object(id)]), ids: 0 },
        None => ReadWriteSet::writes_map(params, map),
    }
}

/// The land object `raw` of the map `tx` reads, its stack, and the index of stroke `stroke` in
/// it; refused for a lock (D54), an object that is not land, and a stroke it does not hold.
fn land_stroke(tx: &Tx<'_>, raw: u64, stroke: u64) -> Result<(ObjectId, Arc<Object>, usize), ToolError> {
    let id = ObjectId::from_raw(raw).ok_or(crate::invalid!("object", "must be an object id, which is never 0"))?;
    let map = tx.map()?;
    if let Some(what) = object_lock(map, id) {
        return Err(ToolError::from_explain(&DocError::Locked { what }));
    }
    let object = map.object(id).cloned().ok_or(crate::invalid!("object", "names no object of this map"))?;
    let Payload::Painted { kind: PaintedKind::Region, painted } = object.payload() else { return Err(crate::invalid!("object", "is not a land object")) };
    let k = painted.entries.iter().position(|e| e.id().raw() == stroke).ok_or(crate::invalid!("stroke", "names no stroke of the object"))?;
    Ok((id, Arc::clone(&object), k))
}

fn ribbon_of(painted: &Painted, k: usize, refusal: ToolError) -> Result<Ribbon, ToolError> {
    match painted.entries.get(k).map(|e| &**e) {
        Some(EntryContent::Ribbon(r)) => Ok(r.clone()),
        _ => Err(refusal),
    }
}

fn painted(object: &Object) -> Option<&Painted> {
    match object.payload() {
        Payload::Painted { painted, .. } => Some(painted),
        _ => None,
    }
}

/// Stages a deep edit of entry `k` of `object` by `edit` (see the [module](self) docs): its
/// replay once done and still holding for the object as it stands, else what it reads, waiting.
fn stage(tx: &mut Tx<'_>, id: ObjectId, object: Arc<Object>, k: usize, edit: EntryEdit, what: &'static str) -> Result<Outcome, ToolError> {
    let stroke = painted(&object).and_then(|p| p.entries.get(k)).map(Entry::id).ok_or(ToolError::internal("A deep edit lost its stroke."))?;
    let job = DeepJob::Entry { index: k, edit };
    let Some(done) = deep_done(tx, id, Arc::clone(&object), job)? else {
        return Ok(Outcome::value(json!({ "object": id.raw(), "stroke": stroke.raw(), "edit": what, "evaluating": true })));
    };
    // A cancellation of this edit, through either of its handles, is never published as a success
    // (a restyle that keeps the body replays nothing, so no step checks it).
    if tx.deep_progress().is_cancelled() {
        return Err(ToolError::Cancelled);
    }
    let new = done.edited.painted.clone();
    let patch = match patch_of(&object, &new) {
        Some(p) => p,
        None => Patch::ObjectReplace {
            id,
            content: fantasymapcraft_doc::ObjectContent {
                payload: Payload::Painted { kind: PaintedKind::Region, painted: new.clone() },
                ..object.content().clone()
            },
        },
    };
    let mut cost = crate::EditCost::new();
    crate::stroke::check_record(cost.add_stored(crate::stroke::record_bytes(&patch, crate::EDIT_LIMIT)).bytes(), tx.edit_limit())?;
    let whole = matches!(patch, Patch::ObjectReplace { .. });
    tx.apply(patch)?;
    tx.keep_checkpoints(id, done.checkpoints.clone())?;
    let w = done.edited.work;
    Ok(Outcome::value(json!({
        "object": id.raw(),
        "stroke": stroke.raw(),
        "edit": what,
        "replayed": done.edited.replayed,
        "from": w.from,
        "steps": w.steps,
        "stale": w.stale,
        "segments": w.segments,
        "emitted": w.emitted,
        "compared": w.compared,
        "whole": w.whole,
        "indexed": w.indexed,
        "bodies": done.edited.bodies,
        "peak_bytes": done.edited.peak_bytes,
        "reserved_bytes": done.max_bytes,
        "restaged": done.restaged,
        "estimated_bytes": done.estimated,
        "changed_areas": done.edited.changed.len(),
        "changed": done.edited.changed.iter().map(|r| super::rect_json(*r)).collect::<Vec<_>>(),
        "strokes": new.entries.len(),
        "written_whole": whole,
    })))
}

/// The replay of deep job `job` on `object` (its id `id`), once done and still holding for the
/// object as it stands; else what it reads is staged, waiting (`None`). Its working memory is
/// reserved against the room before it runs and charged as it goes: past it, the replay stops and
/// is refused.
pub(super) fn deep_done(tx: &mut Tx<'_>, id: ObjectId, object: Arc<Object>, job: DeepJob) -> Result<Option<DeepDone>, ToolError> {
    let map = tx.map()?;
    let (limits, min_feature): (Limits, Mu) = (map.meta().limits, Mu(map.meta().min_feature_mu));
    let pinned = tx.pinned_packs();
    if let Some(done) = tx.deep_result().filter(|d| d.holds_for(&object, &job, (tx.packs(), &pinned), &limits, min_feature)) {
        return Ok(Some(done.clone()));
    }
    let base = painted(&object).and_then(|p| p.base.as_ref()).map_or_else(Outline::empty, |b| b.outline.clone());
    let checkpoints = tx.checkpoints(id, &base);
    let packs = tx.packs().to_vec();
    let reserved = {
        let (packs, pinned) = (&packs, &pinned);
        crate::session::schedule::deep_reservation(&object, &job, &checkpoints, &|b| crate::stroke::brush_recipe(packs, pinned, b).ok(), min_feature, &limits)
    };
    let progress = tx.deep_progress();
    tx.await_deep(DeepAwaiting {
        object: id,
        before: object,
        job,
        checkpoints,
        packs,
        pinned,
        limits,
        min_feature,
        progress,
        max_bytes: reserved.bytes,
        bounds: reserved.bounds,
        restaged: false,
        needed: 0,
        estimated: reserved.bytes,
        handed: reserved.with_index,
    })?;
    Ok(None)
}

fn delete(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<DeleteParams>(params)?;
    let (id, object, k) = land_stroke(tx, p.object, p.stroke)?;
    stage(tx, id, object, k, EntryEdit::Delete, "deleted")
}

fn restyle(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<RestyleParams>(params)?;
    let (id, object, k) = land_stroke(tx, p.object, p.stroke)?;
    let stack = painted(&object).ok_or(ToolError::internal("A land object has no stack."))?;
    let mut r = ribbon_of(stack, k, crate::invalid!("stroke", "is a polygon fill, which has no style to change"))?;
    if let Some(b) = &p.brush {
        let brush = BrushRef { id: BrushId::new(b.id.clone()).map_err(|e| ToolError::from_explain(&e))?, version: b.version };
        let recipe = tx.new_brush_recipe(&brush)?;
        if recipe.kind != Kind::Region {
            return Err(crate::invalid!("brush", "is not a land brush"));
        }
        r.lattice_pitch = recipe.lattice_pitch(r.draw_scale).map_err(|e| ToolError::from_explain(&e))?;
        r.brush = brush;
    }
    if let Some(seed) = p.seed {
        r.seed = Seed(seed);
    }
    if let Some(v) = p.size_scale {
        r.overrides.size_scale = Some(v);
    }
    if let Some(v) = p.roughness {
        r.overrides.roughness = Some(v);
    }
    if let Some(v) = p.softness {
        r.overrides.softness = Some(v);
    }
    stage(tx, id, object, k, EntryEdit::Replace(Entry::ribbon(r).map_err(|e| ToolError::from_explain(&e))?), "restyled")
}

fn reshape(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<ReshapeParams>(params)?;
    let (id, object, k) = land_stroke(tx, p.object, p.stroke)?;
    let stack = painted(&object).ok_or(ToolError::internal("A land object has no stack."))?;
    let mut r = ribbon_of(stack, k, crate::invalid!("stroke", "is a polygon fill, which no reshape draws again"))?;
    let limits = tx.map()?.meta().limits;
    match (&p.input, p.offset) {
        (Some(input), None) => {
            let (device, samples) = checked_input(input, p.default_scale)?;
            let recipe = tx.brush_recipe(&r.brush)?;
            let sealed = condition(recipe, device, &samples, limits)?;
            r.lattice_pitch = recipe.lattice_pitch(sealed.draw_scale).map_err(|e| ToolError::from_explain(&e))?;
            r.draw_scale = sealed.draw_scale;
            r.device = device;
            r.parts = parts(&sealed.knots);
            // Drawn again, here.
            r.overrides.moved = [0; 2];
        }
        (None, Some([dx, dy])) => {
            let at = |v: f64| GridPoint::from_mu(Mu(v), Mu(0.0)).map(|p| p.x).map_err(|_| crate::invalid!("offset", "moves past the widest map"));
            let (dx, dy) = (at(dx)?, at(dy)?);
            for knot in r.parts.iter_mut().flat_map(|part| part.knots.iter_mut()) {
                knot.x = knot.x.checked_add(dx).ok_or(crate::invalid!("offset", "moves past the widest map"))?;
                knot.y = knot.y.checked_add(dy).ok_or(crate::invalid!("offset", "moves past the widest map"))?;
                GridPoint::new(knot.x, knot.y).check(&limits).map_err(|_| crate::invalid!("offset", "moves the stroke off the map"))?;
            }
        }
        _ => return Err(crate::invalid!("input", "or `offset` must be given, not both")),
    }
    stage(tx, id, object, k, EntryEdit::Replace(Entry::ribbon(r).map_err(|e| ToolError::from_explain(&e))?), "reshaped")
}

/// The coast edge nearest `p` within `reach` quanta: its object, its ends, the span covering the
/// nearest point on it, and the distance in quanta. The objects of `only`, or every land object of
/// `map`, in id order (ties to the lower object, then the edge met first).
struct Near {
    object: Arc<Object>,
    a: GridPoint,
    b: GridPoint,
    owner: Owner,
    segment: u32,
    t: f64,
    distance: f64,
}

fn nearest(map: &Map, only: Option<ObjectId>, p: GridPoint, reach: f64) -> Option<Near> {
    let mut best: Option<Near> = None;
    let (px, py) = (p.x as f64, p.y as f64);
    for object in map.objects().iter() {
        if only.is_some_and(|id| id != object.id()) {
            continue;
        }
        let Payload::Painted { kind: PaintedKind::Region, painted } = object.payload() else { continue };
        for ring in painted.outline.rings() {
            for (a, b, spans) in ring.edge_spans() {
                let (ax, ay, bx, by) = (a.x as f64, a.y as f64, b.x as f64, b.y as f64);
                let (ex, ey) = (bx - ax, by - ay);
                let len2 = ex * ex + ey * ey;
                let s = if len2 > 0.0 { (((px - ax) * ex + (py - ay) * ey) / len2).clamp(0.0, 1.0) } else { 0.0 };
                let (qx, qy) = (ax + s * ex, ay + s * ey);
                let distance = ((px - qx) * (px - qx) + (py - qy) * (py - qy)).sqrt();
                if distance > reach || best.as_ref().is_some_and(|n| distance >= n.distance) {
                    continue;
                }
                // The span that covers the nearest point: the last one starting at or before it.
                let along = |q: GridPoint| (((q.x as f64 - ax) * ex + (q.y as f64 - ay) * ey) / len2.max(1.0)).clamp(0.0, 1.0);
                let Some(span) = spans.iter().rev().find(|sp| along(sp.from) <= s).or(spans.first()) else { continue };
                let (from, next) = (along(span.from), spans.iter().find(|sp| along(sp.from) > along(span.from)).map_or(1.0, |sp| along(sp.from)));
                let k = if next > from { (s - from) / (next - from) } else { 0.0 };
                let [t0, t1] = span.interval.t;
                best = Some(Near {
                    object: Arc::clone(object),
                    a,
                    b,
                    owner: span.interval.owner,
                    segment: span.interval.segment,
                    t: t0 + (t1 - t0) * k,
                    distance,
                });
            }
        }
    }
    best
}

fn point_of(tx: &Tx<'_>, p: &AtParams) -> Result<(GridPoint, f64), ToolError> {
    let limits = tx.map()?.meta().limits;
    let q = GridPoint::from_mu(Mu(p.x), Mu(p.y)).map_err(|e| ToolError::from_explain(&e))?;
    q.check(&limits).map_err(|e| ToolError::from_explain(&e))?;
    let reach = p.reach.unwrap_or(DEFAULT_REACH_MU) * fantasymapcraft_base::QUANTA_PER_MU as f64;
    Ok((q, reach))
}

fn only(p: &AtParams) -> Option<ObjectId> {
    p.object.and_then(ObjectId::from_raw)
}

fn mu(q: f64) -> f64 {
    q / fantasymapcraft_base::QUANTA_PER_MU as f64
}

fn owner_json(owner: Owner) -> Value {
    match owner {
        Owner::Entry(id) => json!({ "stroke": id.raw() }),
        Owner::BaseRun(id) => json!({ "base_run": id.raw() }),
    }
}

fn stroke_at(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<AtParams>(params)?;
    let (q, reach) = point_of(tx, &p)?;
    let map = tx.map()?;
    let Some(n) = nearest(map, only(&p), q, reach) else {
        return Ok(Outcome::value(json!({ "found": false })));
    };
    let mut value =
        json!({ "found": true, "object": n.object.id().raw(), "owner": owner_json(n.owner), "segment": n.segment, "t": n.t, "distance": mu(n.distance) });
    if let (Owner::Entry(id), Some(stack), Value::Object(o)) = (n.owner, painted(&n.object), &mut value)
        && let Some(k) = stack.entries.iter().position(|e| e.id() == id)
    {
        o.insert("stroke".into(), json!(id.raw()));
        o.insert("index".into(), json!(k));
        o.insert("above".into(), json!(stack.entries.len() - 1 - k));
        match &*stack.entries[k] {
            EntryContent::Ribbon(r) => {
                o.insert("kind".into(), json!("ribbon"));
                o.insert("brush".into(), json!({ "id": r.brush.id.as_str(), "version": r.brush.version }));
                o.insert("mode".into(), json!(if r.mode == fantasymapcraft_brush_model::Mode::Add { "add" } else { "remove" }));
            }
            EntryContent::Polygon(f) => {
                o.insert("kind".into(), json!("polygon"));
                o.insert("mode".into(), json!(if f.mode == fantasymapcraft_brush_model::Mode::Add { "add" } else { "remove" }));
            }
        }
    }
    Ok(Outcome::value(value))
}

fn edge_at(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<AtParams>(params)?;
    let (q, reach) = point_of(tx, &p)?;
    let map = tx.map()?;
    let Some(n) = nearest(map, only(&p), q, reach) else {
        return Ok(Outcome::value(json!({ "found": false })));
    };
    let pt = |g: GridPoint| {
        let (x, y) = g.to_mu();
        json!([x.0, y.0])
    };
    let mut value = json!({
        "found": true, "object": n.object.id().raw(), "from": pt(n.a), "to": pt(n.b), "owner": owner_json(n.owner),
        "segment": n.segment, "t": n.t, "distance": mu(n.distance),
    });
    if let Some(stack) = painted(&n.object)
        && let Ok((styles, _)) = edge_styles(stack, |b| tx.brush_recipe(b).ok())
        && let (Some(style), Value::Object(o)) = (styles.at(&n.owner, n.segment), &mut value)
    {
        o.insert(
            "style".into(),
            json!({ "roughness": format!("{:?}", style.style).to_lowercase(), "amplitude": mu(style.amp), "scale": mu(style.scale), "octaves": style.octaves }),
        );
    }
    Ok(Outcome::value(value))
}

fn budget(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<BudgetParams>(params)?;
    let id = ObjectId::from_raw(p.object).ok_or(crate::invalid!("object", "must be an object id, which is never 0"))?;
    let map = tx.map()?;
    let object = map.object(id).ok_or(crate::invalid!("object", "names no object of this map"))?;
    let Payload::Painted { kind: PaintedKind::Region, painted } = object.payload() else { return Err(crate::invalid!("object", "is not a land object")) };
    let record = crate::stroke::record_bytes(painted, crate::EDIT_LIMIT);
    Ok(Outcome::value(json!({
        "object": id.raw(),
        "strokes": painted.entries.len(),
        "max_strokes": fantasymapcraft_brush_model::painted::MAX_ENTRIES,
        "depth_warning": DEPTH_WARNING,
        "past_depth_warning": painted.entries.len() > DEPTH_WARNING,
        "vertices": painted.outline.vertex_count(),
        "max_vertices": fantasymapcraft_brush_model::outline::MAX_OUTLINE_VERTICES,
        "settled_base": painted.base.is_some(),
        "record_bytes": record,
        "edit_limit": tx.edit_limit(),
    })))
}
