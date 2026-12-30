//! A region's edges bucketed by rows, for the two questions placement asks of a shape: is a point
//! inside it (its winding number, exactly, in integers), and how far is a point from its boundary,
//! up to a radius. Only the edges that can answer for points in a window are kept.

use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon};

use crate::ScatterError;

#[derive(Clone, Copy, Debug)]
struct Edge {
    a: GridPoint,
    b: GridPoint,
    xmin: i64,
    xmax: i64,
}

/// Convex loops, for one question: whether a point is in any of them.
///
/// They lie over one another by the dozen along a river, and a symbol that looks for room asks of a hundred places, nearly all well inside
/// them. So a fine lattice keeps which of its cells lie wholly in one, and only what is on another cell is asked of each loop near it.
#[derive(Debug, Default)]
pub(crate) struct Hulls<'a> {
    loops: Vec<(GridRect, &'a [GridPoint])>,
    /// Which of those given each is.
    given: Vec<usize>,
    /// The loops whose boxes reach each square, one square's after another's, and where in `listed` each square's end.
    squares: Cells<usize>,
    listed: Vec<u32>,
    covered: Cells<Held>,
}

/// Square cells over a window, each kept with something about all of it.
#[derive(Debug, Default)]
struct Cells<T> {
    from: [i64; 2],
    side: i64,
    across: usize,
    cells: Vec<T>,
}

/// The most cells of [`Cells`].
const MOST_CELLS: u64 = 1 << 18;

impl<T: Clone> Cells<T> {
    /// Cells of `all`, `side` quanta wide or as much wider as keeps to [`MOST_CELLS`], each with `first`.
    fn new(all: GridRect, side: i64, first: T) -> Cells<T> {
        let mut side = side.max(1);
        let along = |lo: i64, hi: i64, side: i64| hi.abs_diff(lo) / side.unsigned_abs() + 1;
        while along(all.min().x, all.max().x, side).saturating_mul(along(all.min().y, all.max().y, side)) > MOST_CELLS {
            side = side.saturating_mul(2);
        }
        let [across, down] = [along(all.min().x, all.max().x, side), along(all.min().y, all.max().y, side)].map(|n| usize::try_from(n).unwrap_or(0));
        Cells { from: [all.min().x, all.min().y], side, across, cells: vec![first; across.saturating_mul(down)] }
    }

    fn cell(&self, p: GridPoint) -> Option<&T> {
        self.cells.get(self.at(p)?)
    }

    /// Where in `cells` that of `p` is.
    fn at(&self, p: GridPoint) -> Option<usize> {
        let [x, y] = [p.x.checked_sub(self.from[0])?, p.y.checked_sub(self.from[1])?];
        let [x, y] = [usize::try_from(x / self.side.max(1)).ok().filter(|_| x >= 0)?, usize::try_from(y / self.side.max(1)).ok().filter(|_| y >= 0)?];
        (x < self.across).then_some(y * self.across + x)
    }

    /// The cells the box `r` reaches.
    fn reached(&mut self, r: GridRect) -> impl Iterator<Item = &mut T> {
        let side = self.side.max(1);
        let down = self.cells.len() / self.across.max(1);
        let at = |v: i64, from: i64, most: usize| v.saturating_sub(from).div_euclid(side).clamp(-1, i64::try_from(most).unwrap_or(i64::MAX));
        let [x0, x1] = [r.min().x, r.max().x].map(|x| at(x, self.from[0], self.across));
        let [y0, y1] = [r.min().y, r.max().y].map(|y| at(y, self.from[1], down));
        let across = self.across.max(1);
        let to = |v: i64| usize::try_from(v.max(0)).unwrap_or(0);
        let (cols, rows) = (to(x0)..to(x1 + 1).min(self.across), to(y0)..to(y1 + 1).min(down));
        self.cells.chunks_mut(across).take(rows.end).skip(rows.start).flat_map(move |row| row.iter_mut().take(cols.end).skip(cols.start))
    }
}

/// The outlines of what a spray keeps off, asked of a great many places near one another: whether one is inside, and whether the way from
/// one to another crosses them.
#[derive(Debug)]
pub(crate) struct Outlines {
    edges: Edges,
    /// The widest edge of each row of `edges`, whose edges lie by where they begin.
    widest: Vec<i64>,
    /// Of each cell, whether an edge comes into it, and once one of its places was asked, whether all of them are inside.
    known: Cells<Known>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Known {
    #[default]
    Nothing,
    HasEdge,
    Inside,
    Outside,
}

impl Outlines {
    /// Of `loops`, closed and read by their non-zero winding together, for places in `window`.
    pub(crate) fn new(loops: &[Vec<GridPoint>], window: GridRect, band: i64, max_rows: u64, max_inserts: u64) -> Result<Outlines, ScatterError> {
        let mut edges = Edges::of_loops(loops.iter().map(Vec::as_slice), window, band, max_rows, max_inserts)?;
        edges.rows.iter_mut().for_each(|row| row.sort_unstable_by_key(|e| e.xmin));
        let widest = edges.rows.iter().map(|row| row.iter().map(|e| e.xmax - e.xmin).max().unwrap_or(0)).collect();
        let mut known = if loops.is_empty() { Cells::default() } else { Cells::new(window, band / 4, Known::Nothing) };
        for l in loops {
            for (i, a) in l.iter().enumerate() {
                let b = l.get(i + 1).or(l.first()).unwrap_or(a);
                known.reached(GridRect::bounding([*a, *b]).unwrap_or(window)).for_each(|c| *c = Known::HasEdge);
            }
        }
        Ok(Outlines { edges, widest, known })
    }

    /// [`Edges::inside`]. It is the same all over a cell no edge comes into, and in all such cells beside one another, so one answer is
    /// kept for them all.
    pub(crate) fn inside(&mut self, p: GridPoint) -> bool {
        let Some(at) = self.known.at(p) else { return !self.known.cells.is_empty() && self.edges.inside(p) };
        match self.known.cells.get(at) {
            Some(Known::Inside) => true,
            Some(Known::Outside) => false,
            Some(Known::Nothing) => {
                let inside = self.edges.inside(p);
                let (as_here, across) = (if inside { Known::Inside } else { Known::Outside }, self.known.across.max(1));
                let mut next = vec![at];
                while let Some(at) = next.pop() {
                    let Some(cell) = self.known.cells.get_mut(at).filter(|c| **c == Known::Nothing) else { continue };
                    *cell = as_here;
                    next.extend((at % across > 0).then(|| at - 1));
                    next.extend((at % across + 1 < across).then_some(at + 1));
                    next.extend(at.checked_sub(across));
                    next.push(at + across);
                }
                inside
            }
            Some(Known::HasEdge) | None => self.edges.inside(p),
        }
    }

    /// Whether the way straight from `a` to `b`, both in the window, meets one.
    pub(crate) fn crosses(&self, a: GridPoint, b: GridPoint) -> bool {
        let last = self.edges.rows.len().saturating_sub(1);
        let (lo, hi) = (self.edges.row_of(a.y.min(b.y)).unwrap_or(0), self.edges.row_of(a.y.max(b.y)).unwrap_or(last));
        let (left, right) = (a.x.min(b.x), a.x.max(b.x));
        let apart = |p: i128, q: i128| p.signum() * q.signum() > 0;
        self.edges.rows.iter().zip(&self.widest).take(hi + 1).skip(lo).any(|(row, widest)| {
            let from = row.partition_point(|e| e.xmin < left.saturating_sub(*widest));
            row.iter().skip(from).take_while(|e| e.xmin <= right).any(|e| {
                let boxes = e.xmax >= left && e.a.y.min(e.b.y) <= a.y.max(b.y) && e.a.y.max(e.b.y) >= a.y.min(b.y);
                boxes && !apart(cross(a, b, e.a), cross(a, b, e.b)) && !apart(cross(e.a, e.b, a), cross(e.a, e.b, b))
            })
        })
    }
}

/// What the loops hold of a cell.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Held {
    #[default]
    None,
    Some,
    All,
}

/// How many of the loops come into a cell more than into the one to its left, and how many more hold it whole: a loop is two changes a row,
/// however wide.
type Change = [i32; 2];

impl Cells<Change> {
    /// What the loops [`Cells::mark`]ed hold of each cell. The last cell of a row is not known: it has what goes on past it.
    fn held(&self) -> Cells<Held> {
        let row = |row: &[Change]| {
            let mut now = [0i32; 2];
            let of = row.iter().map(|c| {
                now = [now[0] + c[0], now[1] + c[1]];
                if now[1] > 0 {
                    Held::All
                } else if now[0] > 0 {
                    Held::Some
                } else {
                    Held::None
                }
            });
            of.collect::<Vec<_>>()
        };
        let mut cells: Vec<Held> = self.cells.chunks(self.across.max(1)).flat_map(row).collect();
        cells.iter_mut().skip(self.across.saturating_sub(1)).step_by(self.across.max(1)).for_each(|last| *last = Held::Some);
        Cells { from: self.from, side: self.side, across: self.across, cells }
    }
    /// Marks the cells the convex `ring`, whose box is `within`, comes into, and those it holds whole; `lines` is room to work in. A cell it
    /// holds has its four corners in it, two quanta from its edge or more, so nothing hangs on rounding; one it may come into is marked where
    /// it comes as near.
    fn mark(&mut self, ring: &[GridPoint], within: GridRect, lines: &mut Vec<[[f64; 2]; 2]>) {
        const NONE: [f64; 2] = [f64::INFINITY, f64::NEG_INFINITY];
        let side = self.side.max(1);
        let row_of = |y: i64| y.saturating_sub(self.from[1]).div_euclid(side);
        let down = i64::try_from(self.cells.len() / self.across.max(1)).unwrap_or(i64::MAX);
        let (first, last) = (row_of(within.min().y).max(0), row_of(within.max().y).min(down - 1));
        if first > last {
            return;
        }
        // Of each row's upper line, and of the last one's lower, the stretch in the ring, and of the row all it reaches.
        lines.clear();
        lines.resize(usize::try_from(last - first + 2).unwrap_or(0), [NONE; 2]);
        let widen = |r: &mut [f64; 2], x: f64| *r = [r[0].min(x), r[1].max(x)];
        let [left, top] = self.from;
        for (i, a) in ring.iter().enumerate() {
            let b = ring.get(i + 1).or(ring.first()).unwrap_or(a);
            // From here on relative to the window, far within what a double holds to a small part of a quantum.
            let [ax, bx] = [a.x, b.x].map(|x| x.saturating_sub(left) as f64);
            let slope = if a.y == b.y { 0.0 } else { (bx - ax) / (b.y - a.y) as f64 };
            if let Some(l) = usize::try_from(row_of(a.y) - first).ok().and_then(|k| lines.get_mut(k)) {
                widen(&mut l[1], ax);
            }
            let (from, to) = (row_of(a.y.min(b.y) + side - 1).max(first), row_of(a.y.max(b.y)).min(last + 1));
            if a.y == b.y {
                continue;
            }
            for row in from..=to {
                let y = top.saturating_add(row.saturating_mul(side));
                let x = ax + (y.saturating_sub(a.y)) as f64 * slope;
                if let Some(l) = usize::try_from(row - first).ok().and_then(|k| lines.get_mut(k)) {
                    widen(&mut l[0], x);
                }
            }
        }
        let cell = |x: f64| (x / side as f64).floor().clamp(-1.0, self.across as f64) as i64;
        for (row, pair) in (usize::try_from(first).unwrap_or(0)..).zip(lines.windows(2)) {
            let [[above, corners], [below, _]] = pair else { continue };
            let all = [above[0].min(below[0]).min(corners[0]), above[1].max(below[1]).max(corners[1])];
            let from = row.saturating_mul(self.across);
            let to = |x: i64| usize::try_from(x.max(0)).unwrap_or(0).min(self.across.saturating_sub(1));
            let mut set = |x0: usize, x1: usize, which: usize| {
                if x0 < x1 {
                    for (at, by) in [(x0, 1), (x1, -1)] {
                        if let Some(c) = self.cells.get_mut(from + at).and_then(|c| c.get_mut(which)) {
                            *c += by;
                        }
                    }
                }
            };
            if all[0] <= all[1] {
                set(to(cell(all[0] - 2.0)), to(cell(all[1] + 2.0) + 1), 0);
            }
            let whole = [above[0].max(below[0]), above[1].min(below[1])];
            if whole[0].is_finite() && whole[1].is_finite() && whole[0] < whole[1] {
                set(to(cell(whole[0] + 2.0) + 1), to(cell(whole[1] - 2.0)), 1);
            }
        }
    }
}

impl<'a> Hulls<'a> {
    /// `loops`, for points in `window`.
    pub(crate) fn new(loops: &'a [Vec<GridPoint>], window: GridRect) -> Hulls<'a> {
        let boxed = |(i, l): (usize, &'a Vec<GridPoint>)| Some(((GridRect::bounding(l.iter().copied())?, l.as_slice()), i));
        let near = loops.iter().enumerate().filter_map(boxed).filter(|((r, _), _)| r.intersects(&window));
        let (loops, given): (Vec<(GridRect, &'a [GridPoint])>, Vec<usize>) = near.unzip();
        if loops.is_empty() {
            return Hulls::default();
        }
        let sum: i128 = loops.iter().map(|(r, _)| i128::from(r.max().x) - i128::from(r.min().x) + i128::from(r.max().y) - i128::from(r.min().y)).sum();
        let mean = i64::try_from(sum / i128::try_from(loops.len()).unwrap_or(1)).unwrap_or(i64::MAX >> 2).clamp(1, i64::MAX >> 2);
        let mut changes = Cells::new(window, mean / 32, Change::default());
        let mut lines = Vec::new();
        for (r, l) in &loops {
            changes.mark(l, *r, &mut lines);
        }
        let covered = changes.held();
        // How many reach each square, then where each square's begin, then which they are.
        let mut side = mean / 2;
        let (squares, held) = loop {
            let mut squares = Cells::new(window, side, 0usize);
            loops.iter().for_each(|(r, _)| squares.reached(*r).for_each(|n| *n += 1));
            let held: usize = squares.cells.iter().sum();
            // One once a square is larger than any of them, four across its corner.
            if held <= 16 * loops.len() || squares.cells.len() <= 4 {
                break (squares, held);
            }
            side = squares.side.saturating_mul(2);
        };
        let mut squares = squares;
        let mut begin = 0;
        for n in &mut squares.cells {
            begin += std::mem::replace(n, begin);
        }
        let mut listed = vec![0u32; held];
        for ((r, _), k) in loops.iter().zip(0u32..) {
            for next in squares.reached(*r) {
                if let Some(at) = listed.get_mut(*next) {
                    *at = k;
                }
                *next += 1;
            }
        }
        Hulls { loops, given, squares, listed, covered }
    }

    /// Whether `p` is in one of them, by the rule [`Edges::inside`] has for a region's edge.
    pub(crate) fn hold(&self, p: GridPoint) -> bool {
        match self.covered.cell(p) {
            Some(Held::All) => return true,
            Some(Held::None) => return false,
            Some(Held::Some) | None => {}
        }
        let Some(at) = self.squares.at(p) else { return self.loops.iter().any(|(r, l)| r.contains(p) && holds(l, p)) };
        self.beside(at).filter_map(|k| self.loops.get(k)).filter(|(r, _)| r.contains(p)).any(|(_, l)| holds(l, p))
    }

    /// Those listed for the square `at`.
    fn beside(&self, at: usize) -> impl Iterator<Item = usize> + '_ {
        let begin = at.checked_sub(1).and_then(|before| self.squares.cells.get(before)).copied().unwrap_or(0);
        let end = self.squares.cells.get(at).copied().unwrap_or(begin);
        self.listed.get(begin..end).unwrap_or(&[]).iter().map(|&k| k as usize)
    }

    /// Tells `of` which of the loops given hold `p`, those [`Hulls::hold`] says there are.
    pub(crate) fn each(&self, p: GridPoint, of: &mut dyn FnMut(usize)) {
        let mut one = |k: usize| {
            if self.loops.get(k).is_some_and(|(r, l)| r.contains(p) && holds(l, p)) {
                self.given.get(k).copied().into_iter().for_each(&mut *of);
            }
        };
        match self.squares.at(p) {
            Some(at) => self.beside(at).for_each(&mut one),
            None => (0..self.loops.len()).for_each(&mut one),
        }
    }
}

/// Whether the convex `ring` holds `p`, by the rule [`Edges::inside`] has for a region's edge.
fn holds(ring: &[GridPoint], p: GridPoint) -> bool {
    let edges = || ring.iter().enumerate().map(|(i, &a)| (a, ring.get(i + 1).or(ring.first()).copied().unwrap_or(a)));
    // To one side of some edges and to the other of others: outside, whichever way it runs round.
    let mut sides = [false; 3];
    for (a, b) in edges() {
        let side = cross(a, b, p).signum();
        sides[usize::from(side >= 0) + usize::from(side > 0)] = true;
        if sides[0] && sides[2] {
            return false;
        }
    }
    if !sides[1] {
        return true;
    }
    // In line with an edge, so maybe on it.
    let mut winding = 0i64;
    for (a, b) in edges() {
        if a.y <= p.y {
            winding += i64::from(b.y > p.y && cross(a, b, p) > 0);
        } else {
            winding -= i64::from(b.y <= p.y && cross(a, b, p) < 0);
        }
    }
    winding != 0
}

/// The edges of a region by rows of `band` quanta from `y0`, for points in a window.
#[derive(Debug)]
pub(crate) struct Edges {
    band: i64,
    y0: i64,
    rows: Vec<Vec<Edge>>,
}

/// `(b − a) × (p − a)`, exact.
fn cross(a: GridPoint, b: GridPoint, p: GridPoint) -> i128 {
    let (bx, by) = (i128::from(b.x) - i128::from(a.x), i128::from(b.y) - i128::from(a.y));
    let (px, py) = (i128::from(p.x) - i128::from(a.x), i128::from(p.y) - i128::from(a.y));
    bx * py - by * px
}

/// The distance in quanta from `p` to the segment `a`–`b`: integers to the projection test, then
/// IEEE `× ÷ sqrt` on the exact integers' nearest doubles, so every target agrees.
fn to_segment(p: GridPoint, a: GridPoint, b: GridPoint) -> f64 {
    let (dx, dy) = (i128::from(b.x) - i128::from(a.x), i128::from(b.y) - i128::from(a.y));
    let (px, py) = (i128::from(p.x) - i128::from(a.x), i128::from(p.y) - i128::from(a.y));
    let len2 = dx * dx + dy * dy;
    let t = px * dx + py * dy;
    let d2 = if len2 == 0 || t <= 0 {
        (px * px + py * py) as f64
    } else if t >= len2 {
        let (qx, qy) = (i128::from(p.x) - i128::from(b.x), i128::from(p.y) - i128::from(b.y));
        (qx * qx + qy * qy) as f64
    } else {
        let c = cross(a, b, p) as f64;
        c * c / len2 as f64
    };
    d2.sqrt()
}

impl Edges {
    /// The edges of `region` that answer for points in `window`: those with a part in its rows
    /// that do not lie wholly left of it (a point's ray runs to the right). `band` is the row
    /// height; the rows and the insertions are counted first and refused past `max_rows` and
    /// `max_inserts`.
    pub(crate) fn new(region: &MultiPolygon, window: GridRect, band: i64, max_rows: u64, max_inserts: u64) -> Result<Self, ScatterError> {
        Self::of_loops(region.rings().map(|r| r.points()), window, band, max_rows, max_inserts)
    }

    /// [`Edges::new`] of closed loops (each closing from its last point to its first), read by
    /// their non-zero winding: a region's rings, or a shape read for a window ([`crate::Clip`]).
    pub(crate) fn of_loops<'a>(
        loops: impl IntoIterator<Item = &'a [GridPoint]>,
        window: GridRect,
        band: i64,
        max_rows: u64,
        max_inserts: u64,
    ) -> Result<Self, ScatterError> {
        let band = band.max(1);
        let (y0, y1) = (window.min().y, window.max().y);
        let nrows = ((i128::from(y1) - i128::from(y0)) / i128::from(band) + 1) as u64;
        if nrows > max_rows {
            return Err(ScatterError::TooManyCells { needed: nrows, max: max_rows });
        }
        let row = |y: i64| ((i128::from(y) - i128::from(y0)) / i128::from(band)).clamp(0, i128::from(nrows) - 1) as usize;
        let mut kept = Vec::new();
        let mut inserts: u64 = 0;
        for pts in loops {
            for (i, &a) in pts.iter().enumerate() {
                let b = pts.get(i + 1).copied().or(pts.first().copied()).unwrap_or(a);
                let (ylo, yhi) = (a.y.min(b.y), a.y.max(b.y));
                let xmax = a.x.max(b.x);
                if yhi < y0 || ylo > y1 || xmax < window.min().x {
                    continue;
                }
                let (r0, r1) = (row(ylo), row(yhi));
                inserts = inserts.saturating_add((r1 - r0 + 1) as u64);
                if inserts > max_inserts {
                    return Err(ScatterError::ShapeTooComplex { needed: inserts, max: max_inserts });
                }
                kept.push((r0, r1, Edge { a, b, xmin: a.x.min(b.x), xmax }));
            }
        }
        let mut rows: Vec<Vec<Edge>> = (0..nrows).map(|_| Vec::new()).collect();
        for (r0, r1, e) in kept {
            for r in rows.iter_mut().take(r1 + 1).skip(r0) {
                r.push(e);
            }
        }
        Ok(Edges { band, y0, rows })
    }

    fn row_of(&self, y: i64) -> Option<usize> {
        let r = (i128::from(y) - i128::from(self.y0)).div_euclid(i128::from(self.band));
        usize::try_from(r).ok().filter(|&r| r < self.rows.len())
    }

    /// Whether `p` is inside the region (non-zero winding), exactly. A point whose row is outside
    /// the window is outside.
    pub(crate) fn inside(&self, p: GridPoint) -> bool {
        let Some(row) = self.row_of(p.y).and_then(|r| self.rows.get(r)) else {
            return false;
        };
        let mut winding: i64 = 0;
        for e in row {
            if e.xmax < p.x {
                continue;
            }
            if e.a.y <= p.y {
                if e.b.y > p.y && cross(e.a, e.b, p) > 0 {
                    winding += 1;
                }
            } else if e.b.y <= p.y && cross(e.a, e.b, p) < 0 {
                winding -= 1;
            }
        }
        winding != 0
    }

    /// The distance in quanta from `p` to the region's boundary, or `radius` when it is farther.
    pub(crate) fn distance_within(&self, p: GridPoint, radius: f64) -> f64 {
        let r = radius.max(0.0);
        // Within ±2⁶² by the callers' bounds: the conversion saturates and the rows clamp.
        let reach = r.ceil() as i64;
        let (lo, hi) = (p.y.saturating_sub(reach), p.y.saturating_add(reach));
        let first = (i128::from(lo) - i128::from(self.y0)).div_euclid(i128::from(self.band)).max(0);
        let last = (i128::from(hi) - i128::from(self.y0)).div_euclid(i128::from(self.band)).min(self.rows.len() as i128 - 1);
        let mut best = r;
        let mut i = first;
        while i <= last {
            if let Some(row) = usize::try_from(i).ok().and_then(|i| self.rows.get(i)) {
                for e in row {
                    if e.xmax.saturating_add(reach) < p.x || e.xmin.saturating_sub(reach) > p.x {
                        continue;
                    }
                    best = best.min(to_segment(p, e.a, e.b));
                }
            }
            i += 1;
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Stream(u64);
    impl Stream {
        fn next(&mut self, most: i64) -> i64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % (2 * most + 1).unsigned_abs()) as i64 - most
        }
    }

    /// Whether `p` is in the loops by the winding of them all, asked of every edge.
    fn wound(loops: &[Vec<GridPoint>], p: GridPoint) -> bool {
        let of = |l: &Vec<GridPoint>| {
            let edges = (0..l.len()).map(|i| (l[i], l[(i + 1) % l.len()]));
            let up = |(a, b): (GridPoint, GridPoint)| match (a.y <= p.y, b.y <= p.y) {
                (true, false) if cross(a, b, p) > 0 => 1,
                (false, true) if cross(a, b, p) < 0 => -1,
                _ => 0i64,
            };
            edges.map(up).sum::<i64>()
        };
        loops.iter().map(of).sum::<i64>() != 0
    }

    /// What is asked of the loops one by one, with what is kept of cells, is what asking every edge of all of them says: at places anywhere,
    /// at corners and on edges, small loops and large ones, with few places to a cell and with many.
    #[test]
    fn loops_asked_by_cells_answer_as_every_edge_does() {
        let mut s = Stream(0x9e37_79b9_7f4a_7c15);
        for round in 0..200i64 {
            let wide = [12, 400, 90_000][round as usize % 3];
            let window = GridRect::new(GridPoint::new(-wide, -wide), GridPoint::new(wide, wide));
            // Triangles and four-cornered shapes run round one way, some past the window.
            let hull = |s: &mut Stream| {
                let at = GridPoint::new(s.next(wide), s.next(wide));
                let far = [wide / 8 + 1, wide][usize::from(s.next(9) == 0)];
                let [w, h] = [s.next(far).abs() + 1, s.next(far).abs() + 1];
                let of = |x: i64, y: i64| GridPoint::new(at.x + x, at.y + y);
                if s.next(1) == 0 { vec![of(0, 0), of(w, h / 3), of(w / 2, h)] } else { vec![of(-w, 0), of(0, -h), of(w, 0), of(0, h)] }
            };
            let hulls: Vec<Vec<GridPoint>> = (0..1 + s.next(30).abs()).map(|_| hull(&mut s)).collect();
            let outlines: Vec<Vec<GridPoint>> = (0..s.next(4).abs()).map(|_| hull(&mut s)).collect();
            let kept = Hulls::new(&hulls, window);
            let mut lines = Outlines::new(&outlines, window, wide / 6 + 1, 1 << 12, 1 << 20).unwrap();
            let edges: Vec<(GridPoint, GridPoint)> = outlines.iter().flat_map(|l| (0..l.len()).map(|i| (l[i], l[(i + 1) % l.len()]))).collect();
            let mut last = GridPoint::new(0, 0);
            for ask in 0..400 {
                let corner = hulls.iter().chain(&outlines).flatten().nth(ask).copied().filter(|p| window.contains(*p));
                let p = corner.unwrap_or_else(|| GridPoint::new(s.next(wide), s.next(wide)));
                assert_eq!(kept.hold(p), hulls.iter().any(|h| wound(std::slice::from_ref(h), p)), "round {round}: {p:?} in {hulls:?}");
                assert_eq!(lines.inside(p), wound(&outlines, p), "round {round}: {p:?} in {outlines:?}");
                let apart = |p: i128, q: i128| p.signum() * q.signum() > 0;
                let meets = |(a, b): &(GridPoint, GridPoint)| {
                    GridRect::new(GridPoint::new(a.x.min(b.x), a.y.min(b.y)), GridPoint::new(a.x.max(b.x), a.y.max(b.y)))
                        .intersects(&GridRect::new(GridPoint::new(p.x.min(last.x), p.y.min(last.y)), GridPoint::new(p.x.max(last.x), p.y.max(last.y))))
                        && !apart(cross(*a, *b, p), cross(*a, *b, last))
                        && !apart(cross(p, last, *a), cross(p, last, *b))
                };
                assert_eq!(lines.crosses(last, p), edges.iter().any(meets), "round {round}: {last:?} to {p:?} over {outlines:?}");
                last = p;
            }
        }
    }
}
