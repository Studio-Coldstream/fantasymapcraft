//! Selection shapes (R5 V2b2): a box, a polygon or a lasso, in map units, closed and filled by
//! the non-zero rule, so a lasso that crosses itself holds every loop it draws. A box is the
//! polygon of its corners: the two select alike because they are the same shape. A tolerance grows
//! the shape (round corners), so a shape held a few points off what it is drawn round still holds
//! it. V5's fill by lasso and V8's outline reuse the capture.
//!
//! What a shape selects is [`super::select::HitIndex::within`]'s (C4).

use std::sync::Arc;

use fantasymapcraft_base::{Limits, Mu, QUANTA_PER_MU, Quanta};
use fantasymapcraft_engine::ToolError;
use fantasymapcraft_geom::{BooleanBudget, GridPoint, GridRect, MultiPolygon, grow};

use super::overlay;

/// The most points a polygon or lasso holds (as `scatter`'s lasso).
pub const MAX_POINTS: usize = 4096;
/// How closely a grown shape's round corners follow true circles, in map units.
const ROUND_MU: f64 = 1.0 / 16.0;

/// A closed selection shape.
#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    /// The points as captured, for drawing it.
    ring: Vec<GridPoint>,
    /// What it holds: where the ring winds non-zero, grown by any tolerance.
    region: Arc<MultiPolygon>,
}

impl Shape {
    /// The box `r`, as the polygon of its corners.
    pub fn rect(r: GridRect, limits: &Limits) -> Result<Shape, ToolError> {
        let (lo, hi) = (r.min(), r.max());
        Shape::ring(&[lo, GridPoint::new(hi.x, lo.y), hi, GridPoint::new(lo.x, hi.y)], limits)
    }

    /// A polygon or lasso through `points` (3 to [`MAX_POINTS`]), closed from its last point back
    /// to its first. One that encloses nothing holds nothing.
    pub fn ring(points: &[GridPoint], limits: &Limits) -> Result<Shape, ToolError> {
        if !(3..=MAX_POINTS).contains(&points.len()) {
            return Err(fantasymapcraft_engine::invalid!("ring", "must hold 3 to 4096 points"));
        }
        let region = MultiPolygon::from_loops(&[points], limits, &BooleanBudget::default()).map_err(|e| ToolError::from_explain(&e))?;
        Ok(Shape { ring: points.to_vec(), region: Arc::new(region) })
    }

    /// This shape grown by `by` (a tolerance), round at its corners; drawn as captured.
    pub fn grown(&self, by: Quanta, limits: &Limits) -> Result<Shape, ToolError> {
        if by.0 <= 0 || self.region.is_empty() {
            return Ok(self.clone());
        }
        let by = Mu(by.0 as f64 / QUANTA_PER_MU as f64);
        let region = grow(&self.region, by, Mu(ROUND_MU), limits, &BooleanBudget::default()).map_err(|e| ToolError::from_explain(&e))?;
        Ok(Shape { ring: self.ring.clone(), region: Arc::new(region) })
    }

    /// What it holds.
    pub fn region(&self) -> &Arc<MultiPolygon> {
        &self.region
    }

    /// The points as captured.
    pub fn points(&self) -> &[GridPoint] {
        &self.ring
    }

    /// The bounds of what it holds; `None` when it holds nothing.
    pub fn bounds(&self) -> Option<GridRect> {
        self.region.bounds()
    }

    /// It as the canvas draws it.
    pub fn overlay(&self, style: overlay::Style) -> overlay::Shape {
        overlay::Shape { ring: self.ring.clone(), closed: true, style }
    }
}
