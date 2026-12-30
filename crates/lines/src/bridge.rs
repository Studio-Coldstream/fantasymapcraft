//! Where a line crosses water, and what is built there (R6 C8, N-C-11): a street's bridges and a
//! pier's deck.
//!
//! **Wet runs.** [`wet_runs`] finds the stretches of a polyline that lie in an area of water
//! ([`Water`]: the area with its edges in a grid of cells, built once for many lines, so a line
//! reads only the edges near it): every point where it crosses an edge of the water, by arc length,
//! and between each two the middle tested in or out (even-odd over all the water's rings). Crossings
//! within a sliver of each other are one place (a crossing at a vertex, counted by both its edges).
//! A stretch along an edge, on it, is on the bank, not in the water. A run starts or ends in the
//! water only where the line starts or ends inside it: a line whose first step is on the edge goes
//! in there. Each run keeps how steeply the line meets the water's edge where it goes in and where
//! it comes out: the sine of the angle between them, 1 square across.
//!
//! **Bridges.** [`bridges`] takes the wet runs of a route's centreline, joins two separated by less
//! dry land than [`BridgeStyle::island`] (an islet is bridged over), and gives each a bridge when it
//! crosses: one that goes in and comes out, both at least as steeply as [`BridgeStyle::min_sine`],
//! no longer than [`BridgeStyle::max_span`]. A run shorter than [`BridgeStyle::min_span`] is the
//! line brushing the water's edge and gets nothing. Every other run is said in
//! [`Crossings::unbridged`], and why: the line runs along the water, ends in it, or crosses too much
//! of it. A bridge's deck is the centreline's band [`BridgeStyle::deck`] wide from
//! [`BridgeStyle::reach`] before the water to as far past it, with square ends; its parapets are the
//! deck's two sides, [`BridgeStyle::parapet`] wide, each turned out onto the bank at both ends as a
//! wing [`BridgeStyle::wing`] long; its planks, where the style has them, are thin strips square across the deck between the
//! parapets, evenly spaced from end to end ([`BridgeStyle::planks`]); its [`shadow`], worked out only where it is drawn, is the deck
//! moved by [`BridgeStyle::shadow`], on the water only. Each depends only on the line and the water,
//! so moving either moves the bridge.
//!
//! **A road over a river** ([`crossings`], a world map's): every wet run of the road's centreline
//! that goes in and comes out is a crossing (one shorter than [`BridgeStyle::min_span`] that meets a
//! bank less steeply than [`BridgeStyle::min_sine`] only brushes it, while one as short across a
//! brook is a crossing; runs closer than [`BridgeStyle::island`] are one, as a meander crossed twice
//! is). How
//! wide the river is across there is the run's length times the lesser sine of its two banks, or, where a rough bank happens to
//! lie along the road just there, twice the way from the middle of the run to the nearer bank: at
//! least [`CrossingStyle::band`], and no longer than [`BridgeStyle::max_span`], it is a bridge, as a
//! street's (and one that comes closer to another crossing than [`CrossingStyle::join`] takes it in: one bridge over both);
//! narrower, a ford: the road broken across the water ([`Ford::gap`], the strip where the
//! river shows over it, reaching past where a slanting river leaves the road's sides, so both its
//! edges are cut by the same water; a brook narrower than [`CrossingStyle::least`], or than its
//! stones need, is widened there to it) and stepping stones wholly in the water ([`Ford::stones`]),
//! as many as fit at their own spacing, from [`MIN_STONES`] to [`MAX_STONES`], a little to either
//! side of the centreline in turn. Each depends only
//! on the road and the water.
//!
//! Only `+ − × ÷ sqrt` and comparisons, in a fixed order (the crate's contract).

use fantasymapcraft_base::{Limits, Mu, QUANTA_PER_MU};
use fantasymapcraft_geom::{BoolOp, GridPoint, GridRect, MultiPolygon, Polygon, Ring, Winding, boolean, disc};

use crate::path::{self, P};
use crate::{LinesBudget, LinesError};

const Q: f64 = QUANTA_PER_MU as f64;
/// The most vertices of one round joint of a deck.
const DISC_POINTS: u32 = 256;
/// Stretches shorter than this, in quanta, are where two crossings meet: no stretch at all.
const SLIVER: f64 = 0.5;

/// A stretch of a polyline in water, by arc length from its first point, in quanta.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Run {
    pub from: f64,
    pub to: f64,
    /// The sine of the angle at which the line goes into the water: `None` where it starts in it.
    pub enter: Option<f64>,
    /// The same where it comes out: `None` where it ends in the water.
    pub leave: Option<f64>,
}

/// A polyline's wet runs, in order, and its whole length in quanta.
#[derive(Clone, Debug, PartialEq)]
pub struct Wet {
    pub length: f64,
    pub runs: Vec<Run>,
    /// The water's edges read to find them: what it cost, for a caller's budget.
    pub read: u64,
}

/// The polyline through `steps` as `f64` points, repeated points left out, with the arc length at
/// each.
struct Line {
    pts: Vec<P>,
    at: Vec<f64>,
}

impl Line {
    fn new(steps: &[GridPoint]) -> Result<Line, LinesError> {
        let pts = path::distinct(steps.iter().map(|&p| path::of(p)));
        if pts.len() < 2 {
            return Err(LinesError::TooFewSteps);
        }
        let mut at = Vec::with_capacity(pts.len());
        let mut s = 0.0;
        at.push(s);
        for w in pts.windows(2) {
            s += path::len(path::sub(w[1], w[0]));
            at.push(s);
        }
        Ok(Line { pts, at })
    }

    fn length(&self) -> f64 {
        self.at.last().copied().unwrap_or(0.0)
    }

    /// The segment `s` falls in: the index of its first point.
    fn segment(&self, s: f64) -> usize {
        let i = self.at.partition_point(|&a| a <= s);
        i.saturating_sub(1).min(self.pts.len().saturating_sub(2))
    }

    /// The point at arc length `s` and the unit direction there.
    fn at(&self, s: f64) -> (P, P) {
        let i = self.segment(s);
        let (a, b) = (self.pts[i], self.pts[i + 1]);
        let l = self.at[i + 1] - self.at[i];
        let t = if l > 0.0 { ((s - self.at[i]) / l).clamp(0.0, 1.0) } else { 0.0 };
        (path::add(a, path::scale(path::sub(b, a), t)), path::unit(path::sub(b, a)).unwrap_or([1.0, 0.0]))
    }

    /// The vertices strictly between arc lengths `from` and `to`, found by the arc lengths' order,
    /// so a stretch costs its own length, not the line's.
    fn between(&self, from: f64, to: f64) -> std::ops::Range<usize> {
        let first = self.at.partition_point(|&a| a <= from);
        let end = self.at.partition_point(|&a| a < to).max(first);
        first..end
    }

    /// The points from arc length `from` to `to`: both ends and the vertices between.
    fn stretch(&self, from: f64, to: f64) -> Vec<P> {
        let mut out = vec![self.at(from).0];
        out.extend(self.pts.get(self.between(from, to)).unwrap_or_default());
        out.push(self.at(to).0);
        path::distinct(out)
    }

    /// How many points [`Line::stretch`] gives at most from `from` to `to`.
    fn count(&self, from: f64, to: f64) -> usize {
        self.between(from, to).len() + 2
    }
}

fn cross(a: P, b: P) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

/// The most cells of a [`Water`]'s grid along one side.
const MAX_SIDE_CELLS: f64 = 1024.0;

/// An area of water ready for [`wet_runs`] and [`bridges`]: the area, and its edges in a grid of
/// cells about as many as the edges, each edge in the cells it passes through, so a line reads only
/// the edges near it and a point's in-or-out test only the edges in its row of cells to its right.
/// Built once for many lines.
#[derive(Clone, Debug)]
pub struct Water {
    area: MultiPolygon,
    /// Each polygon's bounds and its points, so a crossing reads only the water near it.
    parts: Vec<(GridRect, u64)>,
    edges: Vec<(P, P)>,
    origin: P,
    cell: f64,
    cols: usize,
    rows: usize,
    /// Each cell's edges, by index into `edges`, row by row.
    cells: Vec<Vec<u32>>,
}

impl Water {
    /// `area`'s edges, indexed. Refused for more edges than the boolean budget's segments.
    pub fn new(area: MultiPolygon, budget: &LinesBudget) -> Result<Water, LinesError> {
        let mut edges = Vec::new();
        for r in area.rings() {
            let pts = r.points();
            for (i, &a) in pts.iter().enumerate() {
                let b = pts[(i + 1) % pts.len()];
                edges.push((path::of(a), path::of(b)));
            }
        }
        let max = budget.boolean.max_segment_pairs;
        if edges.len() > max || u32::try_from(edges.len()).is_err() {
            return Err(LinesError::Crossings { max });
        }
        let Some(bounds) = area.bounds() else {
            return Ok(Water { area, parts: Vec::new(), edges, origin: [0.0, 0.0], cell: 1.0, cols: 0, rows: 0, cells: Vec::new() });
        };
        let (lo, hi) = (path::of(bounds.min()), path::of(bounds.max()));
        let (w, h) = ((hi[0] - lo[0]).max(1.0), (hi[1] - lo[1]).max(1.0));
        let n = edges.len().max(1) as f64;
        let cell = (w * h / n).sqrt().max(w / MAX_SIDE_CELLS).max(h / MAX_SIDE_CELLS).max(1.0);
        let (cols, rows) = ((w / cell).floor() as usize + 1, (h / cell).floor() as usize + 1);
        let points = |p: &Polygon| std::iter::once(p.outer()).chain(p.holes()).map(|r| r.points().len() as u64).sum::<u64>();
        let parts = area.polygons().iter().map(|p| (p.outer().bounds(), points(p))).collect();
        let mut water = Water { area, parts, edges: Vec::new(), origin: lo, cell, cols, rows, cells: vec![Vec::new(); cols * rows] };
        for (i, &(a, b)) in edges.iter().enumerate() {
            let mut put = Vec::new();
            water.cells_along(a, b, &mut put);
            for c in put {
                water.cells[c].push(i as u32);
            }
        }
        water.edges = edges;
        Ok(water)
    }

    /// The area of water.
    pub fn area(&self) -> &MultiPolygon {
        &self.area
    }

    /// The water's polygons whose bounds meet `rect`, and how many points they hold: what a
    /// boolean against the water there reads.
    fn near(&self, rect: Option<GridRect>) -> (MultiPolygon, u64) {
        let Some(rect) = rect else { return (MultiPolygon::empty(), 0) };
        let mut points = 0u64;
        let mut polygons = Vec::new();
        for (polygon, (bounds, n)) in self.area.polygons().iter().zip(&self.parts) {
            if bounds.intersects(&rect) {
                points = points.saturating_add(*n);
                polygons.push(polygon.clone());
            }
        }
        (MultiPolygon::new(polygons), points)
    }

    pub fn is_empty(&self) -> bool {
        self.edges.is_empty()
    }

    fn col(&self, x: f64) -> usize {
        (((x - self.origin[0]) / self.cell).floor().max(0.0) as usize).min(self.cols.saturating_sub(1))
    }

    fn row(&self, y: f64) -> usize {
        (((y - self.origin[1]) / self.cell).floor().max(0.0) as usize).min(self.rows.saturating_sub(1))
    }

    /// The cells the segment `a`–`b` passes through, a quantum either side, clamped to the grid.
    fn cells_along(&self, a: P, b: P, out: &mut Vec<usize>) {
        if self.cols == 0 {
            return;
        }
        let (y_lo, y_hi) = (a[1].min(b[1]), a[1].max(b[1]));
        let x_at = |y: f64| if a[1] == b[1] { a[0] } else { a[0] + (y - a[1]) * (b[0] - a[0]) / (b[1] - a[1]) };
        for r in self.row(y_lo - 1.0)..=self.row(y_hi + 1.0) {
            let band = (self.origin[1] + r as f64 * self.cell, self.origin[1] + (r + 1) as f64 * self.cell);
            let (y0, y1) = (band.0.max(y_lo).min(y_hi), band.1.min(y_hi).max(y_lo));
            let (x0, x1) = if a[1] == b[1] { (a[0].min(b[0]), a[0].max(b[0])) } else { (x_at(y0).min(x_at(y1)), x_at(y0).max(x_at(y1))) };
            for c in self.col(x0 - 1.0)..=self.col(x1 + 1.0) {
                out.push(r * self.cols + c);
            }
        }
    }

    /// The edges in `cells`, each once, in order.
    fn edges_in(&self, cells: &[usize], out: &mut Vec<u32>) {
        out.clear();
        for &c in cells {
            out.extend_from_slice(&self.cells[c]);
        }
        out.sort_unstable();
        out.dedup();
    }

    /// Whether `p` is in the water (even-odd), reading the edges of its row of cells to its right;
    /// `read` counts them.
    fn inside(&self, p: P, read: &mut u64) -> bool {
        if self.cols == 0 {
            return false;
        }
        let r = self.row(p[1]);
        let cells: Vec<usize> = (self.col(p[0] - 1.0)..self.cols).map(|c| r * self.cols + c).collect();
        let mut near = Vec::new();
        self.edges_in(&cells, &mut near);
        *read = read.saturating_add(near.len() as u64);
        let mut odd = false;
        for &i in &near {
            let (c, d) = self.edges[i as usize];
            if (c[1] > p[1]) != (d[1] > p[1]) {
                let x = c[0] + (p[1] - c[1]) * (d[0] - c[0]) / (d[1] - c[1]);
                if p[0] < x {
                    odd = !odd;
                }
            }
        }
        odd
    }

    /// How far `p` is from the nearest edge of the water, `most` at most.
    fn to_bank(&self, p: P, most: f64, read: &mut u64) -> f64 {
        if self.cols == 0 {
            return most;
        }
        let (mut cells, mut near) = (Vec::new(), Vec::new());
        for r in self.row(p[1] - most)..=self.row(p[1] + most) {
            cells.extend((self.col(p[0] - most)..=self.col(p[0] + most)).map(|c| r * self.cols + c));
        }
        self.edges_in(&cells, &mut near);
        *read = read.saturating_add(near.len() as u64);
        near.iter().fold(most, |least, &i| {
            let (c, d) = self.edges[i as usize];
            let (cd, cp) = (path::sub(d, c), path::sub(p, c));
            let l = cd[0] * cd[0] + cd[1] * cd[1];
            let t = if l > 0.0 { ((cp[0] * cd[0] + cp[1] * cd[1]) / l).clamp(0.0, 1.0) } else { 0.0 };
            least.min(path::len(path::sub(cp, path::scale(cd, t))))
        })
    }

    /// Whether `p` lies on an edge of the water, within half a quantum.
    fn on_edge(&self, p: P, read: &mut u64) -> bool {
        if self.cols == 0 {
            return false;
        }
        let mut cells = Vec::new();
        self.cells_along(p, p, &mut cells);
        let mut near = Vec::new();
        self.edges_in(&cells, &mut near);
        *read = read.saturating_add(near.len() as u64);
        near.iter().any(|&i| {
            let (c, d) = self.edges[i as usize];
            let cd = path::sub(d, c);
            let l = path::len(cd);
            let along = (p[0] - c[0]) * cd[0] + (p[1] - c[1]) * cd[1];
            l > 0.0 && (cross(cd, path::sub(p, c)) / l).abs() <= SLIVER && along >= -SLIVER * l && along <= l * l + SLIVER * l
        })
    }
}

/// The stretches of the polyline through `steps` that lie in `water`. A line of fewer than two
/// distinct steps has none. A stretch along the water's edge, on it, is on the bank: not in the
/// water. Where the line's first or last step is on the edge, it goes in or comes out there (a
/// street from a quay's edge, say): only where it starts or ends inside does the run start or end in
/// the water. Refused for more than the budget's steps, or for more pairs of a segment and an edge
/// near it, and edges read for the in-or-out tests, than the boolean budget's segment pairs.
pub fn wet_runs(steps: &[GridPoint], water: &Water, budget: &LinesBudget) -> Result<Wet, LinesError> {
    wet_runs_metered(steps, budget.steps(), water, budget, &mut |_| true)
}

/// [`wet_runs`] of a polyline of at most `most` points, each edge read charged to `meter` as it is
/// read (a segment's near edges before they are tested): stopped with [`LinesError::Stopped`]
/// when it says no.
fn wet_runs_metered(steps: &[GridPoint], most: usize, water: &Water, budget: &LinesBudget, meter: &mut dyn FnMut(u64) -> bool) -> Result<Wet, LinesError> {
    if steps.len() > most {
        return Err(LinesError::TooManySteps { got: steps.len(), max: most });
    }
    let Ok(line) = Line::new(steps) else { return Ok(Wet { length: 0.0, runs: Vec::new(), read: 0 }) };
    let length = line.length();
    let max = budget.boolean.max_segment_pairs;
    let mut read = 0u64;
    let over = |read: u64| read > max as u64;
    // Where the line crosses an edge, how steeply, and the edge's direction.
    let mut cuts: Vec<(f64, f64, P)> = Vec::new();
    let (mut cells, mut near) = (Vec::new(), Vec::new());
    for (i, w) in line.pts.windows(2).enumerate() {
        let (a, b) = (w[0], w[1]);
        cells.clear();
        water.cells_along(a, b, &mut cells);
        water.edges_in(&cells, &mut near);
        read = read.saturating_add(near.len() as u64);
        if over(read) {
            return Err(LinesError::Crossings { max });
        }
        if !meter(near.len() as u64 + 1) {
            return Err(LinesError::Stopped);
        }
        let ab = path::sub(b, a);
        let l = line.at[i + 1] - line.at[i];
        for &e in &near {
            let (c, d) = water.edges[e as usize];
            let cd = path::sub(d, c);
            let den = cross(ab, cd);
            if den == 0.0 {
                continue;
            }
            let ac = path::sub(c, a);
            let t = cross(ac, cd) / den;
            let u = cross(ac, ab) / den;
            if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u) {
                let sine = (den / (l * path::len(cd))).abs().min(1.0);
                cuts.push((line.at[i] + t * l, sine, path::unit(cd).unwrap_or([1.0, 0.0])));
            }
        }
    }
    cuts.sort_by(|x, y| x.0.total_cmp(&y.0).then(y.1.total_cmp(&x.1)));
    // The bounds of the stretches: the line's ends (no cut: `None`) and its cuts. Cuts within a
    // sliver of each other are one place (a crossing at a vertex of the water, counted by both its
    // edges), the steeper kept; a cut at an end of the line is that end, a real one.
    let mut bounds: Vec<(f64, Option<(f64, P)>)> = vec![(0.0, None)];
    for &(s, sine, edge) in &cuts {
        let s = s.clamp(0.0, length);
        match bounds.last_mut() {
            Some(last) if s - last.0 < SLIVER => match last.1 {
                None => last.1 = Some((sine, edge)),
                Some((was, _)) if sine > was => last.1 = Some((sine, edge)),
                Some(_) => {}
            },
            _ => bounds.push((s, Some((sine, edge)))),
        }
    }
    match bounds.last() {
        Some(&(s, Some(_))) if length - s < SLIVER => {
            if let Some(last) = bounds.last_mut() {
                last.0 = length;
            }
        }
        _ => bounds.push((length, None)),
    }
    // The stretches between them, each in the water or not by its middle.
    type Raw = (f64, f64, Option<(f64, P)>, Option<(f64, P)>);
    let mut runs: Vec<Raw> = Vec::new();
    for k in 0..bounds.len().saturating_sub(1) {
        let ((s0, e0), (s1, e1)) = (bounds[k], bounds[k + 1]);
        let mid = line.at((s0 + s1) / 2.0).0;
        let was = read;
        let wet = s1 - s0 >= SLIVER && water.inside(mid, &mut read) && !water.on_edge(mid, &mut read);
        if over(read) {
            return Err(LinesError::Crossings { max });
        }
        if !meter(read - was + 1) {
            return Err(LinesError::Stopped);
        }
        if !wet {
            continue;
        }
        match runs.last_mut() {
            // Joined where the line touches the edge from inside the water.
            Some(r) if s0 - r.1 < SLIVER => {
                r.1 = s1;
                r.3 = e1;
            }
            _ => runs.push((s0, s1, e0, e1)),
        }
    }
    // How steeply each run meets the edge: where it crosses it, and as a whole, from where it goes
    // in to where it comes out (a line that dips in and runs on along the water meets it steeply
    // only where it dips).
    let runs = runs
        .into_iter()
        .map(|(from, to, enter, leave)| {
            let chord = path::unit(path::sub(line.at(to).0, line.at(from).0));
            let steep = |e: Option<(f64, P)>| e.map(|(sine, edge)| chord.map_or(sine, |c| sine.min(cross(c, edge).abs())));
            Run { from, to, enter: steep(enter), leave: steep(leave) }
        })
        .collect();
    Ok(Wet { length, runs, read })
}

/// The band `width` wide along the polyline through `steps` from arc length `from` to `to`
/// (quanta), with square ends and round joints between.
pub fn strip(steps: &[GridPoint], from: f64, to: f64, width: Mu, limits: &Limits, budget: &LinesBudget) -> Result<MultiPolygon, LinesError> {
    let line = Line::new(steps)?;
    band(&line, from, to, width, limits, budget)
}

/// All within half of `width` of the polyline through `steps`, its ends square to its first and last pieces: unlike
/// [`strip`], nothing is cut from it, so a line that turns back over itself keeps all of it, and it may be of any width.
pub fn swath(steps: &[GridPoint], width: Mu, limits: &Limits, budget: &LinesBudget) -> Result<MultiPolygon, LinesError> {
    crate::error::within("width", width.0, crate::route::MIN_WIDTH_MU, f64::MAX)?;
    let line = Line::new(steps)?;
    // A wide one's joints need be no finer, for their size.
    let budget = LinesBudget { tolerance: Mu(budget.tolerance.0.max(width.0 / 2000.0)), ..*budget };
    pieces(&line.stretch(0.0, line.length()), width, limits, &budget)
}

/// A rectangle along each piece of `pts` and a disc at each joint between, as one area.
fn pieces(pts: &[P], width: Mu, limits: &Limits, budget: &LinesBudget) -> Result<MultiPolygon, LinesError> {
    let half = width.0 * Q / 2.0;
    let mut rings = Vec::with_capacity(2 * pts.len());
    for w in pts.windows(2) {
        rings.push(crate::route::rect(w[0], w[1], half, limits)?);
    }
    for &p in pts.iter().skip(1).take(pts.len().saturating_sub(2)) {
        rings.push(disc(path::grid(p, limits)?, Mu(width.0 / 2.0), budget.tolerance, DISC_POINTS, limits)?.with_winding(Winding::CounterClockwise));
    }
    Ok(MultiPolygon::from_loops(&rings, limits, &budget.boolean)?)
}

fn band(line: &Line, from: f64, to: f64, width: Mu, limits: &Limits, budget: &LinesBudget) -> Result<MultiPolygon, LinesError> {
    crate::error::within("width", width.0, crate::route::MIN_WIDTH_MU, crate::route::MAX_WIDTH_MU)?;
    let (from, to) = (from.clamp(0.0, line.length()), to.clamp(0.0, line.length()));
    if to - from < SLIVER {
        return Ok(MultiPolygon::empty());
    }
    let pts = line.stretch(from, to);
    let half = width.0 * Q / 2.0;
    let band = pieces(&pts, width, limits, budget)?;
    if pts.len() < 3 {
        return Ok(band);
    }
    // Square ends: a turn's disc or piece next to an end would round it off or stick out past the
    // end. Each end is cut square to the way the band runs into it, the chord over its last
    // stretch (twice its width, or half the band if shorter), not to the line's direction at the
    // end point alone: a road that turns just by an end would otherwise have the cut laid across
    // the band behind it.
    let reach = (half * 4.0).min((to - from) / 2.0);
    let mut ends = Vec::with_capacity(2);
    for (s, out) in [(from, -1.0), (to, 1.0)] {
        let (at, dir) = line.at(s);
        let chord = path::unit(path::sub(at, line.at(s - out * reach).0)).unwrap_or(path::scale(dir, out));
        let beyond = path::add(at, path::scale(chord, half * 2.0));
        ends.push(crate::route::rect(at, beyond, half * 2.0, limits)?);
    }
    let ends = MultiPolygon::from_loops(&ends, limits, &budget.boolean)?;
    Ok(boolean(&band, &ends, BoolOp::Difference, limits, &budget.boolean)?)
}

/// How a bridge is built, in map units but for the sine.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BridgeStyle {
    /// The deck's whole width, its parapets' included.
    pub deck: Mu,
    /// How wide each parapet is.
    pub parapet: Mu,
    /// How far the deck reaches onto the land past each bank.
    pub reach: Mu,
    /// How long each parapet's wing is, turned out at each end.
    pub wing: Mu,
    /// A shorter wet run is the line brushing the water's edge: no bridge.
    pub min_span: Mu,
    /// A longer one is not bridged.
    pub max_span: Mu,
    /// The least sine of the angle at which the line meets the water's edge, going in and coming
    /// out, for a bridge: below it the line runs along the water.
    pub min_sine: f64,
    /// Dry land narrower than this between two wet runs is bridged over.
    pub island: Mu,
    /// How far the shadow falls from the deck, across and down.
    pub shadow: [Mu; 2],
    /// The planks of a wooden deck, `None` for one without: how far apart they lie at most, and how wide each is drawn.
    pub planks: Option<[Mu; 2]>,
}

/// The most planks one bridge is drawn with: past it they lie further apart.
pub const MAX_PLANKS: usize = 200;

/// One bridge.
#[derive(Clone, Debug, PartialEq)]
pub struct Bridge {
    /// Where it leaves each bank, on the centreline, in quanta along it.
    pub from: f64,
    pub to: f64,
    pub deck: MultiPolygon,
    pub parapets: MultiPolygon,
    /// Empty for a style without planks.
    pub planks: MultiPolygon,
}

/// Why a wet run has no bridge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unbridged {
    /// The line meets the water's edge too obliquely: it runs along the water, not across it.
    Along,
    /// The line starts or ends in the water.
    Ends,
    /// The water it crosses is wider than a bridge spans.
    TooLong,
}

/// A line's bridges, and the wet runs that have none, with where each starts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Crossings {
    pub bridges: Vec<Bridge>,
    pub unbridged: Vec<(Unbridged, GridPoint)>,
    /// The water's edges read ([`Wet::read`]).
    pub read: u64,
}

impl BridgeStyle {
    fn check(&self) -> Result<(), LinesError> {
        use crate::error::within;
        within("deck", self.deck.0, crate::route::MIN_WIDTH_MU, crate::route::MAX_WIDTH_MU)?;
        within("parapet", self.parapet.0, crate::route::MIN_WIDTH_MU, self.deck.0 / 2.0)?;
        within("reach", self.reach.0, 0.0, crate::route::MAX_WIDTH_MU)?;
        within("wing", self.wing.0, 0.0, crate::route::MAX_WIDTH_MU)?;
        within("min_span", self.min_span.0, 0.0, self.max_span.0)?;
        within("max_span", self.max_span.0, 0.0, crate::route::MAX_DASH_MU)?;
        within("min_sine", self.min_sine, 0.0, 1.0)?;
        within("island", self.island.0, 0.0, crate::route::MAX_DASH_MU)?;
        within("shadow", self.shadow[0].0, -crate::route::MAX_WIDTH_MU, crate::route::MAX_WIDTH_MU)?;
        within("shadow", self.shadow[1].0, -crate::route::MAX_WIDTH_MU, crate::route::MAX_WIDTH_MU)?;
        if let Some([gap, width]) = self.planks {
            within("planks", width.0, crate::route::MIN_WIDTH_MU, crate::route::MAX_WIDTH_MU)?;
            within("planks", gap.0, width.0, crate::route::MAX_DASH_MU)?;
        }
        Ok(())
    }

    /// Into how many stretches planks part a deck `long` quanta from end to end, one plank fewer than that: 0 for a style
    /// without planks, or one whose parapets leave no room for them between.
    fn planks_over(&self, long: f64) -> usize {
        match self.planks {
            Some([gap, _]) if long > SLIVER && self.deck.0 - 2.0 * self.parapet.0 >= crate::route::MIN_WIDTH_MU => {
                ((long / (gap.0 * Q)).ceil() as usize).clamp(1, MAX_PLANKS)
            }
            _ => 0,
        }
    }
}

/// The bridges of the line through `steps` (a route's centreline, flattened) over `water`, as the
/// [module](self) docs say; none for a line of fewer than two distinct steps. Refused as
/// [`wet_runs`] and [`strip`] are, for a style out of range, and for a boolean over its budget.
pub fn bridges(steps: &[GridPoint], water: &Water, style: &BridgeStyle, limits: &Limits, budget: &LinesBudget) -> Result<Crossings, LinesError> {
    style.check()?;
    let wet = wet_runs(steps, water, budget)?;
    let Ok(line) = Line::new(steps) else { return Ok(Crossings::default()) };
    // Runs with an islet between them are one.
    let mut runs: Vec<Run> = Vec::new();
    for r in wet.runs {
        match runs.last_mut() {
            Some(last) if r.from - last.to < style.island.0 * Q => {
                last.to = r.to;
                last.leave = r.leave;
            }
            _ => runs.push(r),
        }
    }
    let mut out = Crossings { read: wet.read, ..Crossings::default() };
    for r in runs {
        let span = r.to - r.from;
        if span < style.min_span.0 * Q {
            continue;
        }
        let why = match (r.enter, r.leave) {
            (None, _) | (_, None) => Some(Unbridged::Ends),
            (Some(a), Some(b)) if a < style.min_sine || b < style.min_sine => Some(Unbridged::Along),
            _ if span > style.max_span.0 * Q => Some(Unbridged::TooLong),
            _ => None,
        };
        if let Some(why) = why {
            let at = if r.enter.is_none() { r.to } else { r.from };
            out.unbridged.push((why, path::grid(line.at(at).0, limits)?));
            continue;
        }
        out.bridges.push(bridge(&line, &r, style, limits, budget)?);
    }
    Ok(out)
}

fn bridge(line: &Line, r: &Run, style: &BridgeStyle, limits: &Limits, budget: &LinesBudget) -> Result<Bridge, LinesError> {
    let (from, to) = ((r.from - style.reach.0 * Q).max(0.0), (r.to + style.reach.0 * Q).min(line.length()));
    let deck = band(line, from, to, style.deck, limits, budget)?;
    // At least the narrowest band: a parapet half the deck leaves none, and rounding may leave
    // a hair less than the least.
    let inner = band(line, from, to, Mu((style.deck.0 - 2.0 * style.parapet.0).max(crate::route::MIN_WIDTH_MU)), limits, budget)?;
    let sides = boolean(&deck, &inner, BoolOp::Difference, limits, &budget.boolean)?;
    // The wings: from each parapet's end, turned out from the deck and back from the water; only
    // where the road runs on straight for a wing's length past the deck's end, so a wing never
    // lies across a road that turns there.
    let (half, p) = (style.deck.0 * Q / 2.0, style.parapet.0 * Q);
    let mut wings = Vec::new();
    if style.wing.0 > 0.0 {
        let wing = style.wing.0 * Q;
        for (s, back) in [(from, -1.0), (to, 1.0)] {
            let (at, dir) = line.at(s);
            let past = s + back * wing;
            if past < 0.0 || past > line.length() || path::dot(dir, line.at(past).1) < STRAIGHT {
                continue;
            }
            let n = path::left(dir);
            for side in [-1.0, 1.0] {
                let corner = path::add(at, path::scale(n, side * (half - p / 2.0)));
                let Some(out) = path::unit(path::add(path::scale(dir, back), path::scale(n, side))) else { continue };
                let end = path::add(corner, path::scale(out, style.wing.0 * Q));
                wings.push(crate::route::rect(corner, end, p / 2.0, limits)?);
            }
        }
    }
    let parapets = if wings.is_empty() {
        sides
    } else {
        let wings = MultiPolygon::from_loops(&wings, limits, &budget.boolean)?;
        boolean(&sides, &wings, BoolOp::Union, limits, &budget.boolean)?
    };
    let n = style.planks_over(to - from);
    let planks = match style.planks {
        Some([_, width]) if n > 1 => {
            let mut strips = Vec::with_capacity(n);
            for i in 1..n {
                let (at, dir) = line.at(from + (to - from) * i as f64 / n as f64);
                let across = path::scale(path::left(dir), half - p);
                strips.push(crate::route::rect(path::sub(at, across), path::add(at, across), width.0 * Q / 2.0, limits)?);
            }
            // On a deck that bends a strip can reach past its outer edge.
            boolean(&MultiPolygon::from_loops(&strips, limits, &budget.boolean)?, &deck, BoolOp::Intersection, limits, &budget.boolean)?
        }
        _ => MultiPolygon::empty(),
    };
    Ok(Bridge { from: r.from, to: r.to, deck, parapets, planks })
}

/// The most stones of one ford.
pub const MAX_STONES: usize = 9;
/// The fewest stones of one ford: a brook's.
pub const MIN_STONES: usize = 2;
/// How far to the side of the centreline a ford's stones step, in turn, in radii.
const STONE_SIDE: f64 = 0.3;

/// The least cosine between a road's direction at a bridge's end and a wing's length past it for
/// the wing to be drawn: about 15°.
const STRAIGHT: f64 = 0.966;
/// The least sine a ford's reach past the river is worked out at: a shallower crossing reaches as
/// far as this one.
const LEAST_FORD_SINE: f64 = 0.3;
/// What building one crossing is charged per point of the road it follows (its bands, their
/// booleans, a ford's widened water and stones).
const BUILD_UNITS: u64 = 64;
/// A ford's stones' spacing, in radii: the water shows between them.
const STONE_SPACING: f64 = 2.8;

/// How a road crosses a river (see the [module](self) docs): a bridge as [`BridgeStyle`] says (its
/// sine is not read), where the river is at least `band` wide across, otherwise a ford.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CrossingStyle {
    pub bridge: BridgeStyle,
    /// The narrowest river a bridge crosses.
    pub band: Mu,
    /// Less dry land than this between a bridge and the next crossing is bridged over with it: as much as the decks and
    /// wings of two would lie over each other on. At least [`BridgeStyle::island`], which joins any two.
    pub join: Mu,
    /// How wide the road is broken at a ford: wider than its widest band.
    pub gap: Mu,
    /// How far past each bank the road is broken at a ford.
    pub margin: Mu,
    /// A ford's stones' greatest radius.
    pub stone: Mu,
    /// The narrowest a ford's water is drawn across: a brook narrower is widened there to this.
    pub least: Mu,
    /// How wide a river's banks are drawn: [`Ford::water`] reaches this far past the gap.
    pub bank: Mu,
}

impl CrossingStyle {
    fn check(&self) -> Result<(), LinesError> {
        use crate::error::within;
        self.bridge.check()?;
        within("band", self.band.0, 0.0, crate::route::MAX_DASH_MU)?;
        within("join", self.join.0, 0.0, crate::route::MAX_DASH_MU)?;
        within("gap", self.gap.0, crate::route::MIN_WIDTH_MU, crate::route::MAX_WIDTH_MU)?;
        within("margin", self.margin.0, 0.0, crate::route::MAX_WIDTH_MU)?;
        within("stone", self.stone.0, crate::route::MIN_WIDTH_MU, crate::route::MAX_WIDTH_MU)?;
        within("least", self.least.0, 0.0, crate::route::MAX_WIDTH_MU)?;
        within("bank", self.bank.0, 0.0, crate::route::MAX_WIDTH_MU)?;
        Ok(())
    }
}

/// A ford: where the road is broken across the river, and its stones.
#[derive(Clone, Debug, PartialEq)]
pub struct Ford {
    /// Where it leaves each bank, on the centreline, in quanta along it.
    pub from: f64,
    pub to: f64,
    /// The strip of the road the river shows over.
    pub gap: MultiPolygon,
    /// The water there: the river (widened to [`CrossingStyle::least`] across where narrower)
    /// within the gap grown by [`CrossingStyle::bank`] all round, so its edge, drawn as banks
    /// within the gap, is only the river's own. The gap reaches past where the river leaves the
    /// road's sides, so both of the road's edges are cut by the same water.
    pub water: MultiPolygon,
    pub stones: MultiPolygon,
}

/// A road's crossings of a river: its bridges and fords, in order along it, each once.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RoadCrossings {
    pub bridges: Vec<Bridge>,
    pub fords: Vec<Ford>,
    /// The water's edges read ([`Wet::read`]).
    pub read: u64,
}

impl RoadCrossings {
    /// How many crossings there are.
    pub fn len(&self) -> usize {
        self.bridges.len() + self.fords.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// How many times as long as the river is wide a road may be in the water where the banks at its ends do not say that it crosses:
/// longer, it runs along it.
const ALONG: f64 = 3.0;

/// The crossings of the road through `steps` (its centreline, flattened: up to the budget's
/// samples, where [`bridges`] takes up to its steps) over the rivers `water`, as the [module](self)
/// docs say. Every edge read and every crossing built is charged to `meter` before the work, which
/// stops with [`LinesError::Stopped`] when it says no (out of work, or cancelled). Refused as
/// [`bridges`] is, and for a style out of range.
pub fn crossings(
    steps: &[GridPoint],
    water: &Water,
    style: &CrossingStyle,
    limits: &Limits,
    budget: &LinesBudget,
    meter: &mut dyn FnMut(u64) -> bool,
) -> Result<RoadCrossings, LinesError> {
    style.check()?;
    // A road's centreline is its flattened curve: up to the budget's samples, not its stored steps.
    let wet = wet_runs_metered(steps, budget.max_samples, water, budget, meter)?;
    let Ok(line) = Line::new(steps) else { return Ok(RoadCrossings::default()) };
    let mut runs: Vec<Run> = Vec::new();
    for r in wet.runs {
        match runs.last_mut() {
            Some(last) if r.from - last.to < style.bridge.island.0 * Q => {
                last.to = r.to;
                last.leave = r.leave;
            }
            _ => runs.push(r),
        }
    }
    let mut out = RoadCrossings { read: wet.read, ..RoadCrossings::default() };
    // Each crossing, and whether a bridge.
    let mut found: Vec<(Run, bool)> = Vec::new();
    for r in runs {
        let span = r.to - r.from;
        let (Some(enter), Some(leave)) = (r.enter, r.leave) else { continue };
        // A short run at a shallow angle brushes the bank; one as short across a brook is a crossing.
        if span < style.bridge.min_span.0 * Q && enter.min(leave) < style.bridge.min_sine {
            continue;
        }
        let mut wide = span * enter.min(leave) >= style.band.0 * Q;
        if !wide && span >= style.band.0 * Q {
            // A rough bank may lie along the road just where it is crossed, however wide the river: then how far the middle of the
            // crossing is from either bank says how wide it is, but for a road that runs on along the water.
            let mut near = 0;
            let across = 2.0 * water.to_bank(line.at((r.from + r.to) / 2.0).0, span / 2.0, &mut near);
            out.read = out.read.saturating_add(near);
            if !meter(near + 1) {
                return Err(LinesError::Stopped);
            }
            wide = across >= style.band.0 * Q && span <= ALONG * across;
        }
        let bridged = wide && span <= style.bridge.max_span.0 * Q;
        found.push((r, bridged));
        // One bridge over both where their decks or wings would lie over each other, and so on back.
        while let [.., (a, a_bridged), (b, b_bridged)] = found.as_slice() {
            if !(*a_bridged || *b_bridged) || b.from - a.to >= style.join.0 * Q || b.to - a.from > style.bridge.max_span.0 * Q {
                break;
            }
            let both = Run { from: a.from, to: b.to, enter: a.enter, leave: b.leave };
            found.truncate(found.len() - 2);
            found.push((both, true));
        }
    }
    for (r, bridged) in found {
        let span = r.to - r.from;
        if bridged {
            // Charged before it is built: the points of the road it follows, its reach past
            // the banks included, its planks, and a share per piece.
            let reach = style.bridge.reach.0 * Q + style.bridge.wing.0 * Q;
            let planks = style.bridge.planks_over(span + 2.0 * style.bridge.reach.0 * Q);
            if !meter(build_units(line.count(r.from - reach, r.to + reach).saturating_add(planks))) {
                return Err(LinesError::Stopped);
            }
            out.bridges.push(bridge(&line, &r, &style.bridge, limits, budget)?);
        } else {
            out.fords.push(ford(&line, &r, water, style, limits, budget, meter)?);
        }
    }
    Ok(out)
}

/// What building along `points` of a road is charged: those points and a share per piece.
fn build_units(points: usize) -> u64 {
    (points as u64).saturating_add(2).saturating_mul(BUILD_UNITS)
}

/// A ford of run `r` (see the [module](self) docs). Charged to `meter` before each part is built:
/// the road's points along its whole reach, widening included, then the points of the water near
/// it, which alone it reads.
fn ford(
    line: &Line,
    r: &Run,
    water: &Water,
    style: &CrossingStyle,
    limits: &Limits,
    budget: &LinesBudget,
    meter: &mut dyn FnMut(u64) -> bool,
) -> Result<Ford, LinesError> {
    let (m, b) = (style.margin.0 * Q, style.bank.0 * Q);
    // How steeply the road crosses: a slanting river leaves the road's sides farther along than
    // its centreline, by half the gap times the cotangent.
    let sine = r.enter.unwrap_or(1.0).min(r.leave.unwrap_or(1.0)).clamp(LEAST_FORD_SINE, 1.0);
    let slant = style.gap.0 * Q / 2.0 * (1.0 - sine * sine).sqrt() / sine;
    let stone = style.stone.0 * Q;
    // How far along the road a stone's centre keeps from the water's edge so all of it is in the
    // water: its radius and the tenth its disc may reach past it, its step to the side
    // ([`STONE_SIDE`] radii) where the edge slants, and what the grown water's curves may fall short.
    let cosine = (1.0 - sine * sine).sqrt();
    let edge = (stone * (1.1 + STONE_SIDE * cosine) + budget.tolerance.0 * Q) / sine;
    // A brook narrower than `least` across, or than [`MIN_STONES`] stones need along the road, is
    // widened by `widen` either side.
    let need = (style.least.0 * Q / sine).max((MIN_STONES - 1) as f64 * STONE_SPACING * stone + 2.0 * edge);
    let widen = ((need - (r.to - r.from)) * sine / 2.0).max(0.0);
    let reach = m + slant + widen / sine;
    if !meter(build_units(line.count(r.from - reach - b, r.to + reach + b))) {
        return Err(LinesError::Stopped);
    }
    let gap = band(line, r.from - reach, r.to + reach, style.gap, limits, budget)?;
    let around = band(line, r.from - reach - b, r.to + reach + b, Mu((style.gap.0 + 2.0 * style.bank.0).min(crate::route::MAX_WIDTH_MU)), limits, budget)?;
    let (near, points) = water.near(around.bounds());
    if !meter(points) {
        return Err(LinesError::Stopped);
    }
    let mut wet = boolean(&around, &near, BoolOp::Intersection, limits, &budget.boolean)?;
    if widen >= 1.0 {
        wet = fantasymapcraft_geom::grow(&wet, Mu(widen / Q), budget.tolerance, limits, &budget.boolean)?;
        wet = boolean(&wet, &around, BoolOp::Intersection, limits, &budget.boolean)?;
    }
    // Stepping stones in the (widened) water, every one wholly in it, at least [`STONE_SPACING`]
    // radii apart so the water shows between them: from [`MIN_STONES`] on a brook to
    // [`MAX_STONES`] across a wider ford, spread evenly from one bank to the other.
    let (first, last) = (r.from - widen / sine + edge, r.to + widen / sine - edge);
    let fit = ((last - first) / (STONE_SPACING * stone)).floor();
    let n = if fit.is_finite() && fit >= 1.0 { (fit as usize + 1).clamp(MIN_STONES, MAX_STONES) } else { MIN_STONES };
    let mut rings = Vec::with_capacity(n);
    for i in 0..n {
        let s = first + (last - first) * i as f64 / (n - 1) as f64;
        let (at, dir) = line.at(s);
        let side = if i % 2 == 0 { STONE_SIDE } else { -STONE_SIDE };
        let size = [1.0, 0.8, 0.9].get(i % 3).copied().unwrap_or(1.0);
        let centre = path::grid(path::add(at, path::scale(path::left(dir), side * stone)), limits)?;
        // A coarse disc: a stone, not a coin.
        let r = (stone * size / Q).max(crate::route::MIN_WIDTH_MU);
        rings.push(disc(centre, Mu(r), Mu(r * 0.1), 32, limits)?.with_winding(Winding::CounterClockwise));
    }
    let stones = MultiPolygon::from_loops(&rings, limits, &budget.boolean)?;
    Ok(Ford { from: r.from, to: r.to, gap, water: wet, stones })
}

/// The shadow of a bridge's `deck`: the deck moved by [`BridgeStyle::shadow`], on the water only.
/// Charged to `meter` before the work: the deck's points, then those of the water near the moved
/// deck, which alone it reads; [`LinesError::Stopped`] when the meter says no.
pub fn shadow(
    deck: &MultiPolygon,
    water: &Water,
    style: &BridgeStyle,
    limits: &Limits,
    budget: &LinesBudget,
    meter: &mut dyn FnMut(u64) -> bool,
) -> Result<MultiPolygon, LinesError> {
    let points = deck.rings().map(|r| r.points().len() as u64).fold(0, u64::saturating_add);
    if !meter(points.saturating_add(1)) {
        return Err(LinesError::Stopped);
    }
    let moved = moved(deck, [style.shadow[0].0 * Q, style.shadow[1].0 * Q], limits)?;
    let (near, points) = water.near(moved.bounds());
    if !meter(points) {
        return Err(LinesError::Stopped);
    }
    Ok(boolean(&moved, &near, BoolOp::Intersection, limits, &budget.boolean)?)
}

/// `area` moved by `by` quanta (rounded onto the grid).
fn moved(area: &MultiPolygon, by: P, limits: &Limits) -> Result<MultiPolygon, LinesError> {
    let ring = |r: &Ring| -> Result<Ring, LinesError> {
        let pts: Result<Vec<GridPoint>, LinesError> = r.points().iter().map(|&q| path::grid(path::add(path::of(q), by), limits)).collect();
        Ok(Ring::new(pts?, limits)?)
    };
    let mut polygons = Vec::with_capacity(area.polygons().len());
    for poly in area.polygons() {
        let holes: Result<Vec<Ring>, LinesError> = poly.holes().iter().map(ring).collect();
        polygons.push(Polygon::new(ring(poly.outer())?, holes?));
    }
    Ok(MultiPolygon::new(polygons))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pt(x: f64, y: f64) -> GridPoint {
        GridPoint::new((x * Q) as i64, (y * Q) as i64)
    }

    fn water(area: MultiPolygon) -> Water {
        Water::new(area, &LinesBudget::default()).unwrap()
    }

    fn band(x0: f64, x1: f64) -> MultiPolygon {
        let ring = Ring::new([pt(x0, -200.0), pt(x1, -200.0), pt(x1, 200.0), pt(x0, 200.0)], &Limits::default()).unwrap();
        MultiPolygon::new([Polygon::new(ring.with_winding(Winding::CounterClockwise), [])])
    }

    /// A river 20 map units wide running north–south at x = 0.
    fn river() -> Water {
        water(band(-10.0, 10.0))
    }

    fn style() -> BridgeStyle {
        BridgeStyle {
            deck: Mu(16.0),
            parapet: Mu(1.5),
            reach: Mu(5.0),
            wing: Mu(6.0),
            min_span: Mu(2.0),
            max_span: Mu(300.0),
            min_sine: 0.34,
            island: Mu(8.0),
            shadow: [Mu(1.6), Mu(2.4)],
            planks: Some([Mu(3.0), Mu(0.4)]),
        }
    }

    fn inside_area(a: &MultiPolygon, p: GridPoint) -> bool {
        water(a.clone()).inside(path::of(p), &mut 0)
    }

    fn across(steps: &[GridPoint], w: &Water) -> Crossings {
        bridges(steps, w, &style(), &Limits::default(), &LinesBudget::default()).unwrap()
    }

    /// A street straight across the river gets one bridge spanning it, whose deck covers the water
    /// it crosses and reaches the land on both sides; a street that runs along the river, in and out
    /// of it, gets none and is said to run along it; one that ends in it is said to end there.
    #[test]
    fn a_street_across_water_gets_a_bridge_and_one_along_it_is_told_why_not() {
        let across = bridges(&[pt(-100.0, 0.0), pt(100.0, 0.0)], &river(), &style(), &Limits::default(), &LinesBudget::default()).unwrap();
        let [b] = &across.bridges[..] else { panic!("{across:?}") };
        assert!(across.unbridged.is_empty());
        assert!(b.to - b.from >= 19.0 * Q && b.to - b.from <= 21.0 * Q, "{} {}", b.from, b.to);
        for x in [-14.0, 0.0, 14.0] {
            assert!(inside_area(&b.deck, pt(x, 0.0)), "the deck misses x = {x}");
        }
        assert!(!inside_area(&b.deck, pt(-20.0, 0.0)) && !inside_area(&b.deck, pt(20.0, 0.0)), "the deck runs on along the street");
        // Parapets on both sides, none down the middle; the shadow on the water only.
        assert!(inside_area(&b.parapets, pt(0.0, 7.4)) && inside_area(&b.parapets, pt(0.0, -7.4)));
        assert!(!inside_area(&b.parapets, pt(0.0, 0.0)));
        // Several planks lie across it, each from one parapet to the other and none past them.
        let of = b.planks.bounds().unwrap();
        assert!(b.planks.polygons().len() > 3 && of.max().y <= pt(0.0, 6.6).y && of.min().y >= pt(0.0, -6.6).y, "{:?}", b.planks);
        assert!(b.planks.polygons().iter().all(|k| k.outer().bounds().max().y > pt(0.0, 6.0).y && k.outer().bounds().min().y < pt(0.0, -6.0).y));
        let shadow = shadow(&b.deck, &river(), &style(), &Limits::default(), &LinesBudget::default(), &mut |_| true).unwrap();
        assert!(!shadow.is_empty() && shadow.bounds().is_some_and(|s| s.min().x >= pt(-10.0, 0.0).x && s.max().x <= pt(10.0, 0.0).x));

        // Parapets that take the whole deck leave no room for planks: the bridge is still built.
        let solid = BridgeStyle { parapet: Mu(8.0), ..style() };
        let solid = bridges(&[pt(-100.0, 0.0), pt(100.0, 0.0)], &river(), &solid, &Limits::default(), &LinesBudget::default()).unwrap();
        assert!(matches!(&solid.bridges[..], [b] if b.planks.is_empty() && !b.deck.is_empty()), "{solid:?}");

        let along =
            bridges(&[pt(-30.0, -150.0), pt(-5.0, -120.0), pt(-5.0, 120.0), pt(-30.0, 150.0)], &river(), &style(), &Limits::default(), &LinesBudget::default())
                .unwrap();
        assert!(along.bridges.is_empty(), "{along:?}");
        assert!(matches!(&along.unbridged[..], [(Unbridged::TooLong | Unbridged::Along, _)]), "{along:?}");
        let grazing = bridges(&[pt(-40.0, -150.0), pt(5.0, 0.0), pt(-40.0, 150.0)], &river(), &style(), &Limits::default(), &LinesBudget::default()).unwrap();
        assert!(grazing.bridges.is_empty() && matches!(&grazing.unbridged[..], [(Unbridged::Along, _)]), "{grazing:?}");
        let ends = bridges(&[pt(-100.0, 0.0), pt(0.0, 0.0)], &river(), &style(), &Limits::default(), &LinesBudget::default()).unwrap();
        assert!(ends.bridges.is_empty() && matches!(&ends.unbridged[..], [(Unbridged::Ends, _)]), "{ends:?}");
    }

    /// The bridge goes with the street and the water: moved, it is moved; a wider river, a longer
    /// bridge; past the longest span, none, and said so.
    #[test]
    fn a_bridge_follows_the_street_and_the_water() {
        let at = |y: f64, water: &Water| bridges(&[pt(-100.0, y), pt(100.0, y)], water, &style(), &Limits::default(), &LinesBudget::default()).unwrap();
        let here = at(0.0, &river());
        let there = at(50.0, &river());
        let (a, b) = (here.bridges[0].deck.bounds().unwrap(), there.bridges[0].deck.bounds().unwrap());
        assert!(b.min().y > a.max().y, "the bridge stayed where the street was");
        let wide = water(band(-40.0, 40.0));
        let long = at(0.0, &wide);
        assert!(long.bridges[0].to - long.bridges[0].from > here.bridges[0].to - here.bridges[0].from);
        let short = BridgeStyle { max_span: Mu(50.0), ..style() };
        let none = bridges(&[pt(-100.0, 0.0), pt(100.0, 0.0)], &wide, &short, &Limits::default(), &LinesBudget::default()).unwrap();
        assert!(none.bridges.is_empty() && matches!(&none.unbridged[..], [(Unbridged::TooLong, _)]), "{none:?}");
    }

    /// A crossing through a vertex of the water's edge, counted by both edges that meet there, is
    /// still one run in the water.
    #[test]
    fn a_crossing_at_a_corner_of_the_water_is_one_run() {
        let ring =
            Ring::new([pt(0.0, -50.0), pt(30.0, 0.0), pt(0.0, 50.0), pt(-30.0, 0.0)], &Limits::default()).unwrap().with_winding(Winding::CounterClockwise);
        let diamond = water(MultiPolygon::new([Polygon::new(ring, [])]));
        let wet = wet_runs(&[pt(-60.0, 0.0), pt(60.0, 0.0)], &diamond, &LinesBudget::default()).unwrap();
        let [r] = &wet.runs[..] else { panic!("{wet:?}") };
        assert!((r.to - r.from - 60.0 * Q).abs() < 1.0, "{r:?}");
        assert!(r.enter.is_some_and(|s| s > 0.5) && r.leave.is_some_and(|s| s > 0.5), "it crosses the corners steeply: {r:?}");
        // Touching a corner from outside is no run.
        let touch = across(&[pt(30.0, -60.0), pt(30.0, 60.0)], &diamond);
        assert!(touch.bridges.is_empty() && touch.unbridged.is_empty(), "{touch:?}");
    }

    /// A street whose first or last step is on the water's edge (a quay's, or a junction snapped to
    /// the bank) goes in or comes out there: it is bridged, not said to end in the water. One along
    /// the edge first, then across, is bridged where it crosses.
    #[test]
    fn a_street_from_the_bank_is_bridged() {
        let w = river();
        for steps in [
            vec![pt(-10.0, 0.0), pt(100.0, 0.0)],
            vec![pt(-100.0, 0.0), pt(10.0, 0.0)],
            vec![pt(-10.0, 0.0), pt(10.0, 0.0)],
            vec![pt(-10.0, -50.0), pt(-10.0, 0.0), pt(100.0, 0.0)],
        ] {
            let c = across(&steps, &w);
            assert!(matches!(&c.bridges[..], [_]) && c.unbridged.is_empty(), "{steps:?}: {c:?}");
        }
    }

    /// A street that lies along the water's edge is on the bank: no bridge, and no notice that it ends
    /// in the water. A street of one point has no crossings, and is not refused.
    #[test]
    fn a_street_along_the_bank_or_of_one_point_has_nothing_to_say() {
        let w = river();
        for steps in [vec![pt(-10.0, -100.0), pt(-10.0, 100.0)], vec![pt(10.0, 150.0), pt(10.0, -150.0)], vec![pt(0.0, 0.0)], vec![pt(0.0, 0.0), pt(0.0, 0.0)]]
        {
            let c = across(&steps, &w);
            assert!(c.bridges.is_empty() && c.unbridged.is_empty(), "{steps:?}: {c:?}");
        }
    }

    /// The index finds the same crossings as reading every edge: a long wiggly river crossed many
    /// times gets a bridge at each crossing, and reads far fewer edges than segments × edges.
    #[test]
    fn a_river_crossed_many_times_gets_a_bridge_at_each_and_reads_few_edges() {
        // A river 20 wide winding north–south across x = 0, crossed by a street along y = 0 that
        // zigzags across it.
        let mut left = Vec::new();
        let mut right = Vec::new();
        for i in 0..=400 {
            let y = -2000.0 + 10.0 * i as f64;
            let x = if i % 2 == 0 { 0.0 } else { 0.5 };
            left.push(pt(x - 10.0, y));
            right.push(pt(x + 10.0, y));
        }
        right.reverse();
        left.extend(right);
        let ring = Ring::new(left, &Limits::default()).unwrap().with_winding(Winding::CounterClockwise);
        let w = water(MultiPolygon::new([Polygon::new(ring, [])]));
        let steps: Vec<GridPoint> = (0..=8).map(|i| pt(if i % 2 == 0 { -60.0 } else { 60.0 }, -400.0 + 100.0 * i as f64)).collect();
        let c = across(&steps, &w);
        assert!(c.bridges.len() == 8 && c.unbridged.is_empty(), "{c:?}");
        let segments_times_edges = 8 * w.edges.len() as u64;
        assert!(c.read * 20 < segments_times_edges, "read {} of {}", c.read, segments_times_edges);
    }

    /// How far `area` reaches behind the plane through `at` facing `dir`, in map units.
    fn behind(area: &MultiPolygon, at: GridPoint, dir: P) -> f64 {
        let o = path::of(at);
        area.rings().flat_map(|r| r.points()).map(|&p| -path::dot(path::sub(path::of(p), o), dir) / Q).fold(f64::MIN, f64::max)
    }

    /// A bridge whose road turns just inside its deck ends square across the road there, not
    /// rounded out past its end; its wings run back along the road. One whose road turns just
    /// past its end has no wings there to lie across the turning road.
    #[test]
    fn a_bridge_ends_square_and_has_wings_only_where_the_road_runs_on_straight() {
        // The deck's west end (x = -15 on the way in) lies a unit before the turn at (-14, 0).
        let turn_inside = across(&[pt(-40.0, 30.0), pt(-14.0, 0.0), pt(100.0, 0.0)], &river());
        let [b] = &turn_inside.bridges[..] else { panic!("{turn_inside:?}") };
        let d = path::unit(path::sub(path::of(pt(-14.0, 0.0)), path::of(pt(-40.0, 30.0)))).unwrap();
        let line = Line::new(&[pt(-40.0, 30.0), pt(-14.0, 0.0), pt(100.0, 0.0)]).unwrap();
        let (from, to) = (b.from - style().reach.0 * Q, b.to + style().reach.0 * Q);
        let end = path::grid(line.at(from).0, &Limits::default()).unwrap();
        // Square to the way the deck runs into its end: the chord over twice its width.
        let inward = path::unit(path::sub(line.at(from + (2.0 * style().deck.0 * Q).min((to - from) / 2.0)).0, path::of(end))).unwrap();
        assert!(behind(&b.deck, end, inward) < 0.1, "the deck rounds out {} units past its end", behind(&b.deck, end, inward));
        assert!(behind(&b.parapets, end, d) > 1.0, "the road runs on straight: wings there");

        // The turn at (-16, 0) a unit before the deck's west end: no wings at that end.
        let turn_outside = across(&[pt(-40.0, 30.0), pt(-16.0, 0.0), pt(100.0, 0.0)], &river());
        let [b] = &turn_outside.bridges[..] else { panic!("{turn_outside:?}") };
        assert!(behind(&b.parapets, pt(-15.0, 0.0), [1.0, 0.0]) < 0.1, "a wing lies across the turning road");
        assert!(behind(&b.parapets, pt(15.0, 0.0), [-1.0, 0.0]) > 1.0, "the east end, straight, keeps its wings");

        // The road turns north a tenth of a unit before the deck's east end (x = 15): the end is cut
        // square to the way the deck runs, not across the new direction through the deck over the
        // river (the owner's look at a bridge whose road hooks away on the far bank).
        let hook = across(&[pt(-100.0, 0.0), pt(14.9, 0.0), pt(15.4, -30.0)], &river());
        let [b] = &hook.bridges[..] else { panic!("{hook:?}") };
        for p in [pt(5.0, -6.0), pt(12.0, -6.0), pt(5.0, 6.0)] {
            assert!(inside_area(&b.deck, p), "the deck is cut away at {p:?}");
        }
    }

    /// A ford across a slanting brook shows the water across the whole road, both its edges cut by
    /// the same brook; a brook narrower than `least` is widened there to it.
    #[test]
    fn a_ford_shows_the_water_across_both_road_edges_and_widens_a_thin_brook() {
        // A brook half a unit wide crossing the road at 45°, along x = y.
        let ring = Ring::new([pt(-200.0, -200.35), pt(200.0, 199.65), pt(200.0, 200.35), pt(-200.0, -199.65)], &Limits::default()).unwrap();
        let brook = water(MultiPolygon::new([Polygon::new(ring.with_winding(Winding::CounterClockwise), [])]));
        let steps = [pt(-50.0, 0.0), pt(50.0, 0.0)];
        // Not widened, so only the slant reaches the road's edges: the road is 4 wide, and where
        // the brook meets each of its edges, it shows.
        let unwidened = CrossingStyle { least: Mu(0.0), ..road() };
        let c = crossings(&steps, &brook, &unwidened, &Limits::default(), &LinesBudget::default(), &mut |_| true).unwrap();
        let [f] = &c.fords[..] else { panic!("{c:?}") };
        for p in [pt(1.9, 1.9), pt(-1.9, -1.9)] {
            assert!(inside_area(&f.gap, p) && inside_area(&f.water, p), "no water where the brook meets the road's edge at {p:?}");
        }
        let c = crossed(&steps, &brook);
        let [f] = &c.fords[..] else { panic!("{c:?}") };
        // A unit from the brook's middle, across it: inside `least` (2.4) but outside the brook.
        let off = pt(1.0 * std::f64::consts::SQRT_2, 0.0);
        assert!(inside_area(&f.water, off), "the thin brook is not widened");
        // Widened as far as two stones need along the road at this slant (about 5.3 across), no
        // farther: 6 along the road is 4.2 across.
        assert!(!inside_area(&f.water, pt(6.0, 0.0)), "widened past what its stones need");
        assert_stones_in_water(f);

        // Square across a brook, and slanting across a stream 1.5 across, just narrower than a
        // bridge needs: every stone in the water.
        let square = crossed(&steps, &water(band(-0.25, 0.25)));
        let ring = Ring::new([pt(-201.06, -200.0), pt(198.94, 200.0), pt(201.06, 200.0), pt(-198.94, -200.0)], &Limits::default()).unwrap();
        let stream = crossed(&steps, &water(MultiPolygon::new([Polygon::new(ring.with_winding(Winding::CounterClockwise), [])])));
        for c in [&square, &stream] {
            let [f] = &c.fords[..] else { panic!("{c:?}") };
            assert_stones_in_water(f);
        }
    }

    /// No part of `f`'s stones lies on the road's dry ground: all are in its water.
    fn assert_stones_in_water(f: &Ford) {
        assert!(f.stones.polygons().len() >= MIN_STONES, "{f:?}");
        let dry = boolean(&f.stones, &f.water, BoolOp::Difference, &Limits::default(), &LinesBudget::default().boolean).unwrap();
        assert!(dry.polygons().is_empty(), "a stone on dry road: {dry:?}");
    }

    /// Two rivers whose bridges would lie over each other are crossed by one bridge, a brook a ford would cross beside a
    /// bridge as well; two brooks keep their fords, and with room between them each river has its own.
    #[test]
    fn crossings_closer_than_their_bridges_reach_are_one_bridge() {
        let steps = [pt(-50.0, 0.0), pt(50.0, 0.0)];
        let narrow = CrossingStyle { bridge: BridgeStyle { island: Mu(0.5), ..road().bridge }, join: Mu(8.0), ..road() };
        let two = |a: (f64, f64), b: (f64, f64)| {
            let bands = [band(a.0, a.1), band(b.0, b.1)];
            let w = water(MultiPolygon::new(bands.iter().flat_map(|m| m.polygons().to_vec())));
            let c = crossings(&steps, &w, &narrow, &Limits::default(), &LinesBudget::default(), &mut |_| true).unwrap();
            for pair in c.bridges.windows(2) {
                let both = boolean(&pair[0].deck, &pair[1].deck, BoolOp::Intersection, &Limits::default(), &LinesBudget::default().boolean).unwrap();
                assert!(both.is_empty(), "two decks at one place");
            }
            (c.bridges.len(), c.fords.len())
        };
        assert_eq!(two((-5.0, 0.0), (1.0, 6.0)), (1, 0));
        assert_eq!(two((-1.0, 0.0), (1.0, 6.0)), (1, 0), "a brook beside it");
        assert_eq!(two((-1.0, 0.0), (1.0, 2.0)), (0, 2), "two brooks");
        assert_eq!(two((-5.0, 0.0), (9.0, 14.0)), (2, 0), "room for two");
    }

    /// Codex on #894: every edge read and every crossing built is charged before it is done, and
    /// the search stops the first time its meter says no, never asking again.
    #[test]
    fn a_crossing_search_charges_as_it_goes_and_stops_when_told() {
        let steps = [pt(-100.0, 0.0), pt(100.0, 0.0)];
        let run = |meter: &mut dyn FnMut(u64) -> bool| crossings(&steps, &river(), &road(), &Limits::default(), &LinesBudget::default(), meter);
        let mut cost = 0;
        let whole = run(&mut |n| {
            cost += n;
            true
        })
        .unwrap();
        assert_eq!(whole.bridges.len(), 1);
        assert!(cost >= whole.read + BUILD_UNITS, "the edges read and the bridge built: {cost}");
        // Its planks are charged too, before they are made: a search that may spend no more than one without them stops.
        let planked = CrossingStyle { bridge: BridgeStyle { planks: Some([Mu(1.0), Mu(0.2)]), ..road().bridge }, ..road() };
        let mut left = cost;
        let stopped = crossings(&steps, &river(), &planked, &Limits::default(), &LinesBudget::default(), &mut |n| {
            left = left.saturating_sub(n);
            left > 0
        });
        assert!(matches!(stopped, Err(LinesError::Stopped)), "{stopped:?}");
        for allowance in [0, cost / 2, cost - 1] {
            let (mut spent, mut asked_after) = (0, 0);
            let got = run(&mut |n| {
                if spent == u64::MAX {
                    asked_after += 1;
                    return false;
                }
                if spent + n > allowance {
                    spent = u64::MAX;
                    return false;
                }
                spent += n;
                true
            });
            assert!(matches!(got, Err(LinesError::Stopped)), "{allowance} of {cost}: {got:?}");
            assert_eq!(asked_after, 0, "nothing is asked once it said no");
        }
    }

    /// Codex on #894 (second look): each ford reads only the water near it and is charged for it,
    /// and for the road along its whole reach. A long road across forty brooks, each of a
    /// thousand points: the charge grows with the brooks' points, no more than a brook's own a
    /// ford, and an allowance short of it stops the search.
    #[test]
    fn many_fords_through_detailed_brooks_are_charged_the_water_they_read() {
        let brooks = |detail: usize| {
            let polygons: Vec<Polygon> = (0..40)
                .map(|k| {
                    let x0 = -400.0 + 20.0 * k as f64;
                    // The west bank a zigzag of `detail` points, the east straight.
                    let mut pts: Vec<GridPoint> = (0..detail).map(|i| pt(x0 + 0.1 * (i % 2) as f64, -200.0 + 400.0 * i as f64 / (detail - 1) as f64)).collect();
                    pts.extend([pt(x0 + 1.0, 200.0), pt(x0 + 1.0, -200.0)]);
                    Polygon::new(Ring::new(pts, &Limits::default()).unwrap().with_winding(Winding::CounterClockwise), [])
                })
                .collect();
            water(MultiPolygon::new(polygons))
        };
        let steps: Vec<GridPoint> = (0..=200).map(|i| pt(-420.0 + 4.2 * i as f64, 0.0)).collect();
        let charged = |w: &Water| {
            let mut cost = 0u64;
            let c = crossings(&steps, w, &road(), &Limits::default(), &LinesBudget::default(), &mut |n| {
                cost += n;
                true
            })
            .unwrap();
            assert_eq!(c.fords.len(), 40, "{c:?}");
            cost
        };
        let (plain, detailed) = (charged(&brooks(2)), charged(&brooks(1000)));
        assert!(detailed >= plain + 40 * 998, "the brooks' points are charged: {plain} then {detailed}");
        assert!(detailed <= plain + 40 * 1000 * 2, "each ford reads only its own brook: {plain} then {detailed}");
        let mut left = detailed / 2;
        let stopped = crossings(&steps, &brooks(1000), &road(), &Limits::default(), &LinesBudget::default(), &mut |n| {
            left = left.saturating_sub(n);
            left > 0
        });
        assert!(matches!(stopped, Err(LinesError::Stopped)), "{stopped:?}");
    }

    /// Codex on #894: many bridges over one detailed river each read the river near their shadow,
    /// and each shadow is charged those points before its boolean; a meter that says no stops it.
    #[test]
    fn many_bridge_shadows_over_one_detailed_river_are_charged_the_water_each_reads() {
        let river = |detail: usize| {
            // The west bank a zigzag of `detail` points, the east straight.
            let mut pts: Vec<GridPoint> = (0..detail).map(|i| pt(-10.0 + 0.1 * (i % 2) as f64, 200.0 - 400.0 * i as f64 / (detail - 1) as f64)).collect();
            pts.extend([pt(10.0, -200.0), pt(10.0, 200.0)]);
            water(MultiPolygon::new([Polygon::new(Ring::new(pts, &Limits::default()).unwrap().with_winding(Winding::CounterClockwise), [])]))
        };
        let decks: Vec<MultiPolygon> = (0..8)
            .flat_map(|k| {
                let y = -140.0 + 40.0 * k as f64;
                across(&[pt(-100.0, y), pt(100.0, y)], &river(2)).bridges.into_iter().map(|b| b.deck)
            })
            .collect();
        assert_eq!(decks.len(), 8);
        let charged = |w: &Water| {
            let mut cost = 0u64;
            for deck in &decks {
                let s = shadow(deck, w, &style(), &Limits::default(), &LinesBudget::default(), &mut |n| {
                    cost += n;
                    true
                })
                .unwrap();
                assert!(!s.is_empty());
            }
            cost
        };
        let (plain, detailed) = (charged(&river(2)), charged(&river(1000)));
        assert!(detailed >= plain + 8 * 998, "each shadow is charged the river's points: {plain} then {detailed}");
        let mut left = 1000u64;
        let stopped = shadow(&decks[0], &river(1000), &style(), &Limits::default(), &LinesBudget::default(), &mut |n| {
            left = left.saturating_sub(n);
            left > 0
        });
        assert!(matches!(stopped, Err(LinesError::Stopped)), "{stopped:?}");
    }

    /// Codex on #894: a road's centreline is its flattened curve, which may hold far more points
    /// than a line's stored steps; such a road still finds its crossing.
    #[test]
    fn a_road_of_more_points_than_a_line_has_steps_still_crosses() {
        let budget = LinesBudget::default();
        let n = budget.steps() + 1000;
        let steps: Vec<GridPoint> = (0..n).map(|i| pt(-50.0 + 100.0 * i as f64 / (n - 1) as f64, 0.01 * (i % 2) as f64)).collect();
        let c = crossings(&steps, &water(band(-0.25, 0.25)), &road(), &Limits::default(), &budget, &mut |_| true).unwrap();
        assert_eq!(c.len(), 1, "{c:?}");
        assert!(
            matches!(bridges(&steps, &river(), &style(), &Limits::default(), &budget), Err(LinesError::TooManySteps { .. })),
            "a street is still its steps"
        );
    }

    /// A road 4 map units wide crossing rivers: bridged where at least `band` across, forded where
    /// narrower.
    fn road() -> CrossingStyle {
        CrossingStyle {
            bridge: BridgeStyle {
                deck: Mu(5.2),
                parapet: Mu(0.6),
                reach: Mu(2.0),
                wing: Mu(2.0),
                min_span: Mu(1.0),
                max_span: Mu(300.0),
                min_sine: 0.5,
                island: Mu(6.0),
                shadow: [Mu(0.4), Mu(0.6)],
                planks: None,
            },
            band: Mu(2.0),
            join: Mu(6.0),
            gap: Mu(4.4),
            margin: Mu(0.3),
            stone: Mu(1.2),
            least: Mu(2.4),
            bank: Mu(0.3),
        }
    }

    fn crossed(steps: &[GridPoint], w: &Water) -> RoadCrossings {
        crossings(steps, w, &road(), &Limits::default(), &LinesBudget::default(), &mut |_| true).unwrap()
    }

    /// A road across a wide river is bridged and across a brook narrower than its band is forded,
    /// the brook showing in the ford's gap and its stones across the water; a road that ends in the
    /// river, or only brushes its bank at a shallow angle, crosses nothing; a meander of the road
    /// out onto a sliver of land and back is one crossing.
    #[test]
    fn a_road_bridges_a_wide_river_fords_a_brook_and_crosses_nothing_it_does_not_cross() {
        let wide = crossed(&[pt(-100.0, 0.0), pt(100.0, 0.0)], &river());
        assert_eq!((wide.bridges.len(), wide.fords.len()), (1, 0), "{wide:?}");

        // A brook half a unit wide: narrower than the least run the road counts at a shallow angle,
        // but crossed square.
        let brook = water(band(-0.25, 0.25));
        let square = crossed(&[pt(-50.0, 0.0), pt(50.0, 0.0)], &brook);
        let [f] = &square.fords[..] else { panic!("{square:?}") };
        assert!(square.bridges.is_empty());
        assert!(inside_area(&f.gap, pt(0.0, 0.0)) && !inside_area(&f.gap, pt(10.0, 0.0)), "the gap is where the road meets the brook");
        assert!(inside_area(&f.water, pt(0.0, 1.0)), "the brook shows in it");
        let stones = f.stones.bounds().unwrap();
        assert!(stones.min().x < pt(-0.25, 0.0).x && stones.max().x > pt(0.25, 0.0).x, "stones across the water: {stones:?}");

        let ends = crossed(&[pt(-100.0, 0.0), pt(0.0, 0.0)], &river());
        let brush = crossed(&[pt(-60.0, -100.0), pt(-9.9, 0.0), pt(-60.0, 100.0)], &river());
        assert!(ends.is_empty() && brush.is_empty(), "{ends:?} {brush:?}");

        // Two arms of one river 3 units apart: one crossing over both.
        let arms = water(MultiPolygon::new(band(-10.0, -1.5).polygons().iter().chain(band(1.5, 10.0).polygons()).cloned().collect::<Vec<_>>()));
        let both = crossed(&[pt(-100.0, 0.0), pt(100.0, 0.0)], &arms);
        assert_eq!(both.len(), 1, "{both:?}");
    }

    /// A rough bank whose tooth lies along the road just where it is crossed hides nothing of the river's width: it is bridged as
    /// with an even bank, on either side. A road that runs on along the water is not.
    #[test]
    fn a_rough_bank_along_the_road_is_bridged_all_the_same() {
        let rough = |tooth: bool| {
            let mut ring = vec![pt(-10.0, -50.0), pt(10.0, -50.0), pt(10.0, 50.0), pt(-10.0, 50.0)];
            if tooth {
                ring.extend([pt(-10.0, 3.0), pt(-13.0, 0.1), pt(-8.0, -0.1), pt(-10.0, -3.0)]);
            }
            water(MultiPolygon::from_loops(&[ring], &Limits::default(), &LinesBudget::default().boolean).unwrap())
        };
        for steps in [[pt(-60.0, 0.0), pt(60.0, 0.0)], [pt(60.0, 0.0), pt(-60.0, 0.0)]] {
            for tooth in [false, true] {
                let c = crossed(&steps, &rough(tooth));
                assert_eq!((c.bridges.len(), c.fords.len()), (1, 0), "tooth {tooth}: {c:?}");
            }
        }
        // In at one end of a long reach and out at the other, always near the bank.
        let along = crossed(&[pt(-12.0, -40.0), pt(-9.0, -30.0), pt(-9.0, 30.0), pt(-12.0, 40.0)], &rough(false));
        assert!(along.bridges.is_empty(), "{along:?}");
    }
}
