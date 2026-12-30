//! Hatch clusters along a fall line: short strokes that run down a slope from a guide line (a
//! ridge, a crown's edge, a flank), in small groups, the way a pen shades a hillside.
//!
//! Walking along the guide, the hatch lays clusters of two to four strokes [`Hand::hatch_spacing`]
//! apart (each spacing varied by up to 15 %), then moves on a further one and a half to two and a
//! half spacings before the next cluster. Each stroke starts on the guide and runs down the fall
//! direction turned by [`Hand::hatch_angle`], so every hatch of a hand leans alike; a cluster's
//! outer strokes are shorter than its inner ones. Strokes are the hand's pen at
//! [`HATCH_WEIGHT`] of its weight.

use fantasymapcraft_geom::{GeomError, GridPoint, MultiPolygon};

use super::pen::pen_line;
use super::{Hand, HandError, V, add, count, length, lerp, mul, pt, rotate, sub, union_all, unit, v};
use crate::rng::Stream;

/// A hatch stroke's pen weight, as a share of the hand's.
pub const HATCH_WEIGHT: f64 = 0.6;

/// A hatch: its strokes as one region, and where each stroke starts and ends.
#[derive(Clone, Debug)]
pub struct Hatch {
    pub region: MultiPolygon,
    pub strokes: Vec<[GridPoint; 2]>,
}

/// Hatch clusters along `guide` (at least two distinct points), running down `fall` (any length
/// but zero), each stroke from `length[0]` to `length[1]` long.
pub fn hatch(hand: &Hand, rng: &mut Stream, guide: &[GridPoint], fall: V, length_range: [f64; 2]) -> Result<Hatch, HandError> {
    hand.check()?;
    let down = unit(fall).ok_or(HandError::Parameter("fall"))?;
    let dir = rotate(down, hand.hatch_angle);
    let [short, long] = length_range;
    if !(short.is_finite() && long.is_finite() && 0.0 < short && short <= long) {
        return Err(HandError::Parameter("hatch length"));
    }
    let mut points: Vec<V> = guide.iter().map(|&p| v(p)).collect();
    points.dedup();
    let segments: Vec<(V, V, f64)> = points.windows(2).filter_map(|w| if let [a, b] = w { Some((*a, *b, length(sub(*b, *a)))) } else { None }).collect();
    let total: f64 = segments.iter().map(|s| s.2).sum();
    if segments.is_empty() || total <= 0.0 {
        return Err(HandError::Geom(GeomError::TooFewVertices));
    }
    // The point `s` along the guide.
    let at = |mut s: f64| -> V {
        for &(a, b, l) in &segments {
            if s <= l {
                return lerp(a, b, if l > 0.0 { s / l } else { 0.0 });
            }
            s -= l;
        }
        points.last().copied().unwrap_or([0.0, 0.0])
    };
    let spacing = hand.hatch_spacing;
    // At most one stroke per 0.85 spacing along the guide.
    count((total / (0.85 * spacing)).ceil(), "hatch strokes")?;
    let fine = Hand { weight: hand.weight * HATCH_WEIGHT, ..hand.clone() };
    let mut strokes = Vec::new();
    let mut s = spacing * rng.range(0.25, 1.0);
    while s <= total {
        let k = 2 + (rng.next_u64() % 3) as usize;
        for j in 0..k {
            if s > total {
                break;
            }
            let outer = j == 0 || j + 1 == k;
            let len = rng.range(short, long) * if outer { 0.65 } else { 1.0 };
            let start = at(s);
            strokes.push([pt(start)?, pt(add(start, mul(dir, len)))?]);
            s += spacing * rng.range(0.85, 1.15);
        }
        s += spacing * rng.range(1.5, 2.5);
    }
    let mut marks = Vec::with_capacity(strokes.len());
    for stroke in &strokes {
        marks.push(pen_line(&fine, rng, stroke)?);
    }
    Ok(Hatch { region: union_all(marks)?, strokes })
}
