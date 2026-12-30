//! Exact-area polygon fills (P1-C1; CONCEPT §2.4 "two evaluators", B.3): closed rings drawn with
//! the coverage `render` gives them, the **area** of each pixel they cover, not point samples.
//!
//! **What is drawn.** An [`AreaFill`] is up to [`MAX_LEVELS`] levels, each a set of closed rings
//! in grid quanta at its own opacity, and a [`FillRule`]. A pixel's coverage by a level is the
//! signed area the rings' edges sweep to their right inside the pixel, summed over the edges, then
//! folded by the rule: nonzero takes `min(|sum|, 1)`, even-odd the distance of `|sum|` to the
//! nearest even number. That is the rule `vello_cpu` (and so `render`) applies to its own signed
//! area accumulation, and it is the exact area of the pixel inside the rings wherever the winding
//! number in the pixel is 0 or ±1 (always, for a canonical region: rings that never overlap,
//! holes inside their outer ring). The levels are then laid over each other **by area**,
//! `1 − Π (1 − opacity × coverage)`: what `render` gives for one fill per level in the same colour,
//! src-over (coordinator call C10's dry reference). [`coverage`] is the same in `f64` on the CPU.
//!
//! **How.** The WebGL2 downlevel this crate keeps to has no compute or storage buffers, and `f32`
//! blending is not universal, so the pass is a fragment pass that reads its edges from a table
//! texture (`crate::data`). On the CPU, each edge is turned into pixel coordinates in `f64`, clipped
//! to the rows of the fill on the target (the part left of the fill's pixels becomes a vertical
//! edge one pixel to their left, which gives every pixel the same sum; the part right of them is
//! dropped, since it gives nothing), made relative to the fill's first pixel, rounded to `f32` and
//! listed under every pixel row it crosses, level by level, in a canonical order. One quad per ring
//! (its pixel bounds) then runs `area.wgsl`'s `fs_fill`: each fragment sums the closed-form part of
//! every edge in its row (the edge clipped to the row, split where it crosses the pixel's sides,
//! each piece a trapezoid), folds and composes. A pixel's value is a function of its position and
//! the table alone, so where two quads overlap they write the same value, and the layer is the same
//! for any order the levels' rings are handed in after the canonical sort.
//!
//! **Where `f32` enters, bounded.** The edges are rounded to `f32` relative to the fill's first
//! pixel: within `M` pixels of it, every coordinate moves by at most `ulp(M) / 2` (`2⁻¹²` px for a
//! fill 4,096 pixels across), a shift of the geometry that every pixel sees alike. In the shader
//! the offsets from a pixel's corner are exact (Sterbenz) for the edge's ends; the interpolated
//! crossings and the trapezoids cost a few `f32` roundings of values at most `M` each, so each
//! edge's part in a pixel is within about `4 · ulp(M)` of its exact value, and a pixel's coverage
//! within `4 · n · ulp(M)` for the `n` edges listed in its row (`n · 2⁻⁹` of a pixel, 0.07/255 per
//! edge, at `M` = 4,096). The result is then rounded to 8 bits like `render`'s.
//!
//! **Budgets**, checked before anything reaches wgpu: at most [`MAX_LEVELS`] levels and
//! [`MAX_AREA_VERTICES`] ring vertices a fill, at most [`MAX_ROW_EDGES`] edges in one row of one
//! level (the work of one fragment) and [`MAX_AREA_TEXELS`] table texels (rows × levels of index,
//! and every edge once for each row it crosses).
//!
//! **What is written.** A fill handed over by a host ([`crate::WetOverlay::encode_area_fill`]) is
//! written to the area layer's alpha, laid over what the sample layers show (src-over, one colour).
//! A lattice stroke's dried tiles are a fill with a **domain**: the tiles' rectangles, the part of
//! the canvas the fill stands for. Then each pixel holds the domain's area `A` in it (green), which
//! of its eight samples lie in the domain (blue, as bits: inside where the domain's winding to the
//! sample's left is not 0, so a tile holds its left and top sides), and the levels laid by area
//! over the domain's part alone (red, each level's coverage divided by `A`). The compositor
//! ([`crate::WetOverlay::read_coverage`] the same) gives the pixel `(1 − A) × (the mean of the
//! samples outside the domain) + A × red` (`crate::wet::combine`): each part weighted by its own
//! area, each composed by its own rule (the lattice per sample, the contours by area over the
//! dried part). When every sample lies in the domain but `A < 1` (a tile line within 1/16 of a
//! pixel's side), alpha names the side the rest lies on, and the wet part is taken from the
//! neighbour there. So a tile line through a pixel neither gaps nor darkens ink that is the same
//! on both sides. **A pixel a tile line cuts follows this rule, not C10's whole-pixel rule**
//! (each level's coverage of the whole pixel, then composed): the two, and the integral of each
//! point's composed opacity, differ by at most `G = Σ opacity_k − (1 − Π (1 − opacity_k))`, and
//! only where some level partly covers the pixel (an edge pixel under D58); one level (`G = 0`) is
//! exact. A second, separate term comes from slivers: where the wet remainder holds no sample its
//! value is estimated (the dried part's, moved toward the neighbour's samples by at most
//! `crate::wet::SLIVER_CAP` of the pixel), which costs at most a sixteenth of coverage on a pixel
//! of constant ink and at most the remainder's area on an edge pixel (1/16 for a strip at a side,
//! 45/256 for one corner, below 78/256 in all for two opposite corners when diagonal tiles are
//! dried), only on pixels a tile line cuts that close to a side or corner. The bounds and
//! their argument are at `crate::wet::combine`.

use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon};

use crate::data::{self, f};
use crate::wet::WetView;
use crate::{Gpu, GpuError};

/// The most levels a fill may have.
pub const MAX_LEVELS: usize = 8;
/// The most ring vertices a fill may have.
pub const MAX_AREA_VERTICES: usize = 1 << 20;
/// The most edges one row of one level may list (the work of one fragment).
pub const MAX_ROW_EDGES: u32 = 4096;
/// The most table texels a fill may need.
pub const MAX_AREA_TEXELS: u64 = 1 << 21;
/// The bytes of one fill quad: its pixel rectangle (4 × f32).
const QUAD_BYTES: u64 = 16;

/// How a level's rings decide what is inside.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FillRule {
    /// Inside where the winding number is not 0 (`geom`'s canonical regions).
    NonZero,
    /// Inside where the winding number is odd.
    EvenOdd,
}

/// One level of a fill: closed rings in grid quanta (each closes from its last point to its first)
/// and the opacity it is laid at, 0 to 1.
#[derive(Clone, Debug, PartialEq)]
pub struct AreaLevel {
    rings: Vec<Vec<GridPoint>>,
    opacity: f64,
}

impl AreaLevel {
    /// Refused unless `opacity` is from 0 to 1. Rings of fewer than three points enclose nothing and
    /// are kept as given (they add no area).
    pub fn new(rings: Vec<Vec<GridPoint>>, opacity: f64) -> Result<AreaLevel, GpuError> {
        if !(0.0..=1.0).contains(&opacity) {
            return Err(GpuError::OutOfRange { field: "fill opacity" });
        }
        Ok(AreaLevel { rings, opacity })
    }

    /// A region's rings (outer rings and holes alike) at `opacity`.
    pub fn of_region(region: &MultiPolygon, opacity: f64) -> Result<AreaLevel, GpuError> {
        AreaLevel::new(region.rings().map(|r| r.points().to_vec()).collect(), opacity)
    }

    pub fn rings(&self) -> &[Vec<GridPoint>] {
        &self.rings
    }

    pub fn opacity(&self) -> f64 {
        self.opacity
    }
}

/// What one area pass draws (see the [module](self) docs).
#[derive(Clone, Debug, PartialEq)]
pub struct AreaFill {
    levels: Vec<AreaLevel>,
    rule: FillRule,
    /// The rings bounding what the fill stands for (dried tiles), nonzero; `None` for a fill
    /// laid over the samples.
    domain: Option<Vec<Vec<GridPoint>>>,
}

impl AreaFill {
    /// Refused past [`MAX_LEVELS`] levels or [`MAX_AREA_VERTICES`] vertices.
    pub fn new(levels: Vec<AreaLevel>, rule: FillRule) -> Result<AreaFill, GpuError> {
        if levels.len() > MAX_LEVELS {
            return Err(GpuError::TooMany { what: "levels in one fill", max: MAX_LEVELS as u32 });
        }
        let vertices: usize = levels.iter().flat_map(|l| &l.rings).map(Vec::len).sum();
        if vertices > MAX_AREA_VERTICES {
            return Err(GpuError::TooMany { what: "ring vertices in one fill", max: MAX_AREA_VERTICES as u32 });
        }
        Ok(AreaFill { levels, rule, domain: None })
    }

    /// Land edge v2's fill (P1; see [`crate::WetOverlay::encode_land`]): `validated` (a region,
    /// winding 0 or 1, at full opacity) standing for the part of `extent` outside `zone` (a
    /// region). The domain is `extent`'s rectangle turned as an outer ring with `zone`'s rings
    /// reversed, so its winding is 1 outside the zone and 0 inside it, and its area in a pixel is
    /// exact. `extent` is grown to hold the zone.
    pub fn outside_zone(validated: &MultiPolygon, zone: &MultiPolygon, extent: GridRect) -> Result<AreaFill, GpuError> {
        let extent = zone.bounds().map_or(extent, |b| extent.union(b));
        let (lo, hi) = (extent.min(), extent.max());
        // Turned as `geom` turns an outer ring (positive twice-area), by construction: no area is
        // summed, so any rectangle, the ends of the coordinates included, is safe (review of #73).
        let rect = vec![lo, GridPoint::new(lo.x, hi.y), hi, GridPoint::new(hi.x, lo.y)];
        let mut domain = vec![rect];
        domain.extend(zone.rings().map(|r| r.points().iter().rev().copied().collect::<Vec<_>>()));
        AreaFill::new(vec![AreaLevel::of_region(validated, 1.0)?], FillRule::NonZero)?.with_domain(domain)
    }

    /// The fill standing for the inside of `domain` (disjoint rectangles: dried tiles).
    pub(crate) fn with_domain(mut self, domain: Vec<Vec<GridPoint>>) -> Result<AreaFill, GpuError> {
        let vertices: usize = self.levels.iter().flat_map(|l| &l.rings).chain(&domain).map(Vec::len).sum();
        if vertices > MAX_AREA_VERTICES {
            return Err(GpuError::TooMany { what: "ring vertices in one fill", max: MAX_AREA_VERTICES as u32 });
        }
        self.domain = Some(domain);
        Ok(self)
    }

    pub fn levels(&self) -> &[AreaLevel] {
        &self.levels
    }

    pub fn rule(&self) -> FillRule {
        self.rule
    }

    /// Whether no level has a ring.
    pub fn is_empty(&self) -> bool {
        self.levels.iter().all(|l| l.rings.is_empty())
    }

    /// Each ring's edges, in pixels of `view` (`f64`), level by level, the domain's last.
    fn edges(&self, view: &WetView) -> Vec<Vec<[[f64; 2]; 2]>> {
        let o = view.origin();
        let s = view.quanta_per_px();
        let px = |p: GridPoint| [(p.x as f64 - o[0]) / s, (p.y as f64 - o[1]) / s];
        let ring_edges = |rings: &[Vec<GridPoint>]| -> Vec<[[f64; 2]; 2]> {
            rings
                .iter()
                .flat_map(|r| {
                    let n = r.len();
                    (0..n).filter_map(move |i| {
                        let (a, b) = (r.get(i)?, r.get((i + 1) % n)?);
                        Some([px(*a), px(*b)])
                    })
                })
                .collect()
        };
        self.levels.iter().map(|l| ring_edges(&l.rings)).chain(self.domain.as_deref().map(ring_edges)).collect()
    }
}

/// The area of the height-`h` strip of a pixel to the right of a piece of edge from offset `a` to
/// `b` from its left side that crosses neither side.
fn trapezoid(h: f64, a: f64, b: f64) -> f64 {
    h * (1.0 - 0.5 * (a.clamp(0.0, 1.0) + b.clamp(0.0, 1.0)))
}

/// The strip of height `h` to the right of an edge from offset `u0` (top) to `u1` (bottom), split
/// where it crosses the pixel's sides.
fn strip(h: f64, u0: f64, u1: f64) -> f64 {
    let cuts = if u1 < u0 { [1.0, 0.0] } else { [0.0, 1.0] };
    let (lo, hi) = (u0.min(u1), u0.max(u1));
    let (mut total, mut t_prev, mut u_prev) = (0.0, 0.0, u0);
    for c in cuts {
        if lo < c && c < hi {
            let t = (c - u0) / (u1 - u0);
            total += trapezoid(h * (t - t_prev), u_prev, c);
            t_prev = t;
            u_prev = c;
        }
    }
    total + trapezoid(h * (1.0 - t_prev), u_prev, u1)
}

/// One edge's signed part in the unit pixel at `p` (its top-left corner), as `area.wgsl`'s
/// `edge_area`: +1 for an edge running down (`y` growing), −1 up.
fn edge_area(e: [[f64; 2]; 2], p: [f64; 2]) -> f64 {
    let (mut a, mut b) = ([e[0][0] - p[0], e[0][1] - p[1]], [e[1][0] - p[0], e[1][1] - p[1]]);
    let mut dir = 1.0;
    if b[1] < a[1] {
        std::mem::swap(&mut a, &mut b);
        dir = -1.0;
    }
    if b[1] <= 0.0 || a[1] >= 1.0 || b[1] == a[1] {
        return 0.0;
    }
    let slope = (b[0] - a[0]) / (b[1] - a[1]);
    let (y0, y1) = (a[1].max(0.0), b[1].min(1.0));
    let x0 = if a[1] < 0.0 { a[0] - a[1] * slope } else { a[0] };
    let x1 = if b[1] > 1.0 { a[0] + (1.0 - a[1]) * slope } else { b[0] };
    dir * strip(y1 - y0, x0, x1)
}

fn fold(sum: f64, rule: FillRule) -> f64 {
    let s = sum.abs();
    match rule {
        FillRule::NonZero => s.min(1.0),
        FillRule::EvenOdd => {
            let m = s - 2.0 * (0.5 * s).floor();
            m.min(2.0 - m)
        }
    }
}

/// The CPU reference of one pixel (`x`, `y`) of a fill without a domain in `view`: its opacity, 0
/// to 1, in `f64` from the exact edges (see the [module](self) docs).
pub fn coverage(fill: &AreaFill, view: &WetView, x: u32, y: u32) -> f64 {
    let p = [f64::from(x), f64::from(y)];
    let clear: f64 =
        fill.edges(view).iter().zip(&fill.levels).map(|(edges, l)| 1.0 - l.opacity * fold(edges.iter().map(|e| edge_area(*e, p)).sum(), fill.rule)).product();
    1.0 - clear
}

/// The CPU reference of the texel `area.wgsl` writes for pixel (`x`, `y`) of `fill` in `view`
/// (see its notes), from the exact edges in `f64`: alpha the levels by area for a fill without a
/// domain; with one, red the levels over the domain's part, green the domain's area, blue the
/// domain's samples as bits, alpha the side the rest of a pixel lies on when every sample is in
/// the domain but not all of the pixel.
pub fn texel(fill: &AreaFill, view: &WetView, x: u32, y: u32) -> [u8; 4] {
    let p = [f64::from(x), f64::from(y)];
    let edges = fill.edges(view);
    let sum = |k: usize, p: [f64; 2]| edges.get(k).map_or(0.0, |l| l.iter().map(|e| edge_area(*e, p)).sum::<f64>());
    let Some(domain) = fill.domain.as_ref().map(|_| fill.levels.len()) else {
        let clear: f64 = fill.levels.iter().enumerate().map(|(k, l)| 1.0 - l.opacity * fold(sum(k, p), fill.rule)).product();
        return [0, 0, 0, crate::wet::quantise(1.0 - clear)];
    };
    // The winding of the domain's edges to the left of `q` (rows `y0 <= q.y < y1`), as the shader.
    let left = |q: [f64; 2]| -> i32 {
        edges.get(domain).map_or(0, |l| {
            l.iter()
                .filter(|e| e[0][1].min(e[1][1]) <= q[1] && q[1] < e[0][1].max(e[1][1]))
                .filter(|e| e[0][0] + (q[1] - e[0][1]) * (e[1][0] - e[0][0]) / (e[1][1] - e[0][1]) <= q[0])
                .map(|e| if e[1][1] > e[0][1] { 1 } else { -1 })
                .sum()
        })
    };
    let a = sum(domain, p).abs().min(1.0);
    let mut bits = 0u8;
    for (i, [ox, oy]) in crate::wet::SAMPLES.iter().enumerate() {
        if left([p[0] + 0.5 + ox, p[1] + 0.5 + oy]) != 0 {
            bits |= 1 << i;
        }
    }
    let mut clear = 1.0;
    if a > 0.0 {
        for (k, l) in fill.levels.iter().enumerate() {
            clear *= 1.0 - l.opacity * (fold(sum(k, p), fill.rule) / a).min(1.0);
        }
    }
    let mut side = 0u8;
    if bits == 255 && a < 1.0 {
        let e = 1.0 / 256.0;
        let probes = [[1.0 - e, 0.5], [e, 0.5], [0.5, 1.0 - e], [0.5, e], [1.0 - e, 1.0 - e], [e, 1.0 - e], [1.0 - e, e], [e, e]];
        side = (1u8..).zip(probes).find(|(_, d)| left([p[0] + d[0], p[1] + d[1]]) == 0).map_or(0, |(k, _)| k);
    }
    [crate::wet::quantise(1.0 - clear), crate::wet::quantise(a), bits, side]
}

/// [`coverage`] of every pixel of a `width × height` target, rounded to 8 bits; rows top to
/// bottom. Refused as `crate::wet::reference_samples` refuses.
pub fn reference(fill: &AreaFill, view: &WetView, width: u32, height: u32) -> Result<Vec<u8>, GpuError> {
    crate::wet::check_reference(width, height)?;
    Ok((0..height).flat_map(|y| (0..width).map(move |x| (y, x))).map(|(y, x)| crate::wet::quantise(coverage(fill, view, x, y))).collect())
}

/// A fill ready for the shader: its table, uniform words and quads.
struct Prepared {
    texels: Vec<[u32; 4]>,
    words: Vec<u32>,
    quads: Vec<u8>,
}

/// The part of edge `p → q` (pixels) within rows `[top, bottom]`, then with what lies left of
/// `left` made vertical at `left` and what lies right of `right` dropped (see the [module](self)
/// docs).
fn clip(p: [f64; 2], q: [f64; 2], top: f64, bottom: f64, left: f64, right: f64, out: &mut Vec<[[f64; 2]; 2]>) {
    if p[1] == q[1] || p[1].max(q[1]) <= top || p[1].min(q[1]) >= bottom {
        return;
    }
    // The parameters along p → q where it meets the top and bottom rows.
    let (tt, tb) = ((top - p[1]) / (q[1] - p[1]), (bottom - p[1]) / (q[1] - p[1]));
    let (t0, t1) = (tt.min(tb).max(0.0), tt.max(tb).min(1.0));
    // A point along the edge, exactly on the row it was clipped to.
    let at = |t: f64| {
        let y = if t == tt {
            top
        } else if t == tb {
            bottom
        } else {
            p[1] + (q[1] - p[1]) * t
        };
        [p[0] + (q[0] - p[0]) * t, y]
    };
    // Where it crosses `left` and `right`, within [t0, t1].
    let mut ts = vec![t0, t1];
    if q[0] != p[0] {
        for x in [left, right] {
            let t = (x - p[0]) / (q[0] - p[0]);
            if t0 < t && t < t1 {
                ts.push(t);
            }
        }
    }
    ts.sort_by(f64::total_cmp);
    for w in ts.windows(2) {
        let (Some(&a), Some(&b)) = (w.first(), w.get(1)) else { continue };
        if b <= a {
            continue;
        }
        let (u, v) = (at(a), at(b));
        let mid = 0.5 * (u[0] + v[0]);
        if mid > right {
            continue;
        }
        if mid < left {
            out.push([[left, u[1]], [left, v[1]]]);
        } else {
            out.push([u, v]);
        }
    }
}

/// `fill`'s table, uniform and quads for a `width × height` target in `view`; `None` when nothing
/// of it lies on the target. Refused past the budgets.
fn prepare(gpu: &Gpu, fill: &AreaFill, view: &WetView, width: u32, height: u32) -> Result<Option<Prepared>, GpuError> {
    let edges = fill.edges(view);
    // The fill's pixels on the target: the bounds of every ring, whole pixels, clipped.
    let mut quads: Vec<[f64; 4]> = Vec::new();
    let o = view.origin();
    let s = view.quanta_per_px();
    for r in fill.levels.iter().flat_map(|l| &l.rings).chain(fill.domain.iter().flatten()) {
        let Some(b) = GridRect::bounding(r.iter().copied()) else { continue };
        let x0 = ((b.min().x as f64 - o[0]) / s).floor().max(0.0);
        let y0 = ((b.min().y as f64 - o[1]) / s).floor().max(0.0);
        let x1 = ((b.max().x as f64 - o[0]) / s).ceil().min(f64::from(width));
        let y1 = ((b.max().y as f64 - o[1]) / s).ceil().min(f64::from(height));
        if x0 < x1 && y0 < y1 {
            quads.push([x0, y0, x1, y1]);
        }
    }
    if quads.is_empty() {
        return Ok(None);
    }
    let left = quads.iter().map(|q| q[0]).fold(f64::INFINITY, f64::min);
    let top = quads.iter().map(|q| q[1]).fold(f64::INFINITY, f64::min);
    let right = quads.iter().map(|q| q[2]).fold(f64::NEG_INFINITY, f64::max);
    let bottom = quads.iter().map(|q| q[3]).fold(f64::NEG_INFINITY, f64::max);
    let rows = (bottom - top) as u32;
    let levels = fill.levels.len() as u32;
    // The lists per row: each level's, then the domain's.
    let lists_per_row = edges.len() as u32;
    // Edges per level, local to the fill's first pixel, as f32, in a canonical order.
    let mut lists: Vec<Vec<Vec<[f32; 4]>>> = vec![vec![Vec::new(); lists_per_row as usize]; rows as usize];
    let mut entries: u64 = 0;
    for (k, level) in edges.iter().enumerate() {
        let mut local: Vec<[f32; 4]> = Vec::new();
        let mut clipped = Vec::new();
        for e in level {
            clipped.clear();
            clip(e[0], e[1], top, bottom, left - 1.0, right + 1.0, &mut clipped);
            for [a, b] in &clipped {
                local.push([(a[0] - left) as f32, (a[1] - top) as f32, (b[0] - left) as f32, (b[1] - top) as f32]);
            }
        }
        local.sort_by(|a, b| a.iter().zip(b).map(|(x, y)| x.total_cmp(y)).find(|o| o.is_ne()).unwrap_or(std::cmp::Ordering::Equal));
        for e in local {
            let (y0, y1) = (f64::from(e[1].min(e[3])), f64::from(e[1].max(e[3])));
            if y1 <= y0 {
                continue;
            }
            let r0 = y0.floor().max(0.0) as u32;
            let r1 = (y1.ceil() as u32).min(rows);
            for r in r0..r1 {
                let Some(list) = lists.get_mut(r as usize).and_then(|l| l.get_mut(k)) else { continue };
                list.push(e);
                entries += 1;
                if list.len() > MAX_ROW_EDGES as usize {
                    return Err(GpuError::TooMany { what: "edges in one pixel row of a fill", max: MAX_ROW_EDGES });
                }
            }
            if entries > MAX_AREA_TEXELS {
                return Err(GpuError::TooMany { what: "table texels for one fill", max: MAX_AREA_TEXELS as u32 });
            }
        }
    }
    let index = u64::from(rows) * u64::from(lists_per_row);
    let max = MAX_AREA_TEXELS.min(data::max_texels(gpu));
    if index + entries > max {
        return Err(GpuError::TooMany { what: "table texels for one fill", max: u32::try_from(max).unwrap_or(u32::MAX) });
    }
    let mut texels: Vec<[u32; 4]> = Vec::with_capacity((index + entries) as usize);
    let mut start = 0u32;
    for row in &lists {
        for list in row {
            texels.push([start, list.len() as u32, 0, 0]);
            start += list.len() as u32;
        }
    }
    for row in &lists {
        for list in row {
            texels.extend(list.iter().map(|e| e.map(f)));
        }
    }
    let rule = u32::from(fill.rule == FillRule::EvenOdd) | if fill.domain.is_some() { 2 } else { 0 };
    let mut words = vec![rows, levels, rule, index as u32, f(left as f32), f(top as f32), f(width as f32), f(height as f32)];
    let mut opacity = [0.0f32; MAX_LEVELS];
    for (o, l) in opacity.iter_mut().zip(&fill.levels) {
        *o = l.opacity as f32;
    }
    words.extend(opacity.map(f));
    let quads = quads.iter().flat_map(|q| q.map(|v| v as f32)).flat_map(f32::to_le_bytes).collect();
    Ok(Some(Prepared { texels, words, quads }))
}

/// The area pass's pipelines and layout, made once per overlay that uses them.
#[derive(Debug)]
pub(crate) struct AreaPipelines {
    layout: wgpu::BindGroupLayout,
    fill: wgpu::RenderPipeline,
}

impl AreaPipelines {
    pub(crate) fn new(gpu: &Gpu) -> AreaPipelines {
        let device = gpu.device();
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fantasymapcraft-gpu area"),
            entries: &[data::uniform_entry(0), data::texture_entry(1, wgpu::TextureSampleType::Uint, wgpu::TextureViewDimension::D2)],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("fantasymapcraft-gpu area"),
            source: wgpu::ShaderSource::Wgsl(include_str!("area.wgsl").into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("fantasymapcraft-gpu area"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let make = |entries: (&str, &str), stride: u64, attributes: &[wgpu::VertexAttribute], targets: &[Option<wgpu::ColorTargetState>]| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("fantasymapcraft-gpu area"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some(entries.0),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout { array_stride: stride, step_mode: wgpu::VertexStepMode::Instance, attributes })],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some(entries.1), compilation_options: Default::default(), targets }),
                multiview_mask: None,
                cache: None,
            })
        };
        let fill_target = Some(wgpu::ColorTargetState { format: crate::wet::FORMAT, blend: None, write_mask: wgpu::ColorWrites::ALL });
        let fill = make(("vs_quad", "fs_fill"), QUAD_BYTES, &wgpu::vertex_attr_array![0 => Float32x4], &[fill_target]);
        AreaPipelines { layout, fill }
    }

    fn bind(&self, gpu: &Gpu, words: &[u32], table: &wgpu::TextureView) -> wgpu::BindGroup {
        let uniform = data::uniform(gpu, "fantasymapcraft-gpu area", words);
        gpu.device().create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("fantasymapcraft-gpu area"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(table) },
            ],
        })
    }
}

/// Checks that `fill` can be drawn on a `width × height` target in `view` (the budgets), with
/// nothing recorded.
pub(crate) fn check(gpu: &Gpu, fill: &AreaFill, view: &WetView, width: u32, height: u32) -> Result<(), GpuError> {
    prepare(gpu, fill, view, width, height).map(|_| ())
}

/// Records `fill` into `target` (one `FORMAT` texture of `width × height`), cleared first. Refused
/// past the budgets, with nothing recorded.
pub(crate) fn encode_fill(
    gpu: &Gpu,
    pipes: &AreaPipelines,
    encoder: &mut wgpu::CommandEncoder,
    target: &wgpu::TextureView,
    view: &WetView,
    size: [u32; 2],
    fill: &AreaFill,
) -> Result<(), GpuError> {
    let prepared = prepare(gpu, fill, view, size[0], size[1])?;
    let table = match &prepared {
        Some(p) => Some(data::table(gpu, "fantasymapcraft-gpu area table", &p.texels)?),
        None => None,
    };
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("fantasymapcraft-gpu area"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
        })],
        ..Default::default()
    });
    let (Some(p), Some(table)) = (prepared, table) else { return Ok(()) };
    let bind = pipes.bind(gpu, &p.words, &table);
    let buffer = data::filled(gpu, "fantasymapcraft-gpu area quads", p.quads.clone(), wgpu::BufferUsages::VERTEX);
    let n = (p.quads.len() as u64 / QUAD_BYTES) as u32;
    pass.set_pipeline(&pipes.fill);
    pass.set_bind_group(0, &bind, &[]);
    pass.set_vertex_buffer(0, buffer.slice(..));
    pass.draw(0..6, 0..n);
    Ok(())
}
