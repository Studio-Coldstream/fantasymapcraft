//! `object.transform`: move, rotate and scale labels; move, rotate, scale and mirror placed symbols (N-S-08), by a nudge or to a
//! typed value, all named objects in one transaction (one undo step).
//!
//! Each instance turns and scales about its own anchor; a move moves the anchor. With `about`, a
//! turn or scale by a factor also carries every anchor round that point, so a group of symbols
//! turns and grows as one (the editor's transform box, R5 V5b2): each anchor's offset from the
//! point is turned by the rounded turn (`base::canon`'s sine and cosine) and scaled by the factor,
//! then rounded to the grid, half to even ([`TurnScale`], which the editor's preview uses too).
//! Values are put
//! on the document's canonical steps: positions to grid quanta, rotations to
//! `doc::object::ROTATION_STEPS` per turn, scales to 16.16 fixed point. On-grid values compose
//! exactly: moves in whole quanta and turns in whole rotation steps add. An off-grid value is
//! rounded to the grid first (half away from zero), so only its rounded steps add, and a change
//! by `-a` undoes one by `a` (but for anchors carried by `about` by other than a quarter turn:
//! each is rounded to the grid, so turning back can leave it a quantum off on each axis). A
//! scale and its inverse restore the scale only when neither step rounds. Every parameter is bounded before any work, and every object is checked (an
//! unlocked instance, a result inside the map's limits and the scale range) before anything is
//! staged: a refusal names the object and changes nothing.

use std::collections::BTreeSet;

use fantasymapcraft_base::canon::{canon_sin_cos, to_grid};
use fantasymapcraft_base::{Arg, Message, ObjectId, units::Mu};
use fantasymapcraft_doc::object::{MAX_SCALE, MIN_SCALE, ROTATION_STEPS, SCALE_ONE};
use fantasymapcraft_doc::{Map, Payload, Xform};
use fantasymapcraft_engine::tool::{Area, Effects, ModeSet, Outcome, ParamLimits, ParamType, Params, Status, ToolSpec, parse_params};
use fantasymapcraft_engine::tx::Keys;
use fantasymapcraft_engine::{Authority, EditCost, ReadWriteSet, ToolError, Tx};
use fantasymapcraft_format::Patch;
use fantasymapcraft_geom::GridPoint;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::symbol::{instance, objects_deps};

mod carry;

pub const SPECS: &[ToolSpec] = &[ToolSpec {
    id: "object.transform",
    title: "Transform objects",
    summary: "Moves, turns and resizes objects of every kind but the map's frame, painted marks and a Battle map's walls: land, lakes, rivers, roads, areas, walls, symbols and names; mirrors symbols. All but symbols and names take changes (`move_by`, `rotate_by`, `scale_by`) alone; with `about` everything turns and grows about one point. The whole selection is one undo step; locked objects are refused.",
    beginner: "Move, turn or resize anything on the map; mirror symbols.",
    area: Area::Object,
    modes: ModeSet::ALL,
    effects: Effects::EDITS,
    params: Params::of::<Transform>(),
    limits: ParamLimits { max_bytes: 256 << 10, max_depth: 8 },
    status: Status::Ready,
    deps: transform_deps,
    run: transform,
}];

/// The most a rotation turns, either way, in degrees.
pub const MAX_DEGREES: f64 = 360.0;
/// The farthest a position or one nudge reaches along an axis, in map units: the widest extent map
/// limits allow (a map's own limits are checked when the command runs).
pub const MAX_MOVE_MU: f64 = fantasymapcraft_base::limits::MAX_EXTENT_MU_CEILING as f64;
/// The smallest and largest factor a scale is set to (the document's range, 1/64 to 64).
pub const MIN_FACTOR: f64 = MIN_SCALE as f64 / SCALE_ONE as f64;
pub const MAX_FACTOR: f64 = MAX_SCALE as f64 / SCALE_ONE as f64;
/// The smallest and largest factor a scale is multiplied by: from one end of the range to the
/// other.
pub const MIN_SCALE_BY: f64 = MIN_FACTOR / MAX_FACTOR;
pub const MAX_SCALE_BY: f64 = MAX_FACTOR / MIN_FACTOR;

/// The most objects one transform names: a land and all that stands on it.
pub const MAX_CARRIED: usize = 16_384;

/// How to mirror.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Flip {
    /// Mirror each one from how it is now.
    Toggle,
    /// Mirrored.
    On,
    /// Not mirrored.
    Off,
}

/// `object.transform`'s parameters: at least one change, and not both the nudge and the typed
/// value of one kind.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Transform {
    /// 1 to 16384 objects. A fill's symbols go with it, and the houses of a street or quarter and the towers and gates of a wall stand
    /// along it anew.
    pub ids: Vec<u64>,
    /// Move by `[dx, dy]` map units (`y` down): a nudge.
    #[serde(default)]
    pub move_by: Option<[f64; 2]>,
    /// The same as `move_by`, as `object.move` names it.
    #[serde(default)]
    pub offset: Option<[f64; 2]>,
    /// Move the anchor to `[x, y]` in map units; one symbol or point label only.
    #[serde(default)]
    pub move_to: Option<[f64; 2]>,
    /// Turn clockwise by this many degrees, -360 to 360.
    #[serde(default)]
    pub rotate_by: Option<f64>,
    /// Set the rotation, degrees clockwise from upright, -360 to 360; symbols and point labels only.
    #[serde(default)]
    pub rotate_to: Option<f64>,
    /// Multiply the scale by this factor, 1/4096 to 4096; the result must stay within 1/64 to 64 for symbols, 1/16 to 16 for labels.
    #[serde(default)]
    pub scale_by: Option<f64>,
    /// Set the scale: 1 is its own size; symbols take 1/64 to 64, labels 1/16 to 16.
    #[serde(default)]
    pub scale_to: Option<f64>,
    /// Mirror across each symbol's own vertical axis.
    #[serde(default)]
    pub flip: Option<Flip>,
    /// Turn and scale the anchors' places about this point `[x, y]` in map units as well, so the
    /// objects keep their places relative to each other; only with `rotate_by` or `scale_by`, not
    /// with a move or a typed value.
    #[serde(default)]
    pub about: Option<[f64; 2]>,
    /// With `scale_by`: how wide rivers, roads and town walls are is scaled too. Left out or false, they keep their widths.
    #[serde(default)]
    pub line_widths: bool,
}

/// Whether a coordinate or offset in map units is finite and within [`MAX_MOVE_MU`].
pub(crate) fn within(mu: f64) -> bool {
    mu.is_finite() && mu.abs() <= MAX_MOVE_MU
}

/// Refuses a rotation that is not a number or past [`MAX_DEGREES`].
pub(crate) fn check_degrees(field: &'static str, degrees: f64) -> Result<(), ToolError> {
    if degrees.is_finite() && degrees.abs() <= MAX_DEGREES {
        Ok(())
    } else {
        Err(fantasymapcraft_engine::invalid!(field, "must be a number of degrees from -360 to 360"))
    }
}

/// Refuses a scale factor that is not a number or outside the range: the document's for a typed
/// scale, [`MIN_SCALE_BY`] to [`MAX_SCALE_BY`] for a multiplier. Zero and negatives are refused.
pub(crate) fn check_factor(field: &'static str, factor: f64, by: bool) -> Result<(), ToolError> {
    let (least, most) = if by { (MIN_SCALE_BY, MAX_SCALE_BY) } else { (MIN_FACTOR, MAX_FACTOR) };
    if factor.is_finite() && (least..=most).contains(&factor) {
        return Ok(());
    }
    Err(if by {
        fantasymapcraft_engine::invalid!(field, "must be a factor from 1/4096 to 4096")
    } else {
        fantasymapcraft_engine::invalid!(field, "must be a factor from 1/64 to 64")
    })
}

/// `degrees` clockwise added to `from` rotation steps, wrapped to one turn. Rounds half away from
/// zero, so turning by `-a` undoes turning by `a` exactly.
pub(crate) fn degrees_to_steps(degrees: f64, from: u16) -> Result<u16, ToolError> {
    check_degrees("rotation", degrees)?;
    let turn = i64::from(ROTATION_STEPS);
    // Bounded above: at most one turn of steps, exact in f64.
    let steps = (degrees * ROTATION_STEPS as f64 / MAX_DEGREES).round() as i64;
    u16::try_from((i64::from(from) + steps).rem_euclid(turn)).map_err(|_| fantasymapcraft_engine::invalid!("rotation", "is out of range"))
}

/// A typed scale factor in the document's fixed point.
pub(crate) fn factor_to_scale(factor: f64) -> Result<u32, ToolError> {
    check_factor("scale", factor, false)?;
    fixed(factor * f64::from(SCALE_ONE))
}

/// A fixed-point scale, refused outside the document's range.
fn fixed(scale: f64) -> Result<u32, ToolError> {
    let rounded = scale.round();
    if !(f64::from(MIN_SCALE)..=f64::from(MAX_SCALE)).contains(&rounded) {
        return Err(fantasymapcraft_engine::invalid!("scale", "would leave the range 1/64 to 64"));
    }
    // In range, so it fits.
    Ok(rounded as u32)
}

impl ParamType for Transform {
    fn check(&self) -> Result<(), ToolError> {
        crate::object::ids_up_to(&self.ids, MAX_CARRIED)?;
        if self.line_widths && self.scale_by.is_none() {
            return Err(fantasymapcraft_engine::invalid!("line_widths", "takes scale_by"));
        }
        let both = |a: bool, b: bool, field| if a && b { Err(fantasymapcraft_engine::invalid!(field, "cannot be given with its `_to` twin")) } else { Ok(()) };
        let move_by = crate::object_edit::one_offset(self.offset, self.move_by)?;
        both(move_by.is_some(), self.move_to.is_some(), "move_by")?;
        both(self.rotate_by.is_some(), self.rotate_to.is_some(), "rotate_by")?;
        both(self.scale_by.is_some(), self.scale_to.is_some(), "scale_by")?;
        let any = move_by.is_some()
            || self.move_to.is_some()
            || self.rotate_by.is_some()
            || self.rotate_to.is_some()
            || self.scale_by.is_some()
            || self.scale_to.is_some()
            || self.flip.is_some();
        if !any {
            return Err(fantasymapcraft_engine::invalid!("move_by", "or another change must be given"));
        }
        if let Some(to) = self.move_to {
            if !to.iter().all(|&v| within(v)) {
                return Err(fantasymapcraft_engine::invalid!("move_to", "must be finite and within the widest map"));
            }
            if self.ids.len() != 1 {
                return Err(fantasymapcraft_engine::invalid!("move_to", "takes exactly one object"));
            }
        }
        for (field, value) in [("rotate_by", self.rotate_by), ("rotate_to", self.rotate_to)] {
            if let Some(v) = value {
                check_degrees(field, v)?;
            }
        }
        if let Some(f) = self.scale_by {
            check_factor("scale_by", f, true)?;
        }
        if let Some(f) = self.scale_to {
            check_factor("scale_to", f, false)?;
        }
        if let Some(about) = self.about {
            if !about.iter().all(|&v| within(v)) {
                return Err(fantasymapcraft_engine::invalid!("about", "must be finite and within the widest map"));
            }
            if self.rotate_by.is_none() && self.scale_by.is_none() {
                return Err(fantasymapcraft_engine::invalid!("about", "takes rotate_by or scale_by"));
            }
            if move_by.is_some() || self.move_to.is_some() || self.rotate_to.is_some() || self.scale_to.is_some() {
                return Err(fantasymapcraft_engine::invalid!("about", "cannot be given with a move or a typed rotation or scale"));
            }
        }
        Ok(())
    }
}

fn transform_deps(p: &Value, map: Option<&Map>) -> ReadWriteSet {
    let Ok(p) = parse_params::<Transform>(p) else { return ReadWriteSet::default() };
    let alone = |raw: &u64| crate::object::id(*raw).ok().and_then(|id| map?.object(id)).is_none_or(|o| carry::stands_alone(o.payload()));
    // What goes with the others is looked for on the whole map, as a move does.
    if p.ids.iter().all(alone) { objects_deps(&p.ids, map) } else { ReadWriteSet::edits(Keys::whole_map(), 0) }
}

fn grid(x: f64, y: f64) -> Result<GridPoint, ToolError> {
    GridPoint::from_mu(Mu(x), Mu(y)).map_err(|e| ToolError::from_explain(&e))
}

/// Where `at` goes when turned by `turn` (sine and cosine of the rounded turn, clockwise with `y`
/// down) and scaled by `factor` about `pivot`, rounded to the grid; `None` past the grid.
fn carried(at: GridPoint, pivot: GridPoint, (sin, cos): (f64, f64), factor: f64) -> Option<GridPoint> {
    // Inside the map's limits both offsets are far below 2^53: exact in f64.
    let (dx, dy) = ((at.x as f64 - pivot.x as f64), (at.y as f64 - pivot.y as f64));
    let x = (cos * dx - sin * dy) * factor;
    let y = (sin * dx + cos * dy) * factor;
    Some(GridPoint::new(pivot.x.checked_add(to_grid(x)?)?, pivot.y.checked_add(to_grid(y)?)?))
}

// A rotation is a `u16` of steps, so adding steps wraps a whole turn.
const _: () = assert!(ROTATION_STEPS == 1 << 16);

/// `object.transform`'s `rotate_by`, `scale_by` and `about` on the document's canonical steps: the
/// turn rounded to rotation steps, the point rounded to the grid, each scale rounded to 16.16
/// fixed point. The command applies it to each symbol; the editor's transform box previews with
/// it, so what is previewed is what is stored.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TurnScale {
    steps: u16,
    sin_cos: (f64, f64),
    factor: Option<f64>,
    pivot: Option<GridPoint>,
}

/// What a turn or resize of `ids` about one point carries though it is not among them: a fill's symbols, the junctions of roads, and what
/// was changed by hand along a street or a wall. Refused, with why, as the command refuses them: a line without one it is joined to.
pub fn goes_with(map: &Map, ids: &BTreeSet<ObjectId>) -> Result<BTreeSet<ObjectId>, ToolError> {
    Ok(carry::gathered(map, ids, true)?.0.difference(ids).copied().collect())
}

/// The area river or road `id` of `map` is drawn over once it is carried by `turn` about its point, as the command stores it: with its
/// widths as they are, or with `line_widths` grown too. `None` for no line, or one the command would refuse.
pub fn line_carried(map: &Map, id: ObjectId, turn: &TurnScale, line_widths: bool) -> Option<fantasymapcraft_geom::MultiPolygon> {
    let o = map.object(id).filter(|o| matches!(o.payload(), Payload::Line(_)))?;
    let carry = carry::Carry { turn: Some(turn), by: None, widths: line_widths };
    match carry.content(map, id, o, &mut carry::Kept::default()).ok()?.payload {
        Payload::Line(line) => crate::line::built(map, &line).ok(),
        _ => None,
    }
}

/// Why a [`TurnScale`] has no result for a symbol.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Beyond {
    /// Its anchor would be carried off the grid.
    Grid,
    /// Its scale would leave 1/64 to 64.
    Scale,
}

impl TurnScale {
    /// A turn by `rotate_by` degrees clockwise and a scale by `scale_by`, about each symbol's own
    /// anchor or, with `about` (map units), about that point too; each bounded as
    /// `object.transform` bounds it.
    pub fn new(rotate_by: Option<f64>, scale_by: Option<f64>, about: Option<[f64; 2]>) -> Result<TurnScale, ToolError> {
        let steps = match rotate_by {
            Some(d) => degrees_to_steps(d, 0)?,
            None => 0,
        };
        if let Some(f) = scale_by {
            check_factor("scale_by", f, true)?;
        }
        let pivot = match about {
            Some([x, y]) if within(x) && within(y) => Some(grid(x, y)?),
            Some(_) => return Err(fantasymapcraft_engine::invalid!("about", "must be finite and within the widest map")),
            None => None,
        };
        Ok(TurnScale { steps, sin_cos: canon_sin_cos(f64::from(steps) / f64::from(ROTATION_STEPS)), factor: scale_by, pivot })
    }

    /// The turn in rotation steps, `0` to a turn less one.
    pub fn steps(&self) -> u16 {
        self.steps
    }

    /// The point, rounded to the grid, with `about`.
    pub fn pivot(&self) -> Option<GridPoint> {
        self.pivot
    }

    /// `xform` turned and scaled (its anchor carried round the point, with `about`), as stored.
    /// The map's own limits are the command's to check.
    pub fn apply(&self, xform: &Xform) -> Result<Xform, Beyond> {
        let mut out = *xform;
        if let Some(pivot) = self.pivot {
            let at = carried(xform.point(), pivot, self.sin_cos, self.factor.unwrap_or(1.0)).ok_or(Beyond::Grid)?;
            (out.x, out.y) = (at.x, at.y);
        }
        out.rotation = xform.rotation.wrapping_add(self.steps);
        if let Some(f) = self.factor {
            out.scale = fixed(f64::from(xform.scale) * f).map_err(|_| Beyond::Scale)?;
        }
        Ok(out)
    }
}

fn transform(tx: &mut Tx<'_>, _: &Authority, params: &Value) -> Result<Outcome, ToolError> {
    let p = parse_params::<Transform>(params)?;
    let map = &tx.map()?.clone();
    let limits = map.meta().limits;
    let by = p.move_by.or(p.offset).map(|[dx, dy]| grid(dx, dy)).transpose()?;
    let to = p.move_to.map(|[x, y]| grid(x, y)).transpose()?;
    let turn_scale = (p.rotate_by.is_some() || p.scale_by.is_some()).then(|| TurnScale::new(p.rotate_by, p.scale_by, p.about)).transpose()?;
    let named = p.ids.iter().map(|&raw| crate::object::id(raw)).collect::<Result<BTreeSet<_>, _>>()?;
    let (all, follow) = carry::gathered(map, &named, p.about.is_some() || turn_scale.is_none())?;
    let carry = carry::Carry { turn: turn_scale.as_ref(), by, widths: p.line_widths };
    let (mut kept, mut lands) = (carry::Kept::default(), Vec::new());
    let mut staged = Vec::with_capacity(all.len());
    // As they were named, then what goes with them.
    let order = p.ids.iter().filter_map(|&raw| crate::object::id(raw).ok()).filter(|id| all.contains(id));
    for object in order.chain(all.difference(&named).copied()) {
        let raw = object.raw();
        if tx.cancel().is_cancelled() {
            return Err(ToolError::Cancelled);
        }
        if let Some(o) = map.object(object).filter(|o| !carry::stands_alone(o.payload())) {
            crate::symbol::check_unlocked(map, object)?;
            if to.is_some() || p.rotate_to.is_some() || p.scale_to.is_some() || p.flip.is_some() {
                let text = "Object {id} is no symbol and no name: it takes `move_by`, `rotate_by` and `scale_by` alone.";
                return Err(ToolError::Failed(Message::new(text).with("id", Arg::Literal(raw.to_string()))));
            }
            if matches!(o.payload(), Payload::Painted { kind: fantasymapcraft_doc::PaintedKind::Region, .. }) {
                lands.push(object);
            } else {
                staged.push((object, carry.content(map, object, o, &mut kept)?));
            }
            continue;
        }
        if let Some(content) = carry.part(map, object, &all)? {
            staged.push((object, content));
            continue;
        }
        if let Some(o) = map.object(object)
            && let Payload::Label(label) = o.payload()
        {
            crate::symbol::check_unlocked(map, object)?;
            if p.flip.is_some() {
                return Err(fantasymapcraft_engine::invalid!("flip", "labels cannot be mirrored"));
            }
            let mut label = label.clone();
            let outside = || fantasymapcraft_engine::invalid!("ids", "a label anchor would leave the map's limits");
            match &mut label.anchor {
                fantasymapcraft_doc::LabelAnchor::Point(at) => {
                    let mut rotation = label.overrides.rotation;
                    if let Some(ts) = &turn_scale {
                        // Labels retain their own size range and use the same rounded turn as symbols.
                        if let Some(pivot) = ts.pivot {
                            *at = carried(*at, pivot, ts.sin_cos, ts.factor.unwrap_or(1.0)).ok_or_else(outside)?;
                        }
                        rotation = rotation.wrapping_add(ts.steps);
                    }
                    label.overrides.rotation = match p.rotate_to {
                        Some(d) => degrees_to_steps(d, 0)?,
                        None => rotation,
                    };
                    if let Some(to) = to {
                        *at = to;
                    }
                    if let Some(by) = by {
                        *at = GridPoint::new(at.x.checked_add(by.x).ok_or_else(outside)?, at.y.checked_add(by.y).ok_or_else(outside)?);
                    }
                }
                fantasymapcraft_doc::LabelAnchor::Curve(points) => {
                    if p.rotate_to.is_some() || to.is_some() {
                        return Err(fantasymapcraft_engine::invalid!("ids", "curve labels take rotate_by and move_by instead of typed anchor or rotation"));
                    }
                    // Without `about` a curve keeps its size, so only a turn changes its points.
                    if let Some(ts) = turn_scale.as_ref().filter(|ts| ts.pivot.is_some() || ts.steps != 0)
                        && let Some(pivot) = ts.pivot.or_else(|| curve_pivot(points))
                    {
                        for at in points.iter_mut() {
                            *at = carried(*at, pivot, ts.sin_cos, if ts.pivot.is_some() { ts.factor.unwrap_or(1.0) } else { 1.0 }).ok_or_else(outside)?;
                        }
                    }
                    if let Some(by) = by {
                        for at in points.iter_mut() {
                            *at = GridPoint::new(at.x.checked_add(by.x).ok_or_else(outside)?, at.y.checked_add(by.y).ok_or_else(outside)?);
                        }
                    }
                }
            }
            if p.scale_by.is_some() || p.scale_to.is_some() {
                label.overrides.size_scale = Some(p.scale_to.unwrap_or(label.overrides.size_scale.unwrap_or(1.0) * p.scale_by.unwrap_or(1.0)));
            }
            label.validate().and_then(|()| label.check_limits(&limits)).map_err(|e| ToolError::from_explain(&e))?;
            let mut content = o.content().clone();
            content.payload = Payload::Label(label);
            staged.push((object, content));
            continue;
        }
        let (object, mut content) = instance(map, raw)?;
        if let Some(by) = by {
            crate::object_edit::translate_instance(map, object, &mut content.payload, by)?;
        }
        let Payload::Instance { xform, area, placement, .. } = &mut content.payload else {
            return Err(ToolError::Failed(Message::new("Object {id} is not a placed symbol.").with("id", Arg::Literal(raw.to_string()))));
        };
        let outside = || ToolError::Failed(Message::new("Object {id} would move outside the map's limits.").with("id", Arg::Literal(raw.to_string())));
        let beyond_scale =
            || ToolError::Failed(Message::new("Object {id} would be scaled outside 1/64 to 64 times its size.").with("id", Arg::Literal(raw.to_string())));
        let before = xform.point();
        if let Some(to) = to {
            (xform.x, xform.y) = (to.x, to.y);
        }
        if let Some(ts) = &turn_scale {
            *xform = ts.apply(xform).map_err(|b| match b {
                Beyond::Grid => outside(),
                Beyond::Scale => beyond_scale(),
            })?;
        }
        xform.point().check(&limits).map_err(|_| outside())?;
        let carried_off = p.about.is_some() && xform.point() != before;
        if let Some(d) = p.rotate_to {
            xform.rotation = degrees_to_steps(d, 0)?;
        }
        if let Some(f) = p.scale_to {
            xform.scale = factor_to_scale(f).map_err(|_| beyond_scale())?;
        }
        let scaled = p.scale_by.is_some() || p.scale_to.is_some();
        xform.flip = match p.flip {
            Some(Flip::Toggle) => !xform.flip,
            Some(Flip::On) => true,
            Some(Flip::Off) => false,
            None => xform.flip,
        };
        // An area's instance keeps what was set by hand when the area is derived again (HP-05).
        // There is no flag of its own for a mirror: a mirrored one is pinned, kept as it is.
        if area.is_some() {
            placement.moved |= to.is_some() || carried_off;
            placement.scaled |= scaled || p.rotate_by.is_some() || p.rotate_to.is_some();
            placement.pinned |= p.flip.is_some();
        }
        staged.push((object, content));
    }
    let mut cost = EditCost::new();
    for id in lands {
        carry.land(tx, map, id, &mut cost)?;
    }
    let labels: Vec<_> = staged.iter().filter_map(|(id, c)| matches!(c.payload, Payload::Label(_)).then_some(*id)).collect();
    for (id, content) in staged {
        let patch = Patch::ObjectReplace { id, content };
        cost.add(&patch).check(tx.edit_limit())?;
        tx.apply(patch)?;
    }
    crate::surface::paint::run_through(tx, map, &named.iter().map(|&id| (id, Some(id))).collect(), &mut cost)?;
    let mut outcome = Outcome::value(json!({ "transformed": p.ids }));
    if follow > 0 {
        outcome.value["follow"] = json!(follow);
    }
    outcome.notices.extend(kept.notices());
    for id in labels {
        outcome.notices.extend(crate::label::report(tx, id)?.notices);
    }
    Ok(outcome)
}

/// The point a curve label turns about by itself: the mean of its stored points, to the nearest
/// grid point. It turns with the points, so half turns come back exactly (ties go to the even
/// place, or a mean halfway between two would walk) and other turns to within rounding;
/// the middle of the drawn letters would not (their upright box changes shape with the angle, and
/// the text changes sides of the curve to stay readable).
#[must_use]
pub fn curve_pivot(points: &[GridPoint]) -> Option<GridPoint> {
    let n = i128::try_from(points.len()).ok().filter(|n| *n > 0)?;
    let mean = |of: fn(&GridPoint) -> i64| {
        let sum: i128 = points.iter().map(|p| i128::from(of(p))).sum();
        let (below, rest) = (sum.div_euclid(n), sum.rem_euclid(n));
        let up = 2 * rest > n || (2 * rest == n && below.rem_euclid(2) == 1);
        i64::try_from(below + i128::from(up)).ok()
    };
    Some(GridPoint::new(mean(|p| p.x)?, mean(|p| p.y)?))
}
