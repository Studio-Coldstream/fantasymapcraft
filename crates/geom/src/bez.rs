//! Adapters to and from `kurbo`, whose coordinates are map units in `f64`.
//!
//! In: a `BezPath` becomes closed grid polylines by rounding every point (control points included) to the
//! grid, half to even, and flattening its curves canonically ([`crate::flatten`]); the result
//! depends only on those grid points, never on kurbo's own arithmetic. Out: rings become `BezPath`s
//! of straight segments, exactly (every grid point inside `Limits` is an exact `f64` in map units).

use fantasymapcraft_base::{Limits, Mu};
use kurbo::{BezPath, PathEl, Point};

use crate::budget::BooleanBudget;
use crate::flatten::{cubic_steps, flatten_cubic, flatten_quadratic, quadratic_steps};
use crate::{GeomError, GridPoint, MultiPolygon, Polygon, Ring};

impl GridPoint {
    /// The nearest grid point to a kurbo point in map units ([`GridPoint::from_mu`]).
    pub fn from_kurbo(p: Point) -> Result<Self, GeomError> {
        Self::from_mu(Mu(p.x), Mu(p.y))
    }

    /// The point in map units.
    pub fn to_kurbo(self) -> Point {
        let (x, y) = self.to_mu();
        Point::new(x.0, y.0)
    }
}

/// Appends closed polylines for `rings` to `path`.
fn push_rings<'a>(path: &mut BezPath, rings: impl IntoIterator<Item = &'a Ring>) {
    for ring in rings {
        let mut points = ring.points().iter().map(|p| p.to_kurbo());
        if let Some(first) = points.next() {
            path.move_to(first);
            points.for_each(|p| path.line_to(p));
            path.close_path();
        }
    }
}

impl Ring {
    pub fn to_bezpath(&self) -> BezPath {
        let mut path = BezPath::new();
        push_rings(&mut path, [self]);
        path
    }
}

impl Polygon {
    pub fn to_bezpath(&self) -> BezPath {
        let mut path = BezPath::new();
        push_rings(&mut path, self.rings());
        path
    }
}

impl MultiPolygon {
    pub fn to_bezpath(&self) -> BezPath {
        let mut path = BezPath::new();
        push_rings(&mut path, self.rings());
        path
    }

    /// The region of `path` under the non-zero rule: [`loops_from_bezpath`] within the budget's
    /// `max_vertices`, then [`MultiPolygon::from_loops`].
    pub fn from_bezpath(path: &BezPath, tolerance: Mu, n_max: u32, limits: &Limits, budget: &BooleanBudget) -> Result<Self, GeomError> {
        Self::from_loops(&loops_from_bezpath(path, tolerance, n_max, limits, budget.max_vertices)?, limits, budget)
    }
}

/// One element of a path on the grid, with a curve's start point filled in.
enum Piece {
    Move(GridPoint),
    Line(GridPoint),
    Quad([GridPoint; 3]),
    Cubic([GridPoint; 4]),
    Close,
}

/// Walks `path` as grid pieces without allocating: points rounded and checked against `limits`;
/// a segment after a close continues from where the subpath started, as kurbo draws it.
fn walk(path: &BezPath, limits: &Limits, mut f: impl FnMut(Piece) -> Result<(), GeomError>) -> Result<(), GeomError> {
    let point = |p: Point| -> Result<GridPoint, GeomError> {
        let g = GridPoint::from_kurbo(p)?;
        g.check(limits)?;
        Ok(g)
    };
    // The subpath's start, and the last point of the open loop (none right after a close).
    let (mut start, mut last): (Option<GridPoint>, Option<GridPoint>) = (None, None);
    for el in path.elements() {
        if last.is_none()
            && !matches!(el, PathEl::MoveTo(_) | PathEl::ClosePath)
            && let Some(s) = start
        {
            f(Piece::Move(s))?;
            last = Some(s);
        }
        match *el {
            PathEl::MoveTo(p) => {
                let p = point(p)?;
                f(Piece::Move(p))?;
                (start, last) = (Some(p), Some(p));
            }
            PathEl::LineTo(p) => {
                let p = point(p)?;
                f(Piece::Line(p))?;
                last = Some(p);
            }
            PathEl::QuadTo(p1, p2) => {
                let (p1, p2) = (point(p1)?, point(p2)?);
                f(Piece::Quad([last.unwrap_or(p1), p1, p2]))?;
                last = Some(p2);
            }
            PathEl::CurveTo(p1, p2, p3) => {
                let (p1, p2, p3) = (point(p1)?, point(p2)?, point(p3)?);
                f(Piece::Cubic([last.unwrap_or(p1), p1, p2, p3]))?;
                last = Some(p3);
            }
            PathEl::ClosePath => {
                f(Piece::Close)?;
                last = None;
            }
        }
    }
    Ok(())
}

/// Each subpath of `path` as a closed polyline on the grid (a subpath is closed, as filling
/// does), in the direction it runs; [`MultiPolygon::from_loops`] makes a region of them. Curves
/// are flattened within `tolerance`, each with at most `n_max` steps, and the whole path to at
/// most `max_points` points.
///
/// Refused when a point is not finite or outside `limits`, a curve is over budget, or the path
/// would have more than `max_points` points ([`GeomError::TooManyVertices`]). Every check runs in
/// a first pass that counts the points (Wang's counts, no sampling) and allocates nothing; only
/// a path within budget is flattened.
pub fn loops_from_bezpath(path: &BezPath, tolerance: Mu, n_max: u32, limits: &Limits, max_points: usize) -> Result<Vec<Vec<GridPoint>>, GeomError> {
    let mut count = 0usize;
    walk(path, limits, |piece| {
        let n = match piece {
            Piece::Move(_) | Piece::Line(_) => 1,
            Piece::Quad(q) => quadratic_steps(q, tolerance, n_max, limits)? as usize,
            Piece::Cubic(c) => cubic_steps(c, tolerance, n_max, limits)? as usize,
            Piece::Close => 0,
        };
        count = charge(count, n, max_points)?;
        Ok(())
    })?;
    // Only loops with points are stored, so there are never more loops than counted points.
    let mut loops = Vec::new();
    let mut current: Vec<GridPoint> = Vec::new();
    let flush = |loops: &mut Vec<Vec<GridPoint>>, current: &mut Vec<GridPoint>| {
        if !current.is_empty() {
            loops.push(std::mem::take(current));
        }
    };
    walk(path, limits, |piece| {
        match piece {
            Piece::Move(p) => {
                flush(&mut loops, &mut current);
                current.push(p);
            }
            Piece::Line(p) => current.push(p),
            Piece::Quad(q) => current.extend(flatten_quadratic(q, tolerance, n_max, limits)?.into_iter().skip(1)),
            Piece::Cubic(c) => current.extend(flatten_cubic(c, tolerance, n_max, limits)?.into_iter().skip(1)),
            Piece::Close => flush(&mut loops, &mut current),
        }
        Ok(())
    })?;
    flush(&mut loops, &mut current);
    Ok(loops)
}

/// `count + n`, refused past `max_points` or when the sum does not fit in a `usize` (on wasm32,
/// a long path's true total can).
fn charge(count: usize, n: usize, max_points: usize) -> Result<usize, GeomError> {
    match count.checked_add(n) {
        Some(c) if c <= max_points => Ok(c),
        _ => Err(GeomError::TooManyVertices { cap: max_points }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flatten::SAMPLED;

    /// A total that overflows is refused, even with the largest budget.
    #[test]
    fn an_overflowing_count_is_refused() {
        assert_eq!(charge(usize::MAX - 1, 1, usize::MAX), Ok(usize::MAX));
        assert_eq!(charge(usize::MAX, 1, usize::MAX), Err(GeomError::TooManyVertices { cap: usize::MAX }));
        assert_eq!(charge(3, 2, 4), Err(GeomError::TooManyVertices { cap: 4 }));
    }

    /// The refusal comes before any curve is sampled: a small curve that fits comes first and a
    /// large one that does not follows, so sampling as it goes would sample the first.
    #[test]
    fn an_over_budget_path_samples_no_curve() {
        let mut path = BezPath::new();
        path.move_to((0.0, 0.0));
        path.curve_to((0.0, 1.0), (1.0, 1.0), (1.0, 0.0));
        path.curve_to((1.0, -1000.0), (1000.0, -1000.0), (1000.0, 0.0));
        let limits = Limits::default();
        SAMPLED.with(|s| s.set(0));
        let r = loops_from_bezpath(&path, Mu(0.001), 1 << 20, &limits, 1000);
        assert_eq!(r, Err(GeomError::TooManyVertices { cap: 1000 }));
        assert_eq!(SAMPLED.with(|s| s.get()), 0, "a curve was sampled before the refusal");
        // Within budget, both are sampled.
        assert!(loops_from_bezpath(&path, Mu(0.001), 1 << 20, &limits, 1 << 20).is_ok());
        assert_eq!(SAMPLED.with(|s| s.get()), 2);
    }
}
