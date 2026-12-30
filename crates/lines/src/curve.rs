//! Interpolating cubic routes with limited angle-bisector handles (D179).
//!
//! Each handle is at most one sixth of either adjacent chord. The two handles' projections
//! along a span are ordered, so its projection is monotone: no local loop, even at a hairpin.
//! Its convex hull stays within chord_length/6 of that chord (plus grid rounding). Shared
//! tangents are the bisector of unit chord directions; endpoints use their only chord.
//! Repeated points and exact reversals have a zero tangent. No trigonometry or platform math.
//!
//! **A step put onto the curve** (a road junction) gives its neighbours new tangents, so the curve
//! shifts: only from the step before its span's to the step after it, by a small part of that
//! span's chord (under a sixteenth over seeded roads, uneven and sharply bent ones too;
//! `lines/it::route::a_step_put_on_a_smooth_route_shifts_it_little_and_only_beside_it`). Steps are
//! all a route stores, so the old curve cannot be kept exactly.

use fantasymapcraft_base::{Limits, QUANTA_PER_MU, canon};
use fantasymapcraft_geom::{GridPoint, GridRect, flatten_cubic};

use crate::path::{self, P};
use crate::{LinesBudget, LinesError};

/// Maximum flattened segments per stored span. A tighter tolerance needing more is refused.
pub const MAX_SPAN_SEGMENTS: u32 = 256;

/// The handle at step `i`, a sixth of the shorter chord beside it at most, times `reach`.
fn tangent(steps: &[GridPoint], i: usize, reach: f64) -> P {
    let at = path::of(steps[i]);
    let before = i.checked_sub(1).map(|j| path::sub(at, path::of(steps[j])));
    let after = steps.get(i + 1).map(|p| path::sub(path::of(*p), at));
    match (before, after) {
        (Some(a), Some(b)) => {
            let (Some(a_dir), Some(b_dir)) = (path::unit(a), path::unit(b)) else { return [0.0, 0.0] };
            // The mean shrinks to zero toward a reversal, rather than normalizing a tiny
            // bisector into a large sideways bulge at a hairpin. Both adjacent spans share it.
            path::scale(path::add(a_dir, b_dir), reach * path::len(a).min(path::len(b)) / 12.0)
        }
        (Some(a), None) | (None, Some(a)) => path::scale(a, reach / 6.0),
        _ => [0.0, 0.0],
    }
}

// Grid rounding can turn a nearly perpendicular handle just past a span's end. Keep the
// projection of every control in its outer third, exactly in integer arithmetic. This makes
// the no-local-loop guarantee hold on the stored grid too (a zero handle is a cusp).
fn limited(anchor: GridPoint, control: GridPoint, other: GridPoint) -> GridPoint {
    let dx = i128::from(other.x) - i128::from(anchor.x);
    let dy = i128::from(other.y) - i128::from(anchor.y);
    let dot = (i128::from(control.x) - i128::from(anchor.x)) * dx + (i128::from(control.y) - i128::from(anchor.y)) * dy;
    if dot < 0 || 3 * dot > dx * dx + dy * dy { anchor } else { control }
}

/// One stored span before it is flattened: cheap to make, so a caller can tell what it costs and
/// whether it comes near a point, and leave it out.
#[derive(Clone, Copy, Debug)]
pub struct Span {
    ends: [GridPoint; 2],
    /// The curve's control points between its ends; `None` for a straight span.
    controls: Option<[GridPoint; 2]>,
}

impl Span {
    /// Span `i` of the route through `steps`: from step `i` to step `i + 1`. Refused as
    /// [`LinesError::TooFewSteps`] when there is none.
    pub fn new(steps: &[GridPoint], i: usize, smooth: bool, limits: &Limits) -> Result<Span, LinesError> {
        Span::reaching(steps, i, smooth, 1.0, limits)
    }

    /// As [`Span::new`], its handles `reach` times as long, at most twice: rounder bends, each span within that many sixths of its
    /// chord of it.
    fn reaching(steps: &[GridPoint], i: usize, smooth: bool, reach: f64, limits: &Limits) -> Result<Span, LinesError> {
        let (Some(&p), Some(&q)) = (steps.get(i), steps.get(i.saturating_add(1))) else { return Err(LinesError::TooFewSteps) };
        let ends = [p, q];
        if !smooth || steps.len() <= 2 || p == q {
            return Ok(Span { ends, controls: None });
        }
        let a = path::grid(path::add(path::of(p), tangent(steps, i, reach)), limits)?;
        let b = path::grid(path::sub(path::of(q), tangent(steps, i + 1, reach)), limits)?;
        let (a, b) = (limited(p, a, q), limited(q, b, p));
        let chord = path::sub(path::of(q), path::of(p));
        let cross = |c: GridPoint| {
            let v = path::sub(path::of(c), path::of(p));
            v[0] * chord[1] - v[1] * chord[0]
        };
        Ok(Span { ends, controls: (cross(a) != 0.0 || cross(b) != 0.0).then_some([a, b]) })
    }

    /// A box that holds every point of it: its ends and controls, which a cubic stays among.
    pub fn bounds(&self) -> GridRect {
        let [p, q] = self.ends;
        let ends = GridRect::new(p, q);
        self.controls.map_or(ends, |[a, b]| ends.union(GridRect::new(a, b)))
    }

    /// At most how many segments [`Span::points`] gives (one more than [`MAX_SPAN_SEGMENTS`] when it
    /// would be refused).
    pub fn segments(&self, budget: &LinesBudget) -> usize {
        let Some([a, b]) = self.controls else { return 1 };
        let [p, q] = self.ends;
        canon::wang_cubic_steps([p, a, b, q].map(path::of), budget.tolerance.0 * QUANTA_PER_MU as f64, MAX_SPAN_SEGMENTS + 1) as usize
    }

    /// Its points, both ends exact.
    pub fn points(&self, limits: &Limits, budget: &LinesBudget) -> Result<Vec<GridPoint>, LinesError> {
        let [p, q] = self.ends;
        match self.controls {
            None => Ok(self.ends.to_vec()),
            Some([a, b]) => Ok(flatten_cubic([p, a, b, q], budget.tolerance, MAX_SPAN_SEGMENTS, limits)?),
        }
    }
}

/// Flatten each stored span separately, retaining its exact endpoints and original index.
/// Controls and samples use canonical half-even grid rounding; tolerance is not silently capped.
/// Memory is bounded by the sample budget, checked before each span is retained.
pub fn route_spans(steps: &[GridPoint], smooth: bool, limits: &Limits, budget: &LinesBudget) -> Result<Vec<Vec<GridPoint>>, LinesError> {
    spans(steps, smooth, 1.0, limits, budget)
}

/// The smooth curve a river without an amplitude runs along: as [`route_spans`]', its bends as round as its steps allow.
pub(crate) fn river_spans(steps: &[GridPoint], limits: &Limits, budget: &LinesBudget) -> Result<Vec<Vec<GridPoint>>, LinesError> {
    spans(steps, true, 2.0, limits, budget)
}

fn spans(steps: &[GridPoint], smooth: bool, reach: f64, limits: &Limits, budget: &LinesBudget) -> Result<Vec<Vec<GridPoint>>, LinesError> {
    crate::error::within("tolerance", budget.tolerance.0, 0.001, 10.0)?;
    if steps.len() > budget.steps() {
        return Err(LinesError::TooManySteps { got: steps.len(), max: budget.steps() });
    }
    for p in steps {
        p.check(limits)?;
    }
    if steps.len() < 2 || steps.iter().all(|p| Some(p) == steps.first()) {
        return Err(LinesError::TooFewSteps);
    }
    let mut out = Vec::with_capacity(steps.len() - 1);
    let mut count = 1usize;
    for i in 0..steps.len() - 1 {
        let span = Span::reaching(steps, i, smooth, reach, limits)?.points(limits, budget)?;
        count += span.len() - 1;
        if count > budget.samples() {
            return Err(LinesError::CurveSamples { needed: count, max: budget.samples() });
        }
        out.push(span);
    }
    Ok(out)
}
