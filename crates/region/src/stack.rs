//! The append-only stack rule (CONCEPT §2.5, B.4): one entry's body applied to a stored outline,
//! and the owner of every piece of the new boundary. See the [module](super) docs.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

use fantasymapcraft_base::{Limits, Mu, ObjectId};
use fantasymapcraft_brush_model::recipe::{EdgeTerm, Kind};
use fantasymapcraft_brush_model::{Mode, Outline, Owner, OwnerInterval, OwnerSpan, PolygonEntry, Recipe, Ribbon};
use fantasymapcraft_geom::{BYTES_PER_EDGE, BoolOp, BooleanBudget, GeomError, GridPoint, GridRect, MultiPolygon, Ring, boolean};

use fantasymapcraft_brush::{BodyBudget, BrushError, OutTaper, ribbon_body};

/// How far, in quanta, a source segment may lie from an output edge and still be the segment the
/// edge came from. The boolean rounds a crossing to the grid (under one quantum), and an edge
/// between two rounded crossings can sit a little further from its source; the wider tolerances are
/// tried only for an edge that finds no source at the narrower one.
pub const SNAP_TOLERANCES: [i64; 3] = [2, 4, 8];

/// What one application may cost.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RegionBudget {
    /// The budget of the boolean, checked before its sweep: the outline's and the body's vertices
    /// together, and the pairs of their edges whose bounds overlap; under a byte cap
    /// (`max_bytes`, #271b) its working memory, by its bound, refused past it before it runs.
    pub boolean: BooleanBudget,
}

/// The result of [`stack_apply`].
#[derive(Clone, Debug, PartialEq)]
pub struct Applied {
    /// The new stored outline; the old one itself (shared, not copied) when nothing changed.
    pub outline: Outline,
    /// Whether any vertex changed.
    pub geometry_changed: bool,
    /// Whether any owner span changed (an identical repeated stroke changes owners only).
    pub owners_changed: bool,
    /// The dirty area: the body's bounds grown by the widest snap tolerance. Outside it every old
    /// edge the body does not cut is kept with its spans (or, on an outline stored before `geom`'s
    /// pairing rule, cut otherwise along its line with them); the kept piece of an edge the body
    /// cuts can be split beyond it, where it now crosses the ring's own edges. `None` for an empty
    /// body.
    pub dirty: Option<GridRect>,
    /// The bounds of every edge that was added, removed or given other spans; `None` when there
    /// is none. It can reach beyond `dirty`: an edge the body cuts changes as a whole, however far
    /// its other end is. What is derived from edges (the rough edge) is re-derived from this.
    pub changed: Option<GridRect>,
}

impl Applied {
    /// Whether the entry changed the outline at all; `false` is the honest "no change" (HP-01 rule 5).
    pub fn is_change(&self) -> bool {
        self.geometry_changed || self.owners_changed
    }
}

fn dx(p: GridPoint, q: GridPoint) -> (i128, i128) {
    (i128::from(q.x) - i128::from(p.x), i128::from(q.y) - i128::from(p.y))
}

/// `(b − a) × (c − a)`, exact.
pub(crate) fn cross(a: GridPoint, b: GridPoint, c: GridPoint) -> i128 {
    let ((ux, uy), (vx, vy)) = (dx(a, b), dx(a, c));
    ux * vy - uy * vx
}

/// `(b − a) · (c − a)`, exact.
pub(crate) fn dot(a: GridPoint, b: GridPoint, c: GridPoint) -> i128 {
    let ((ux, uy), (vx, vy)) = (dx(a, b), dx(a, c));
    ux * vx + uy * vy
}

fn gcd(mut a: i128, mut b: i128) -> i128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a.abs()
}

/// The parameter of `p` projected on `s0 → s1`, 0 to 1; exact at the two ends.
fn param(s0: GridPoint, s1: GridPoint, p: GridPoint) -> f64 {
    if p == s0 {
        0.0
    } else if p == s1 {
        1.0
    } else {
        (dot(s0, s1, p) as f64 / dot(s0, s1, s1) as f64).clamp(0.0, 1.0)
    }
}

/// `rect` grown by `by` quanta on every side.
pub(crate) fn grow(rect: GridRect, by: i64) -> GridRect {
    let (lo, hi) = (rect.min(), rect.max());
    GridRect::new(GridPoint::new(lo.x.saturating_sub(by), lo.y.saturating_sub(by)), GridPoint::new(hi.x.saturating_add(by), hi.y.saturating_add(by)))
}

/// A source boundary segment: an edge of the body, or an edge of the old outline with its spans.
#[derive(Clone, Copy)]
struct Source<'a> {
    a: GridPoint,
    b: GridPoint,
    /// The body's segment number, or `None` for an edge of the old outline.
    body: Option<u32>,
    /// The old edge's spans (empty for a body edge).
    spans: &'a [OwnerSpan],
}

/// A source that runs along an output edge within the tolerance, over `lo..hi` in lattice steps of
/// the edge.
struct Candidate {
    source: usize,
    lo: f64,
    hi: f64,
}

/// One span of an output edge before it is stored: it starts at lattice step `k`.
struct Piece {
    k: i128,
    interval: OwnerInterval,
}

/// An output edge and its lattice: the `g + 1` grid points on it, `g` steps apart.
struct Edge {
    a: GridPoint,
    b: GridPoint,
    g: i128,
}

impl Edge {
    fn step(&self) -> (i128, i128) {
        let (ex, ey) = dx(self.a, self.b);
        (ex / self.g, ey / self.g)
    }

    /// The grid point at lattice step `k`.
    fn at(&self, k: i128) -> GridPoint {
        let (sx, sy) = self.step();
        GridPoint::new(self.a.x + i64::try_from(sx * k).unwrap_or(0), self.a.y + i64::try_from(sy * k).unwrap_or(0))
    }

    /// Twice the point at `half` half steps.
    fn twice_at(&self, half: i128) -> (i128, i128) {
        let (sx, sy) = self.step();
        (2 * i128::from(self.a.x) + sx * half, 2 * i128::from(self.a.y) + sy * half)
    }
}

/// Splicing (B.4): the pieces of an output edge as its spans, adjoining intervals of one source
/// segment one span.
fn splice(edge: &Edge, pieces: Vec<Piece>) -> Vec<OwnerSpan> {
    let mut spans: Vec<OwnerSpan> = Vec::with_capacity(pieces.len());
    for p in pieces {
        if let Some(last) = spans.last_mut()
            && last.interval.owner == p.interval.owner
            && last.interval.segment == p.interval.segment
            && last.interval.t[1] == p.interval.t[0]
        {
            last.interval.t[1] = p.interval.t[1];
        } else {
            spans.push(OwnerSpan { from: edge.at(p.k), interval: p.interval });
        }
    }
    spans
}

/// The line an edge lies on, with its direction: the edge's step in lowest terms and where the
/// line crosses (`step × a`). Edges with equal keys lie on one line and run the same way.
type Line = (i128, i128, i128);

fn line_of(a: GridPoint, b: GridPoint) -> Line {
    let (ex, ey) = dx(a, b);
    let g = gcd(ex, ey).max(1);
    let (sx, sy) = (ex / g, ey / g);
    (sx, sy, sx * i128::from(a.y) - sy * i128::from(a.x))
}

/// Where `p` lies along a line of direction `step`: increasing the way the line runs.
fn along_line(step: (i128, i128), p: GridPoint) -> i128 {
    step.0 * i128::from(p.x) + step.1 * i128::from(p.y)
}

/// The old edges of a stored outline by the line they lie on, for output edges that are not old
/// edges and reach beyond the dirty area: an outline stored before `geom`'s pairing rule
/// (P1b-O1b) can have its touching points paired otherwise by the next boolean, however far away,
/// so that old edges join into one or one splits in two there (the same boundary, cut otherwise).
///
/// Each line's edges are sorted by where they start along it: the edges of a well-formed outline
/// that run one way along one line do not overlap, so their ends are in the same order, and the
/// edges overlapping an output edge are found by a binary search and read in order. Every query
/// is charged its search steps and the edges it reads, against a cap given at the start
/// ([`BrushError::TooManyOwnerReads`]).
struct Lines<'a> {
    by_line: BTreeMap<Line, Vec<Source<'a>>>,
    reads: Cell<u64>,
    cap: u64,
    /// The old edges indexed (and sorted), not charged against the read `cap`: the whole
    /// outline's on the uncapped whole-ring path, only queried lines in a capped replay,
    /// and those the change read on the cell path (#155).
    indexed: u64,
}

impl<'a> Lines<'a> {
    fn new(old: &BTreeMap<(GridPoint, GridPoint), &'a [OwnerSpan]>, cap: u64, needed: Option<&[Line]>) -> Self {
        let mut by_line: BTreeMap<_, Vec<_>> = BTreeMap::new();
        let mut indexed = 0;
        for (&(a, b), &spans) in old {
            if needed.is_some_and(|lines| lines.binary_search(&line_of(a, b)).is_err()) {
                continue;
            }
            indexed += 1;
            // Two initial slots avoid the default four-slot allocation for singleton
            // lines in a capped replay; subsequent growth doubles as usual.
            by_line.entry(line_of(a, b)).or_insert_with(|| Vec::with_capacity(if needed.is_some() { 2 } else { 0 })).push(Source { a, b, body: None, spans });
        }
        for (&(sx, sy, _), edges) in by_line.iter_mut() {
            edges.sort_unstable_by_key(|o| (along_line((sx, sy), o.a), along_line((sx, sy), o.b)));
        }
        Self { by_line, reads: Cell::new(0), cap, indexed }
    }

    fn charge(&self, n: u64) -> Result<(), BrushError> {
        let reads = self.reads.get().saturating_add(n);
        self.reads.set(reads);
        if reads > self.cap { Err(BrushError::TooManyOwnerReads { cap: self.cap }) } else { Ok(()) }
    }

    /// The old edges on the output edge `a → b`'s line, running its way, that overlap it in more
    /// than a point, each with the lattice steps of the output edge it covers, in order.
    fn along(&self, edge: &Edge) -> Result<Vec<(i128, i128, Source<'a>)>, BrushError> {
        let step = edge.step();
        // The lattice step of a grid point on the edge's line (every grid point on it is one).
        let k = |q: GridPoint| if step.0 != 0 { (i128::from(q.x) - i128::from(edge.a.x)) / step.0 } else { (i128::from(q.y) - i128::from(edge.a.y)) / step.1 };
        let line = line_of(edge.a, edge.b);
        let Some(edges) = self.by_line.get(&line) else { return Ok(Vec::new()) };
        let dir = (line.0, line.1);
        let (from, to) = (along_line(dir, edge.a), along_line(dir, edge.b));
        // The first edge that ends past the output edge's start.
        let first = edges.partition_point(|o| along_line(dir, o.b) <= from);
        self.charge(u64::from(usize::BITS - edges.len().leading_zeros()))?;
        let mut out = Vec::new();
        for &o in edges.iter().skip(first).take_while(|o| along_line(dir, o.a) < to) {
            self.charge(1)?;
            let (k0, k1) = (k(o.a).max(0), k(o.b).min(edge.g));
            if k0 < k1 {
                out.push((k0, k1, o));
            }
        }
        Ok(out)
    }

    /// The spans of an output edge outside the dirty area that is not an old edge, carried from the
    /// old edges along it, exactly; `Ok(None)` unless they cover it end to end without overlap.
    fn carry(&self, a: GridPoint, b: GridPoint) -> Result<Option<Vec<OwnerSpan>>, BrushError> {
        let (ex, ey) = dx(a, b);
        let edge = Edge { a, b, g: gcd(ex, ey).max(1) };
        let mut pieces = Vec::new();
        let mut at = 0;
        for (k0, k1, o) in self.along(&edge)? {
            if k0 != at || Resolver::old_piece(&o, &edge, k0, k1, &mut pieces).is_none() {
                return Ok(None);
            }
            at = k1;
        }
        Ok((at == edge.g).then(|| splice(&edge, pieces)))
    }
}

struct Resolver<'a> {
    sources: Vec<Source<'a>>,
    /// The sources by the buckets their bounds touch.
    buckets: BTreeMap<(i64, i64), Vec<u32>>,
    shift: u32,
    area: GridRect,
    /// `+1` when the body's boundary keeps its direction in the result (`Add`), `−1` when it is
    /// reversed (`Remove`).
    body_sign: i128,
    owner: Owner,
}

impl<'a> Resolver<'a> {
    fn shift(area: GridRect) -> u32 {
        let extent = (area.max().x - area.min().x).max(area.max().y - area.min().y).max(1);
        (64 - (extent / 64).leading_zeros()).max(6)
    }

    fn cell_bounds(area: GridRect, shift: u32, rect: GridRect) -> (i64, i64, i64, i64) {
        let clip = |v: i64, lo: i64, hi: i64| v.clamp(lo, hi) >> shift;
        let (lo, hi) = (area.min(), area.max());
        (clip(rect.min().x, lo.x, hi.x), clip(rect.max().x, lo.x, hi.x), clip(rect.min().y, lo.y, hi.y), clip(rect.max().y, lo.y, hi.y))
    }

    fn cells(&self, rect: GridRect) -> impl Iterator<Item = (i64, i64)> + use<> {
        let (x0, x1, y0, y1) = Self::cell_bounds(self.area, self.shift, rect);
        (x0..=x1).flat_map(move |x| (y0..=y1).map(move |y| (x, y)))
    }

    /// No allocation: count every push and bound occupied cells by both pushes and grid size.
    fn bucket_bytes(sources: impl Iterator<Item = (GridPoint, GridPoint)>, area: GridRect) -> u64 {
        let shift = Self::shift(area);
        let cells = |rect| {
            let (x0, x1, y0, y1) = Self::cell_bounds(area, shift, rect);
            ((x1 - x0 + 1) as u64).saturating_mul((y1 - y0 + 1) as u64)
        };
        let pushes = sources.map(|(a, b)| cells(GridRect::new(a, b))).fold(0u64, u64::saturating_add);
        // Vec<u32>: minimum four slots and doubling, at most 16 bytes per push.
        // BTreeMap: 128 bytes per occupied cell bounds a minimally occupied node's
        // key/Vec slots, child pointers and header at minimum occupancy;
        // 512 more covers an underfull root, including a singleton map.
        pushes.saturating_mul(16).saturating_add(pushes.min(cells(area)).saturating_mul(128)).saturating_add(if pushes == 0 { 0 } else { 512 })
    }

    fn new(sources: Vec<Source<'a>>, area: GridRect, body_sign: i128, owner: Owner) -> Self {
        let shift = Self::shift(area);
        let mut this = Self { sources, buckets: BTreeMap::new(), shift, area, body_sign, owner };
        for i in 0..this.sources.len() {
            let Some(s) = this.sources.get(i) else { continue };
            for cell in this.cells(GridRect::new(s.a, s.b)) {
                this.buckets.entry(cell).or_default().push(u32::try_from(i).unwrap_or(u32::MAX));
            }
        }
        this
    }

    fn candidates(&self, a: GridPoint, b: GridPoint, g: i128, tol: i64) -> Vec<Candidate> {
        let mut found: Vec<u32> = self.cells(grow(GridRect::new(a, b), tol)).filter_map(|c| self.buckets.get(&c)).flatten().copied().collect();
        found.sort_unstable();
        found.dedup();
        let len2 = dot(a, b, b) as f64;
        let (len, tol, steps) = (len2.sqrt(), tol as f64, g as f64);
        let mut out = Vec::new();
        for i in found {
            let Some(s) = self.sources.get(i as usize) else { continue };
            let sign = if s.body.is_some() { self.body_sign } else { 1 };
            let ((ex, ey), (sx, sy)) = (dx(a, b), dx(s.a, s.b));
            if (ex * sx + ey * sy) * sign <= 0 {
                continue;
            }
            // Signed distances of the source's ends from the edge's line, and where along the
            // source it stays within the tolerance.
            let (d0, d1) = (cross(a, b, s.a) as f64 / len, cross(a, b, s.b) as f64 / len);
            let (mut t0, mut t1) = (0.0f64, 1.0f64);
            if d0 == d1 {
                if d0.abs() > tol {
                    continue;
                }
            } else {
                let (p, q) = ((-tol - d0) / (d1 - d0), (tol - d0) / (d1 - d0));
                (t0, t1) = (p.min(q).max(0.0), p.max(q).min(1.0));
                if t0 >= t1 {
                    continue;
                }
            }
            let (u0, u1) = (dot(a, b, s.a) as f64 / len2 * steps, dot(a, b, s.b) as f64 / len2 * steps);
            let (p, q) = (u0 + t0 * (u1 - u0), u0 + t1 * (u1 - u0));
            let (lo, hi) = (p.min(q).max(0.0), p.max(q).min(steps));
            if hi - lo > 1e-9 {
                out.push(Candidate { source: i as usize, lo, hi });
            }
        }
        out
    }

    /// Whether the old edge `old` lies strictly outside the body beside its edge `body`, at the
    /// point of the output edge whose doubled coordinates are `twice` (so that the middle of a
    /// lattice step can be asked about): then the old edge is the boundary there, and otherwise
    /// (inside or coincident) the body's is, by stack order.
    ///
    /// Exact integers throughout. When the old edge's ends are on different sides, the point is
    /// projected on the old edge at `t = n ÷ d`, kept within its ends, and the side there is the
    /// sign of `c0 · (d − n) + c1 · n`, compared as two products that fit `u128` for any
    /// coordinates on a map (differences under 2³¹, so a cross product under 2⁶³ and `d` under
    /// 2⁶⁴). It only falls (or stays) as the point moves along the edge, so the place where the
    /// owner changes can be searched for.
    fn old_is_outer(old: &Source<'_>, body: &Source<'_>, twice: (i128, i128)) -> bool {
        // Positive on the outside of a body edge (rings keep the region on one side).
        let (c0, c1) = (cross(body.a, body.b, old.a), cross(body.a, body.b, old.b));
        if c0 > 0 && c1 > 0 {
            return true;
        }
        if c0 <= 0 && c1 <= 0 {
            return false;
        }
        let (ex, ey) = dx(old.a, old.b);
        let d = 2 * (ex * ex + ey * ey);
        let n = (ex * (twice.0 - 2 * i128::from(old.a.x)) + ey * (twice.1 - 2 * i128::from(old.a.y))).clamp(0, d);
        let (at_a, at_b) = (c0.unsigned_abs().checked_mul((d - n).unsigned_abs()), c1.unsigned_abs().checked_mul(n.unsigned_abs()));
        let (outside, inside) = if c0 > 0 { (at_a, at_b) } else { (at_b, at_a) };
        // Off any map the products could overflow: then it is not known to be outside.
        matches!((outside, inside), (Some(p), Some(q)) if p > q)
    }

    /// The spans of the old edge `o` that lattice steps `k0..k1` of the output edge cover, each
    /// from its own start.
    fn old_piece(o: &Source<'_>, edge: &Edge, k0: i128, k1: i128, pieces: &mut Vec<Piece>) -> Option<()> {
        let (a, b, g) = (edge.a, edge.b, edge.g);
        let (p0, p1) = (edge.at(k0), edge.at(k1));
        let n = o.spans.len();
        let from = |i: usize| if i >= n { Some(o.b) } else { o.spans.get(i).map(|s| s.from) };
        let (q0, q1) = (param(o.a, o.b, p0), param(o.a, o.b, p1));
        let mut starts: Vec<(i128, usize)> = Vec::new();
        for i in 0..n {
            let (Some(f), Some(next)) = (from(i), from(i + 1)) else { continue };
            let (s0, s1) = (param(o.a, o.b, f), param(o.a, o.b, next));
            if s0.max(q0) >= s1.min(q1) {
                continue;
            }
            let k = if s0 <= q0 { k0 } else { (dot(a, b, f) as f64 / dot(a, b, b) as f64 * g as f64).round_ties_even() as i128 };
            if k < k1 && starts.last().is_none_or(|l| l.0 < k) {
                starts.push((k.max(k0), i));
            }
        }
        if starts.is_empty() {
            return None;
        }
        for (j, &(k, i)) in starts.iter().enumerate() {
            let (start, end) = (edge.at(k), starts.get(j + 1).map_or(p1, |n| edge.at(n.0)));
            let (span, f, next) = (o.spans.get(i)?, from(i)?, from(i + 1)?);
            let [t0, t1] = span.interval.t;
            let (s0, s1) = (param(o.a, o.b, f), param(o.a, o.b, next));
            let at = |p: GridPoint| {
                if p == f {
                    t0
                } else if p == next {
                    t1
                } else {
                    t0 + ((param(o.a, o.b, p) - s0) / (s1 - s0)).clamp(0.0, 1.0) * (t1 - t0)
                }
            };
            let t = [at(start), at(end)];
            if t[0] == t[1] {
                return None;
            }
            pieces.push(Piece { k, interval: OwnerInterval { t, ..span.interval } });
        }
        Some(())
    }

    /// The spans of the output edge `a → b` at one tolerance; `None` when a part of it finds no
    /// source.
    fn resolve(&self, a: GridPoint, b: GridPoint, tol: i64) -> Option<Vec<OwnerSpan>> {
        let (ex, ey) = dx(a, b);
        let g = gcd(ex, ey).max(1);
        let edge = Edge { a, b, g };
        let candidates = self.candidates(a, b, g, tol);
        let mut breaks: Vec<i128> = vec![0, g];
        for c in &candidates {
            breaks.extend([c.lo, c.hi].iter().map(|u| u.round_ties_even() as i128).filter(|k| (1..g).contains(k)));
        }
        breaks.sort_unstable();
        breaks.dedup();
        let mut pieces: Vec<Piece> = Vec::new();
        for w in breaks.windows(2) {
            let [k0, k1] = *w else { continue };
            let overlap = |c: &Candidate| c.hi.min(k1 as f64) - c.lo.max(k0 as f64);
            let best = candidates.iter().map(overlap).fold(0.0, f64::max);
            if best <= 0.0 {
                return None;
            }
            let pick = |body: bool| {
                let of_kind = candidates.iter().filter(|c| self.sources.get(c.source).is_some_and(|s| s.body.is_some() == body));
                of_kind
                    .filter(|c| overlap(c) >= 0.5 * best)
                    .fold(None::<&Candidate>, |m, c| if m.is_some_and(|m| overlap(m) >= overlap(c)) { m } else { Some(c) })
            };
            let source = |c: Option<&Candidate>| c.and_then(|c| self.sources.get(c.source));
            let (body, old) = (source(pick(true)), source(pick(false)));
            if body.is_none() && old.is_none() {
                return None;
            }
            // The window in at most two parts, each the old edge's or the body's. Where both run
            // along it, the old edge owns what is strictly outside the body, asked at the middle
            // of each lattice step; and where that changes within the window (the sources cross
            // there) the window is cut at the lattice point nearest the crossing, found by
            // bisection on the exact predicate.
            let mut parts = [(k0, k1, old.is_some()), (k1, k1, false)];
            if let (Some(s), Some(o)) = (body, old) {
                let outer = |step: i128| Self::old_is_outer(o, s, edge.twice_at(2 * step + 1));
                let (first, last) = (outer(k0), outer(k1 - 1));
                parts = [(k0, k1, first), (k1, k1, last)];
                if first != last {
                    let (mut lo, mut hi) = (k0, k1 - 1);
                    while hi - lo > 1 {
                        let mid = lo + (hi - lo) / 2;
                        if outer(mid) == first {
                            lo = mid;
                        } else {
                            hi = mid;
                        }
                    }
                    parts = [(k0, hi, first), (hi, k1, last)];
                }
            }
            for (k0, k1, old_owns) in parts {
                if k0 == k1 {
                    continue;
                }
                if old_owns {
                    Self::old_piece(old?, &edge, k0, k1, &mut pieces)?;
                } else {
                    self.body_piece(body?, k0, edge.at(k0), edge.at(k1), &mut pieces)?;
                }
            }
        }
        Some(splice(&edge, pieces))
    }

    fn body_piece(&self, s: &Source<'_>, k: i128, p0: GridPoint, p1: GridPoint, pieces: &mut Vec<Piece>) -> Option<()> {
        let t = [param(s.a, s.b, p0), param(s.a, s.b, p1)];
        if t[0] == t[1] {
            return None;
        }
        pieces.push(Piece { k, interval: OwnerInterval { owner: self.owner, segment: s.body?, t } });
        Some(())
    }
}

/// Applies one entry to a stored outline (the append-only stack rule): `Add` is `outline ∪ body`,
/// `Remove` is `outline − body`, with every edge of the result owned (see the [module](super)
/// docs for the owner rule and the segment numbering). `owner` is the entry, the topmost of its
/// stack. Base runs need no parameter: the stored outline already names them, and they are carried
/// like any other owner.
///
/// Refused before any work: inputs over `budget.boolean` (under its byte cap, a boolean whose edge
/// term or bound passes it, as `geom`'s `TooMuchMemory`) or off the map. Refused after it: an
/// outline over `brush-model`'s outline caps, and an edge whose source cannot be found within the
/// widest of [`SNAP_TOLERANCES`] ([`BrushError::OwnerUnresolved`]).
pub fn stack_apply(outline: &Outline, body: &MultiPolygon, mode: Mode, owner: ObjectId, limits: &Limits, budget: &RegionBudget) -> Result<Applied, BrushError> {
    // The whole-ring boolean reads the outline as one region, a copy: the reference the cell path
    // ([`crate::stack_apply_in`], P1b-O4b) equals, and what the commit and the cell path's own
    // fallback use.
    stack_apply_over(outline, &outline.to_region(), body, mode, owner, limits, budget)
}

/// Replay-only whole-ring step. Charge the copy before making it, then the boolean and
/// owner/outline phases separately: their working storage does not coexist.
pub(crate) fn replay_whole(
    outline: &Outline,
    body: &MultiPolygon,
    mode: Mode,
    owner: ObjectId,
    limits: &Limits,
    budget: &RegionBudget,
) -> Result<Applied, BrushError> {
    let cap = budget.boolean.max_bytes;
    if cap == u64::MAX {
        return stack_apply(outline, body, mode, owner, limits, budget);
    }
    let copy = crate::cells::region_copy(outline.vertex_count());
    let body_vertices = body.rings().map(|r| r.points().len() as u64).fold(0, u64::saturating_add);
    let vertices = (outline.vertex_count() as u64).saturating_add(body_vertices);
    let dirty = dirty_of(body);
    let old_sources =
        outline.rings().flat_map(|r| r.edge_spans()).filter(|(a, b, _)| dirty.is_some_and(|d| GridRect::new(*a, *b).intersects(&d))).count() as u64;
    // The local source vectors get the rest of the established whole-step allowance.
    // Owners::new separately charges bucket coverage and the optional line index
    // from counts before constructing them; distant edges also need their map slots.
    let sources = body_vertices.saturating_add(old_sources).saturating_mul(crate::WHOLE_STEP_PER_VERTEX - 256);
    whole_charge(outline.span_count().saturating_sub(outline.vertex_count()) as u64, vertices, copy.saturating_add(sources), cap)?;
    let mut within = *budget;
    within.boolean.max_bytes = cap.saturating_sub(copy);
    let before = outline.to_region();
    apply_counting_with_room(outline, &before, (body, mode, owner), limits, &within, Some((copy, cap, sources))).map(|(applied, _)| applied).map_err(
        |e| match e {
            BrushError::Geom(GeomError::TooMuchMemory { needed, cap: refused }) if refused != cap => {
                BrushError::Geom(GeomError::TooMuchMemory { needed: needed.saturating_add(copy), cap })
            }
            e => e,
        },
    )
}

/// The owner phase after releasing the output-edge list: maps, kept-edge set, output
/// region and span vectors (256 bytes per vertex), plus extra spans in temporary
/// vectors, the result and final sharing. The separate sharing build charges its own new chunks, trees and scratch after these maps are dropped.
fn whole_charge(extra_spans: u64, vertices: u64, copy: u64, cap: u64) -> Result<(), BrushError> {
    let needed = copy.saturating_add(vertices.saturating_mul(256)).saturating_add(extra_spans.saturating_mul(4 * size_of::<OwnerSpan>() as u64));
    if needed > cap {
        return Err(BrushError::Geom(GeomError::TooMuchMemory { needed, cap }));
    }
    Ok(())
}

/// [`stack_apply`] given `before`, the outline's region ([`Outline::to_region`]), for a caller that
/// applies many bodies to one outline and keeps that copy.
pub(crate) fn stack_apply_over(
    outline: &Outline,
    before: &MultiPolygon,
    body: &MultiPolygon,
    mode: Mode,
    owner: ObjectId,
    limits: &Limits,
    budget: &RegionBudget,
) -> Result<Applied, BrushError> {
    apply_counting(outline, before, body, mode, owner, limits, budget).map(|(applied, _)| applied)
}

/// The boolean of an application within `budget`. Under a byte cap (`budget.max_bytes` other than
/// `u64::MAX`, #271b) the edge term of its bound (`geom::BYTES_PER_EDGE` an input edge) is refused
/// past the cap first, as [`GeomError::TooMuchMemory`]: it holds what the bound's own counting
/// allocates (#277), so that counting stays within the cap; then `geom` counts the bound and
/// refuses past the cap before its engine allocates. A boolean within the cap gives the uncapped
/// result.
fn capped_boolean(before: &MultiPolygon, body: &MultiPolygon, op: BoolOp, limits: &Limits, budget: &BooleanBudget) -> Result<MultiPolygon, GeomError> {
    let cap = budget.max_bytes;
    if cap != u64::MAX {
        let edges = before.rings().chain(body.rings()).map(|r| r.points().len() as u64).fold(0u64, u64::saturating_add);
        let needed = BYTES_PER_EDGE.saturating_mul(edges);
        if needed > cap {
            return Err(GeomError::TooMuchMemory { needed, cap });
        }
    }
    boolean(before, body, op, limits, budget)
}

/// What gives each output edge of an application its owners (the rule of the [module](super)
/// docs), shared by the whole-ring and the cell-restricted paths: the old edges an output edge may
/// be (with their spans), the resolver over the sources near the dirty area, and the old edges by
/// line for the output edges that reach beyond it.
pub(crate) struct Owners<'a> {
    old_edges: BTreeMap<(GridPoint, GridPoint), &'a [OwnerSpan]>,
    lines: Option<Lines<'a>>,
    resolver: Resolver<'a>,
    dirty: GridRect,
    storage_bytes: u64,
}

impl<'a> Owners<'a> {
    /// The owners of an application of `body` in `mode` as entry `owner` (the entry) to an outline whose edges
    /// `old_edges` are (all of them, or for the cell path all an output edge may be or lie along),
    /// with `old_sources` the old edges whose bounds touch `dirty`, in the outline's order; `output`
    /// the edges whose owners will be asked for (those that reach beyond `dirty` read the old
    /// edges along them). The reads along lines are charged against `cap`.
    pub(crate) fn new(
        (body, mode, owner): (&MultiPolygon, Mode, ObjectId),
        dirty: GridRect,
        old_edges: BTreeMap<(GridPoint, GridPoint), &'a [OwnerSpan]>,
        old_sources: Vec<(GridPoint, GridPoint, &'a [OwnerSpan])>,
        output: &[(GridPoint, GridPoint)],
        (cap, room): (u64, Option<(u64, u64, u64)>),
    ) -> Result<Self, BrushError> {
        // The sources: every body edge, numbered across its rings in order, and the old edges that
        // reach the dirty area.
        let mut sources = Vec::new();
        let mut segment = 0u32;
        for (a, b) in body.rings().flat_map(Ring::edges) {
            sources.push(Source { a, b, body: Some(segment), spans: &[] });
            segment = segment.checked_add(1).ok_or(BrushError::OwnerUnresolved)?;
        }
        sources.extend(old_sources.into_iter().map(|(a, b, spans)| Source { a, b, body: None, spans }));
        // Output edges that are not old edges and reach beyond the dirty area: an old edge the body
        // cuts (its kept piece runs from its far end to the new crossing), and where touching points
        // of a stored outline are paired otherwise now (see [`Lines`]). Any of them builds the index
        // of old edges by line. The old edges along those that reach into the dirty area are sources
        // too (for a cut edge, already among them); those wholly outside it are carried exactly.
        let within = |a: GridPoint, b: GridPoint| dirty.contains(a) && dirty.contains(b);
        let reaching = output.iter().any(|&(a, b)| !within(a, b) && !old_edges.contains_key(&(a, b)));
        let mut lines = None;
        let charge = |bytes: u64| -> Result<(), BrushError> {
            if let Some((held, cap, _)) = room {
                let needed = held.saturating_add(bytes);
                if needed > cap {
                    return Err(BrushError::Geom(GeomError::TooMuchMemory { needed, cap }));
                }
            }
            Ok(())
        };
        // A capped replay indexes only the directed lines that will be queried.
        // Count and charge this exact-sized temporary vector before allocating it.
        // Uncapped callers retain their existing full index.
        let requested = || output.iter().copied().filter(|&(a, b)| !within(a, b) && !old_edges.contains_key(&(a, b)));
        let mut needed = Vec::new();
        let mut storage_bytes = 0;
        if room.is_some() && reaching {
            let count = requested().count();
            storage_bytes = (count as u64).saturating_mul(size_of::<Line>() as u64);
            charge(storage_bytes)?;
            needed = Vec::with_capacity(count);
            needed.extend(requested().map(|(a, b)| line_of(a, b)));
            needed.sort_unstable();
            needed.dedup();
        }
        if reaching {
            let count = if room.is_some() { old_edges.keys().filter(|&&(a, b)| needed.binary_search(&line_of(a, b)).is_ok()).count() } else { old_edges.len() };
            // Each indexed edge enters one line: two initial Source slots, then
            // doubling; 192 bytes per map entry at minimum node occupancy,
            // plus 1024 for an underfull root. Sorting uses no scratch allocation.
            storage_bytes = storage_bytes.saturating_add((count as u64).saturating_mul(2 * size_of::<Source<'_>>() as u64 + 192)).saturating_add(1024);
        }
        charge(storage_bytes)?;
        if reaching {
            let l = Lines::new(&old_edges, cap, room.map(|_| needed.as_slice()));
            for &(a, b) in output {
                if !within(a, b) && GridRect::new(a, b).intersects(&dirty) && !old_edges.contains_key(&(a, b)) {
                    let (ex, ey) = dx(a, b);
                    let edge = Edge { a, b, g: gcd(ex, ey).max(1) };
                    sources.extend(l.along(&edge)?.into_iter().map(|(_, _, o)| o).filter(|o| !GridRect::new(o.a, o.b).intersects(&dirty)));
                }
            }
            lines = Some(l);
        }
        if let Some((_, _, prepaid)) = room {
            // Along-line sources can add more pushes; charge that growth before
            // building the resolver too. The initial sources were counted by the caller.
            let buckets = Resolver::bucket_bytes(sources.iter().map(|s| (s.a, s.b)), dirty);
            storage_bytes = storage_bytes.saturating_add(buckets.saturating_sub(prepaid));
            charge(storage_bytes)?;
        }
        let resolver = Resolver::new(sources, dirty, if mode == Mode::Add { 1 } else { -1 }, Owner::Entry(owner));
        Ok(Self { old_edges, lines, resolver, dirty, storage_bytes })
    }

    /// An allocation-free bound on one resolution's pieces. Two breaks per source,
    /// at most two parts per interval, each reading at most one source's spans.
    /// A far edge may instead concatenate spans along an old line.
    fn span_bound(&self, a: GridPoint, b: GridPoint) -> u64 {
        let near = GridRect::new(a, b).intersects(&self.dirty);
        if !near && let Some(spans) = self.old_edges.get(&(a, b)) {
            return spans.len() as u64;
        }
        let bounds = grow(GridRect::new(a, b), SNAP_TOLERANCES.iter().copied().max().unwrap_or(0));
        // Read the resolver's existing buckets; duplicate references only enlarge the bound.
        let (sources, most) = self
            .resolver
            .cells(bounds)
            .filter_map(|cell| self.resolver.buckets.get(&cell))
            .flatten()
            .filter_map(|&i| self.resolver.sources.get(i as usize))
            .filter(|s| GridRect::new(s.a, s.b).intersects(&bounds))
            .fold((0u64, 1u64), |(n, most), s| (n.saturating_add(1), most.max(s.spans.len() as u64)));
        let resolved = sources.saturating_mul(2).saturating_add(1).saturating_mul(2).saturating_mul(most);
        if near {
            resolved
        } else {
            // carry only reads this directed line. Every piece clips one old edge's
            // spans; summing the line bounds all of them, including partial edges.
            let carried = self
                .lines
                .as_ref()
                .and_then(|l| l.by_line.get(&line_of(a, b)))
                .map_or(0, |edges| edges.iter().map(|e| e.spans.len() as u64).fold(0, u64::saturating_add));
            resolved.max(carried)
        }
    }

    /// The spans of the output edge `a → b`, whether it is an old edge, and whether it changed (it
    /// is not an old edge, or its spans are not the old ones).
    pub(crate) fn resolve(&self, a: GridPoint, b: GridPoint) -> Result<(Vec<OwnerSpan>, bool, bool), BrushError> {
        let old = self.old_edges.get(&(a, b));
        let near = GridRect::new(a, b).intersects(&self.dirty);
        Ok(match old {
            Some(old) if !near => (old.to_vec(), true, false),
            None if !near => {
                let carried = match &self.lines {
                    Some(l) => l.carry(a, b)?,
                    None => None,
                };
                // Not carried along an old edge's line: a part of the kept piece of an edge the
                // body cut, split where the piece now crosses the ring's own edges (the boolean
                // rounds that crossing to a vertex already there, beyond the dirty area). Its
                // source is the cut edge, which reaches the dirty area and is among the
                // resolver's sources: found by the rule that finds the rest of the piece.
                let found = match carried {
                    Some(spans) => spans,
                    None => self.resolved(a, b)?,
                };
                (found, false, true)
            }
            _ => {
                let found = self.resolved(a, b)?;
                let touched = old.is_none_or(|old| *old != found.as_slice());
                (found, old.is_some(), touched)
            }
        })
    }

    /// The spans of the output edge `a → b` from the sources, at the narrowest snap tolerance that
    /// finds one for every part of it.
    fn resolved(&self, a: GridPoint, b: GridPoint) -> Result<Vec<OwnerSpan>, BrushError> {
        SNAP_TOLERANCES.iter().find_map(|&tol| self.resolver.resolve(a, b, tol)).ok_or(BrushError::OwnerUnresolved)
    }

    /// The old edges' reads along lines, search steps included.
    pub(crate) fn reads(&self) -> u64 {
        self.lines.as_ref().map_or(0, |l| l.reads.get())
    }

    /// The old edges indexed by line, if any were.
    pub(crate) fn indexed(&self) -> u64 {
        self.lines.as_ref().map_or(0, |l| l.indexed)
    }

    /// Whether `a → b` is an old edge.
    pub(crate) fn is_old(&self, a: GridPoint, b: GridPoint) -> bool {
        self.old_edges.contains_key(&(a, b))
    }
}

/// The widest snap tolerance: how far the dirty area reaches beyond the body's bounds.
pub(crate) fn dirty_of(body: &MultiPolygon) -> Option<GridRect> {
    let widest = SNAP_TOLERANCES.iter().copied().max().unwrap_or(0);
    body.bounds().map(|b| grow(b, widest))
}

/// The pair budget's reads, as a cap on the reads along lines.
pub(crate) fn reads_cap(budget: &RegionBudget) -> u64 {
    u64::try_from(budget.boolean.max_segment_pairs).unwrap_or(u64::MAX)
}

/// [`stack_apply_over`], and the old edges it read (search steps included) to carry the owners of
/// edges an outline stored before `geom`'s pairing rule had cut otherwise ([`Lines`]).
fn apply_counting(
    outline: &Outline,
    before: &MultiPolygon,
    body: &MultiPolygon,
    mode: Mode,
    owner: ObjectId,
    limits: &Limits,
    budget: &RegionBudget,
) -> Result<(Applied, u64), BrushError> {
    apply_counting_with_room(outline, before, (body, mode, owner), limits, budget, None)
}

fn apply_counting_with_room(
    outline: &Outline,
    before: &MultiPolygon,
    (body, mode, owner): (&MultiPolygon, Mode, ObjectId),
    limits: &Limits,
    budget: &RegionBudget,
    room: Option<(u64, u64, u64)>,
) -> Result<(Applied, u64), BrushError> {
    let unchanged = |dirty| Applied { outline: outline.clone(), geometry_changed: false, owners_changed: false, dirty, changed: None };
    let Some(dirty) = dirty_of(body) else { return Ok((unchanged(None), 0)) };
    let op = match mode {
        Mode::Add => BoolOp::Union,
        Mode::Remove => BoolOp::Difference,
    };
    let region = capped_boolean(before, body, op, limits, &budget.boolean)?;

    let (vertices, output_vertices) = if room.is_some() {
        let input = before.rings().chain(body.rings()).map(|r| r.points().len() as u64).fold(0, u64::saturating_add);
        let output = region.rings().map(|r| r.points().len() as u64).fold(0, u64::saturating_add);
        (input.max(output), output)
    } else {
        (0, 0)
    };
    if let Some((copy, cap, sources)) = room {
        whole_charge(outline.span_count().saturating_sub(outline.vertex_count()) as u64, vertices, copy.saturating_add(sources), cap)?;
    }

    // Count initial bucket coverage without allocating, before Owners::new or its maps.
    let buckets = if room.is_some() {
        let old = outline.rings().flat_map(|r| r.edge_spans()).map(|(a, b, _)| (a, b)).filter(|&(a, b)| GridRect::new(a, b).intersects(&dirty));
        Resolver::bucket_bytes(body.rings().flat_map(Ring::edges).chain(old), dirty)
    } else {
        0
    };
    let room = room.map(|(copy, cap, sources)| (copy, cap, sources.saturating_add(buckets)));
    if let Some((copy, cap, sources)) = room {
        whole_charge(outline.span_count().saturating_sub(outline.vertex_count()) as u64, vertices, copy.saturating_add(sources), cap)?;
    }

    // Every old edge by its ends, to be kept as it is; those that reach the dirty area are sources.
    let mut old_edges: BTreeMap<(GridPoint, GridPoint), &[OwnerSpan]> = BTreeMap::new();
    let mut old_sources = Vec::new();
    for ring in outline.rings() {
        for (a, b, spans) in ring.edge_spans() {
            old_edges.insert((a, b), spans);
            if GridRect::new(a, b).intersects(&dirty) {
                old_sources.push((a, b, spans));
            }
        }
    }
    let output: Vec<(GridPoint, GridPoint)> = region.rings().flat_map(Ring::edges).collect();
    let held = room.map(|(copy, cap, sources)| {
        let extra = outline.span_count().saturating_sub(outline.vertex_count()) as u64;
        (
            copy.saturating_add(sources).saturating_add(vertices.saturating_mul(256)).saturating_add(extra.saturating_mul(4 * size_of::<OwnerSpan>() as u64)),
            cap,
            buckets,
        )
    });
    let owners = Owners::new((body, mode, owner), dirty, old_edges, old_sources, &output, (reads_cap(budget), held))?;
    let room = room.map(|(copy, cap, sources)| (copy, cap, sources.saturating_add(owners.storage_bytes)));
    drop(output);

    let mut all = Vec::new();
    let mut span_count = 0u64;
    let mut changed: Option<GridRect> = None;
    let mut touch = |a: GridPoint, b: GridPoint| changed = Some(changed.map_or(GridRect::new(a, b), |r| r.including(a).including(b)));
    let mut kept = BTreeSet::new();
    for ring in region.rings() {
        let mut spans = Vec::with_capacity(ring.points().len());
        for (a, b) in ring.edges() {
            if let Some((copy, cap, sources)) = room {
                // Bound the next edge's resolver scratch and copied spans without making them.
                let spans = span_count.saturating_add(owners.span_bound(a, b));
                let extra = spans.saturating_sub(output_vertices).max(outline.span_count().saturating_sub(outline.vertex_count()) as u64);
                whole_charge(extra, vertices, copy.saturating_add(sources), cap)?;
            }
            let (found, old, touched) = owners.resolve(a, b)?;
            span_count = span_count.saturating_add(found.len() as u64);
            if old {
                kept.insert((a, b));
            }
            if touched {
                touch(a, b);
            }
            spans.extend(found);
        }
        all.push(spans);
    }
    owners.old_edges.keys().filter(|e| !kept.contains(e)).for_each(|&(a, b)| touch(a, b));
    let geometry_changed = region != *before;
    let owners_changed = all.len() != outline.ring_count() || all.iter().zip(outline.spans()).any(|(now, was)| !now.iter().eq(was));
    let reads = owners.reads();
    if !geometry_changed && !owners_changed {
        return Ok((unchanged(Some(dirty)), reads));
    }
    // The owner maps are not needed while the sharing build makes the next outline.
    drop(owners);
    drop(kept);
    let next = if let Some((copy, cap, _)) = room {
        let spans = all.iter().map(|s| (s.capacity() as u64).saturating_mul(size_of::<OwnerSpan>() as u64)).fold(0, u64::saturating_add);
        let held = copy
            .saturating_add(output_vertices.saturating_mul(2 * size_of::<GridPoint>() as u64))
            .saturating_add((all.capacity() as u64).saturating_mul(128))
            .saturating_add(spans);
        if held > cap {
            return Err(BrushError::Geom(GeomError::TooMuchMemory { needed: held, cap }));
        }
        Outline::new_sharing_within(region, all, outline, cap - held).map_err(|e| match e {
            fantasymapcraft_brush_model::BrushModelError::Geom(GeomError::TooMuchMemory { needed, .. }) => {
                BrushError::Geom(GeomError::TooMuchMemory { needed: held.saturating_add(needed), cap })
            }
            e => e.into(),
        })?
    } else {
        Outline::new_sharing(region, all, outline)?
    };
    Ok((Applied { outline: next, geometry_changed, owners_changed, dirty: Some(dirty), changed }, reads))
}

/// `Ok` if `recipe` paints a region whose edge this build derives: not a mark or another kind
/// ([`BrushError::NotARegion`]), and no `Feather` term.
pub(crate) fn check_region_recipe(recipe: &Recipe) -> Result<(), BrushError> {
    recipe.validate()?;
    if recipe.kind != Kind::Region {
        return Err(BrushError::NotARegion);
    }
    if recipe.edge.iter().any(|t| matches!(t, EdgeTerm::Feather { .. })) {
        return Err(BrushError::UnsupportedTerm("a feathered edge"));
    }
    Ok(())
}

/// Seals a land stroke: the whole ribbon's body ([`ribbon_body`]) applied once, owned by the
/// ribbon. Refused for a brush that is not a region brush, and as [`ribbon_body`] and
/// [`stack_apply`] refuse.
pub fn apply_ribbon(
    outline: &Outline,
    ribbon: &Ribbon,
    recipe: &Recipe,
    min_feature: Mu,
    out_taper: Option<&OutTaper<'_>>,
    limits: &Limits,
    budget: &BodyBudget,
) -> Result<Applied, BrushError> {
    let body = ribbon_entry_body(ribbon, recipe, min_feature, out_taper, limits, budget)?;
    // The stack's boolean has the body's boolean budget.
    stack_apply(outline, &body, ribbon.mode, ribbon.id, limits, &RegionBudget { boolean: budget.boolean })
}

/// The body [`apply_ribbon`] applies for `ribbon`, its recipe checked as a land brush's: what a
/// deep edit's stack operation holds for a ribbon entry (`crate::StackOp::Body`, with
/// `RegionBudget { boolean: budget.boolean }`), so a replay applies what the append applied.
pub fn ribbon_entry_body(
    ribbon: &Ribbon,
    recipe: &Recipe,
    min_feature: Mu,
    out_taper: Option<&OutTaper<'_>>,
    limits: &Limits,
    budget: &BodyBudget,
) -> Result<MultiPolygon, BrushError> {
    check_region_recipe(recipe)?;
    ribbon_body(ribbon, recipe, min_feature, out_taper, limits, budget)
}

/// Applies a polygon entry: its polygon is its body.
pub fn apply_polygon(outline: &Outline, entry: &PolygonEntry, limits: &Limits, budget: &RegionBudget) -> Result<Applied, BrushError> {
    entry.validate(limits)?;
    stack_apply(outline, &entry.body, entry.mode, entry.id, limits, budget)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: i64, y: i64) -> GridPoint {
        GridPoint::new(x, y)
    }

    /// Review of #59, finding 2: an old edge that is one exact unit outside the body's edge at the
    /// point asked about is outside, however long the two edges are.
    #[test]
    fn the_owner_tie_break_is_the_exact_side() {
        let body = Source { a: p(0, 0), b: p(1_000_000_000, 999_999_999), body: Some(0), spans: &[] };
        let old = Source { a: p(-499_999_999, 500_000_001), b: p(500_000_001, -499_999_999), body: None, spans: &[] };
        assert!(cross(body.a, body.b, p(1, 1)) > 0);
        assert!(Resolver::old_is_outer(&old, &body, (2, 2)), "the old edge is strictly outside the body at (1, 1)");
    }

    /// Review of #59, finding 2: where a body edge and an old edge cross inside one output edge,
    /// the owner changes at the crossing, not for the whole edge by its middle.
    #[test]
    fn owners_change_where_the_sources_cross() {
        let (Some(new), Some(before)) = (ObjectId::from_raw(2), ObjectId::from_raw(1)) else { return };
        let span = [OwnerSpan { from: p(0, 0), interval: OwnerInterval { owner: Owner::Entry(before), segment: 0, t: [0.0, 1.0] } }];
        // The old edge is outside the body's (to the left of its direction) up to x = 500.
        let body = Source { a: p(0, -1), b: p(1000, 1), body: Some(3), spans: &[] };
        let old = Source { a: p(0, 0), b: p(1000, 0), body: None, spans: &span };
        let resolver = Resolver::new(vec![body, old], GridRect::new(p(-10, -10), p(1010, 10)), 1, Owner::Entry(new));
        let spans = resolver.resolve(p(0, 0), p(1000, 0), 2).unwrap_or_default();
        let owners: Vec<(GridPoint, Owner)> = spans.iter().map(|s| (s.from, s.interval.owner)).collect();
        assert_eq!(owners, [(p(0, 0), Owner::Entry(before)), (p(500, 0), Owner::Entry(new))]);
        // The other way round: the body's edge first.
        let body = Source { a: p(0, 1), b: p(1000, -1), body: Some(3), spans: &[] };
        let resolver = Resolver::new(vec![body, old], GridRect::new(p(-10, -10), p(1010, 10)), 1, Owner::Entry(new));
        let spans = resolver.resolve(p(0, 0), p(1000, 0), 2).unwrap_or_default();
        let owners: Vec<(GridPoint, Owner)> = spans.iter().map(|s| (s.from, s.interval.owner)).collect();
        assert_eq!(owners, [(p(0, 0), Owner::Entry(new)), (p(500, 0), Owner::Entry(before))]);
    }

    /// Review of #152, verify: `n` pairs of lakes that touch, stored as two holes each (before
    /// `geom`'s pairing rule), all their shores on one line and running one way. A far edit joins
    /// every pair's shores; carrying their owners reads only the old edges along each joined
    /// shore, found by a search, so the reads grow with the pairs, not with their square.
    #[test]
    fn carrying_the_owners_of_aligned_re_paired_shores_reads_in_proportion_to_them() {
        let limits = Limits::default();
        let Some(owner) = ObjectId::from_raw(1) else { return };
        let reads = |n: i64| {
            let ring = |v: &[(i64, i64)]| Ring::new(v.iter().map(|&(x, y)| p(x, y)), &limits);
            let Ok(outer) = ring(&[(-5000, -5000), (n * 10_000 + 5000, -5000), (n * 10_000 + 5000, 5000), (-5000, 5000)]) else { return 0 };
            let mut holes = Vec::new();
            for k in 0..n {
                let dx = k * 10_000;
                holes.extend(ring(&[(dx, 0), (dx - 3000, 0), (dx - 3000, -1000)]));
                holes.extend(ring(&[(dx, 0), (dx + 3000, -1000), (dx + 3000, 0)]));
            }
            let region = MultiPolygon::new([fantasymapcraft_geom::Polygon::new(outer, holes)]);
            let mut segment = 0;
            let spans: Vec<Vec<OwnerSpan>> = region
                .rings()
                .map(|r| {
                    r.edges()
                        .flat_map(|(a, b)| {
                            segment += 1;
                            (0..8).map(move |j| OwnerSpan {
                                from: p(a.x + (b.x - a.x) * j / 8, a.y + (b.y - a.y) * j / 8),
                                interval: OwnerInterval { owner: Owner::Entry(owner), segment, t: [j as f64 / 8.0, (j + 1) as f64 / 8.0] },
                            })
                        })
                        .collect()
                })
                .collect();
            let Ok(stored) = Outline::new(region.clone(), spans) else { return 0 };
            let far = Ring::new([p(0, 200_000), p(1000, 200_000), p(1000, 201_000), p(0, 201_000)], &limits)
                .map(|r| MultiPolygon::new([fantasymapcraft_geom::Polygon::new(r, [])]));
            let Ok(far) = far else { return 0 };
            let Some(next) = ObjectId::from_raw(2) else { return 0 };
            match apply_counting(&stored, &region, &far, Mode::Add, next, &limits, &RegionBudget::default()) {
                Ok((applied, reads)) => {
                    assert!(applied.outline.ring_count() < stored.ring_count(), "the shores of every pair are joined");
                    // A capped whole replay of many small holes also exercises the
                    // sharing builder's per-ring storage. Re-paired far shores carry
                    // only their line's spans, rather than the whole coast's.
                    let mut budget = RegionBudget::default();
                    // Room for the actual step and its per-ring sharing build, but
                    // less than charging the whole coast's spans for a far edge.
                    budget.boolean.max_bytes = n as u64 * 20_000;
                    let capped = replay_whole(&stored, &far, Mode::Add, next, &limits, &budget).unwrap();
                    assert!(capped.outline == applied.outline);
                    reads
                }
                Err(e) => panic!("{n} pairs: {e:?}"),
            }
        };
        let (few, many) = (reads(20), reads(80));
        assert!(few > 0, "nothing was carried");
        // Each joined shore reads its two old shores after a search of the line's 2n edges.
        assert!(many <= 5 * few, "{many} reads for 80 pairs, {few} for 20");
    }
}
