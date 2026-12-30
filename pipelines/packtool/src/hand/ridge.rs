//! A ridgeline by midpoint displacement: the jagged top of a mountain range, a cliff's edge.
//!
//! Starting from the chord between its ends, each round puts a new point at the middle of every
//! segment, moved off it across the chord by a seeded share (−1 to 1) of the round's amplitude;
//! each round's amplitude is the last one's times `roughness`. Moving every point across the
//! chord, never along it, keeps the points in order along it (no overhangs), and the ends stay
//! where they are. No point strays further from the chord than `amplitude / (1 − roughness)`.

use fantasymapcraft_geom::{GeomError, GridPoint};

use super::{HandError, V, add, lerp, mul, perp, pt, sub, unit, v};
use crate::rng::Stream;

/// The most rounds of displacement: 2¹² + 1 points.
pub const MAX_DEPTH: u32 = 12;

/// A ridgeline from `from` to `to` (apart), `depth` rounds deep (1 to [`MAX_DEPTH`]), its first
/// round moving the middle by up to `amplitude` quanta and each later one by `roughness` (0 to
/// below 1) of the last. Consecutive points that round to one grid point are kept once.
pub fn ridgeline(rng: &mut Stream, from: GridPoint, to: GridPoint, amplitude: f64, roughness: f64, depth: u32) -> Result<Vec<GridPoint>, HandError> {
    if !(1..=MAX_DEPTH).contains(&depth) || !(amplitude.is_finite() && amplitude >= 0.0) || !(0.0..1.0).contains(&roughness) {
        return Err(HandError::Parameter("ridgeline"));
    }
    let (a, b) = (v(from), v(to));
    let across = perp(unit(sub(b, a)).ok_or(HandError::Geom(GeomError::TooFewVertices))?);
    let mut points: Vec<V> = vec![a, b];
    let mut amp = amplitude;
    for _ in 0..depth {
        let mut next = Vec::with_capacity(points.len() * 2);
        for w in points.windows(2) {
            if let [p, q] = w {
                next.push(*p);
                next.push(add(lerp(*p, *q, 0.5), mul(across, amp * rng.range(-1.0, 1.0))));
            }
        }
        next.push(b);
        points = next;
        amp *= roughness;
    }
    let mut out = points.into_iter().map(pt).collect::<Result<Vec<_>, _>>()?;
    out.dedup();
    Ok(out)
}
