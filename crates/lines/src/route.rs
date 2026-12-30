//! Roads, trails and sea routes (N-W-10, HP-06 §3.7–3.8): a casing, a fill and dashes along the
//! steps.
//!
//! The casing and the fill are bands of their width around the steps, with round joins and
//! caps. A straight route's is the union of a rectangle per segment and a disc per step. A smooth
//! one's turns a little at each of many points: consecutive segments there share a mitred joint
//! instead, which passes a round one by at most the tolerance, and a disc only where they turn too
//! sharply for that and at its ends ([`flattened_route`], #449). Drawn per class, every casing goes
//! below every fill, so where routes meet they read as one surface (LI3 orders them).
//!
//! **Dashes are laid out by arc length per segment** (HP-06 §3.8): each segment between two
//! steps holds a whole number of dash periods (the pattern's period rounded to fit, at least
//! one), starting and ending on half a gap, so a step always falls in a gap and corners stay
//! clean. A dash depends only on its own segment, so moving one step changes the dashes of the
//! two segments that meet there and no others. A dash shorter than a quantum is not drawn.

use fantasymapcraft_base::{Limits, Mu, QUANTA_PER_MU};
use fantasymapcraft_geom::{GridPoint, MultiPolygon, Polygon, Ring, Winding, disc};

use crate::error::within;
use crate::path::{self, P};
use crate::{LinesBudget, LinesError};

/// The widest casing, fill or dash, in map units; a width is 0 (not drawn) or at least
/// [`MIN_WIDTH_MU`].
pub const MAX_WIDTH_MU: f64 = 1_000.0;
/// The narrowest casing, fill or dash that is drawn.
pub const MIN_WIDTH_MU: f64 = 0.01;
/// The shortest dash or gap of a pattern, in map units.
pub const MIN_DASH_MU: f64 = 0.05;
/// The longest dash or gap of a pattern, in map units.
pub const MAX_DASH_MU: f64 = 100_000.0;

const Q: f64 = QUANTA_PER_MU as f64;
/// The most vertices of one round join or cap.
const DISC_POINTS: u32 = 1024;

/// A dash pattern: dashes `on` long, `width` wide, `off` apart.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DashPattern {
    pub width: Mu,
    pub on: Mu,
    pub off: Mu,
}

/// How a route is drawn: a casing (the outer band), a fill (the inner band) and dashes on top.
/// A width of 0 leaves that band out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RouteStyle {
    pub casing: Mu,
    pub fill: Mu,
    pub dash: Option<DashPattern>,
}

impl RouteStyle {
    /// A road: a dark casing around a light fill.
    pub const ROAD: RouteStyle = RouteStyle { casing: Mu(1.6), fill: Mu(1.0), dash: None };
    /// A road with a dashed centre line.
    pub const HIGHWAY: RouteStyle = RouteStyle { casing: Mu(2.2), fill: Mu(1.5), dash: Some(DashPattern { width: Mu(0.25), on: Mu(1.2), off: Mu(0.9) }) };
    /// A trail: dashes only.
    pub const TRAIL: RouteStyle = RouteStyle { casing: Mu(0.0), fill: Mu(0.0), dash: Some(DashPattern { width: Mu(0.45), on: Mu(1.6), off: Mu(1.0) }) };
    /// A sea route: long, thin dashes.
    pub const SEA_ROUTE: RouteStyle = RouteStyle { casing: Mu(0.0), fill: Mu(0.0), dash: Some(DashPattern { width: Mu(0.3), on: Mu(2.5), off: Mu(1.8) }) };

    /// `Ok` when every width and length is a finite number in its range.
    pub fn check(&self) -> Result<(), LinesError> {
        width("casing", self.casing.0)?;
        width("fill", self.fill.0)?;
        if let Some(d) = self.dash {
            within("dash.width", d.width.0, MIN_WIDTH_MU, MAX_WIDTH_MU)?;
            within("dash.on", d.on.0, MIN_DASH_MU, MAX_DASH_MU)?;
            within("dash.off", d.off.0, MIN_DASH_MU, MAX_DASH_MU)?;
        }
        Ok(())
    }
}

fn width(name: &'static str, w: f64) -> Result<f64, LinesError> {
    if w == 0.0 { Ok(w) } else { within(name, w, MIN_WIDTH_MU, MAX_WIDTH_MU) }
}

/// One dash: the segment it lies on (it runs from step `segment` toward step `segment + 1`),
/// its ends and its region (butt ends).
#[derive(Clone, Debug, PartialEq)]
pub struct Dash {
    pub segment: usize,
    pub from: GridPoint,
    pub to: GridPoint,
    pub region: MultiPolygon,
}

/// A route's derived geometry. A band whose width is 0 is empty.
#[derive(Clone, Debug, PartialEq)]
pub struct Route {
    pub casing: MultiPolygon,
    pub fill: MultiPolygon,
    /// The dashes, segment by segment, each segment's from its first step on.
    pub dashes: Vec<Dash>,
}

/// The route along `steps` in `style`. Refused, before any work, for a style or tolerance out
/// of range, fewer than two distinct steps, more than the budget's steps, a step outside
/// `limits`, or more dashes than the budget allows; then for a band outside `limits` or over
/// the boolean budget.
pub fn route(steps: &[GridPoint], style: &RouteStyle, limits: &Limits, budget: &LinesBudget) -> Result<Route, LinesError> {
    style.check()?;
    within("tolerance", budget.tolerance.0, 0.001, 10.0)?;
    if steps.len() > budget.steps() {
        return Err(LinesError::TooManySteps { got: steps.len(), max: budget.steps() });
    }
    for s in steps {
        s.check(limits)?;
    }
    // Segments by the index of their first step; repeated steps make no segment.
    let segments: Vec<(usize, P, P)> = steps.windows(2).enumerate().filter(|(_, w)| w[0] != w[1]).map(|(i, w)| (i, path::of(w[0]), path::of(w[1]))).collect();
    if segments.is_empty() {
        return Err(LinesError::TooFewSteps);
    }
    let periods = |len: f64, d: &DashPattern| (len / ((d.on.0 + d.off.0) * Q)).round_ties_even().max(1.0);
    if let Some(d) = &style.dash {
        let needed: f64 = segments.iter().map(|(_, a, b)| periods(path::len(path::sub(*b, *a)), d)).sum();
        if needed.is_nan() || needed > budget.dashes() as f64 {
            return Err(LinesError::TooManyDashes { needed: if needed < usize::MAX as f64 { needed as usize } else { usize::MAX }, max: budget.dashes() });
        }
    }
    let casing = band(steps, &segments, style.casing, limits, budget)?;
    let fill = band(steps, &segments, style.fill, limits, budget)?;
    let mut dashes = Vec::new();
    if let Some(d) = &style.dash {
        let half = d.width.0 * Q / 2.0;
        for &(segment, a, b) in &segments {
            let len = path::len(path::sub(b, a));
            let Some(dir) = path::unit(path::sub(b, a)) else { continue };
            let n = periods(len, d);
            let k = len / (n * (d.on.0 + d.off.0) * Q);
            let (on, off) = (d.on.0 * Q * k, d.off.0 * Q * k);
            let mut j = 0.0;
            while j < n {
                let s0 = off / 2.0 + j * (on + off);
                let from = path::grid(path::add(a, path::scale(dir, s0)), limits)?;
                let to = path::grid(path::add(a, path::scale(dir, s0 + on)), limits)?;
                j += 1.0;
                if from == to {
                    continue;
                }
                let ring = rect(path::of(from), path::of(to), half, limits)?;
                dashes.push(Dash { segment, from, to, region: MultiPolygon::new([Polygon::new(ring, [])]) });
            }
        }
    }
    Ok(Route { casing, fill, dashes })
}

/// The band `width` wide around the segments: a rectangle per segment and a disc per step.
fn band(steps: &[GridPoint], segments: &[(usize, P, P)], width: Mu, limits: &Limits, budget: &LinesBudget) -> Result<MultiPolygon, LinesError> {
    if width.0 == 0.0 {
        return Ok(MultiPolygon::empty());
    }
    let half = width.0 * Q / 2.0;
    let mut rings = Vec::with_capacity(segments.len() + steps.len());
    for &(_, a, b) in segments {
        rings.push(rect(a, b, half, limits)?);
    }
    let mut seen: Vec<GridPoint> = steps.to_vec();
    seen.sort_unstable();
    seen.dedup();
    for p in seen {
        rings.push(disc(p, Mu(width.0 / 2.0), budget.tolerance, DISC_POINTS, limits)?.with_winding(Winding::CounterClockwise));
    }
    Ok(MultiPolygon::from_loops(&rings, limits, &budget.boolean)?)
}

/// The casing and fill, without dashes, of a smooth route already flattened to `points` (its
/// [`crate::route_spans`] end to end, or a stretch of them): the bands [`curved_route`] draws along
/// those points, but for the round cap at either end of them. Refused like [`route`], its points
/// counted as samples.
pub fn flattened_route(points: &[GridPoint], style: &RouteStyle, limits: &Limits, budget: &LinesBudget) -> Result<Route, LinesError> {
    style.check()?;
    within("tolerance", budget.tolerance.0, 0.001, 10.0)?;
    if points.len() > budget.samples().saturating_add(1) {
        return Err(LinesError::CurveSamples { needed: points.len(), max: budget.samples() });
    }
    for p in points {
        p.check(limits)?;
    }
    let mut points = points.to_vec();
    points.dedup();
    if points.len() < 2 {
        return Err(LinesError::TooFewSteps);
    }
    let widest = Mu(style.casing.0.max(style.fill.0));
    let casing = joined_band(&points, style.casing, widest, limits, budget)?;
    let fill = joined_band(&points, style.fill, widest, limits, budget)?;
    Ok(Route { casing, fill, dashes: Vec::new() })
}

/// The band `width` wide along `points` (consecutive ones distinct): a piece per segment, joined to
/// the next along their shared mitre where [`mitred`] allows it for a band `widest` wide; else
/// square to its segment, with a disc over the turn. Both of a route's bands take the same joints,
/// so its casing holds its fill round every turn. Every piece turns the same way, so none takes
/// another's area away.
fn joined_band(points: &[GridPoint], width: Mu, widest: Mu, limits: &Limits, budget: &LinesBudget) -> Result<MultiPolygon, LinesError> {
    if width.0 == 0.0 {
        return Ok(MultiPolygon::empty());
    }
    let (half, outer) = (width.0 * Q / 2.0, widest.0 * Q / 2.0);
    let round = |p: GridPoint| -> Result<Ring, LinesError> {
        Ok(disc(p, Mu(width.0 / 2.0), budget.tolerance, DISC_POINTS, limits)?.with_winding(Winding::CounterClockwise))
    };
    // The band's two corners at `p`, off it by `off` and its opposite.
    let corners = |p: GridPoint, off: P| -> Result<[GridPoint; 2], LinesError> {
        Ok([path::grid(path::add(path::of(p), off), limits)?, path::grid(path::sub(path::of(p), off), limits)?])
    };
    let mut loops = Vec::with_capacity(points.len() + 1);
    for &end in points.first().into_iter().chain(points.last()) {
        loops.push(round(end)?);
    }
    // Each segment with the next, if any: its vector, and the joint the one before left it.
    let vector = |w: &[GridPoint]| path::sub(path::of(w[1]), path::of(w[0]));
    let mut ahead = points.windows(2).map(vector).skip(1);
    let mut from = None;
    for w in points.windows(2) {
        let v = vector(w);
        let square = path::scale(path::left(path::unit(v).unwrap_or([1.0, 0.0])), half);
        let start = match from.take() {
            Some(shared) => shared,
            None => corners(w[0], square)?,
        };
        let end = match ahead.next() {
            None => corners(w[1], square)?,
            Some(next) => match mitred(v, next, outer, budget.tolerance.0 * Q) {
                Some(mitre) => *from.insert(corners(w[1], path::scale(path::left(mitre), half))?),
                None => {
                    loops.push(round(w[1])?);
                    corners(w[1], square)?
                }
            },
        };
        // Convex: a joint slides a corner along at most half the segment.
        if let Some(piece) = crate::river::hull(&[start[0], end[0], end[1], start[1]]) {
            loops.push(Ring::new(piece, limits)?.with_winding(Winding::CounterClockwise));
        }
    }
    Ok(MultiPolygon::from_loops(&loops, limits, &budget.boolean)?)
}

/// The mitre where a segment along `a` meets one along `b`, for a half width of 1, along the bisector
/// of their directions: the joint of a band `half` quanta either side, and of any narrower.
/// `None` where it would pass a round join of the band by more than `tolerance`, or slide the
/// band's inner corner past half of either segment (a bend tighter than the band is wide).
fn mitred(a: P, b: P, half: f64, tolerance: f64) -> Option<P> {
    let sum = path::add(path::unit(a)?, path::unit(b)?);
    // Cosine and sine of half the turn.
    let cos2 = path::dot(sum, sum) / 4.0;
    let (cos, sin) = (cos2.sqrt(), (1.0 - cos2).max(0.0).sqrt());
    let near = half * (1.0 - cos) <= tolerance * cos;
    let fits = half * sin <= cos * path::len(a).min(path::len(b)) / 2.0;
    (cos > 0.0 && near && fits).then(|| path::scale(sum, 1.0 / (2.0 * cos2)))
}

/// The rectangle `half` either side of `a`–`b`, turned counter-clockwise.
pub(crate) fn rect(a: P, b: P, half: f64, limits: &Limits) -> Result<Ring, LinesError> {
    let n = path::left(path::unit(path::sub(b, a)).unwrap_or([1.0, 0.0]));
    let off = path::scale(n, half);
    let corners = [path::add(a, off), path::add(b, off), path::sub(b, off), path::sub(a, off)];
    let mut pts = Vec::with_capacity(4);
    for c in corners {
        pts.push(path::grid(c, limits)?);
    }
    Ok(Ring::new(pts, limits)?.with_winding(Winding::CounterClockwise))
}

/// A route through its points; straight routes retain the original evaluator byte for byte.
/// Smooth dashes are spaced by arc length of each stored span and bend with that span.
pub fn curved_route(steps: &[GridPoint], smooth: bool, style: &RouteStyle, limits: &Limits, budget: &LinesBudget) -> Result<Route, LinesError> {
    if !smooth || steps.len() == 2 {
        return route(steps, style, limits, budget);
    }
    style.check()?;
    within("tolerance", budget.tolerance.0, 0.001, 10.0)?;
    let spans = crate::route_spans(steps, true, limits, budget)?;
    let points: Vec<_> = spans.iter().enumerate().flat_map(|(i, s)| s.iter().skip(usize::from(i != 0)).copied()).collect();
    let paths: Vec<_> = spans.iter().map(|s| path::Path::new(path::distinct(s.iter().copied().map(path::of)))).collect();
    let periods = |len: f64, d: &DashPattern| (len / ((d.on.0 + d.off.0) * Q)).round_ties_even().max(1.0) as usize;
    if let Some(d) = &style.dash {
        let needed = paths.iter().flatten().fold(0usize, |n, p| n.saturating_add(periods(p.length(), d)));
        if needed > budget.dashes() {
            return Err(LinesError::TooManyDashes { needed, max: budget.dashes() });
        }
    }
    let Route { casing, fill, .. } = flattened_route(&points, style, limits, budget)?;
    let mut dashes = Vec::new();
    if let Some(d) = &style.dash {
        for (segment, (span, path)) in spans.iter().zip(&paths).enumerate() {
            let Some(path) = path else { continue };
            let n = periods(path.length(), d);
            let period = path.length() / n as f64;
            let off = period * d.off.0 / (d.on.0 + d.off.0);
            for i in 0..n {
                let start = i as f64 * period + off / 2.0;
                let end = (i + 1) as f64 * period - off / 2.0;
                let from = path::grid(path.at(start).0, limits)?;
                let to = path::grid(path.at(end).0, limits)?;
                if from == to {
                    continue;
                }
                let mut pts = vec![from];
                pts.extend(span.iter().zip(path.stations()).filter(|(_, s)| **s > start && **s < end).map(|(p, _)| *p));
                pts.push(to);
                pts.dedup();
                let segs: Vec<_> = pts.windows(2).map(|w| (segment, path::of(w[0]), path::of(w[1]))).collect();
                let half = d.width.0 * Q / 2.0;
                let mut rings = segs.iter().map(|&(_, a, b)| rect(a, b, half, limits)).collect::<Result<Vec<_>, _>>()?;
                // Only interior corners are round; dash ends retain the style's butt caps.
                for &p in pts.iter().skip(1).take(pts.len().saturating_sub(2)) {
                    rings.push(disc(p, Mu(d.width.0 / 2.0), budget.tolerance, DISC_POINTS, limits)?);
                }
                let region = MultiPolygon::from_loops(&rings, limits, &budget.boolean)?;
                dashes.push(Dash { segment, from, to, region });
            }
        }
    }
    Ok(Route { casing, fill, dashes })
}
