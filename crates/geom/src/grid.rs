//! Points and rectangles on the stored grid (architecture §2.4): `i64` quanta, 1/1024 map unit.

use fantasymapcraft_base::{Limits, Mu, Quanta};

use crate::GeomError;

/// A point on the grid, in quanta. Points order lexicographically, by `x` and then by `y`: that is
/// the order canonical rings use to pick their first vertex (CONCEPT B.6).
///
/// Map coordinates have `x` to the right and `y` **down** (CONCEPT §2.2, `Sample`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GridPoint {
    pub x: i64,
    pub y: i64,
}

impl GridPoint {
    pub const fn new(x: i64, y: i64) -> Self {
        Self { x, y }
    }

    pub fn from_quanta(x: Quanta, y: Quanta) -> Self {
        Self { x: x.0, y: y.0 }
    }

    /// The nearest grid point to a point in map units, ties to even;
    /// [`GeomError::NotOnGrid`] when a coordinate is not finite or does not fit in an `i64`.
    pub fn from_mu(x: Mu, y: Mu) -> Result<Self, GeomError> {
        match (x.to_quanta(), y.to_quanta()) {
            (Some(x), Some(y)) => Ok(Self::from_quanta(x, y)),
            _ => Err(GeomError::NotOnGrid),
        }
    }

    /// The point in map units; exact for every point inside [`Limits`].
    pub fn to_mu(self) -> (Mu, Mu) {
        (Quanta(self.x).to_mu(), Quanta(self.y).to_mu())
    }

    /// The point moved by `by`, exactly; refused outside `limits`.
    pub fn moved(self, by: GridPoint, limits: &Limits) -> Result<Self, GeomError> {
        let to = Self::new(self.x.saturating_add(by.x), self.y.saturating_add(by.y));
        to.check(limits).map(|()| to)
    }

    /// `Ok` if both coordinates lie within the map's extent.
    pub fn check(self, limits: &Limits) -> Result<(), GeomError> {
        limits.check_coordinate(Quanta(self.x))?;
        limits.check_coordinate(Quanta(self.y))?;
        Ok(())
    }
}

/// An axis-aligned rectangle on the grid with **inclusive** corners: it holds `min ≤ p ≤ max` on
/// both axes, so a single point has a rectangle of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GridRect {
    min: GridPoint,
    max: GridPoint,
}

impl GridRect {
    /// The rectangle spanned by two corners, in either order.
    pub fn new(a: GridPoint, b: GridPoint) -> Self {
        Self { min: GridPoint::new(a.x.min(b.x), a.y.min(b.y)), max: GridPoint::new(a.x.max(b.x), a.y.max(b.y)) }
    }

    /// The smallest rectangle holding every point; `None` when there are none.
    pub fn bounding(points: impl IntoIterator<Item = GridPoint>) -> Option<Self> {
        let mut points = points.into_iter();
        let first = points.next()?;
        Some(points.fold(Self::new(first, first), |r, p| r.including(p)))
    }

    pub fn min(&self) -> GridPoint {
        self.min
    }

    pub fn max(&self) -> GridPoint {
        self.max
    }

    /// This rectangle grown to hold `p`.
    pub fn including(self, p: GridPoint) -> Self {
        Self { min: GridPoint::new(self.min.x.min(p.x), self.min.y.min(p.y)), max: GridPoint::new(self.max.x.max(p.x), self.max.y.max(p.y)) }
    }

    /// The smallest rectangle holding both.
    pub fn union(self, other: Self) -> Self {
        self.including(other.min).including(other.max)
    }

    pub fn contains(&self, p: GridPoint) -> bool {
        (self.min.x..=self.max.x).contains(&p.x) && (self.min.y..=self.max.y).contains(&p.y)
    }

    /// Whether the two share at least one point (touching counts).
    pub fn intersects(&self, other: &Self) -> bool {
        self.min.x <= other.max.x && other.min.x <= self.max.x && self.min.y <= other.max.y && other.min.y <= self.max.y
    }
}

/// A coordinate already checked against the boolean engine's range, as the engine's `i32`.
pub(crate) fn kernel_i32(c: i64) -> i32 {
    i32::try_from(c).unwrap_or_default()
}
