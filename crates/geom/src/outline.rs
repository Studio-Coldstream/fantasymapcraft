//! The outline of a stroke: a path with a width, drawn as the region it covers ([`stroke_outline`]).
//!
//! **A union of pieces.** Each segment is a rectangle, each join and each cap a piece of its own (a triangle, a miter's kite, part of a
//! disc), every one wound the same way, and [`MultiPolygon::from_loops`] unites them. A path may cross itself, lie on itself, turn
//! back or bend tighter than its width: a point under several pieces is covered, never cancelled, so there is nothing to repair.
//!
//! **Not the engine's own stroke.** `i_overlay` 9.2.0 strokes paths in whole numbers too, tried first and set aside: it walks both sides
//! of the path and, at every join, in to the path itself and out again. Where a path runs nearly straight on, its rounded points can pass
//! each other there and leave a cut from the edge to the middle of the stroke, as its outline does to [`crate::grow()`] (#481); it clips a
//! miter past its limit where SVG cuts the corner straight, up to four half widths further out at the usual limit; and it draws nothing
//! two steps wide.
//!
//! **How near it is.** A bounded approximation. The true outline is that of the path as given, its width rounded to the grid (at least two
//! steps). Rounds are chords of a regular polygon within the tolerance, inside the true circle; each corner of a piece is rounded to the
//! grid (at most 0.71 quanta off), and so is each point where pieces cross. So the result's edge lies within the tolerance and
//! [`OUTLINE_ROUNDING`] quanta of the true one, however wide the stroke. A curve has been flattened before, within a tolerance of its own.
//!
//! The same bytes on every target: `+ − × ÷ √`, `base::canon` for the directions of rounds, and the engine's whole numbers. The turn at a
//! corner is judged in whole numbers.

use fantasymapcraft_base::canon::{canon_sin_cos, disc_vertex_count, to_grid};
use fantasymapcraft_base::{Limits, Mu, QUANTA_PER_MU};

use crate::{BooleanBudget, GeomError, GridPoint, MAX_CURVE_POINTS, MultiPolygon};

/// How far rounding to the grid may move the edge of a stroke's outline, in quanta, beside the tolerance of its rounds.
pub const OUTLINE_ROUNDING: f64 = 2.0;

/// What an open path's ends look like, as in SVG.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StrokeCap {
    /// Cut straight at the end.
    #[default]
    Butt,
    /// Cut straight half a width past the end.
    Square,
    /// Half a disc about the end.
    Round,
}

/// What the outer side of a corner looks like, as in SVG.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StrokeJoin {
    /// Cut straight from side to side.
    Bevel,
    /// The sides run on until they meet, where that point lies within `limit` half widths of the corner; else as [`StrokeJoin::Bevel`].
    /// At least 1 (SVG's usual one is 4: corners sharper than about 29° are cut straight).
    /// Compared to within a few parts in 10¹⁵; there is no largest one, but a stroke whose tip would lie outside the map's limits is refused.
    Miter { limit: f64 },
    /// Part of a disc about the corner.
    Round,
}

/// How a path is stroked.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StrokeStyle {
    /// Rounded to the grid, and at least two steps.
    pub width: Mu,
    pub cap: StrokeCap,
    pub join: StrokeJoin,
}

/// The region a stroke of `style` along `path` covers, canonical; the path runs on from its last point to its first where it is `closed`.
/// Its rounds are within `tolerance` of true circles ([the module docs](self) give the whole bound). Points repeated one after another
/// count once. A path of one point is a disc with round caps and nothing with others; an empty one is nothing.
///
/// Refused when the width or the tolerance is not finite and positive, a miter limit is not a finite number of at least 1, a point is
/// outside `limits`, or a corner of a piece is (a miter's tip far out, or any of a width past the map), a round needs more than
/// [`MAX_CURVE_POINTS`] points, the pieces have more points than `budget.max_vertices` (counted before they are made), or as [`MultiPolygon::from_loops`] refuses their union: more pairs of edges that
/// may cross, or more working memory, than `budget` allows (both before its engine runs).
pub fn stroke_outline(
    path: &[GridPoint],
    closed: bool,
    style: &StrokeStyle,
    tolerance: Mu,
    limits: &Limits,
    budget: &BooleanBudget,
) -> Result<MultiPolygon, GeomError> {
    // × 1024 is exact (a power of two).
    let width = style.width.0 * QUANTA_PER_MU as f64;
    if !(width.is_finite() && width > 0.0) {
        return Err(GeomError::InvalidWidth);
    }
    if let StrokeJoin::Miter { limit } = style.join
        && !(limit.is_finite() && limit >= 1.0)
    {
        return Err(GeomError::InvalidMiterLimit);
    }
    let t = tolerance.0 * QUANTA_PER_MU as f64;
    if !(t.is_finite() && t > 0.0) {
        return Err(GeomError::InvalidTolerance);
    }
    if path.len() > budget.max_vertices {
        return Err(GeomError::TooManyVertices { cap: budget.max_vertices });
    }
    path.iter().try_for_each(|p| p.check(limits))?;
    let radius = width.round_ties_even().max(2.0) / 2.0;
    let round = style.join == StrokeJoin::Round || style.cap == StrokeCap::Round;
    let round = if round { disc_vertex_count(radius, t, MAX_CURVE_POINTS)? } else { 0 };
    let mut pieces = Pieces { radius, round, loops: Vec::new(), points: 0, cap: budget.max_vertices, limits: *limits };

    let mut points = path.to_vec();
    points.dedup();
    while closed && points.len() > 1 && points.first() == points.last() {
        points.pop();
    }
    match points.as_slice() {
        [] => {}
        [dot] => {
            if style.cap == StrokeCap::Round {
                pieces.room(usize::try_from(round).unwrap_or(usize::MAX))?;
                let all = (0..round).map(|i| pieces.at(*dot, pieces.direction(i))).collect::<Result<_, _>>()?;
                pieces.add(all)?;
            }
        }
        points => pieces.along(points, closed, style)?,
    }
    MultiPolygon::from_loops(&pieces.loops, limits, budget)
}

/// A direction, of length 1 but for rounding.
type Direction = [f64; 2];

fn cross(a: Direction, b: Direction) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

fn back(d: Direction) -> Direction {
    [-d[0], -d[1]]
}

/// `d` turned a quarter counter-clockwise (`y` up).
fn left(d: Direction) -> Direction {
    [-d[1], d[0]]
}

/// The tangent of half the turn from `u` to `v` (not along one line), where the miter there is within `limit` half widths; `None` past it.
///
/// A miter is `1 / cos(turn / 2)` half widths long, its square `2 / (1 + cos)`. At a turn that all but goes back the cosine is -1 to the last
/// digit and `1 + cos` nothing, so what is small is taken from the cross product instead, a whole number: with `L = |u| |v|`,
/// `L² = cross² + dot²`, so `L + dot = cross² / (L - dot)`. Both sides of the comparison are products of positive numbers, right to a few
/// parts in 10¹⁵, and so is the tangent.
fn miter(u: (i128, i128), v: (i128, i128), limit: f64) -> Option<f64> {
    // Each is a difference of coordinates inside `Limits`, below 2³¹, so every product here is below 2¹²⁶.
    let (cross, dot) = ((u.0 * v.1 - u.1 * v.0).unsigned_abs() as f64, u.0 * v.0 + u.1 * v.1);
    let length = (((u.0 * u.0 + u.1 * u.1) * (v.0 * v.0 + v.1 * v.1)) as f64).sqrt();
    let (away, dot) = (dot < 0, dot.unsigned_abs() as f64);
    // `length + dot` where the turn is less than a right angle, `length - dot` where it is more: either way a sum.
    let sum = length + dot;
    let within = if away { 2.0 * length * sum <= limit * limit * (cross * cross) } else { 2.0 * length <= limit * limit * sum };
    within.then(|| if away { sum / cross } else { cross / sum })
}

/// The pieces of one stroke, each a loop wound counter-clockwise (`y` up).
struct Pieces {
    /// Half the width, in quanta.
    radius: f64,
    /// How many directions a full round goes through ([`Pieces::direction`]); 0 where there are no rounds.
    round: u32,
    loops: Vec<Vec<GridPoint>>,
    /// The points of `loops`, and the most there may be.
    points: usize,
    cap: usize,
    limits: Limits,
}

impl Pieces {
    /// Refused where `more` points beside those there are would be too many: asked before they are made.
    fn room(&self, more: usize) -> Result<(), GeomError> {
        if self.points.saturating_add(more) > self.cap { Err(GeomError::TooManyVertices { cap: self.cap }) } else { Ok(()) }
    }

    /// The point half a width times `d` from `p`, on the grid and inside the limits: `p` itself stays exact, so pieces about one point
    /// share theirs, and whatever is worked out with it is far from overflowing.
    fn at(&self, p: GridPoint, d: Direction) -> Result<GridPoint, GeomError> {
        let along = |from: i64, d: f64| to_grid(self.radius * d).and_then(|by| from.checked_add(by)).ok_or(GeomError::NotOnGrid);
        let point = GridPoint::new(along(p.x, d[0])?, along(p.y, d[1])?);
        point.check(&self.limits)?;
        Ok(point)
    }

    /// The `i`th direction rounds go through, in order from (1, 0) counter-clockwise: those of a disc's canonical polygon, the same ones
    /// for every join and cap, so a path and its reverse have the same outline. Worked out when it is asked for: a round finer than the
    /// budget is refused before it is made.
    fn direction(&self, i: u32) -> Direction {
        #[cfg(test)]
        tests::MADE.with(|made| made.set(made.get() + 1));
        let (sin, cos) = canon_sin_cos(f64::from(i) / f64::from(self.round.max(1)));
        [cos, sin]
    }

    /// Adds a piece, wound as the others are: rounding can turn one a step thin the other way, and it would then cancel what it lies on.
    fn add(&mut self, mut piece: Vec<GridPoint>) -> Result<(), GeomError> {
        self.room(piece.len())?;
        self.points += piece.len();
        // Each coordinate is inside `Limits`, below 2³⁰.
        let next = piece.iter().cycle().skip(1);
        let area = piece.iter().zip(next).fold(0i128, |sum, (a, b)| sum + i128::from(a.x) * i128::from(b.y) - i128::from(b.x) * i128::from(a.y));
        if area < 0 {
            piece.reverse();
        }
        if area != 0 {
            self.loops.push(piece);
        }
        Ok(())
    }

    /// The pieces of a path of two points or more, no two neighbours the same (nor its ends, where it is closed).
    fn along(&mut self, points: &[GridPoint], closed: bool, style: &StrokeStyle) -> Result<(), GeomError> {
        // Four for each segment at least.
        self.room((points.len() - usize::from(!closed)).saturating_mul(4))?;
        let next = points.iter().skip(1).chain(points.first().filter(|_| closed));
        // Each segment with its direction, and as the whole numbers corners are judged by.
        let segments: Vec<(GridPoint, GridPoint, Direction)> = points
            .iter()
            .zip(next)
            .map(|(&a, &b)| {
                // Exact: both are inside `Limits` (|q| < 2⁵²).
                let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
                let length = (dx * dx + dy * dy).sqrt();
                (a, b, [dx / length, dy / length])
            })
            .collect();
        for &(a, b, d) in &segments {
            let (l, r) = (left(d), back(left(d)));
            self.add(vec![self.at(a, r)?, self.at(b, r)?, self.at(b, l)?, self.at(a, l)?])?;
        }
        let around = segments.last().zip(segments.first()).filter(|_| closed);
        for (one, other) in segments.iter().zip(segments.iter().skip(1)).chain(around) {
            self.join(*one, *other, style.join)?;
        }
        if !closed && let (Some(first), Some(last)) = (segments.first(), segments.last()) {
            self.end(first.0, back(first.2), style.cap)?;
            self.end(last.1, last.2, style.cap)?;
        }
        Ok(())
    }

    /// The outer side of the corner between two segments.
    fn join(
        &mut self,
        (a, corner, d): (GridPoint, GridPoint, Direction),
        (_, b, e): (GridPoint, GridPoint, Direction),
        join: StrokeJoin,
    ) -> Result<(), GeomError> {
        let (ux, uy) = (i128::from(corner.x - a.x), i128::from(corner.y - a.y));
        let (vx, vy) = (i128::from(b.x - corner.x), i128::from(b.y - corner.y));
        let (turn, on) = (ux * vy - uy * vx, ux * vx + uy * vy);
        if turn == 0 {
            // Straight on there is no corner; straight back only a round one shows.
            return if on < 0 && join == StrokeJoin::Round { self.end(corner, d, StrokeCap::Round) } else { Ok(()) };
        }
        // Counter-clockwise from the one side to the other.
        let (from, to) = if turn > 0 { (back(left(d)), back(left(e))) } else { (left(e), left(d)) };
        match join {
            StrokeJoin::Round => self.sector(corner, from, to),
            StrokeJoin::Bevel => {
                let piece = vec![corner, self.at(corner, from)?, self.at(corner, to)?];
                self.add(piece)
            }
            StrokeJoin::Miter { limit } => {
                let mut piece = vec![corner, self.at(corner, from)?];
                if let Some(tan) = miter((ux, uy), (vx, vy), limit) {
                    // Half a width out along the middle of the turn and on by the tangent of half of it. The sum of the sides and the
                    // difference of the directions are the same the other way along.
                    let middle = |i: usize| ((from[i] + to[i]) + tan * (d[i] - e[i])) / 2.0;
                    piece.push(self.at(corner, [middle(0), middle(1)])?);
                }
                piece.push(self.at(corner, to)?);
                self.add(piece)
            }
        }
    }

    /// The cap at `p`, an end the path runs out of along `d`.
    fn end(&mut self, p: GridPoint, d: Direction, cap: StrokeCap) -> Result<(), GeomError> {
        let (r, l) = (back(left(d)), left(d));
        match cap {
            StrokeCap::Butt => Ok(()),
            StrokeCap::Square => {
                let [far_r, far_l] = [r, l].map(|side| self.at(p, [side[0] + d[0], side[1] + d[1]]));
                self.add(vec![self.at(p, r)?, far_r?, far_l?, self.at(p, l)?])
            }
            // In quarters: a sector is less than half a turn.
            StrokeCap::Round => {
                self.sector(p, r, d)?;
                self.sector(p, d, l)
            }
        }
    }

    /// The part of the disc about `p` counter-clockwise between two directions less than half a turn apart.
    fn sector(&mut self, p: GridPoint, from: Direction, to: Direction) -> Result<(), GeomError> {
        let mut piece = vec![p, self.at(p, from)?];
        let lower = |d: Direction| d[1] < 0.0 || (d[1] == 0.0 && d[0] < 0.0);
        let before = |d: Direction| match (lower(d), lower(from)) {
            (false, true) => true,
            (true, false) => false,
            _ => cross(d, from) >= 0.0,
        };
        // The first direction past `from`: they are in order.
        let (mut first, mut end) = (0, self.round);
        while first < end {
            let i = first + (end - first) / 2;
            if before(self.direction(i)) { first = i + 1 } else { end = i }
        }
        for i in 0..self.round {
            let d = self.direction((first + i) % self.round);
            if !(cross(from, d) > 0.0 && cross(d, to) > 0.0) {
                break;
            }
            // And the one that ends it.
            self.room(piece.len() + 2)?;
            piece.push(self.at(p, d)?);
        }
        piece.push(self.at(p, to)?);
        self.add(piece)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    thread_local! {
        /// How many directions of rounds this thread has worked out.
        pub(super) static MADE: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    }

    /// Fine rounds of a wide stroke, of about a million points: a budget they are past refuses them before they are made, for a dot, a cap
    /// and a join.
    #[test]
    fn rounds_past_the_budget_are_refused_before_they_are_made() {
        let point = |x: i64, y: i64| GridPoint::new(x, y);
        let line = [point(0, 0), point(9_000, 0), point(0, 1)];
        let quanta = |q: f64| Mu(q / QUANTA_PER_MU as f64);
        for (path, max_vertices) in [(&line[..1], 1), (&line[..2], 20), (&line[..], 30)] {
            for (cap, join) in [(StrokeCap::Round, StrokeJoin::Bevel), (StrokeCap::Round, StrokeJoin::Round)] {
                MADE.set(0);
                let style = StrokeStyle { width: quanta(200_000_000.0), cap, join };
                let budget = BooleanBudget { max_vertices, ..BooleanBudget::default() };
                let refused = stroke_outline(path, false, &style, quanta(0.0005), &Limits::default(), &budget);
                assert_eq!(refused, Err(GeomError::TooManyVertices { cap: max_vertices }));
                assert!(MADE.get() < 1_000, "{} directions made for {max_vertices} vertices", MADE.get());
            }
        }
    }
}
