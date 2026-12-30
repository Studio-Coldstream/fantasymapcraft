//! Canonical flattening of curves and discs (CONCEPT B.6, architecture §1.3): the step and vertex
//! counts come from `base::canon`, points are evaluated with `+ − ×` in a fixed order and rounded
//! to the grid half to even, so the same curve gives the same points on every target.
//!
//! Tolerances are in map units. The chord error of the steps is at most the tolerance; rounding
//! to the grid adds at most half a quantum per axis. Counts are never clamped silently: a curve or
//! disc that needs more points than its budget is refused.

use fantasymapcraft_base::canon::{self, canon_sin_cos};
use fantasymapcraft_base::{Limits, Mu, QUANTA_PER_MU};

use crate::{GeomError, GridPoint, Ring, Winding};

/// The largest point budget (`n_max`) a curve or disc accepts, so a budget's sentinel (`n_max + 1`)
/// and the points it allows fit on every target, wasm32 included (about 16 MB of points at most).
pub const MAX_CURVE_POINTS: u32 = 1 << 20;

/// `Ok` if `n_max` is from 1 to [`MAX_CURVE_POINTS`].
fn check_budget(n_max: u32) -> Result<(), GeomError> {
    if (1..=MAX_CURVE_POINTS).contains(&n_max) { Ok(()) } else { Err(GeomError::InvalidBudget { n_max }) }
}

/// Every control point inside `limits`, so its coordinates are exact in `f64` (|q| < 2⁵³).
fn check_points(points: &[GridPoint], limits: &Limits) -> Result<(), GeomError> {
    points.iter().try_for_each(|p| p.check(limits))
}

/// The tolerance in quanta; refused unless finite and positive.
fn tolerance_quanta(tolerance: Mu) -> Result<f64, GeomError> {
    // × 1024 is exact (a power of two).
    let t = tolerance.0 * QUANTA_PER_MU as f64;
    if t.is_finite() && t > 0.0 { Ok(t) } else { Err(GeomError::InvalidTolerance) }
}

fn as_f64(p: GridPoint) -> [f64; 2] {
    // Exact for every point inside `Limits` (|q| < 2⁵³), which callers check first.
    [p.x as f64, p.y as f64]
}

fn to_grid(x: f64, y: f64) -> Result<GridPoint, GeomError> {
    match (canon::to_grid(x), canon::to_grid(y)) {
        (Some(x), Some(y)) => Ok(GridPoint::new(x, y)),
        _ => Err(GeomError::NotOnGrid),
    }
}

/// The step count for the cubic `c` (in quanta) at tolerance `t` (in quanta), refused past `n_max`.
fn steps(c: [[f64; 2]; 4], t: f64, n_max: u32) -> Result<u32, GeomError> {
    // `n_max` is at most MAX_CURVE_POINTS (checked), so `n_max + 1` is a true over-budget sentinel.
    let n = canon::wang_cubic_steps(c, t, n_max + 1);
    if n > n_max { Err(GeomError::CurveOverBudget { cap: n_max }) } else { Ok(n) }
}

#[cfg(test)]
thread_local! {
    /// How many curves this thread has sampled: lets unit tests prove a refusal came first.
    pub(crate) static SAMPLED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Points `0..=n` of a curve evaluated at `t = i/n`, with exact end points and no consecutive
/// repeats.
fn sample(start: GridPoint, end: GridPoint, n: u32, eval: impl Fn(f64) -> [f64; 2]) -> Result<Vec<GridPoint>, GeomError> {
    #[cfg(test)]
    SAMPLED.with(|s| s.set(s.get() + 1));
    let mut out = Vec::with_capacity(n as usize + 1);
    out.push(start);
    for i in 1..n {
        let [x, y] = eval(f64::from(i) / f64::from(n));
        out.push(to_grid(x, y)?);
    }
    out.push(end);
    out.dedup();
    Ok(out)
}

/// The step count [`flatten_cubic`] uses, with all its refusals, and nothing allocated.
pub(crate) fn cubic_steps(p: [GridPoint; 4], tolerance: Mu, n_max: u32, limits: &Limits) -> Result<u32, GeomError> {
    check_points(&p, limits)?;
    check_budget(n_max)?;
    let t = tolerance_quanta(tolerance)?;
    steps(p.map(as_f64), t, n_max)
}

/// The step count [`flatten_quadratic`] uses, with all its refusals, and nothing allocated.
pub(crate) fn quadratic_steps(p: [GridPoint; 3], tolerance: Mu, n_max: u32, limits: &Limits) -> Result<u32, GeomError> {
    check_points(&p, limits)?;
    check_budget(n_max)?;
    let t = tolerance_quanta(tolerance)?;
    let [q0, q1, q2] = p.map(as_f64);
    let elevate = |a: [f64; 2], b: [f64; 2]| [(a[0] + 2.0 * b[0]) / 3.0, (a[1] + 2.0 * b[1]) / 3.0];
    steps([q0, elevate(q0, q1), elevate(q2, q1), q2], t, n_max)
}

/// The cubic Bézier with control points `p` flattened within `tolerance`: its points from `p[0]` to
/// `p[3]` inclusive, at equal parameter steps (Wang's count, `canon::wang_cubic_steps`).
/// Refused when a control point is outside `limits`, the tolerance is not finite and positive,
/// `n_max` is not from 1 to [`MAX_CURVE_POINTS`], or more than `n_max` steps are needed.
pub fn flatten_cubic(p: [GridPoint; 4], tolerance: Mu, n_max: u32, limits: &Limits) -> Result<Vec<GridPoint>, GeomError> {
    let n = cubic_steps(p, tolerance, n_max, limits)?;
    let [c0, c1, c2, c3] = p.map(as_f64);
    sample(p[0], p[3], n, |s| {
        let m = 1.0 - s;
        let (b0, b1, b2, b3) = (m * m * m, 3.0 * m * m * s, 3.0 * m * s * s, s * s * s);
        [b0 * c0[0] + b1 * c1[0] + b2 * c2[0] + b3 * c3[0], b0 * c0[1] + b1 * c1[1] + b2 * c2[1] + b3 * c3[1]]
    })
}

/// The quadratic Bézier with control points `p` flattened within `tolerance`, as
/// [`flatten_cubic`]. Its step count is Wang's for its exact degree elevation, which is the
/// quadratic bound `ceil(sqrt(|P0 − 2P1 + P2| / (4τ)))`.
pub fn flatten_quadratic(p: [GridPoint; 3], tolerance: Mu, n_max: u32, limits: &Limits) -> Result<Vec<GridPoint>, GeomError> {
    let n = quadratic_steps(p, tolerance, n_max, limits)?;
    let [q0, q1, q2] = p.map(as_f64);
    sample(p[0], p[2], n, |s| {
        let m = 1.0 - s;
        let (b0, b1, b2) = (m * m, 2.0 * m * s, s * s);
        [b0 * q0[0] + b1 * q1[0] + b2 * q2[0], b0 * q0[1] + b1 * q1[1] + b2 * q2[1]]
    })
}

/// The canonical polygon of the disc of `radius` around `center` (CONCEPT B.6, "Discs"): the
/// regular polygon with `canon::disc_vertex_count` vertices at turns `i/n` (positions from
/// `canon_sin_cos`, rounded to the grid), as a counter-clockwise ring. Refused when the centre is
/// outside `limits`, the radius or tolerance is not finite and positive, `n_max` is not from 1 to
/// [`MAX_CURVE_POINTS`], more than `n_max` vertices are needed, a vertex is outside `limits`, or the
/// disc is too small to enclose any grid area.
pub fn disc(center: GridPoint, radius: Mu, tolerance: Mu, n_max: u32, limits: &Limits) -> Result<Ring, GeomError> {
    center.check(limits)?;
    check_budget(n_max)?;
    let t = tolerance_quanta(tolerance)?;
    let r = radius.0 * QUANTA_PER_MU as f64;
    if !(r.is_finite() && r > 0.0) {
        return Err(GeomError::InvalidRadius);
    }
    let n = canon::disc_vertex_count(r, t, n_max)?;
    // A canonical disc has at least 8 vertices, even when the budget is smaller.
    if n > n_max {
        return Err(GeomError::Disc(canon::DiscRefusal::OverBudget { cap: n_max }));
    }
    let [cx, cy] = as_f64(center);
    let points = (0..n)
        .map(|i| {
            let (sin, cos) = canon_sin_cos(f64::from(i) / f64::from(n));
            to_grid(cx + r * cos, cy + r * sin)
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Ring::new(points, limits)?.with_winding(Winding::CounterClockwise))
}
