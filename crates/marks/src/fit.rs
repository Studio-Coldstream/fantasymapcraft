//! Bounded fitting of contour rings (CONCEPT §2.4 "Bounded dry processing", B.3, B.6).
//!
//! **What is kept.** A fitted ring is a subset of its contour's vertices, in order, rounded to the
//! grid (half to even). Every ring keeps its place: none is removed, merged, split or turned
//! inside out, and the rings of every level keep the arrangement they had (each level inside the
//! one below it, all inside the silhouette) as far as the rounded polyline has it.
//!
//! **Fixed vertices.** A vertex on a block line (a lattice line every [`crate::PAGE`] cells,
//! `crate::tile`) is kept. Contours cross those lines only at cell-edge crossings, which every
//! computation finds as the same number, so a ring is cut there into **chains** that each lie in
//! one block; each chain is fitted from its own vertices and the vertices near it, which do not
//! depend on which tile or rectangle is being computed. A ring with no fixed vertex is split at two
//! canonical anchors: its lexicographically smallest vertex and the vertex farthest from it (of
//! equal distances, the smallest).
//!
//! **The algorithm** is Douglas-Peucker with a topology test (after Saalfeld): a chain from `a` to
//! `b` is replaced by the chord `a→b` when every vertex between lies within `ε = h/4` of the chord
//! (squared distances in `f64`, `+ − × ÷` only) **and** the shortcut is safe; otherwise it is split
//! at its farthest vertex (the first of equal ones) and both halves are tried. Since every point of
//! the chain lies within `ε` of the chord and every point of the chord within `ε` of the chain, the
//! fitted ring lies within `ε` of its contour both ways (Hausdorff), plus the grid rounding of half
//! a quantum per coordinate.
//!
//! **Safe** is decided on the rounded points in exact integer arithmetic: no vertex of any other
//! chain of any level in the rectangle (but those on its border, which are not the contour's), and
//! no vertex of the same ring outside the shortcut, lies inside or on the polygon the shortcut
//! sweeps (the sub-chain closed by its chord), unless it is the chord's own end. Every original
//! segment lies outside that polygon, so no fitted segment can cross another, and nothing passes
//! over a vertex, so the nesting of rings and of levels is that of the rounded contour. A chord along
//! a block line is never taken (the chain on the line's other side could take the same chord and
//! close the ring to nothing).
//!
//! **Polylines.** A ring whose fitting would leave fewer than three vertices, no area, or an area of
//! the other sign, is kept as its rounded polyline (its fixed vertices with the rest), and counted
//! ([`FitStats::polylines`]). This holds for every ring, with fixed vertices or without: a sliver
//! through a block line is as easily closed to nothing as one inside a block. The decision is the
//! ring's own, and a ring that differs between two computations (one crossing a rectangle's border
//! is closed along it) crosses a block line twice on that line, where no chord is taken, so it
//! does not collapse in either.
//!
//! **Rounding.** Where contour features lie within about a quantum of each other the rounding
//! itself may make rings touch, cross, lose their area or leave the level below; fitting cannot
//! undo that. `crate::dry` checks the arrangement again on the rounded rings and refuses the
//! computation when it changed ([`BrushError::RoundingChangedTopology`]): no ring is
//! dropped, merged or un-nested without saying so.

use std::collections::BTreeMap;

use fantasymapcraft_base::canon;
use fantasymapcraft_geom::{GeomError, GridPoint};

use crate::contour::{Loops, Point};
use crate::store::PAGE;
use fantasymapcraft_brush::BrushError;

/// What fitting did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FitStats {
    pub rings: u64,
    /// Vertices before fitting.
    pub vertices_in: u64,
    /// Vertices after fitting.
    pub vertices_out: u64,
    /// Rings kept as their rounded polyline.
    pub polylines: u64,
    /// Shortcuts within the bound refused by the topology test.
    pub refused: u64,
}

/// The fitted rings of one level.
pub(crate) type Rings = Vec<Vec<GridPoint>>;

/// A vertex of the rectangle, by level, ring and index.
#[derive(Clone, Copy, Debug)]
struct At {
    level: u32,
    ring: u32,
    index: u32,
    p: GridPoint,
}

struct Fitter<'a> {
    loops: &'a [Loops],
    rounded: Vec<Rings>,
    eps: f64,
    /// The side of a block in quanta: block lines are its multiples.
    block: i64,
    bucket: i64,
    index: BTreeMap<(i64, i64), Vec<At>>,
}

fn on_line(v: f64, block: i64) -> bool {
    v.fract() == 0.0 && v.abs() < 9.0e15 && (v as i64).rem_euclid(block) == 0
}

fn dist2(p: Point, a: Point, b: Point) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let (px, py) = (p[0] - a[0], p[1] - a[1]);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 { ((px * dx + py * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
    let (ex, ey) = (px - t * dx, py - t * dy);
    ex * ex + ey * ey
}

fn cross(o: GridPoint, a: GridPoint, b: GridPoint) -> i128 {
    let d = |p: i64, q: i64| i128::from(p) - i128::from(q);
    d(a.x, o.x) * d(b.y, o.y) - d(a.y, o.y) * d(b.x, o.x)
}

fn on_segment(p: GridPoint, a: GridPoint, b: GridPoint) -> bool {
    cross(a, b, p) == 0 && a.x.min(b.x) <= p.x && p.x <= a.x.max(b.x) && a.y.min(b.y) <= p.y && p.y <= a.y.max(b.y)
}

/// Whether `p` is inside the closed polygon `poly` or on its boundary (exact).
fn inside_or_on(p: GridPoint, poly: &[GridPoint]) -> bool {
    let mut inside = false;
    for (n, &a) in poly.iter().enumerate() {
        let b = poly.get(n + 1).or(poly.first()).copied().unwrap_or(a);
        if on_segment(p, a, b) {
            return true;
        }
        if (a.y > p.y) != (b.y > p.y) {
            let t = i128::from(b.x - a.x) * i128::from(p.y - a.y) - i128::from(b.y - a.y) * i128::from(p.x - a.x);
            if (b.y > a.y) == (t > 0) {
                inside = !inside;
            }
        }
    }
    inside
}

/// Twice the signed area of a closed polyline; positive for an outer ring as contours run (the
/// region on the left as the map is seen).
pub(crate) fn twice_area(points: &[GridPoint]) -> i128 {
    let n = points.len();
    (0..n)
        .map(|k| {
            let (p, q) = (points.get(k).copied().unwrap_or_default(), points.get((k + 1) % n).copied().unwrap_or_default());
            i128::from(q.x) * i128::from(p.y) - i128::from(p.x) * i128::from(q.y)
        })
        .sum()
}

impl Fitter<'_> {
    fn point(&self, level: usize, ring: usize, k: usize) -> Point {
        self.loops.get(level).and_then(|l| l.get(ring)).and_then(|r| r.get(k)).copied().unwrap_or([0.0, 0.0])
    }

    fn grid(&self, level: usize, ring: usize, k: usize) -> GridPoint {
        self.rounded.get(level).and_then(|l| l.get(ring)).and_then(|r| r.get(k)).copied().unwrap_or_default()
    }

    fn fixed(&self, p: Point) -> bool {
        on_line(p[0], self.block) || on_line(p[1], self.block)
    }

    /// Whether the chord between ring positions `a` and `b` (indices, cyclic; the chain runs `len`
    /// steps from `a`) may replace what lies between.
    fn safe(&self, level: usize, ring: usize, a: usize, len: usize) -> bool {
        let n = self.loops.get(level).and_then(|l| l.get(ring)).map_or(0, Vec::len).max(1);
        let b = (a + len) % n;
        let (pa, pb) = (self.point(level, ring, a), self.point(level, ring, b));
        if self.fixed(pa) && self.fixed(pb) && ((pa[0] == pb[0] && on_line(pa[0], self.block)) || (pa[1] == pb[1] && on_line(pa[1], self.block))) {
            return false;
        }
        let poly: Vec<GridPoint> = (0..=len).map(|s| self.grid(level, ring, (a + s) % n)).collect();
        let (ga, gb) = (self.grid(level, ring, a), self.grid(level, ring, b));
        let (mut x0, mut y0, mut x1, mut y1) = (i64::MAX, i64::MAX, i64::MIN, i64::MIN);
        for p in &poly {
            (x0, y0, x1, y1) = (x0.min(p.x), y0.min(p.y), x1.max(p.x), y1.max(p.y));
        }
        let near = (self.eps + 3.0) * (self.eps + 3.0);
        let chord = ([ga.x as f64, ga.y as f64], [gb.x as f64, gb.y as f64]);
        for bx in x0.div_euclid(self.bucket)..=x1.div_euclid(self.bucket) {
            for by in y0.div_euclid(self.bucket)..=y1.div_euclid(self.bucket) {
                for v in self.index.get(&(bx, by)).into_iter().flatten() {
                    if v.p == ga || v.p == gb || v.p.x < x0 || v.p.x > x1 || v.p.y < y0 || v.p.y > y1 {
                        continue;
                    }
                    if v.level as usize == level && v.ring as usize == ring && (v.index as usize + n - a) % n <= len {
                        continue;
                    }
                    if dist2([v.p.x as f64, v.p.y as f64], chord.0, chord.1) > near {
                        continue;
                    }
                    if inside_or_on(v.p, &poly) {
                        return false;
                    }
                }
            }
        }
        true
    }

    /// Fits the chain of `len` steps from ring position `start`, marking kept vertices.
    fn chain(&self, level: usize, ring: usize, start: usize, len: usize, keep: &mut [bool], stats: &mut FitStats) {
        let n = keep.len().max(1);
        let at = |s: usize| (start + s) % n;
        let mut stack = vec![(0usize, len)];
        while let Some((a, b)) = stack.pop() {
            if b < a + 2 {
                continue;
            }
            let (pa, pb) = (self.point(level, ring, at(a)), self.point(level, ring, at(b)));
            let (mut far, mut d) = (a + 1, -1.0);
            for s in a + 1..b {
                let e = dist2(self.point(level, ring, at(s)), pa, pb);
                if e > d {
                    (far, d) = (s, e);
                }
            }
            if d <= self.eps * self.eps {
                if self.safe(level, ring, at(a), b - a) {
                    continue;
                }
                stats.refused += 1;
            }
            if let Some(k) = keep.get_mut(at(far)) {
                *k = true;
            }
            stack.push((far, b));
            stack.push((a, far));
        }
    }
}

/// The fitted, rounded rings of every level (see the [module](self) docs). `pitch` is the lattice
/// pitch `h`; `border` the rectangle the rings were closed along, `[x0, x1] × [y0, y1]` in quanta.
pub(crate) fn fit(loops: &[Loops], pitch: u32, border: [f64; 4]) -> Result<(Vec<Rings>, FitStats), BrushError> {
    let h = i64::from(pitch).max(1);
    let round = |p: &Point| match (canon::to_grid(p[0]), canon::to_grid(p[1])) {
        (Some(x), Some(y)) => Ok(GridPoint::new(x, y)),
        _ => Err(BrushError::Geom(GeomError::NotOnGrid)),
    };
    let rounded = loops
        .iter()
        .map(|l| l.iter().map(|r| r.iter().map(round).collect::<Result<Vec<_>, _>>()).collect::<Result<Vec<_>, _>>())
        .collect::<Result<Vec<_>, _>>()?;
    let mut f = Fitter { loops, rounded, eps: f64::from(pitch) / 4.0, block: h.saturating_mul(PAGE as i64), bucket: h, index: BTreeMap::new() };
    let on_border = |p: &Point| p[0] == border[0] || p[0] == border[1] || p[1] == border[2] || p[1] == border[3];
    let mut index: BTreeMap<(i64, i64), Vec<At>> = BTreeMap::new();
    for (level, l) in loops.iter().enumerate() {
        for (ring, r) in l.iter().enumerate() {
            for (k, p) in r.iter().enumerate() {
                if on_border(p) {
                    continue;
                }
                let g = f.grid(level, ring, k);
                let at = At { level: level as u32, ring: ring as u32, index: k as u32, p: g };
                index.entry((g.x.div_euclid(f.bucket), g.y.div_euclid(f.bucket))).or_default().push(at);
            }
        }
    }
    f.index = index;

    let mut stats = FitStats::default();
    let mut out = Vec::with_capacity(loops.len());
    for (level, l) in loops.iter().enumerate() {
        let mut fitted = Vec::with_capacity(l.len());
        for (ring, r) in l.iter().enumerate() {
            let n = r.len();
            stats.rings += 1;
            stats.vertices_in += n as u64;
            let mut keep: Vec<bool> = r.iter().map(|p| f.fixed(*p)).collect();
            let fixed: Vec<usize> = (0..n).filter(|&k| keep.get(k).copied().unwrap_or(false)).collect();
            let free = fixed.is_empty();
            if free && n > 0 {
                // Anchors: the smallest vertex and the vertex farthest from it.
                let lex = |p: &Point, q: &Point| p[0].total_cmp(&q[0]).then(p[1].total_cmp(&q[1]));
                let first = (0..n).min_by(|&a, &b| lex(&f.point(level, ring, a), &f.point(level, ring, b))).unwrap_or(0);
                let p0 = f.point(level, ring, first);
                let second = (0..n)
                    .max_by(|&a, &b| {
                        let (pa, pb) = (f.point(level, ring, a), f.point(level, ring, b));
                        let d = |p: Point| (p[0] - p0[0]) * (p[0] - p0[0]) + (p[1] - p0[1]) * (p[1] - p0[1]);
                        d(pa).total_cmp(&d(pb)).then(lex(&pb, &pa))
                    })
                    .unwrap_or(0);
                for k in [first, second] {
                    if let Some(slot) = keep.get_mut(k) {
                        *slot = true;
                    }
                }
                let to_second = (second + n - first) % n;
                f.chain(level, ring, first, to_second, &mut keep, &mut stats);
                f.chain(level, ring, second, n - to_second, &mut keep, &mut stats);
            } else {
                for (m, &a) in fixed.iter().enumerate() {
                    let b = fixed.get(m + 1).copied().unwrap_or(fixed.first().copied().unwrap_or(a) + n);
                    f.chain(level, ring, a, b - a, &mut keep, &mut stats);
                }
            }
            let mut ring_out: Vec<GridPoint> = (0..n).filter(|&k| keep.get(k).copied().unwrap_or(false)).map(|k| f.grid(level, ring, k)).collect();
            // Every ring, fixed vertices or not: one that would collapse or turn over is kept as its
            // rounded polyline, which holds its fixed vertices too.
            let all: Vec<GridPoint> = (0..n).map(|k| f.grid(level, ring, k)).collect();
            let (before, after) = (twice_area(&all), twice_area(&ring_out));
            if ring_out.len() < 3 || after == 0 || (before > 0) != (after > 0) {
                stats.polylines += u64::from(ring_out.len() != n);
                ring_out = all;
            }
            stats.vertices_out += ring_out.len() as u64;
            fitted.push(ring_out);
        }
        out.push(fitted);
    }
    Ok((out, stats))
}
