//! The spine (CONCEPT §2.1, B.6): the centripetal Catmull-Rom curve through a ribbon's knots,
//! flattened into the canonical chain of points every evaluator shares.
//!
//! **Knots.** All of a ribbon's knots, across its linked parts, are one sequence: parts are a
//! storage detail. A knot at the same grid position as the knot kept before it is dropped (its
//! `dt_ms` still counts), so duplicate knots and zero-length spans add nothing and a join between
//! parts never doubles a point. Only pressure, speed and `dt_ms` are read; tilt and twist stay in
//! the knots, unused until a brush needs them.
//!
//! **Spans.** The span from kept knot `i` to `i + 1` is the centripetal Catmull-Rom segment
//! through knots `i − 1 … i + 2` (knot intervals `|ΔP|^½`, by two square roots), as a cubic
//! Bézier whose two inner control points are rounded to the grid. It is **defined** once knot
//! `i + 2` exists, and never changes after that. Where a neighbour is missing, the knot is
//! mirrored through the span's end (`2·P₁ − P₂` before the first knot, `2·Pₙ − Pₙ₋₁` after the
//! last), which gives a zero second difference there. So the first span is final as soon as the
//! third knot exists, and the last span is **provisional** until a further knot arrives: it is the
//! only part of the spine that differs between a stroke in progress and the same knots with more
//! to come.
//!
//! **Flattening.** Each span is flattened by `geom::flatten_cubic`: B.6's corrected Wang count of
//! equal parameter steps at the stroke's tolerance, points rounded half to even, consecutive
//! repeats removed, the knots themselves exact. Neighbouring spans share their knot once.
//!
//! **Values along a span.** A point between two knots takes `u`, time, pressure and speed by
//! linear interpolation in the fraction of the span's flattened length (the sum of its chords)
//! that lies before the point: `a + (b − a)·f`. At the knots the stored values are used as they
//! are; `u` is never recomputed from the geometry.
//!
//! One knot gives one point: the evaluator draws a disc there.

use fantasymapcraft_base::canon::to_grid;
use fantasymapcraft_base::{Limits, Mu};
use fantasymapcraft_brush_model::{Knot, Ribbon};
use fantasymapcraft_geom::{GeomError, GridPoint, MAX_CURVE_POINTS, flatten_cubic};

use crate::BrushError;

/// A point of the flattened spine with the stroke's inputs there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpinePoint {
    pub pos: GridPoint,
    /// The material coordinate, in quanta.
    pub u: f64,
    /// Milliseconds since the ribbon's first knot.
    pub t_ms: f64,
    /// Pressure, 0 to 1.
    pub pressure: f64,
    /// Pointer speed in quanta per second.
    pub speed: f64,
}

/// A ribbon's spine, built incrementally: knots may arrive in any number of calls, and the result
/// is the same as from one call with all of them.
#[derive(Clone, Debug)]
pub struct Spine {
    tolerance: Mu,
    max_points: u32,
    limits: Limits,
    /// The knots kept (none at the position of the one before).
    knots: Vec<SpinePoint>,
    /// The flattened defined spans, from the first knot.
    defined: Vec<SpinePoint>,
    /// The time and `u` of the last knot pushed, kept or dropped.
    last: Option<(f64, i64)>,
}

/// Where a [`Spine`] stood ([`Spine::mark`]).
#[derive(Clone, Copy, Debug)]
pub(crate) struct SpineMark {
    knots: usize,
    defined: usize,
    last: Option<(f64, i64)>,
}

fn xy(p: GridPoint) -> [f64; 2] {
    // Exact for every point inside `Limits` (knots are checked on entry).
    [p.x as f64, p.y as f64]
}

fn dist(a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    (dx * dx + dy * dy).sqrt()
}

/// The Bézier control point after `p1` of the centripetal Catmull-Rom span from `p1` to `p2` with
/// `p0` before it: `p1 + (d1²·(p2 − p1) − d2²·(p0 − p1)) / (3·d1·(d1 + d2))`, where `d1² = |p1 − p0|`
/// and `d2² = |p2 − p1|`. (The control point before `p2` is the same with the span reversed.)
fn control(p0: [f64; 2], p1: [f64; 2], p2: [f64; 2]) -> Result<GridPoint, BrushError> {
    let (d1sq, d2sq) = (dist(p0, p1), dist(p1, p2));
    let (d1, d2) = (d1sq.sqrt(), d2sq.sqrt());
    let den = 3.0 * d1 * (d1 + d2);
    let at = |i: usize| -> f64 {
        let (a, b, c) = (p0.get(i).copied().unwrap_or(0.0), p1.get(i).copied().unwrap_or(0.0), p2.get(i).copied().unwrap_or(0.0));
        // A neighbour on the knot itself gives no direction: the tangent there is zero.
        if den > 0.0 { b + (d1sq * (c - b) - d2sq * (a - b)) / den } else { b }
    };
    match (to_grid(at(0)), to_grid(at(1))) {
        (Some(x), Some(y)) => Ok(GridPoint::new(x, y)),
        _ => Err(GeomError::NotOnGrid.into()),
    }
}

fn mirror(through: [f64; 2], p: [f64; 2]) -> [f64; 2] {
    [2.0 * through[0] - p[0], 2.0 * through[1] - p[1]]
}

fn lerp(a: f64, b: f64, f: f64) -> f64 {
    a + (b - a) * f
}

impl Spine {
    /// An empty spine flattened within `tolerance` (τ, `base::canon::tolerance`), holding at most
    /// `max_points` points. Refused when the tolerance is not finite and positive.
    pub fn new(tolerance: Mu, max_points: u32, limits: &Limits) -> Result<Self, BrushError> {
        if !(tolerance.0.is_finite() && tolerance.0 > 0.0) {
            return Err(BrushError::InvalidTolerance);
        }
        Ok(Self { tolerance, max_points, limits: *limits, knots: Vec::new(), defined: Vec::new(), last: None })
    }

    /// The spine of all of `ribbon`'s knots where they were drawn ([`Ribbon::as_drawn`]), its linked
    /// parts as one sequence. The ribbon is validated first.
    pub fn of_ribbon(ribbon: &Ribbon, tolerance: Mu, max_points: u32, limits: &Limits) -> Result<Self, BrushError> {
        ribbon.validate(limits)?;
        // Where a moved ribbon was drawn was on a map, not always within what this one allows now.
        let limits = if ribbon.overrides.moved == [0; 2] { *limits } else { Limits::widest() };
        let mut spine = Self::new(tolerance, max_points, &limits)?;
        ribbon.as_drawn().try_for_each(|k| spine.push_one(&k))?;
        Ok(spine)
    }

    /// Adds knots at the end. Refused, leaving the spine as it was before the call, when a knot is
    /// not valid or off the map, its `u` is below the one before, or the spine would pass its
    /// point budget.
    pub fn push(&mut self, knots: &[Knot]) -> Result<(), BrushError> {
        let before = self.mark();
        let result = knots.iter().try_for_each(|k| self.push_one(k));
        if result.is_err() {
            self.rollback(before);
        }
        result
    }

    /// Where the spine stands, for [`Spine::rollback`]: pushing only appends, so this is enough to
    /// undo any pushes after it.
    pub(crate) fn mark(&self) -> SpineMark {
        SpineMark { knots: self.knots.len(), defined: self.defined.len(), last: self.last }
    }

    /// Puts the spine back where it stood at `mark`, undoing every push since.
    pub(crate) fn rollback(&mut self, mark: SpineMark) {
        self.knots.truncate(mark.knots);
        self.defined.truncate(mark.defined);
        self.last = mark.last;
    }

    /// Reads one more knot after the knots that gave `last` (the time and `u` of the last knot
    /// read) and `kept` (the last knot kept): the point to keep, or `None` for a knot at the
    /// position of the one kept before it.
    fn admit(limits: &Limits, last: &mut Option<(f64, i64)>, kept: Option<&SpinePoint>, k: &Knot) -> Result<Option<SpinePoint>, BrushError> {
        k.validate(limits)?;
        let t_ms = match *last {
            None => 0.0,
            Some((_, u)) if k.u < u => return Err(fantasymapcraft_brush_model::BrushModelError::NotIncreasing { field: "knots.u" }.into()),
            Some((t, _)) => t + f64::from(k.dt_ms),
        };
        *last = Some((t_ms, k.u));
        if kept.is_some_and(|l| l.pos == k.pos()) {
            return Ok(None);
        }
        // `u` is exact in f64 below 2⁵³ quanta (far beyond any stroke); past that it is rounded, the
        // same way on every target.
        Ok(Some(SpinePoint { pos: k.pos(), u: k.u as f64, t_ms, pressure: f64::from(k.pressure) / 65535.0, speed: f64::from(k.speed) }))
    }

    fn push_one(&mut self, k: &Knot) -> Result<(), BrushError> {
        let Some(point) = Self::admit(&self.limits, &mut self.last, self.knots.last(), k)? else { return Ok(()) };
        self.knots.push(point);
        let span = match *self.knots.as_slice() {
            [first] => {
                self.defined.push(first);
                None
            }
            // The first span, final now that its second neighbour exists.
            [a, b, c] => Some((None, a, b, c)),
            [.., a, b, c, d] => Some((Some(a), b, c, d)),
            _ => None,
        };
        if let Some((p0, p1, p2, p3)) = span {
            let points = self.span_points(p0, p1, p2, Some(p3), self.defined.len())?;
            self.defined.extend(points);
        }
        Ok(())
    }

    /// The points of the span from `p1` to `p2` after `p1`, given `held` points already in the
    /// spine.
    fn span_points(&self, p0: Option<SpinePoint>, p1: SpinePoint, p2: SpinePoint, p3: Option<SpinePoint>, held: usize) -> Result<Vec<SpinePoint>, BrushError> {
        let over = BrushError::TooManyVertices { cap: self.max_points };
        let room = u32::try_from(held).ok().and_then(|h| self.max_points.checked_sub(h)).filter(|&r| r > 0).ok_or(over.clone())?;
        let (a, b) = (xy(p1.pos), xy(p2.pos));
        let before = p0.map_or(mirror(a, b), |p| xy(p.pos));
        let after = p3.map_or(mirror(b, a), |p| xy(p.pos));
        let controls = [p1.pos, control(before, a, b)?, control(after, b, a)?, p2.pos];
        let flat = flatten_cubic(controls, self.tolerance, room.min(MAX_CURVE_POINTS), &self.limits).map_err(|e| match e {
            GeomError::CurveOverBudget { .. } => over,
            e => e.into(),
        })?;
        // Chord lengths from p1 to each point; the last is the span's flattened length.
        let mut along = 0.0;
        let lengths: Vec<f64> = flat
            .windows(2)
            .map(|w| {
                if let [p, q] = *w {
                    along += dist(xy(p), xy(q));
                }
                along
            })
            .collect();
        let total = along;
        let last = flat.len().saturating_sub(2);
        Ok(flat
            .iter()
            .skip(1)
            .zip(&lengths)
            .enumerate()
            .map(|(i, (&pos, &len))| {
                if i == last || total <= 0.0 {
                    return SpinePoint { pos, ..p2 };
                }
                let f = len / total;
                SpinePoint {
                    pos,
                    u: lerp(p1.u, p2.u, f),
                    t_ms: lerp(p1.t_ms, p2.t_ms, f),
                    pressure: lerp(p1.pressure, p2.pressure, f),
                    speed: lerp(p1.speed, p2.speed, f),
                }
            })
            .collect())
    }

    /// The points of the defined spans, from the first knot: they no longer change as knots are
    /// added.
    pub fn defined_points(&self) -> &[SpinePoint] {
        &self.defined
    }

    /// Every point of the spine: the defined spans, then the provisional last span.
    pub fn points(&self) -> Result<Vec<SpinePoint>, BrushError> {
        let mut all = self.defined.clone();
        let tail = match *self.knots.as_slice() {
            [a, b] => self.span_points(None, a, b, None, all.len())?,
            [.., a, b, c] => self.span_points(Some(a), b, c, None, all.len())?,
            _ => Vec::new(),
        };
        all.extend(tail);
        Ok(all)
    }

    /// The points that would follow [`Spine::defined_points`] if `extra` knots were pushed, without
    /// changing this spine: the spans the further knots define, then the provisional last span.
    /// With no further knots it is the provisional last span alone. The cost follows the further
    /// knots, not the spine's length.
    ///
    /// Refused as [`Spine::push`] would refuse the knots.
    pub fn tail_points(&self, extra: &[Knot]) -> Result<Vec<SpinePoint>, BrushError> {
        // The last three knots kept are all an undefined span reads of the knots before it.
        let first = self.knots.len().saturating_sub(3);
        let mut knots: Vec<SpinePoint> = self.knots.iter().skip(first).copied().collect();
        let mut last = self.last;
        for k in extra {
            if let Some(point) = Self::admit(&self.limits, &mut last, knots.last(), k)? {
                knots.push(point);
            }
        }
        let mut out = Vec::new();
        if let (true, Some(&only)) = (self.knots.is_empty(), knots.first()) {
            out.push(only);
        }
        // Spans are numbered by their first knot; those from `undefined` on are not in `defined`.
        let undefined = self.knots.len().saturating_sub(2) - first;
        for i in undefined..knots.len().saturating_sub(1) {
            let (Some(&p1), Some(&p2)) = (knots.get(i), knots.get(i + 1)) else { break };
            let p0 = i.checked_sub(1).and_then(|j| knots.get(j)).copied();
            let p3 = knots.get(i + 2).copied();
            let points = self.span_points(p0, p1, p2, p3, self.defined.len() + out.len())?;
            out.extend(points);
        }
        Ok(out)
    }

    /// The last knot kept: the current end of the stroke.
    pub fn end(&self) -> Option<&SpinePoint> {
        self.knots.last()
    }

    /// The number of knots kept.
    pub fn knot_count(&self) -> usize {
        self.knots.len()
    }
}
