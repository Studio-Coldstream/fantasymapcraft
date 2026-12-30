//! A rough edge: an area's outline moved in and out by noise, for a brush whose edge should not be
//! drawn with a ruler (`biome.paint`'s `roughness`).
//!
//! Each ring is resampled at an even spacing and each sample moves along the outline's normal by
//! gradient noise read **where the edge lies on the map**, not along the ring: two strokes with one
//! seed that meet have one edge where they share it, and the same stroke again moves nothing. The
//! noise is symmetrical, so the edge wanders about where it was. [`RoughEdge::beyond`] lets a
//! caller move several outlines of one stroke, each a little wider than the other, alike.
//!
//! Notches run from [`RoughEdge::notch`] wide down to a sixteenth of it. Moved outlines that cross
//! themselves are resolved by `geom`.

use fantasymapcraft_base::Limits;
use fantasymapcraft_base::canon::to_grid;
use fantasymapcraft_geom::{BooleanBudget, GridPoint, MultiPolygon};

use crate::error::WorldgenError;
use crate::noise::fbm2;
use crate::outline::{P, V, at, ease, perimeter, resample, smooth};

/// The most points an outline is resampled at: for a longer one the spacing grows, up to four times
/// its own ([`FINEST`]); one longer still is refused.
pub const MAX_ROUGH_POINTS: usize = 1 << 15;

/// Samples in the widest notch.
const FINEST: f64 = 40.0;
/// Notches from the widest to a sixteenth of it.
const OCTAVES: u32 = 5;
/// What brings the noise, whose octaves seldom agree, near its bounds of ±1; the ease holds the rest.
const GAIN: f64 = 2.2;

/// How an edge is made rough. Lengths are in quanta.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoughEdge {
    /// The farthest the edge moves outward.
    pub out: f64,
    /// The farthest it moves inward: less than half as far as the area is wide, or it is cut apart.
    pub inward: f64,
    /// The width of the widest notches, more than 0.
    pub notch: f64,
    /// How far the outline lies outside the edge whose noise it follows.
    pub beyond: f64,
    pub seed: u64,
}

/// `area` with its edge moved as `edge` says, held to `limits`. Refused when it is too long for its
/// notches ([`MAX_ROUGH_POINTS`]), before any work.
pub fn rough_edge(area: &MultiPolygon, edge: &RoughEdge, limits: &Limits, budget: &BooleanBudget) -> Result<MultiPolygon, WorldgenError> {
    let rings: Vec<Vec<P>> = area.rings().map(|r| r.points().iter().map(|p| (p.x as f64, p.y as f64)).collect()).collect();
    let fine = (edge.notch / FINEST).max(1.0);
    let long: f64 = rings.iter().map(|r| perimeter(r)).sum();
    let step = fine.max(long / MAX_ROUGH_POINTS as f64);
    if step > 4.0 * fine {
        return Err(WorldgenError::TooDetailed { cap: MAX_ROUGH_POINTS });
    }
    let most = limits.max_extent_quanta();
    let loops: Vec<Vec<GridPoint>> = rings
        .iter()
        .map(|ring| {
            let count = (to_grid(perimeter(ring) / step).unwrap_or(0).max(12)) as usize;
            let s = resample(ring, count);
            // The normals of the outline smoothed over a quarter of a notch, so it bends round a corner.
            let half = to_grid(edge.notch / 8.0 / step).unwrap_or(0).clamp(1, (count / 12) as i64) as usize;
            let b = smooth(&s.iter().map(|&(x, y)| V(x, y)).collect::<Vec<_>>(), half, 2);
            (0..count as isize)
                .map(|j| {
                    let (a, c, p) = (at(&b, j - 1), at(&b, j + 1), at(&s, j));
                    let (tx, ty) = (c.0 - a.0, c.1 - a.1);
                    let l = (tx * tx + ty * ty).sqrt();
                    // Out of the area on every ring, as in the coast synthesiser.
                    let n = if l > 0.0 { (-ty / l, tx / l) } else { (0.0, 0.0) };
                    let (x, y) = ((p.0 - n.0 * edge.beyond) / edge.notch, (p.1 - n.1 * edge.beyond) / edge.notch);
                    let noise = ease(GAIN * fbm2(edge.seed, x, y, 0, OCTAVES, OCTAVES, 0.75), 1.0);
                    let by = noise * if noise < 0.0 { edge.inward } else { edge.out };
                    let q = |v: f64| to_grid(v).unwrap_or(0).clamp(-most, most);
                    GridPoint::new(q(p.0 + n.0 * by), q(p.1 + n.1 * by))
                })
                .collect()
        })
        .collect();
    Ok(MultiPolygon::from_loops(&loops, limits, budget)?)
}
