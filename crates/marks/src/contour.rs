//! Contours of the bilinear reconstruction (CONCEPT §2.4, B.3): the closed rings bounding where the
//! stored samples, read as one surface, are at least a level.
//!
//! **The surface.** Between the four lattice points of a cell, `f` is the bilinear interpolation of
//! their samples. Every sample takes part as the number it is: a point in no page reads
//! [`EMPTY`] (−1.25) like a stored one, and a value that is not finite (which the sampler never
//! stores) is read as `EMPTY` too. Both evaluators threshold this same surface (CONCEPT §2.4).
//!
//! **Levels.** A [`Level`] is `{f ≥ value}` or, when strict, `{f > value}`. The silhouette of a
//! mark is strict, `{f > 0}` ([`Level::SILHOUETTE`]: the look module's rough silhouette); deposit
//! levels are not, `{f ≥ threshold}`. A lattice point is inside a level by that comparison of its
//! `f32` sample. A level for which `EMPTY` would be inside is refused: it would cover the map.
//!
//! **Marching squares.** Each cell is classified by its four corners. On a cell edge whose corners
//! differ, the crossing is at `t = (c − v_a) ÷ (v_b − v_a)` (clamped to `[0, 1]`) from corner `a`,
//! in `f64` from the two `f32` samples, where `a` is the corner with the smaller lattice index
//! (the left one of a row edge, the upper one of a column edge) whichever side is inside; the point
//! is `a + t·h` along the edge. So the crossing on an edge two cells share, or two tiles or blocks
//! read, is the same number from either side. Within a cell the contour is the straight segment
//! between crossings (the usual piecewise-linear reading of the bilinear surface), oriented with the
//! region on its left as the map is seen (`y` down): outer rings run counter-clockwise.
//!
//! **Saddles.** A cell whose inside corners are diagonal is a saddle. It is decided by the sign of
//! the bilinear function at its saddle point (B.3): with `a, b, c, d` the top-left, top-right,
//! bottom-left and bottom-right samples less the level, `f − level` at the saddle point is
//! `(a·d − b·c) ÷ (a + d − b − c)`, and the denominator's sign is known from which diagonal is
//! inside, so the rule needs no division: the inside corners are **joined** through the cell when
//! the product of the inside diagonal is at least (strict level: greater than) the product of the
//! outside diagonal, and **separated** otherwise. The tie, `f` exactly the level at the saddle
//! point, is decided as a lattice point with that value would be: joined for `≥`, separated for
//! `>`.
//!
//! **Closing.** The cells contoured together form a rectangle of whole blocks (`crate::tile`); a
//! ring that leaves it is closed along its border, on the lattice lines that bound it, where the
//! region is inside. No sample is clamped and no ring is closed anywhere else.

use std::collections::BTreeMap;

use crate::look::{EMPTY, SILHOUETTE};
use crate::store::{PAGE, PAGE_POINTS, PageKey, SampleStore};
use crate::tile::Blocks;
use fantasymapcraft_brush::BrushError;

/// A source of lattice samples by page: the stable pages of a [`SampleStore`], or a
/// [`SampleGrid`]. A missing page reads [`EMPTY`] everywhere.
pub trait Samples {
    /// The page's [`PAGE_POINTS`] values in rows of increasing `j`, or `None` when it holds none.
    fn page(&self, key: PageKey) -> Option<&[f32]>;

    /// How many pages hold samples.
    fn page_count(&self) -> usize;

    /// The keys of the pages that hold samples, each once, in any order. Contouring a rectangle
    /// with more blocks than this has pages walks these instead of the rectangle, so the work
    /// follows the samples, not the rectangle's area.
    fn page_keys(&self) -> impl Iterator<Item = PageKey> + '_;
}

impl Samples for SampleStore {
    fn page(&self, key: PageKey) -> Option<&[f32]> {
        SampleStore::page(self, key)
    }

    fn page_count(&self) -> usize {
        SampleStore::page_count(self)
    }

    fn page_keys(&self) -> impl Iterator<Item = PageKey> + '_ {
        self.pages().map(|(key, _)| key)
    }
}

/// Samples set one by one, for tools and tests (the sampler fills a [`SampleStore`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SampleGrid {
    pages: BTreeMap<PageKey, Vec<f32>>,
}

impl SampleGrid {
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the sample at `(i, j)`; `false` (and nothing set) beyond any page.
    pub fn set(&mut self, i: i64, j: i64, value: f32) -> bool {
        let Some((key, at)) = PageKey::of(i, j) else { return false };
        match self.pages.entry(key).or_insert_with(|| vec![EMPTY; PAGE_POINTS]).get_mut(at) {
            Some(slot) => {
                *slot = value;
                true
            }
            None => false,
        }
    }

    /// The sample at `(i, j)`, [`EMPTY`] where none was set.
    pub fn get(&self, i: i64, j: i64) -> f32 {
        PageKey::of(i, j).and_then(|(key, at)| self.pages.get(&key)?.get(at).copied()).unwrap_or(EMPTY)
    }
}

impl Samples for SampleGrid {
    fn page(&self, key: PageKey) -> Option<&[f32]> {
        self.pages.get(&key).map(Vec::as_slice)
    }

    fn page_count(&self) -> usize {
        self.pages.len()
    }

    fn page_keys(&self) -> impl Iterator<Item = PageKey> + '_ {
        self.pages.keys().copied()
    }
}

/// A level to contour (see the [module](self) docs).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Level {
    pub value: f32,
    /// `{f > value}` when set, else `{f ≥ value}`.
    pub strict: bool,
}

impl Level {
    /// The rough silhouette of a mark, `{f > 0}`.
    pub const SILHOUETTE: Level = Level { value: SILHOUETTE, strict: true };

    /// The deposit level `{f ≥ value}`.
    pub fn at_least(value: f32) -> Self {
        Self { value, strict: false }
    }

    /// Whether a sample is inside the level. A value that is not finite reads as [`EMPTY`].
    pub fn inside(self, v: f32) -> bool {
        let v = if v.is_finite() { v } else { EMPTY };
        if self.strict { v > self.value } else { v >= self.value }
    }

    /// Refused: a value that is not finite, or a level `EMPTY` is inside.
    pub(crate) fn check(self) -> Result<(), BrushError> {
        if self.value.is_finite() && !self.inside(EMPTY) { Ok(()) } else { Err(BrushError::BadLevel) }
    }
}

/// The parameter of the crossing of `level` on an edge from sample `va` (the corner with the
/// smaller lattice index) to `vb`, or `None` when both are on the same side.
pub fn crossing(va: f32, vb: f32, level: Level) -> Option<f64> {
    if level.inside(va) == level.inside(vb) {
        return None;
    }
    let (a, b, c) = (f64::from(sane(va)), f64::from(sane(vb)), f64::from(level.value));
    Some(((c - a) / (b - a)).clamp(0.0, 1.0))
}

/// Whether the inside corners of a saddle cell are joined through it, from its top-left, top-right,
/// bottom-left and bottom-right samples (see the [module](self) docs). Only meaningful for a saddle.
pub fn saddle_joins(tl: f32, tr: f32, bl: f32, br: f32, level: Level) -> bool {
    let c = f64::from(level.value);
    let [a, b, cc, d] = [tl, tr, bl, br].map(|v| f64::from(sane(v)) - c);
    let (ins, outs) = if level.inside(tl) { (a * d, b * cc) } else { (b * cc, a * d) };
    let s = ins - outs;
    if level.strict { s > 0.0 } else { s >= 0.0 }
}

/// The bilinear reconstruction inside a cell at `(fx, fy)` in `[0, 1]²` from its top-left,
/// top-right, bottom-left and bottom-right samples.
pub fn bilinear(tl: f32, tr: f32, bl: f32, br: f32, fx: f64, fy: f64) -> f64 {
    let [a, b, c, d] = [tl, tr, bl, br].map(|v| f64::from(sane(v)));
    let top = a + (b - a) * fx;
    let bottom = c + (d - c) * fx;
    top + (bottom - top) * fy
}

fn sane(v: f32) -> f32 {
    if v.is_finite() { v } else { EMPTY }
}

/// What contouring may cost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ContourBudget {
    pub max_cells: u64,
    pub max_vertices: u64,
    pub max_rings: u64,
}

pub(crate) type Point = [f64; 2];
/// The closed rings of one level, each without its first point repeated.
pub(crate) type Loops = Vec<Vec<Point>>;

/// What contouring found besides the rings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ContourStats {
    /// Cells read.
    pub cells: u64,
    /// Contour and closing vertices, over all levels.
    pub vertices: u64,
    /// Rings that could not be closed (a fault; always 0 for consistent input).
    pub unclosed: u64,
    /// Rings that enclose no area, left out: where samples lie exactly at the level along lattice
    /// lines and below it on both sides, the level is that line alone (see [`rings`]).
    pub empty: u64,
}

/// Twice the signed area of a ring, measured from its first point. Exactly 0 for a ring that runs
/// along lattice lines and back (its vertices are lattice points then, and every product is exact).
fn area(ring: &[Point]) -> f64 {
    let Some(&o) = ring.first() else { return 0.0 };
    let n = ring.len();
    (0..n)
        .map(|k| {
            let (p, q) = (ring.get(k).copied().unwrap_or(o), ring.get((k + 1) % n).copied().unwrap_or(o));
            (q[0] - o[0]) * (p[1] - o[1]) - (p[0] - o[0]) * (q[1] - o[1])
        })
        .sum()
}

/// The samples of one block's cells: `(PAGE + 1)²` points, the block's own and its far corners.
struct BlockValues {
    values: Vec<f32>,
}

const SIDE: usize = PAGE + 1;

impl BlockValues {
    /// `None` when none of the four pages exists: every sample is `EMPTY`, inside no level.
    fn read(samples: &impl Samples, bx: i64, by: i64) -> Option<Self> {
        let key = |dx: i64, dy: i64| Some(PageKey { x: i32::try_from(bx + dx).ok()?, y: i32::try_from(by + dy).ok()? });
        let pages: [Option<&[f32]>; 4] = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(dx, dy)| key(dx, dy).and_then(|k| samples.page(k)));
        if pages.iter().all(Option::is_none) {
            return None;
        }
        let mut values = vec![EMPTY; SIDE * SIDE];
        for (dj, row) in values.chunks_mut(SIDE).enumerate() {
            for (di, slot) in row.iter_mut().enumerate() {
                let page = usize::from(di >= PAGE) + 2 * usize::from(dj >= PAGE);
                let at = (dj % PAGE) * PAGE + di % PAGE;
                if let Some(v) = pages.get(page).copied().flatten().and_then(|p| p.get(at)) {
                    *slot = sane(*v);
                }
            }
        }
        Some(Self { values })
    }

    fn at(&self, di: usize, dj: usize) -> f32 {
        self.values.get(dj * SIDE + di).copied().unwrap_or(EMPTY)
    }
}

/// The blocks to read and the rectangle of cells they close along.
struct Frame {
    h: f64,
    /// The cells contoured: `[i0, i1) × [j0, j1)`.
    cells: ((i64, i64), (i64, i64)),
}

impl Frame {
    fn x(&self, i: i64) -> f64 {
        i as f64 * self.h
    }
}

/// One cell's corners, their samples and which are inside.
struct Cell {
    i: i64,
    j: i64,
    v: [f32; 4],
    inside: [bool; 4],
}

// Corner order around the cell's perimeter, counter-clockwise as the map is seen; side `k` runs
// from corner `k` to the next.
const TL: usize = 0;
const BL: usize = 1;
const BR: usize = 2;

impl Cell {
    fn corner(&self, f: &Frame, k: usize) -> Point {
        let (i, j) = match k {
            TL => (self.i, self.j),
            BL => (self.i, self.j + 1),
            BR => (self.i + 1, self.j + 1),
            _ => (self.i + 1, self.j),
        };
        [f.x(i), f.x(j)]
    }

    /// The crossing on side `k` (from corner `k` to the next one counter-clockwise: left, bottom,
    /// right, top), computed from the side's lower-index corner.
    fn crossing(&self, f: &Frame, level: Level, k: usize) -> Option<Point> {
        let [tl, bl, br, tr] = self.v;
        let (x, y) = (f.x(self.i), f.x(self.j));
        Some(match k {
            TL => [x, y + crossing(tl, bl, level)? * f.h],
            BL => [x + crossing(bl, br, level)? * f.h, f.x(self.j + 1)],
            BR => [f.x(self.i + 1), y + crossing(tr, br, level)? * f.h],
            _ => [x + crossing(tl, tr, level)? * f.h, y],
        })
    }
}

fn key(p: Point) -> (u64, u64) {
    // + 0.0 makes −0.0 into 0.0, so one place has one key.
    ((p[0] + 0.0).to_bits(), (p[1] + 0.0).to_bits())
}

/// The oriented edges of one level.
struct Edges {
    edges: Vec<(Point, Point)>,
    cap: u64,
}

impl Edges {
    fn push(&mut self, a: Point, b: Point) -> Result<(), BrushError> {
        if key(a) == key(b) {
            return Ok(());
        }
        if self.edges.len() as u64 >= self.cap {
            return Err(BrushError::TooManyContourVertices { cap: self.cap });
        }
        self.edges.push((a, b));
        Ok(())
    }
}

/// Emits a cell's contour segments and its sides on the frame's border.
fn cell_edges(f: &Frame, c: &Cell, level: Level, out: &mut Edges) -> Result<(), BrushError> {
    let crossings: [Option<Point>; 4] = [0, 1, 2, 3].map(|k| c.crossing(f, level, k));
    // A crossing on side k leaves the region (counter-clockwise) when corner k is inside.
    let found: Vec<(usize, Point)> = (0..4).filter_map(|k| crossings.get(k).copied().flatten().map(|p| (k, p))).collect();
    match found.as_slice() {
        [] => {}
        [(k0, p0), (_, p1)] => {
            if c.inside.get(*k0).copied().unwrap_or(false) {
                out.push(*p0, *p1)?;
            } else {
                out.push(*p1, *p0)?;
            }
        }
        [_, _, _, _] => {
            let [tl, bl, br, tr] = c.v;
            let joins = saddle_joins(tl, tr, bl, br, level);
            for k in 0..4 {
                if !c.inside.get(k).copied().unwrap_or(false) {
                    continue;
                }
                // Side k leaves; joined: to the next side's crossing, which enters; separated: to
                // the previous side's.
                let to = if joins { (k + 1) % 4 } else { (k + 3) % 4 };
                if let (Some(a), Some(b)) = (crossings.get(k).copied().flatten(), crossings.get(to).copied().flatten()) {
                    out.push(a, b)?;
                }
            }
        }
        // Three crossings cannot happen: corners alternate in and out around the cell.
        _ => {}
    }
    // Sides on the frame's border: the inside part of the side, counter-clockwise.
    let ((i0, i1), (j0, j1)) = f.cells;
    let on_border = [c.i == i0, c.j == j1 - 1, c.i == i1 - 1, c.j == j0];
    for k in 0..4 {
        if !on_border.get(k).copied().unwrap_or(false) {
            continue;
        }
        let next = (k + 1) % 4;
        let (a, b) = (c.corner(f, k), c.corner(f, next));
        let (ia, ib) = (c.inside.get(k).copied().unwrap_or(false), c.inside.get(next).copied().unwrap_or(false));
        let x = crossings.get(k).copied().flatten();
        match (ia, ib, x) {
            (true, true, _) => out.push(a, b)?,
            (true, false, Some(x)) => out.push(a, x)?,
            (false, true, Some(x)) => out.push(x, b)?,
            _ => {}
        }
    }
    Ok(())
}

/// The pseudo-angle of a turn from direction `d_in` to `d_out`: 0 straight on, up to 2 for a turn
/// back, positive to the left as the map is seen.
fn turn(d_in: Point, d_out: Point) -> f64 {
    let left = d_in[1] * d_out[0] - d_in[0] * d_out[1];
    let dot = d_in[0] * d_out[0] + d_in[1] * d_out[1];
    let sum = left.abs() + dot.abs();
    if sum == 0.0 || sum.is_nan() {
        return 0.0;
    }
    let p = dot / sum;
    if left > 0.0 {
        1.0 - p
    } else if left < 0.0 {
        p - 1.0
    } else if dot > 0.0 {
        0.0
    } else {
        2.0
    }
}

/// Joins oriented edges into closed rings. Where several edges leave one point (rings that touch),
/// the one turning furthest left is taken, so each ring keeps to its own region.
fn chain(edges: &[(Point, Point)], unclosed: &mut u64) -> Loops {
    let mut from: BTreeMap<(u64, u64), Vec<usize>> = BTreeMap::new();
    for (n, (a, _)) in edges.iter().enumerate() {
        from.entry(key(*a)).or_default().push(n);
    }
    let mut used = vec![false; edges.len()];
    let mut loops = Vec::new();
    for first in 0..edges.len() {
        if used.get(first).copied().unwrap_or(true) {
            continue;
        }
        let Some(&(start, _)) = edges.get(first) else { continue };
        let mut ring = Vec::new();
        let mut at = first;
        loop {
            if let Some(u) = used.get_mut(at) {
                *u = true;
            }
            let Some(&(a, b)) = edges.get(at) else { break };
            ring.push(a);
            if key(b) == key(start) {
                break;
            }
            let d_in = [b[0] - a[0], b[1] - a[1]];
            let next = from.get(&key(b)).into_iter().flatten().copied().filter(|&n| !used.get(n).copied().unwrap_or(true)).max_by(|&m, &n| {
                let t = |e: usize| edges.get(e).map_or(f64::NEG_INFINITY, |(p, q)| turn(d_in, [q[0] - p[0], q[1] - p[1]]));
                // The furthest left; of equal turns, the earlier edge.
                t(m).total_cmp(&t(n)).then(n.cmp(&m))
            });
            match next {
                Some(n) => at = n,
                None => {
                    *unclosed += 1;
                    break;
                }
            }
        }
        loops.push(ring);
    }
    loops
}

/// The rings of `level` before fitting, over the cells a rectangle of tiles reads, closed along
/// their border, oriented with the region on the left: what [`crate::ink_shapes_in`] fits. For
/// tests and tools; refused like it. A ring that encloses no area is left out: where samples lie
/// exactly at a level that is not strict along a lattice line, with the samples beside the line
/// below it, the level is the line alone, and the contour runs along it and back.
pub fn rings(samples: &impl Samples, pitch: u32, range: crate::TileRange, level: Level, max_cells: u64) -> Result<Vec<Vec<[f64; 2]>>, BrushError> {
    let blocks = crate::tile::blocks_of(range, pitch).ok_or(BrushError::NoLattice)?;
    let budget = ContourBudget { max_cells, max_vertices: u64::MAX, max_rings: u64::MAX };
    let (mut loops, _) = contour(samples, pitch, blocks, &[level], &budget)?;
    Ok(loops.pop().unwrap_or_default())
}

/// The rings of every level over the cells of `blocks`, closed along their border (see the
/// [module](self) docs). Every block with a page among its four is read; the cell count is checked
/// against the budget before any sample is read, the vertex and ring counts as they grow.
pub(crate) fn contour(
    samples: &impl Samples,
    pitch: u32,
    blocks: Blocks,
    levels: &[Level],
    budget: &ContourBudget,
) -> Result<(Vec<Loops>, ContourStats), BrushError> {
    for level in levels {
        level.check()?;
    }
    let f = Frame { h: f64::from(pitch), cells: blocks.cells() };
    let key_of = |bx: i64, by: i64| Some(PageKey { x: i32::try_from(bx).ok()?, y: i32::try_from(by).ok()? });
    let has = |bx: i64, by: i64| key_of(bx, by).is_some_and(|k| samples.page(k).is_some());
    // The blocks with a page among their four, counted before anything is read. They are found
    // the cheaper way: by asking for each block of the rectangle, or, when the rectangle has more
    // blocks than four for each page held, from the pages held (each is read by its own block and
    // the three above and to the left of it). Either way the work is at most four probes per page
    // held, never the rectangle's area, and the blocks come in the same order, `y` then `x`.
    let side = |a: i64, b: i64| u128::try_from(i128::from(b) - i128::from(a) + 1).unwrap_or(0);
    let candidates = side(blocks.x.0, blocks.x.1).saturating_mul(side(blocks.y.0, blocks.y.1));
    let mut active = Vec::new();
    let mut cells = 0u64;
    let mut count = |active: &mut Vec<(i64, i64)>, block: (i64, i64)| {
        active.push(block);
        cells = cells.saturating_add(PAGE_POINTS as u64);
        if cells > budget.max_cells { Err(BrushError::TooManyTileCells { cap: budget.max_cells }) } else { Ok(()) }
    };
    if candidates <= (samples.page_count() as u128).saturating_mul(4) {
        for by in blocks.y.0..=blocks.y.1 {
            for bx in blocks.x.0..=blocks.x.1 {
                if has(bx, by) || has(bx + 1, by) || has(bx, by + 1) || has(bx + 1, by + 1) {
                    count(&mut active, (bx, by))?;
                }
            }
        }
    } else {
        // The cell cap is checked as each distinct block is found, so the set never outgrows it.
        let mut found = std::collections::BTreeSet::new();
        for key in samples.page_keys() {
            let (px, py) = (i64::from(key.x), i64::from(key.y));
            for (bx, by) in [(px - 1, py - 1), (px, py - 1), (px - 1, py), (px, py)] {
                if (blocks.x.0..=blocks.x.1).contains(&bx)
                    && (blocks.y.0..=blocks.y.1).contains(&by)
                    && found.insert((by, bx))
                    && (found.len() as u64).saturating_mul(PAGE_POINTS as u64) > budget.max_cells
                {
                    return Err(BrushError::TooManyTileCells { cap: budget.max_cells });
                }
            }
        }
        for (by, bx) in found {
            count(&mut active, (bx, by))?;
        }
    }
    let mut edges: Vec<Edges> = levels.iter().map(|_| Edges { edges: Vec::new(), cap: budget.max_vertices }).collect();
    let mut total = 0u64;
    for &(bx, by) in &active {
        let Some(values) = BlockValues::read(samples, bx, by) else { continue };
        let (i0, j0) = (bx * PAGE as i64, by * PAGE as i64);
        for dj in 0..PAGE {
            for di in 0..PAGE {
                let v = [values.at(di, dj), values.at(di, dj + 1), values.at(di + 1, dj + 1), values.at(di + 1, dj)];
                let cell_ij = (i0 + di as i64, j0 + dj as i64);
                for (level, out) in levels.iter().zip(edges.iter_mut()) {
                    let inside = v.map(|x| level.inside(x));
                    let border = cell_ij.0 == f.cells.0.0 || cell_ij.0 == f.cells.0.1 - 1 || cell_ij.1 == f.cells.1.0 || cell_ij.1 == f.cells.1.1 - 1;
                    if inside == [false; 4] || (inside == [true; 4] && !border) {
                        continue;
                    }
                    let before = out.edges.len();
                    cell_edges(&f, &Cell { i: cell_ij.0, j: cell_ij.1, v, inside }, *level, out)?;
                    total += (out.edges.len() - before) as u64;
                    if total > budget.max_vertices {
                        return Err(BrushError::TooManyContourVertices { cap: budget.max_vertices });
                    }
                }
            }
        }
    }
    let mut stats = ContourStats { cells, vertices: total, unclosed: 0, empty: 0 };
    let mut rings = 0u64;
    let mut out = Vec::with_capacity(levels.len());
    for e in &edges {
        let mut loops = chain(&e.edges, &mut stats.unclosed);
        let before = loops.len();
        loops.retain(|r| area(r) != 0.0);
        stats.empty += (before - loops.len()) as u64;
        rings += loops.len() as u64;
        if rings > budget.max_rings {
            return Err(BrushError::TooManyRings { cap: budget.max_rings });
        }
        out.push(loops);
    }
    Ok((out, stats))
}
