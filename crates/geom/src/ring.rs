//! Rings, polygons and multipolygons in canonical form (CONCEPT B.6, "Order").
//!
//! **Canonical form.** A [`Ring`] is a closed loop of grid points, stored without repeating its
//! first vertex. It has at least three vertices, no two consecutive vertices equal, no vertex on
//! the straight line through its neighbours (straight-through points and zero-width spikes are
//! removed), and a non-zero area. It starts at its lexicographically smallest vertex; when that
//! vertex occurs more than once (a ring that touches itself), at the occurrence whose rotation is
//! lexicographically smallest. So the same loop gives the same ring however its input was rotated,
//! and, once its winding is fixed with [`Ring::with_winding`], however it was traversed.
//!
//! A [`Polygon`] is an outer ring wound counter-clockwise and holes wound clockwise, the holes
//! sorted; a [`MultiPolygon`] holds polygons sorted by their outer ring. Rings sort as their
//! vertex lists do, so by start vertex first.
//!
//! **Winding** is as the map is seen: `x` right and `y` down. A counter-clockwise ring has a
//! positive [`Ring::twice_area`].
//!
//! **What is not checked.** Construction does not check that a ring is simple, nor that holes lie
//! inside their outer ring and apart from each other: that costs a sweep. The region of a polygon
//! is where its rings' winding number is non-zero, which for well-formed input is the outer ring
//! minus its holes. Boolean results ([`crate::boolean()`]) are always well formed, and
//! [`MultiPolygon::from_loops`] turns any closed polylines into a well-formed region.

use fantasymapcraft_base::Limits;

use crate::{GeomError, GridPoint, GridRect};

/// Which way a ring turns, as the map is seen (`y` down).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Winding {
    CounterClockwise,
    Clockwise,
}

/// A closed loop of grid points in canonical form (see the [module](self) documentation).
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Ring {
    points: Vec<GridPoint>,
}

/// `(a − o) × (b − o)` in exact integer arithmetic.
fn cross(o: GridPoint, a: GridPoint, b: GridPoint) -> i128 {
    let (ax, ay) = (i128::from(a.x) - i128::from(o.x), i128::from(a.y) - i128::from(o.y));
    let (bx, by) = (i128::from(b.x) - i128::from(o.x), i128::from(b.y) - i128::from(o.y));
    ax * by - ay * bx
}

/// The point at cyclic index `i` of a non-empty slice.
fn at(points: &[GridPoint], i: usize) -> GridPoint {
    points.get(i % points.len().max(1)).copied().unwrap_or_default()
}

/// Removes consecutive repeats, including the closing repeat of the first vertex.
fn dedup_cyclic(points: &mut Vec<GridPoint>) {
    points.dedup();
    while points.len() > 1 && points.first() == points.last() {
        points.pop();
    }
}

/// Removes repeated and collinear vertices until none is left. Every vertex that is collinear
/// with its neighbours is removed in the same pass, which gives the same result as removing them
/// one by one (two neighbouring removable vertices lie on one line with both their neighbours), and
/// does not depend on where the loop starts or which way it runs.
fn clean(mut points: Vec<GridPoint>) -> Vec<GridPoint> {
    loop {
        dedup_cyclic(&mut points);
        let n = points.len();
        if n < 3 {
            return points;
        }
        let keep: Vec<bool> = (0..n).map(|i| cross(at(&points, i + n - 1), at(&points, i), at(&points, i + 1)) != 0).collect();
        if keep.iter().all(|&k| k) {
            return points;
        }
        let mut keep = keep.into_iter();
        points.retain(|_| keep.next().unwrap_or(true));
    }
}

/// Twice the signed area, positive for a loop that turns counter-clockwise with `y` down.
pub(crate) fn twice_area(points: &[GridPoint]) -> i128 {
    let n = points.len();
    (0..n)
        .map(|i| {
            let (p, q) = (at(points, i), at(points, i + 1));
            i128::from(q.x) * i128::from(p.y) - i128::from(p.x) * i128::from(q.y)
        })
        .sum()
}

/// Rotates the loop to start at its smallest vertex, ties broken by the smallest rotation.
fn rotate_canonical(points: &mut [GridPoint]) {
    let Some(&min) = points.iter().min() else { return };
    let rotation = |k: usize| points.iter().skip(k).chain(points.iter().take(k));
    let start = (0..points.len()).filter(|&k| points.get(k) == Some(&min)).min_by(|&a, &b| rotation(a).cmp(rotation(b))).unwrap_or(0);
    points.rotate_left(start);
}

impl Ring {
    /// The canonical ring through `points`, kept in the direction they run. A closing repeat of
    /// the first point is allowed and dropped. Refused when a point is outside `limits`, when
    /// fewer than three vertices remain after cleaning ([`GeomError::TooFewVertices`]), or when the
    /// loop encloses no area ([`GeomError::ZeroArea`]).
    pub fn new(points: impl IntoIterator<Item = GridPoint>, limits: &Limits) -> Result<Self, GeomError> {
        let points: Vec<GridPoint> = points.into_iter().collect();
        for p in &points {
            p.check(limits)?;
        }
        let mut points = clean(points);
        if points.len() < 3 {
            return Err(GeomError::TooFewVertices);
        }
        if twice_area(&points) == 0 {
            return Err(GeomError::ZeroArea);
        }
        rotate_canonical(&mut points);
        Ok(Self { points })
    }

    /// The vertices, starting at the canonical first one; the ring closes from the last back to it.
    pub fn points(&self) -> &[GridPoint] {
        &self.points
    }

    /// The directed edges `(from, to)`, closing edge included.
    pub fn edges(&self) -> impl Iterator<Item = (GridPoint, GridPoint)> + '_ {
        (0..self.points.len()).map(|i| (at(&self.points, i), at(&self.points, i + 1)))
    }

    /// Twice the signed area in quanta², exact: positive when the ring turns counter-clockwise.
    pub fn twice_area(&self) -> i128 {
        twice_area(&self.points)
    }

    pub fn winding(&self) -> Winding {
        if self.twice_area() > 0 { Winding::CounterClockwise } else { Winding::Clockwise }
    }

    /// This ring, reversed if needed to turn the given way, in canonical form.
    pub fn with_winding(mut self, winding: Winding) -> Self {
        if self.winding() != winding {
            self.points.reverse();
            rotate_canonical(&mut self.points);
        }
        self
    }

    pub fn bounds(&self) -> GridRect {
        // A ring has at least three points, so the fallback is never used.
        GridRect::bounding(self.points.iter().copied()).unwrap_or(GridRect::new(GridPoint::default(), GridPoint::default()))
    }
}

/// An outer ring (counter-clockwise) with holes (clockwise, sorted), in canonical form.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Polygon {
    outer: Ring,
    holes: Vec<Ring>,
}

impl Polygon {
    /// The polygon of `outer` and `holes`, each turned the canonical way and the holes sorted.
    pub fn new(outer: Ring, holes: impl IntoIterator<Item = Ring>) -> Self {
        let mut holes: Vec<Ring> = holes.into_iter().map(|h| h.with_winding(Winding::Clockwise)).collect();
        holes.sort();
        Self { outer: outer.with_winding(Winding::CounterClockwise), holes }
    }

    pub fn outer(&self) -> &Ring {
        &self.outer
    }

    pub fn holes(&self) -> &[Ring] {
        &self.holes
    }

    /// The outer ring, then the holes.
    pub fn rings(&self) -> impl Iterator<Item = &Ring> {
        std::iter::once(&self.outer).chain(&self.holes)
    }

    /// Twice the area in quanta², exact: the outer ring's less its holes'.
    pub fn twice_area(&self) -> i128 {
        self.rings().map(Ring::twice_area).sum()
    }
}

/// Polygons sorted by their outer ring: the canonical form of a region.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct MultiPolygon {
    polygons: Vec<Polygon>,
}

impl MultiPolygon {
    /// The empty region.
    pub fn empty() -> Self {
        Self::default()
    }

    /// The polygons, sorted. Whether they overlap is not checked (see the [module](self) docs).
    pub fn new(polygons: impl IntoIterator<Item = Polygon>) -> Self {
        let mut polygons: Vec<Polygon> = polygons.into_iter().collect();
        polygons.sort();
        Self { polygons }
    }

    pub fn polygons(&self) -> &[Polygon] {
        &self.polygons
    }

    pub fn is_empty(&self) -> bool {
        self.polygons.is_empty()
    }

    /// Every ring: each polygon's outer ring, then its holes.
    pub fn rings(&self) -> impl Iterator<Item = &Ring> {
        self.polygons.iter().flat_map(Polygon::rings)
    }

    /// Twice the area in quanta², exact.
    pub fn twice_area(&self) -> i128 {
        self.polygons.iter().map(Polygon::twice_area).sum()
    }

    pub fn bounds(&self) -> Option<GridRect> {
        self.polygons.iter().map(|p| p.outer.bounds()).reduce(GridRect::union)
    }

    /// This region moved by `by`, exactly, in place: every ring keeps its first vertex, its
    /// direction and its order, so moving back gives the same region. Refused when a vertex would
    /// leave `limits`.
    pub fn moved(mut self, by: GridPoint, limits: &Limits) -> Result<Self, GeomError> {
        for p in &mut self.polygons {
            for q in std::iter::once(&mut p.outer).chain(&mut p.holes).flat_map(|r| &mut r.points) {
                *q = q.moved(by, limits)?;
            }
        }
        Ok(self)
    }
}

/// `count` things of `each` bytes; `None` past `u64::MAX`.
fn bytes_of(count: usize, each: usize) -> Option<u64> {
    u64::try_from(count).ok()?.checked_mul(u64::try_from(each).ok()?)
}

impl Ring {
    /// The bytes this ring owns on the heap: its vertex buffer, by capacity. `None` past
    /// `u64::MAX`.
    pub fn heap_bytes(&self) -> Option<u64> {
        bytes_of(self.points.capacity(), size_of::<GridPoint>())
    }
}

impl Polygon {
    /// The bytes this polygon owns on the heap: its rings' buffers and its hole list, by
    /// capacity. `None` past `u64::MAX`.
    pub fn heap_bytes(&self) -> Option<u64> {
        let mut total = bytes_of(self.holes.capacity(), size_of::<Ring>())?.checked_add(self.outer.heap_bytes()?)?;
        for hole in &self.holes {
            total = total.checked_add(hole.heap_bytes()?)?;
        }
        Some(total)
    }
}

impl MultiPolygon {
    /// The bytes this region owns on the heap: its polygon list and everything the polygons own,
    /// by capacity. `None` past `u64::MAX`.
    pub fn heap_bytes(&self) -> Option<u64> {
        let mut total = bytes_of(self.polygons.capacity(), size_of::<Polygon>())?;
        for polygon in &self.polygons {
            total = total.checked_add(polygon.heap_bytes()?)?;
        }
        Some(total)
    }
}
