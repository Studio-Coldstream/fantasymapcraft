//! A building placed beside a street turns its front to it (R6 C3; N-C-04): what `symbol.place`'s
//! `face_street` does, and what the editor's preview of it shows.
//!
//! The front is the symbol's bottom edge, as drawn upright. The nearest street is the one whose
//! edge (its casing's, along the curve it is drawn with) is nearest to the point, within
//! [`REACH_MU`]; routes without a casing, such as trails and sea routes, are no streets. The
//! building is turned so that its front faces that nearest place square on. Where its front would
//! then stand in the street, or less than [`SNAP_MU`] past the set-back, it also moves along that
//! line until its front is [`SET_BACK_MU`] from the street's edge; farther away it stays where it
//! was put, with a front yard (D249). Stored geometry only, so hiding a street changes nothing. Canonical arithmetic.

use std::collections::BTreeMap;
use std::sync::Arc;

use fantasymapcraft_base::canon::{canon_sin_cos, to_grid};
use fantasymapcraft_base::{ObjectId, QUANTA_PER_MU};
use fantasymapcraft_derive::{Budget, CancelToken, DeriveError, NoProgress, Resolved, Resolver, Work};
use fantasymapcraft_doc::object::{ROTATION_STEPS, SCALE_ONE};
use fantasymapcraft_doc::{LayerId, Line, LineShape, Map, NodeKind, Payload, SymbolChoice, Xform};
use fantasymapcraft_engine::ToolError;
use fantasymapcraft_geom::GridPoint;
use fantasymapcraft_pack::{Look, Pack};

use crate::line::budget;
use crate::symbol::mode_of;

/// How far from a street's edge a building still turns to it, in map units: 40 m on a new City map.
pub const REACH_MU: f64 = 82.0;
/// Between a building's front and the street's edge, in map units: half a metre on a new City map.
pub const SET_BACK_MU: f64 = 1.0;
/// How much farther than that a front may be and still be moved to it, in map units: 2 m on a new
/// City map. A gap any wider is a front yard, and is kept.
pub const SNAP_MU: f64 = 4.0;

const Q: f64 = QUANTA_PER_MU as f64;

pub(crate) type P = [f64; 2];

/// The nearest street to a point: its id, how far its edge is (below 0 inside it) and its half
/// width, and the unit vector from the street to the point, all in quanta.
struct Nearest {
    street: ObjectId,
    edge: f64,
    half: f64,
    out: P,
    foot: P,
}

/// A map's streets as buildings beside them read them: each one's curve is worked out once, when a building first may be near.
pub struct Streets<'m> {
    map: &'m Map,
    /// Each with its half width in quanta, in the order drawn.
    lines: Vec<(ObjectId, &'m Line, f64)>,
    /// `None`: one `lines` refuses, which is not drawn either, and `derive` says so.
    curves: BTreeMap<ObjectId, Option<Vec<Vec<GridPoint>>>>,
}

/// `placed` turned, and moved where it stands too near, to face the street it is beside, and that
/// street; `None` when there is no street within reach, or no loaded pack draws `choice`.
pub fn beside_street(
    map: &Map,
    packs: &[Arc<Pack>],
    look: Option<&Look>,
    layer: LayerId,
    choice: &SymbolChoice,
    placed: Xform,
) -> Result<Option<(Xform, ObjectId)>, ToolError> {
    let cancel = CancelToken::new();
    let budget = Budget::new(fantasymapcraft_engine::dependents::WORK_ALLOWANCE).map_err(|e| ToolError::from_explain(&e))?;
    let mut work = Work::new(budget, &cancel, &NoProgress);
    beside(&mut Streets::of(map), packs, look, layer, choice, placed, &mut work)
}

/// [`beside_street`] for one of several buildings, from streets read once.
pub(crate) fn beside(
    streets: &mut Streets<'_>,
    packs: &[Arc<Pack>],
    look: Option<&Look>,
    layer: LayerId,
    choice: &SymbolChoice,
    placed: Xform,
    work: &mut Work<'_>,
) -> Result<Option<(Xform, ObjectId)>, ToolError> {
    let map = streets.map;
    let at = [placed.x as f64, placed.y as f64];
    let Some(near) = streets.nearest(at, REACH_MU * Q, work).map_err(|e| ToolError::from_explain(&e))? else { return Ok(None) };
    let Some(front) = front(map, packs, look, layer, choice, &placed, work)? else { return Ok(None) };
    // The front faces the street: down the line from the point to it.
    let rotation = rotation_of([-near.out[1], near.out[0]]);
    let mut to = Xform { rotation, ..placed };
    if near.edge < front + (SET_BACK_MU + SNAP_MU) * Q {
        let (s, c) = canon_sin_cos(f64::from(rotation) / f64::from(ROTATION_STEPS));
        // Along the turned building's own axis, so its front is at the set-back to the grid.
        let out = [s, -c];
        let far = near.half + SET_BACK_MU * Q + front;
        let (Some(x), Some(y)) = (to_grid(near.foot[0] + out[0] * far), to_grid(near.foot[1] + out[1] * far)) else { return Ok(None) };
        if GridPoint::new(x, y).check(&map.meta().limits).is_ok() {
            (to.x, to.y) = (x, y);
        }
    }
    Ok(Some((to, near.street)))
}

/// How far `choice`'s front is below its anchor, in quanta as placed. A missing symbol has none.
fn front(
    map: &Map,
    packs: &[Arc<Pack>],
    look: Option<&Look>,
    layer: LayerId,
    choice: &SymbolChoice,
    placed: &Xform,
    work: &mut Work<'_>,
) -> Result<Option<f64>, ToolError> {
    let mut resolver = look.map_or_else(Resolver::default, |look| Resolver::of(Some(map), packs, look));
    let symbol = match resolver.resolve(packs, mode_of(map.kind()), choice, work).map_err(|e| ToolError::from_explain(&e))? {
        Resolved::Art { symbol, .. } => symbol,
        Resolved::Missing { .. } => return Ok(None),
    };
    let Some(bottom) = symbol.footprint().rings().flat_map(|r| r.points()).map(|p| p.y).max() else { return Ok(None) };
    let k =
        symbol.info().default_size as f64 / symbol.size().x.max(1) as f64 * map.effective_scale(layer, false) * f64::from(placed.scale) / f64::from(SCALE_ONE);
    Ok(Some((bottom - symbol.anchor().y) as f64 * k))
}

/// The street `at` is in, or whose edge is nearest to it within `reach_mu` map units.
pub fn street_at(map: &Map, at: GridPoint, reach_mu: f64) -> Option<ObjectId> {
    let cancel = CancelToken::new();
    let budget = Budget::new(fantasymapcraft_engine::dependents::WORK_ALLOWANCE).ok()?;
    let mut work = Work::new(budget, &cancel, &NoProgress);
    Streets::of(map).nearest([at.x as f64, at.y as f64], reach_mu * Q, &mut work).ok()?.map(|n| n.street)
}

impl<'m> Streets<'m> {
    pub(crate) fn of(map: &'m Map) -> Streets<'m> {
        let nodes = map.layers().iter().filter(|c| c.kind.takes_routes()).flat_map(|c| &c.nodes);
        let ids = nodes.filter_map(|n| if let NodeKind::Layer { objects } = &n.kind { Some(objects) } else { None }).flatten();
        let lines = ids.filter_map(|&id| {
            let Some(Payload::Line(line)) = map.object(id).map(|o| o.payload()) else { return None };
            let LineShape::Route { style, .. } = &line.shape else { return None };
            Some((id, line, style.casing_mu * Q / 2.0)).filter(|(_, _, half)| *half > 0.0)
        });
        Streets { map, lines: lines.collect(), curves: BTreeMap::new() }
    }

    /// The street whose edge is nearest to `at`, within `reach` quanta; the first drawn of two as near.
    fn nearest(&mut self, at: P, reach: f64, work: &mut Work<'_>) -> Result<Option<Nearest>, DeriveError> {
        let count = |n: usize| u64::try_from(n).unwrap_or(u64::MAX);
        let mut best: Option<Nearest> = None;
        for &(id, line, half) in &self.lines {
            work.spend(count(line.steps.len()))?;
            if !may_reach(line, at, half + reach) {
                continue;
            }
            let limits = &self.map.meta().limits;
            let curve = self
                .curves
                .entry(id)
                .or_insert_with(|| fantasymapcraft_lines::route_spans(&line.steps, fantasymapcraft_derive::build::route_smooth(line), limits, &budget()).ok());
            let Some(spans) = curve else { continue };
            work.spend(count(spans.iter().map(Vec::len).sum()))?;
            let Some((foot, away)) = spans.iter().filter_map(|s| foot_of(s, at)).min_by(|a, b| a.1.total_cmp(&b.1)) else { continue };
            let edge = away - half;
            if edge <= reach && best.as_ref().is_none_or(|b| edge < b.edge) {
                let Some(out) = outward(spans, foot, at, away) else { continue };
                best = Some(Nearest { street: id, edge, half, out, foot });
            }
        }
        Ok(best)
    }
}

/// Whether `line` can come within `by` of `at`: the box of one of its stretches, grown by the
/// stretch's own length for the bulge of a smooth curve, does.
fn may_reach(line: &Line, at: P, by: f64) -> bool {
    line.steps.windows(2).any(|w| {
        let [a, b] = w else { return false };
        let (a, b) = ([a.x as f64, a.y as f64], [b.x as f64, b.y as f64]);
        let by = by + length([b[0] - a[0], b[1] - a[1]]);
        (0..2).all(|k| at[k] >= a[k].min(b[k]) - by && at[k] <= a[k].max(b[k]) + by)
    })
}

pub(crate) fn length(v: P) -> f64 {
    (v[0] * v[0] + v[1] * v[1]).sqrt()
}

/// The point of the stretch from `a` to `b` nearest to `at`, and how far it is.
pub(crate) fn foot_on(a: P, b: P, at: P) -> (P, f64) {
    let ab = [b[0] - a[0], b[1] - a[1]];
    let l2 = ab[0] * ab[0] + ab[1] * ab[1];
    let t = if l2 > 0.0 { (((at[0] - a[0]) * ab[0] + (at[1] - a[1]) * ab[1]) / l2).clamp(0.0, 1.0) } else { 0.0 };
    let foot = [a[0] + ab[0] * t, a[1] + ab[1] * t];
    (foot, length([at[0] - foot[0], at[1] - foot[1]]))
}

/// The point of the polyline nearest to `at`, and how far it is.
fn foot_of(points: &[GridPoint], at: P) -> Option<(P, f64)> {
    points
        .windows(2)
        .filter_map(|w| if let [a, b] = w { Some(foot_on([a.x as f64, a.y as f64], [b.x as f64, b.y as f64], at)) } else { None })
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

/// The unit vector from the street at `foot` to `at`; on the street's own line, where that has no
/// direction, its right-hand side along the steps.
fn outward(spans: &[Vec<GridPoint>], foot: P, at: P, away: f64) -> Option<P> {
    if away > Q / 16.0 {
        return Some([(at[0] - foot[0]) / away, (at[1] - foot[1]) / away]);
    }
    let along = spans
        .iter()
        .flat_map(|s| s.windows(2))
        .filter_map(|w| if let [a, b] = w { Some(([a.x as f64, a.y as f64], [b.x as f64, b.y as f64])) } else { None })
        .filter(|(a, b)| a != b)
        .min_by(|x, y| gap(x, foot).total_cmp(&gap(y, foot)))
        .map(|(a, b)| [b[0] - a[0], b[1] - a[1]])?;
    let l = length(along);
    Some([-along[1] / l, along[0] / l])
}

/// How much longer the way from one end of a stretch to the other is by `p`.
fn gap((a, b): &(P, P), p: P) -> f64 {
    length([p[0] - a[0], p[1] - a[1]]) + length([p[0] - b[0], p[1] - b[1]]) - length([b[0] - a[0], b[1] - a[1]])
}

/// The rotation (in [`ROTATION_STEPS`], clockwise as the map is seen) that turns the direction to
/// the right nearest to the unit vector `u`: its quarter turn, then the step in it by halving.
fn rotation_of(u: P) -> u16 {
    const QUARTER: u32 = ROTATION_STEPS / 4;
    let (q, [x, y]) = if u[0] > 0.0 && u[1] >= 0.0 {
        (0, u)
    } else if u[0] <= 0.0 && u[1] > 0.0 {
        (1, [u[1], -u[0]])
    } else if u[0] < 0.0 {
        (2, [-u[0], -u[1]])
    } else {
        (3, [-u[1], u[0]])
    };
    // sin(step) · x − cos(step) · y: negative before the direction, positive after it.
    let past = |step: u32| {
        let (s, c) = canon_sin_cos(f64::from(step) / f64::from(ROTATION_STEPS));
        s * x - c * y
    };
    let (mut lo, mut hi) = (0, QUARTER);
    while hi - lo > 1 {
        let mid = (lo + hi) / 2;
        if past(mid) <= 0.0 { lo = mid } else { hi = mid }
    }
    let step = if past(lo).abs() <= past(hi).abs() { lo } else { hi };
    u16::try_from((q * QUARTER + step) % ROTATION_STEPS).unwrap_or(0)
}
