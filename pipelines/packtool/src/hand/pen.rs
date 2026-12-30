//! A pen line that thickens and thins: the hand's basic mark.
//!
//! The path is sampled every [`Hand::step`] along its length. At each sample the pen's half-width
//! is half its weight, swelled or thinned by up to [`Hand::variation`] through smooth seeded noise,
//! and eased to nothing over the [`Hand::taper`] share of the length at each end (`e(2 − e)`, so
//! the stroke leaves the paper quickly and lands softly). The centre strays sideways by up to
//! [`Hand::wobble`] through a second noise, eased in over one wavelength from each end so the line
//! begins and ends where it was put. The two edges, one forward and one back, close one loop,
//! whose non-zero region is the mark.

use fantasymapcraft_geom::{GeomError, GridPoint, MultiPolygon};

use super::{Hand, HandError, Noise, V, add, count, length, lerp, mul, perp, pt, region, sub, unit, v};
use crate::rng::Stream;

/// The mark of `hand`'s pen drawn along `path` (at least two distinct points), with `rng`
/// choosing how it swells and wobbles.
pub fn pen_line(hand: &Hand, rng: &mut Stream, path: &[GridPoint]) -> Result<MultiPolygon, HandError> {
    hand.check()?;
    let mut points: Vec<V> = path.iter().map(|&p| v(p)).collect();
    points.dedup();
    if points.len() < 2 {
        return Err(HandError::Geom(GeomError::TooFewVertices));
    }
    // Distance along the path at each point.
    let mut along = Vec::with_capacity(points.len());
    let mut total = 0.0;
    along.push(0.0);
    for w in points.windows(2) {
        if let [a, b] = w {
            total += length(sub(*b, *a));
            along.push(total);
        }
    }
    let n = count((total / hand.step).ceil().max(2.0), "pen samples")?;
    let samples: Vec<V> = (0..=n)
        .map(|i| {
            let s = total * i as f64 / n as f64;
            // The segment holding `s`: the last whose start is at or before it.
            let k = along.partition_point(|&a| a <= s).saturating_sub(1).min(points.len() - 2);
            let (a, b) = (points[k], points[k + 1]);
            let span = along[k + 1] - along[k];
            if span > 0.0 { lerp(a, b, (s - along[k]) / span) } else { a }
        })
        .collect();

    let width = Noise::new(rng, total, hand.wavelength)?;
    let stray = Noise::new(rng, total, hand.wavelength)?;
    let mut left = Vec::with_capacity(n + 1);
    let mut right = Vec::with_capacity(n + 1);
    let mut normal = perp(unit(sub(points[1], points[0])).unwrap_or([1.0, 0.0]));
    for (i, &c) in samples.iter().enumerate() {
        let s = total * i as f64 / n as f64;
        let (prev, next) = (samples[i.saturating_sub(1)], samples[(i + 1).min(n)]);
        if let Some(t) = unit(sub(next, prev)) {
            normal = perp(t);
        }
        let end = s.min(total - s);
        let tip = if hand.taper > 0.0 { ease(end / (hand.taper * total)) } else { 1.0 };
        let half = hand.weight / 2.0 * (1.0 + hand.variation * width.at(s)) * tip;
        let centre = add(c, mul(normal, hand.wobble * stray.at(s) * ease(end / hand.wavelength)));
        left.push(pt(add(centre, mul(normal, half)))?);
        right.push(pt(sub(centre, mul(normal, half)))?);
    }
    let mut outline: Vec<GridPoint> = left.into_iter().chain(right.into_iter().rev()).collect();
    outline.dedup();
    region(&[outline])
}

/// `e(2 − e)` for `e` clamped to `0..=1`: 0 at the tip, 1 from the end of the taper on.
fn ease(e: f64) -> f64 {
    let e = e.clamp(0.0, 1.0);
    e * (2.0 - e)
}
