//! A frame's corners of straight lines, joined to its lines ([`super::finish`]).
//!
//! The drawings in a slot of [`JOINED`] are made of the frame's own lines: a broad one along its edge and, for a frame of two,
//! a fine one inside it, which turn in steps or keep the corner, with small things between them. They are drawn at one
//! thickness; a frame has any, and an ornament any size. So a drawing is read ([`Joint::of`]) and made over for the frame
//! ([`Joint::symbol`]): the lines that run on into the frame's are made as thick as those and laid in line with them, the fine
//! one with what stands inside it, and are drawn by the frame itself as far as they lie on its edge ([`Joint::from`]). Nothing
//! else of a drawing changes, and one whose lines cannot be read so is no such corner: the frame's lines stop short of it.
//!
//! Measures are in the drawing's box quanta from its anchor: `u` along the lower edge, `v` up from it. The left edge is the
//! same with the two exchanged, as such a drawing is the same on both sides of its diagonal.

use std::sync::Arc;

use fantasymapcraft_base::{Limits, Mu, QUANTA_PER_MU, canon};
use fantasymapcraft_geom::{BoolOp, GridPoint, GridRect, MultiPolygon, Polygon, Ring, boolean, grow};
use fantasymapcraft_pack::{Geometry, Symbol, SymbolPart};

use super::land::budget;

/// The slots, their first words, whose drawings are joined to the frame.
const JOINED: &str = "ornament.corner.stepped";
/// How many times as thick as it is drawn a line becomes at most: past it the ornament grows instead.
const THICKER: f64 = 2.4;
/// And one that ends in the corner, closed about a square there, which has less room beside it.
const THICKER_CLOSED: f64 = 1.5;
/// How much of its thickness a line loses at most: a pen presses unevenly, and where it is thinnest it would break.
const THINNER: f64 = 0.3;
/// How thick a line made over is for the frame's: its hand-drawn edge stays within the ruled line it runs into.
const WITHIN: f64 = 0.92;
/// Where a line is measured, and where a frame of boxes begins them, as shares of the drawing's reach: a pen's stroke tapers at
/// its end.
const MEASURED: [f64; 5] = [0.6, 0.65, 0.7, 0.75, 0.8];
const CUT: f64 = 0.88;

/// The frame's lines as a corner meets them, in map quanta: how thick the outer is, and the inner, if it has one, with how far
/// its middle is from the outer's.
#[derive(Clone, Copy, Debug)]
pub(super) struct Lines {
    pub(super) outer: f64,
    pub(super) inner: Option<(f64, f64)>,
}

/// A line of a drawing that runs on into the frame's: its middle and its thickness along the edge, and how far out it leaves
/// that edge, in its middle; `None` for one that keeps to it round the corner.
#[derive(Clone, Copy, Debug)]
struct Run {
    /// Which part it is in, and which of its shapes.
    at: (usize, usize),
    middle: f64,
    thick: f64,
    turn: Option<f64>,
}

/// A drawing read as a corner of lines.
#[derive(Clone, Debug)]
pub(super) struct Joint {
    outer: Run,
    inner: Option<Run>,
    reach: f64,
}

/// Where each line of the frame begins, in map quanta from its outer edge; 0 for one that goes all round.
#[derive(Clone, Copy, Debug)]
pub(super) struct From {
    pub(super) outer: i64,
    pub(super) inner: i64,
    /// Where a frame of boxes begins them.
    pub(super) band: i64,
}

impl Joint {
    /// `symbol` read as a corner that reaches `reach`; `None` for a drawing that stands apart from the frame's lines, or whose broad
    /// line is not found: it is drawn as any other is.
    pub(super) fn of(symbol: &Symbol, reach: f64) -> Option<Joint> {
        if !symbol.slot().as_str().starts_with(JOINED) || reach <= 0.0 {
            return None;
        }
        let mut runs: Vec<Run> = shapes(symbol).filter_map(|(at, p)| run(at, p, symbol.anchor(), reach)).collect();
        runs.sort_by(|a, b| a.middle.total_cmp(&b.middle));
        let mut runs = runs.into_iter();
        let outer = runs.next().filter(|r| r.middle.abs() < r.thick)?;
        let inner = runs.next();
        Some(Joint { outer, inner, reach })
    }

    /// Whether it has a line for each of `lines`.
    pub(super) fn meets(&self, lines: Lines) -> bool {
        lines.inner.is_none() || self.inner.is_some()
    }

    /// The least scale at which its lines are thick enough for `lines` ([`THICKER`]).
    pub(super) fn least(&self, lines: Lines) -> f64 {
        lines.outer / (self.outer.thick * THICKER)
    }

    /// Where `lines` begin round it, drawn at `scale`.
    pub(super) fn from(&self, lines: Lines, scale: f64) -> Option<From> {
        let half = lines.outer / 2.0;
        let end = half + CUT * self.reach * scale;
        let begins = |run: Option<Run>, middle: f64, thick: f64| match run {
            Some(Run { turn: Some(turn), middle: own, .. }) => (half + turn * scale + middle - own * scale - thick / 2.0).clamp(1.0, end),
            Some(Run { turn: None, .. }) => 0.0,
            None => half + self.reach * scale,
        };
        let outer = begins(Some(self.outer), 0.0, lines.outer);
        let (middle, thick) = lines.inner.unwrap_or_default();
        let grid = |v: f64| canon::to_grid(v);
        Some(From { outer: grid(outer)?, inner: grid(begins(self.inner, middle, thick))?, band: grid(end)? })
    }

    /// `symbol`, whose joint this is, made over for `lines` at `scale`; `None` where it stays as it is, or cannot be made.
    pub(super) fn symbol(&self, symbol: &Symbol, lines: Lines, scale: f64) -> Option<Arc<Symbol>> {
        let outer = self.outer;
        let limits = Limits::default();
        let anchor = symbol.anchor();
        // How far the fine line moves in to be in line with the frame's, and all that stands inside it.
        let inner = self.inner.zip(lines.inner);
        let by = inner.map_or(0.0, |(run, (middle, _))| middle / scale - run.middle);
        let shift = GridPoint::new(canon::to_grid(by)?, canon::to_grid(-by)?);
        let edge = inner.map_or(0.0, |(run, _)| run.middle / 2.0);
        let closed: Vec<GridRect> = shapes(symbol)
            .filter(|&(at, _)| at != outer.at && inner.is_some_and(|(run, _)| at != run.at))
            .map(|(_, p)| p.outer().bounds())
            .filter(|b| ((b.min().x - anchor.x) as f64) < edge && ((anchor.y - b.max().y) as f64) < edge)
            .collect();
        // A run as far as it is off the edge: the rest of it is the frame's to draw.
        let steps = |shape: MultiPolygon, run: Run, turn: f64| -> Option<MultiPolygon> {
            let far = canon::to_grid(turn + 0.6 * run.thick)?;
            let within = GridRect::new(GridPoint::new(0, anchor.y.checked_sub(far)?), GridPoint::new(anchor.x.checked_add(far)?, symbol.size().y));
            boolean(&shape, &rect(within, &limits)?, BoolOp::Intersection, &limits, &budget()).ok()
        };
        let made = |at: (usize, usize), p: &Polygon| -> Option<MultiPolygon> {
            let shape = MultiPolygon::new([p.clone()]);
            let bounds = p.outer().bounds();
            if at == outer.at {
                // The frame's own line is the corner of one that keeps to its edge.
                let Some(turn) = outer.turn else { return Some(MultiPolygon::empty()) };
                return thickened(steps(shape, outer, turn)?, WITHIN * lines.outer / scale, &limits);
            }
            if let Some((run, (_, thick))) = inner.filter(|(run, _)| run.at == at) {
                let Some(turn) = run.turn else { return Some(MultiPolygon::empty()) };
                return thickened(steps(shape, run, turn)?, WITHIN * thick / scale, &limits)?.moved(shift, &limits).ok();
            }
            if closed.contains(&bounds) {
                let thick = (lines.outer / scale).min(outer.thick * THICKER_CLOSED);
                return thickened(shape, WITHIN * thick, &limits);
            }
            if closed.iter().any(|c| c.contains(bounds.min()) && c.contains(bounds.max())) {
                return Some(shape);
            }
            shape.moved(shift, &limits).ok()
        };
        let mut parts = Vec::with_capacity(symbol.parts().len());
        for (i, part) in symbol.parts().iter().enumerate() {
            let geometry = match &part.geometry {
                Geometry::Fill(region) => {
                    let mut all = Vec::new();
                    for (n, p) in region.polygons().iter().enumerate() {
                        all.extend(made((i, n), p)?.polygons().iter().cloned());
                    }
                    if all.is_empty() {
                        continue;
                    }
                    Geometry::Fill(MultiPolygon::new(all))
                }
                line => line.clone(),
            };
            parts.push(SymbolPart { geometry, ..part.clone() });
        }
        Symbol::new(symbol.info().clone(), symbol.size(), anchor, symbol.footprint().clone(), parts).ok().map(Arc::new)
    }
}

/// The filled shapes of `symbol`, by part and place in it.
fn shapes(symbol: &Symbol) -> impl Iterator<Item = ((usize, usize), &Polygon)> {
    symbol.parts().iter().enumerate().flat_map(|(i, part)| match &part.geometry {
        Geometry::Fill(region) => region.polygons().iter().enumerate().map(|(n, p)| ((i, n), p)).collect(),
        Geometry::Line(_) => Vec::new(),
    })
}

/// The line `shape` is, if it reaches as far as the drawing does along both edges.
fn run(at: (usize, usize), shape: &Polygon, anchor: GridPoint, reach: f64) -> Option<Run> {
    let bounds = shape.outer().bounds();
    if (((bounds.max().x - anchor.x).min(anchor.y - bounds.min().y)) as f64) < reach * 0.9 {
        return None;
    }
    // Where it is crossed that far out: once in and once out again.
    let mut crossed = Vec::with_capacity(MEASURED.len());
    for share in MEASURED {
        let x = anchor.x as f64 + share * reach;
        let mut at = shape.rings().flat_map(Ring::edges).filter(|(a, b)| (a.x as f64 <= x) != (b.x as f64 <= x)).map(|(a, b)| {
            let t = (x - a.x as f64) / (b.x - a.x) as f64;
            anchor.y as f64 - (a.y as f64 + t * (b.y - a.y) as f64)
        });
        let (Some(a), Some(b), None) = (at.next(), at.next(), at.next()) else { return None };
        crossed.push((a.min(b), a.max(b)));
    }
    let mean = |of: fn(&(f64, f64)) -> f64| crossed.iter().map(of).sum::<f64>() / crossed.len() as f64;
    let (middle, thick) = (mean(|c| (c.0 + c.1) / 2.0), mean(|c| c.1 - c.0));
    if thick <= 0.0 {
        return None;
    }
    // Below the diagonal, as far out as it is off the edge.
    let off = shape.outer().points().iter().map(|p| ((p.x - anchor.x) as f64, (anchor.y - p.y) as f64)).filter(|&(u, v)| u > v && v > middle + 1.5 * thick);
    let turn = off.map(|(u, _)| u).fold(f64::NEG_INFINITY, f64::max);
    Some(Run { at, middle, thick, turn: turn.is_finite().then(|| turn - thick / 2.0) })
}

/// `shape`, of lines, with them `thick` on the whole: a line's area is its length times its thickness, and it has two sides.
fn thickened(shape: MultiPolygon, thick: f64, limits: &Limits) -> Option<MultiPolygon> {
    let length = |(a, b): (GridPoint, GridPoint)| {
        let (x, y) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
        (x * x + y * y).sqrt()
    };
    let round: f64 = shape.rings().flat_map(Ring::edges).map(length).sum();
    if round <= 0.0 {
        return Some(shape);
    }
    let own = shape.twice_area() as f64 / round;
    let by = (thick - own).max(-THINNER * own);
    let half = by.abs() / 2.0;
    let widened = |shape: &MultiPolygon| grow(shape, Mu(half / QUANTA_PER_MU as f64), Mu(4.0 / QUANTA_PER_MU as f64), limits, &budget()).ok();
    if half < 1.0 {
        return Some(shape);
    }
    if by > 0.0 {
        return widened(&shape);
    }
    // What is left where all about it grows.
    let past = canon::to_grid(2.0 * half + 4.0)?;
    let b = shape.bounds()?;
    let (lo, hi) = (b.min(), b.max());
    let about = rect(GridRect::new(GridPoint::new(lo.x - past, lo.y - past), GridPoint::new(hi.x + past, hi.y + past)), limits)?;
    let cut = |a: &MultiPolygon, b: &MultiPolygon| boolean(a, b, BoolOp::Difference, limits, &budget()).ok();
    cut(&shape, &widened(&cut(&about, &shape)?)?)
}

fn rect(r: GridRect, limits: &Limits) -> Option<MultiPolygon> {
    let (a, b) = (r.min(), r.max());
    Ring::new([a, GridPoint::new(b.x, a.y), b, GridPoint::new(a.x, b.y)], limits).ok().map(|r| MultiPolygon::new([Polygon::new(r, [])]))
}
