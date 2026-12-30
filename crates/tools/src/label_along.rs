//! A name along a street, a road or another route (R6 C6): the stretch of the route's own curve the
//! name is set on, for `label.add`'s and `label.move`'s `along`.
//!
//! The stretch is as long as the name is taken to be ([`width`], from its letters and size, so no
//! font is needed and every machine stores the same), with its middle as near as it can be to the
//! place asked for (the route's middle when none is) without the name running past either end. It is
//! taken in short steps, since a label's curve is smoothed from its stored points and long steps
//! would cut the route's corners. The name lies in a street at least [`IN_STREET`] as wide as its
//! letters are high, its halo over the kerbs, and above a narrower route. The stretch is stored: a route moved later leaves its name
//! where it was.

use fantasymapcraft_base::canon::to_grid;
use fantasymapcraft_base::{ObjectId, QUANTA_PER_MU};
use fantasymapcraft_doc::{LineShape, Map, Payload};
use fantasymapcraft_engine::ToolError;
use fantasymapcraft_geom::GridPoint;

use crate::facing::{P, foot_on, length};
use crate::line::{budget, failed};

const Q: f64 = QUANTA_PER_MU as f64;

/// A letter's share of the size in width, spacing and some room included; and a wide one's (Chinese,
/// Japanese, Korean).
const LETTER: f64 = 0.8;
const WIDE_LETTER: f64 = 1.1;
/// Half a capital's height over the size: how far below the curve a name is set to lie on its middle.
const HALF_HEIGHT: f64 = 0.33;
/// How wide a route must be for its name to lie in it, over the size.
const IN_STREET: f64 = 0.2;
/// Between a narrow route's edge and the name above it, over the size.
const CLEAR: f64 = 0.2;
/// The most steps a name's stretch is taken in.
const MAX_STEPS: f64 = 2048.0;

/// The offset of a name that lies in its street.
pub(crate) fn in_street(size: f64) -> f64 {
    -HALF_HEIGHT * size
}

/// How long `text` is taken to be at `size`, in the size's unit.
pub(crate) fn width(text: &str, size: f64) -> f64 {
    let longest = text.lines().map(|l| l.chars().map(|c| if c >= '\u{2e80}' { WIDE_LETTER } else { LETTER }).sum::<f64>()).fold(0.0, f64::max);
    longest * size
}

/// The curve for `text` at `size` (map units) along the route `line`, nearest to `near`, and how
/// far above the curve it goes, in map units.
pub fn along(map: &Map, line: ObjectId, near: Option<GridPoint>, text: &str, size: f64) -> Result<(Vec<GridPoint>, f64), ToolError> {
    let Some(Payload::Line(route)) = map.object(line).map(|o| o.payload()) else {
        return Err(fantasymapcraft_engine::invalid!("along", "is not a street, a road or another route"));
    };
    let LineShape::Route { style, .. } = &route.shape else {
        return Err(fantasymapcraft_engine::invalid!("along", "is not a street, a road or another route"));
    };
    let smooth = fantasymapcraft_derive::build::route_smooth(route);
    let spans = fantasymapcraft_lines::route_spans(&route.steps, smooth, &map.meta().limits, &budget()).map_err(|e| failed(&e))?;
    let points = stretch(&spans, near, width(text, size) * Q, size * Q / 2.0);
    if points.len() < 2 {
        return Err(fantasymapcraft_engine::invalid!("along", "is too short to hold a name"));
    }
    let wide = style.casing_mu.max(style.fill_mu);
    let offset = if wide >= IN_STREET * size { in_street(size) } else { wide / 2.0 + CLEAR * size };
    Ok((points, offset))
}

/// The curve for `text` at `size` (map units) along `course` (a river's winding centreline, say),
/// its middle as near to `near` as its ends allow; the whole of a shorter course. In quanta.
pub(crate) fn along_course(course: &[GridPoint], near: Option<GridPoint>, text: &str, size: f64) -> Vec<GridPoint> {
    stretch(&[course.to_vec()], near, width(text, size) * Q, size * Q / 2.0)
}

/// How long `course` is, in map units.
pub(crate) fn course_length(course: &[GridPoint]) -> f64 {
    let step = |w: &[GridPoint]| if let [a, b] = w { length([(b.x - a.x) as f64, (b.y - a.y) as f64]) } else { 0.0 };
    course.windows(2).map(step).sum::<f64>() / Q
}

/// The share of a full turn a curve bends on by at most past each of its ends, so that a tight one does not curl up.
const MOST_TURN: f64 = 0.125;

/// `course` (as drawn) carried on alike past both ends until it is `long`, in map units, for a name of `size`: each end goes on in the bend of its
/// last quarter. `None` for a course that is as long already.
pub(crate) fn carried_on(course: &[GridPoint], long: f64, size: f64) -> Option<Vec<GridPoint>> {
    let whole = course_length(course);
    let more = (long - whole) / 2.0 * Q;
    if more <= 0.0 || whole <= 0.0 {
        return None;
    }
    let step = (size / 2.0).max((long + size) / (MAX_STEPS / 2.0)) * Q;
    let steady = stretch(&[course.to_vec()], None, whole * Q, step.min(whole * Q / 8.0).max(1.0));
    let mut back = steady.clone();
    back.reverse();
    let mut out = past_the_end(&back, more, step)?;
    out.reverse();
    let after = past_the_end(&steady, more, step)?;
    out.extend(steady);
    out.extend(after);
    out.dedup();
    Some(out)
}

/// The points `more` quanta on from the end of `course`, about `step` apart.
fn past_the_end(course: &[GridPoint], more: f64, step: f64) -> Option<Vec<GridPoint>> {
    let points: Vec<P> = course.iter().map(|p| [p.x as f64, p.y as f64]).collect();
    let quarter = (points.len() / 4).max(1);
    let end = *points.last()?;
    let before = |n: usize| points.get(points.len().saturating_sub(1 + n)).copied();
    // The way the curve goes at the start and at the end of its last quarter, and how far lies between.
    let way = |a: P, b: P| {
        let d = [b[0] - a[0], b[1] - a[1]];
        let l = length(d);
        (l > 0.0).then(|| [d[0] / l, d[1] / l])
    };
    let last = way(before(1)?, end)?;
    let first = before(quarter + 1).and_then(|a| way(a, before(quarter)?)).unwrap_or(last);
    let apart = before(quarter).map_or(0.0, |p| length([end[0] - p[0], end[1] - p[1]]));
    // The turn between them, from its sine: a quarter of a curve a name can stand on turns less than a right angle.
    let turned = (first[0] * last[1] - first[1] * last[0]).clamp(-1.0, 1.0) / std::f64::consts::TAU;
    let steps = (more / step).ceil().max(1.0);
    let each = more / steps;
    let turn = if apart > 0.0 { (turned / apart * each).clamp(-MOST_TURN / steps, MOST_TURN / steps) } else { 0.0 };
    let mut at = end;
    (1..=steps as u32)
        .map(|k| {
            let (sin, cos) = fantasymapcraft_base::canon::canon_sin_cos(turn * (f64::from(k) - 0.5));
            at = [at[0] + each * (last[0] * cos - last[1] * sin), at[1] + each * (last[0] * sin + last[1] * cos)];
            Some(GridPoint::new(to_grid(at[0])?, to_grid(at[1])?))
        })
        .collect()
}

/// The part of the curve through `spans` that is `long`, its middle as near to `near` as its ends
/// allow, in steps of about `step`; the whole of a shorter curve. All in quanta.
fn stretch(spans: &[Vec<GridPoint>], near: Option<GridPoint>, long: f64, step: f64) -> Vec<GridPoint> {
    let mut course: Vec<P> = spans.iter().flatten().map(|p| [p.x as f64, p.y as f64]).collect();
    course.dedup();
    // How far along the curve each of its points is.
    let mut at = 0.0;
    let mut far = vec![0.0];
    far.extend(course.windows(2).map(|w| {
        if let [a, b] = w {
            at += length([b[0] - a[0], b[1] - a[1]]);
        }
        at
    }));
    let whole = at;
    let middle = near.map_or(whole / 2.0, |n| {
        let n = [n.x as f64, n.y as f64];
        let mut best = (f64::INFINITY, whole / 2.0);
        for (w, &from) in course.windows(2).zip(&far) {
            let [a, b] = w else { continue };
            let (foot, away) = foot_on(*a, *b, n);
            if away < best.0 {
                best = (away, from + length([foot[0] - a[0], foot[1] - a[1]]));
            }
        }
        best.1
    });
    let half = (long / 2.0).min(whole / 2.0);
    let (start, end) = {
        let middle = middle.clamp(half, whole - half);
        (middle - half, middle + half)
    };
    let steps = ((end - start) / step.max(1.0)).ceil().clamp(1.0, MAX_STEPS);
    let mut out = Vec::new();
    let mut i = 0;
    for k in 0..=steps as u32 {
        let s = start + (end - start) * f64::from(k) / steps;
        while far.get(i + 1).is_some_and(|&f| f < s) {
            i += 1;
        }
        let (Some(a), Some(&from)) = (course.get(i), far.get(i)) else { break };
        let b = course.get(i + 1).unwrap_or(a);
        let l = length([b[0] - a[0], b[1] - a[1]]);
        let t = if l > 0.0 { ((s - from) / l).clamp(0.0, 1.0) } else { 0.0 };
        if let (Some(x), Some(y)) = (to_grid(a[0] + (b[0] - a[0]) * t), to_grid(a[1] + (b[1] - a[1]) * t)) {
            out.push(GridPoint::new(x, y));
        }
    }
    out.dedup();
    out
}
