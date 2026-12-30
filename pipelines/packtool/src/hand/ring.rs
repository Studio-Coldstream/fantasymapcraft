//! A ring with gaps: a town wall's circuit with its gates, a stone circle, a compass rose's band,
//! drawn with the pen.
//!
//! Gaps are given in turns (a quarter turn is 90°, clockwise on the map from `x` towards `y`); the
//! arcs between them are drawn as pen lines along the circle, each sampled as finely as
//! `geom::disc` would sample the whole circle at the hand's tolerance, with its points from
//! `base::canon::canon_sin_cos`. Each arc tapers at its ends like any pen line, so a gap opens
//! between thinning ends. A ring with no gaps is an even band, the difference of two discs.

use fantasymapcraft_base::canon::disc_vertex_count;
use fantasymapcraft_base::{Limits, Mu, QUANTA_PER_MU};
use fantasymapcraft_geom::{BoolOp, GeomError, GridPoint, MultiPolygon, disc};

use super::pen::pen_line;
use super::{Hand, HandError, MAX_SAMPLES, add, combine, count, mul, pt, region, rotate, union_all, v};
use crate::rng::Stream;

/// Most points of the whole circle.
const CIRCLE_POINTS: u32 = 4096;
/// The most gaps one ring may have.
pub const MAX_GAPS: usize = 64;

/// The ring of `radius` quanta around `centre`, open at `gaps`: each `[from, to]` in turns, with
/// `0 ≤ from < to ≤ 1`, in order and apart, leaving an arc between every two; at most
/// [`MAX_GAPS`]. The arcs' points and the pen's samples over all of them are counted, and refused
/// past [`MAX_SAMPLES`], before any is drawn.
pub fn ring(hand: &Hand, rng: &mut Stream, centre: GridPoint, radius: f64, gaps: &[[f64; 2]]) -> Result<MultiPolygon, HandError> {
    hand.check()?;
    if !(radius.is_finite() && radius > hand.weight) {
        return Err(HandError::Parameter("ring radius"));
    }
    if gaps.len() > MAX_GAPS {
        return Err(HandError::TooLarge("ring gaps"));
    }
    let ordered = gaps.iter().all(|[a, b]| a.is_finite() && b.is_finite() && 0.0 <= *a && a < b && *b <= 1.0)
        && gaps.windows(2).all(|w| matches!(w, [g, h] if g[1] < h[0]))
        && match (gaps.first(), gaps.last()) {
            (Some(first), Some(last)) => last[1] - first[0] < 1.0,
            _ => true,
        };
    if !ordered {
        return Err(HandError::Parameter("ring gaps"));
    }
    let limits = Limits::default();
    if gaps.is_empty() {
        let mu = |q: f64| Mu(q / QUANTA_PER_MU as f64);
        let outer = disc(centre, mu(radius + hand.weight / 2.0), hand.tolerance(), CIRCLE_POINTS, &limits)?;
        let inner = disc(centre, mu(radius - hand.weight / 2.0), hand.tolerance(), CIRCLE_POINTS, &limits)?;
        return combine(&region(&[outer])?, &region(&[inner])?, BoolOp::Difference);
    }
    let per_turn = disc_vertex_count(radius, hand.tolerance * QUANTA_PER_MU as f64, CIRCLE_POINTS).map_err(|e| HandError::Geom(GeomError::Disc(e)))?;
    // Each arc from its gap's end to the next gap's start, a turn on for the last; its point count
    // and, from its length, the pen's sample count, all counted before any is drawn.
    let mut plan = Vec::with_capacity(gaps.len());
    let (mut points_total, mut samples_total) = (0usize, 0usize);
    for (i, gap) in gaps.iter().enumerate() {
        let next = gaps.get(i + 1).map_or(gaps[0][0] + 1.0, |g| g[0]);
        let (from, to) = (gap[1], next);
        let n = count(((to - from) * f64::from(per_turn)).ceil().max(2.0), "ring points")?;
        let samples = count((std::f64::consts::TAU * radius * (to - from) / hand.step).ceil().max(2.0) + 1.0, "ring samples")?;
        points_total = points_total.saturating_add(n + 1);
        samples_total = samples_total.saturating_add(samples);
        if points_total > MAX_SAMPLES || samples_total > MAX_SAMPLES {
            return Err(HandError::TooLarge("ring samples"));
        }
        plan.push((from, to, n as u32));
    }
    let mut arcs = Vec::with_capacity(plan.len());
    for (from, to, n) in plan {
        let points = (0..=n)
            .map(|k| pt(add(v(centre), mul(rotate([1.0, 0.0], from + (to - from) * f64::from(k) / f64::from(n)), radius))))
            .collect::<Result<Vec<_>, _>>()?;
        arcs.push(pen_line(hand, rng, &points)?);
    }
    union_all(arcs)
}
