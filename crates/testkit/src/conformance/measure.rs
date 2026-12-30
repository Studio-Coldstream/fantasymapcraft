//! B.3's measures of one handoff, with C5's numbers (the coordinator call amending B.3): the
//! colour difference of every pixel, the error regions above `τ_region`, the mean per tile and
//! border, the boundary displacement per tone level, and the ink components and holes found on one
//! side only.
//!
//! A handoff is two [`Picture`]s of the same pixels, the frame before and the frame after, compared
//! inside a rectangle of them (a tile and a one-pixel border, or the whole frame). Each picture
//! holds its colour over the paper (premultiplied sRGB, as `gpu` and `render` give it), for the
//! colour measures, and each tone level's own coverage mask (one byte a pixel), drawn alone on its
//! side, for the boundary and topology measures: the composite's opacity cannot be split back into
//! levels where two level edges cross one pixel.
//!
//! **Edge pixels (D58, amending C5).** A pixel a silhouette crosses on either side (some level's
//! coverage strictly between 0 and 1 in the frame before or the frame after) is an edge pixel. Edge
//! pixels are judged by the boundary and topology clauses, not by the every-pixel ΔE bound or the
//! region clause; every other pixel keeps both, and the tile mean still counts every pixel. The
//! worst edge pixel's ΔE is kept as a diagnostic ([`Measures::edge_worst`]), not judged.

use crate::parity::{linear_rgb, regions_above, silhouette};

/// C5: every pixel's CIEDE2000 at most this (D58: every pixel that is not an edge pixel).
pub const WORST: f64 = 10.0;
/// C5's `τ_region`: pixels above it form the error regions.
pub const TAU_REGION: f64 = 3.0;
/// C5: no error region larger than this, in pixels (4 px²).
pub const REGION_PX: usize = 4;
/// C5's `τ_mean`: the mean over each tile and its border at most this.
pub const MEAN: f64 = 0.5;
/// B.3 item 2 as C5 keeps it: boundary displacement at most this, in device pixels at the drawing
/// zoom.
pub const BOUNDARY_PX: f64 = 0.5;
/// The tile of B.3's "tile and a one-pixel border" for whole-frame comparisons, in pixels of the
/// view (`gpu`'s and `render`'s tile).
pub const TILE_PX: u32 = 256;

/// One frame: its colour over the paper and each tone level's coverage, `width × height`.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// Premultiplied sRGB RGBA8 rows over the paper.
    pub rgba: Vec<u8>,
    /// Each tone level's coverage, 0 to 255, lowest level first, each level drawn alone.
    pub levels: Vec<Vec<u8>>,
}

/// A rectangle of pixels, `x0..x1 × y0..y1`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x0: u32,
    pub y0: u32,
    pub x1: u32,
    pub y1: u32,
}

impl Rect {
    pub fn whole(width: u32, height: u32) -> Rect {
        Rect { x0: 0, y0: 0, x1: width, y1: height }
    }

    /// Within a picture of `width × height`.
    pub fn clip(self, width: u32, height: u32) -> Rect {
        Rect { x0: self.x0.min(width), y0: self.y0.min(height), x1: self.x1.min(width), y1: self.y1.min(height) }
    }

    /// Grown by `n` pixels on every side, within a picture of `width × height`.
    pub fn grown(self, n: u32, width: u32, height: u32) -> Rect {
        Rect { x0: self.x0.saturating_sub(n), y0: self.y0.saturating_sub(n), x1: (self.x1 + n).min(width), y1: (self.y1 + n).min(height) }
    }

    pub fn is_empty(&self) -> bool {
        self.x1 <= self.x0 || self.y1 <= self.y0
    }

    fn width(&self) -> u32 {
        self.x1.saturating_sub(self.x0)
    }

    fn height(&self) -> u32 {
        self.y1.saturating_sub(self.y0)
    }
}

/// What one handoff measured, inside its rectangle.
#[derive(Clone, Debug, PartialEq)]
pub struct Measures {
    /// The worst CIEDE2000 of a pixel that is not an edge pixel (D58).
    pub worst: f64,
    /// The largest connected region (8-connected) of pixels above [`TAU_REGION`] that are not edge
    /// pixels, in pixels (D58).
    pub region: usize,
    /// The worst CIEDE2000 of an edge pixel: a diagnostic, not judged (D58).
    pub edge_worst: f64,
    /// How many pixels of the rectangle are edge pixels.
    pub edges: usize,
    /// The largest mean over a whole tile of [`TILE_PX`] of the view's tile grid that meets the
    /// rectangle, with its one-pixel border, clipped only at the frame.
    pub tile_mean: f64,
    /// Per tone level, lowest first: the Hausdorff distance between the half-coverage silhouettes,
    /// in pixels of the view (infinite when only one side has the level here).
    pub hausdorff: Vec<f64>,
    /// Ink components and holes of any level found on one side only.
    pub one_sided: OneSided,
    /// Pixels that differ at all.
    pub changed: usize,
}

/// Topology that differs between the sides (B.3 item 3: no ink component or hole on one side
/// only), found by [`one_sided_parts`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OneSided {
    /// Ink components (8-connected, at half coverage) without a one-to-one partner on the other
    /// side: one with no partner, or a group in which components split or merge.
    pub components: usize,
    /// Holes (4-connected background enclosed by ink, not reaching the rectangle's edge) without a
    /// one-to-one partner hole on the other side: a lake that is a bay or gone there, or lakes that
    /// split or merge.
    pub holes: usize,
    /// The largest of them, in pixels.
    pub largest: usize,
}

impl Measures {
    /// The largest per-level boundary displacement.
    pub fn boundary(&self) -> f64 {
        self.hausdorff.iter().copied().fold(0.0, f64::max)
    }

    /// The C5 criteria this handoff fails, with the boundary bound `boundary_px` in pixels of the
    /// view ([`BOUNDARY_PX`] at the drawing zoom), in words; empty when it passes.
    pub fn failures(&self, boundary_px: f64) -> Vec<Criterion> {
        let mut out = Vec::new();
        if self.worst > WORST {
            out.push(Criterion::Worst);
        }
        if self.region > REGION_PX {
            out.push(Criterion::Region);
        }
        if self.tile_mean > MEAN {
            out.push(Criterion::Mean);
        }
        if self.boundary() > boundary_px {
            out.push(Criterion::Boundary);
        }
        if self.one_sided.components + self.one_sided.holes > 0 {
            out.push(Criterion::OneSided);
        }
        out
    }
}

/// A criterion of C5.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Criterion {
    /// Every pixel ΔE ≤ 10, edge pixels aside (D58).
    Worst,
    /// Regions above 3.0 no larger than 4 px², edge pixels aside (D58).
    Region,
    /// The mean per tile and border ≤ 0.5.
    Mean,
    /// Boundary displacement ≤ 0.5 px at the drawing zoom.
    Boundary,
    /// No ink component or hole on one side only.
    OneSided,
}

impl Criterion {
    pub const ALL: [Criterion; 5] = [Criterion::Worst, Criterion::Region, Criterion::Mean, Criterion::Boundary, Criterion::OneSided];

    pub fn name(self) -> &'static str {
        match self {
            Criterion::Worst => "worst pixel",
            Criterion::Region => "error regions",
            Criterion::Mean => "tile mean",
            Criterion::Boundary => "boundary",
            Criterion::OneSided => "one-sided",
        }
    }
}

/// The CIEDE2000 of every pixel of `rect`, rows top to bottom: `craft-render-parity`'s metric
/// (after conversion to linear), each pixel compared alone, as [`crate::parity::delta_e_map`]; a
/// pixel whose bytes are equal on both sides is 0 without being compared.
fn delta_e_rect(before: &Picture, after: &Picture, rect: Rect) -> Vec<f64> {
    let mut out = Vec::with_capacity((rect.width() * rect.height()) as usize);
    for y in rect.y0..rect.y1 {
        for x in rect.x0..rect.x1 {
            let i = ((y * before.width + x) * 4) as usize;
            let (a, b) = (&before.rgba[i..i + 4], &after.rgba[i..i + 4]);
            if a == b {
                out.push(0.0);
                continue;
            }
            let (e, f) = (linear_rgb(a), linear_rgb(b));
            let d = craft_render_parity::Image::new(1, 1, &e)
                .and_then(|ie| craft_render_parity::Image::new(1, 1, &f).and_then(|ia| craft_render_parity::compare(&ie, &ia)))
                .map_or(f64::INFINITY, |r| r.max_delta_e);
            out.push(d);
        }
    }
    out
}

fn crop(values: &[u8], width: u32, rect: Rect) -> Vec<u8> {
    let mut out = Vec::with_capacity((rect.width() * rect.height()) as usize);
    for y in rect.y0..rect.y1 {
        let row = (y * width) as usize;
        out.extend_from_slice(&values[row + rect.x0 as usize..row + rect.x1 as usize]);
    }
    out
}

/// The view's tile grid: tiles of [`TILE_PX`] pixels whose corners lie at multiples of it from
/// `anchor`, the frame's top-left pixel in the zoomed pixel grid of the map (as the canvas's tiles).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tiles {
    pub anchor: [i64; 2],
}

impl Tiles {
    /// The frame's pixels of every whole tile that meets `rect`, each grown by its one-pixel border
    /// and clipped only at the frame (`width × height`).
    fn around(self, rect: Rect, width: u32, height: u32) -> Vec<Rect> {
        let t = i64::from(TILE_PX);
        let (ax, ay) = (self.anchor[0], self.anchor[1]);
        let mut out = Vec::new();
        if rect.is_empty() {
            return out;
        }
        let (c0, c1) = ((ax + i64::from(rect.x0)).div_euclid(t), (ax + i64::from(rect.x1) - 1).div_euclid(t));
        let (r0, r1) = ((ay + i64::from(rect.y0)).div_euclid(t), (ay + i64::from(rect.y1) - 1).div_euclid(t));
        let clamp = |v: i64, max: u32| v.clamp(0, i64::from(max)) as u32;
        for r in r0..=r1 {
            for c in c0..=c1 {
                out.push(Rect {
                    x0: clamp(c * t - ax - 1, width),
                    y0: clamp(r * t - ay - 1, height),
                    x1: clamp((c + 1) * t - ax + 1, width),
                    y1: clamp((r + 1) * t - ay + 1, height),
                });
            }
        }
        out
    }
}

/// The union of `rects`.
fn hull(rects: &[Rect], fallback: Rect) -> Rect {
    rects.iter().fold(fallback, |a, b| Rect { x0: a.x0.min(b.x0), y0: a.y0.min(b.y0), x1: a.x1.max(b.x1), y1: a.y1.max(b.y1) })
}

/// Whether each pixel of `rect` is an edge pixel (D58): some level's coverage strictly between 0
/// and 255 in `before` or in `after`; rows top to bottom.
pub fn edge_pixels(before: &Picture, after: &Picture, rect: Rect) -> Vec<bool> {
    let rect = rect.clip(before.width, before.height);
    (rect.y0..rect.y1)
        .flat_map(|y| (rect.x0..rect.x1).map(move |x| (x, y)))
        .map(|(x, y)| {
            let i = (y * before.width + x) as usize;
            before.levels.iter().chain(&after.levels).any(|l| l.get(i).is_some_and(|c| (1..=254).contains(c)))
        })
        .collect()
}

/// Measures the handoff from `before` to `after` inside `rect`: colour and regions inside it on
/// the pixels that are not edge pixels (and the edge pixels' worst, unjudged), boundary and
/// topology inside it, the tile mean over every pixel of the whole tiles of `tiles` that meet it.
pub fn measure(before: &Picture, after: &Picture, rect: Rect, tiles: Tiles) -> Measures {
    let rect = rect.clip(before.width, before.height);
    let whole = tiles.around(rect, before.width, before.height);
    let outer = hull(&whole, rect);
    let map = delta_e_rect(before, after, outer);
    let at = |x: u32, y: u32| map[((y - outer.y0) * outer.width() + (x - outer.x0)) as usize];
    let edge = edge_pixels(before, after, rect);
    let all: Vec<f64> = (rect.y0..rect.y1).flat_map(|y| (rect.x0..rect.x1).map(move |x| (x, y))).map(|(x, y)| at(x, y)).collect();
    let changed = all.iter().filter(|d| **d > 0.0).count();
    let inner: Vec<f64> = all.iter().zip(&edge).map(|(d, e)| if *e { 0.0 } else { *d }).collect();
    let worst = inner.iter().copied().fold(0.0, f64::max);
    let edge_worst = all.iter().zip(&edge).filter(|(_, e)| **e).map(|(d, _)| *d).fold(0.0, f64::max);
    let edges = edge.iter().filter(|e| **e).count();
    let region = regions_above(rect.width(), rect.height(), &inner, TAU_REGION).first().copied().unwrap_or(0);
    let tile_mean = whole
        .iter()
        .filter(|t| !t.is_empty())
        .map(|t| {
            let sum: f64 = (t.y0..t.y1).flat_map(|y| (t.x0..t.x1).map(move |x| (x, y))).map(|(x, y)| at(x, y)).sum();
            sum / f64::from(t.width() * t.height())
        })
        .fold(0.0, f64::max);
    let mut hausdorff = Vec::new();
    let mut one_sided = OneSided::default();
    for (lb, la) in before.levels.iter().zip(&after.levels) {
        let (cb, ca) = (crop(lb, before.width, rect), crop(la, after.width, rect));
        hausdorff.push(if cb == ca { 0.0 } else { fast_hausdorff(rect.width(), rect.height(), &cb, &ca) });
        let o = one_sided_parts(rect.width(), rect.height(), &cb, &ca);
        one_sided.components += o.components;
        one_sided.holes += o.holes;
        one_sided.largest = one_sided.largest.max(o.largest);
    }
    Measures { worst, region, edge_worst, edges, tile_mean, hausdorff, one_sided, changed }
}

/// Segments bucketed in square cells, for nearest-segment queries.
struct Grid<'a> {
    segs: &'a [[f64; 4]],
    cell: f64,
    cols: i64,
    rows: i64,
    buckets: Vec<Vec<u32>>,
}

impl<'a> Grid<'a> {
    fn new(segs: &'a [[f64; 4]], width: u32, height: u32) -> Grid<'a> {
        let cell = 4.0;
        // Silhouettes lie within the picture grown by a pixel (coverage is 0 beyond it).
        let cols = (f64::from(width) + 4.0) as i64 / 4 + 2;
        let rows = (f64::from(height) + 4.0) as i64 / 4 + 2;
        let mut buckets = vec![Vec::new(); (cols * rows) as usize];
        for (n, s) in segs.iter().enumerate() {
            let (x0, x1) = (s[0].min(s[2]), s[0].max(s[2]));
            let (y0, y1) = (s[1].min(s[3]), s[1].max(s[3]));
            for cy in Self::at(y0, cell, rows)..=Self::at(y1, cell, rows) {
                for cx in Self::at(x0, cell, cols)..=Self::at(x1, cell, cols) {
                    buckets[(cy * cols + cx) as usize].push(n as u32);
                }
            }
        }
        Grid { segs, cell, cols, rows, buckets }
    }

    fn at(v: f64, cell: f64, n: i64) -> i64 {
        (((v + 2.0) / cell).floor() as i64).clamp(0, n - 1)
    }

    /// The distance from `p` to the nearest segment.
    fn nearest(&self, p: [f64; 2]) -> f64 {
        let (cx, cy) = (Self::at(p[0], self.cell, self.cols), Self::at(p[1], self.cell, self.rows));
        let mut best = f64::INFINITY;
        let most = self.cols.max(self.rows);
        for ring in 0..=most {
            // Every segment within `ring − 1` cells has been seen: stop once that is beyond the best.
            if (ring as f64 - 1.0) * self.cell > best {
                break;
            }
            let (x0, x1, y0, y1) = (cx - ring, cx + ring, cy - ring, cy + ring);
            for y in y0.max(0)..=y1.min(self.rows - 1) {
                for x in x0.max(0)..=x1.min(self.cols - 1) {
                    if (x - cx).abs() != ring && (y - cy).abs() != ring {
                        continue;
                    }
                    for &n in &self.buckets[(y * self.cols + x) as usize] {
                        best = best.min(to_segment(p, &self.segs[n as usize]));
                    }
                }
            }
        }
        best
    }
}

fn to_segment(p: [f64; 2], s: &[f64; 4]) -> f64 {
    let (dx, dy) = (s[2] - s[0], s[3] - s[1]);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 { (((p[0] - s[0]) * dx + (p[1] - s[1]) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
    (p[0] - s[0] - t * dx).hypot(p[1] - s[1] - t * dy)
}

/// [`crate::parity::hausdorff`], the same definition (the ends and midpoints of each side's
/// silhouette segments against the other side's segments), with the segments in a grid so that
/// long strokes cost what their silhouettes' lengths do.
pub fn fast_hausdorff(width: u32, height: u32, a: &[u8], b: &[u8]) -> f64 {
    let (sa, sb) = (silhouette(width, height, a), silhouette(width, height, b));
    match (sa.is_empty(), sb.is_empty()) {
        (true, true) => 0.0,
        (false, false) => {
            let directed = |from: &[[f64; 4]], to: &[[f64; 4]]| {
                let grid = Grid::new(to, width, height);
                let mut worst = 0.0_f64;
                for s in from {
                    for p in [[s[0], s[1]], [s[2], s[3]], [(s[0] + s[2]) / 2.0, (s[1] + s[3]) / 2.0]] {
                        worst = worst.max(grid.nearest(p));
                    }
                }
                worst
            };
            directed(&sa, &sb).max(directed(&sb, &sa))
        }
        _ => f64::INFINITY,
    }
}

/// The topology of `a` against `b` (coverage at half): the ink components (8-connected) and the
/// holes (4-connected background that does not reach the rectangle's edge) of each side are
/// labelled, and a part of one side is linked to each part of the same kind on the other side
/// that it overlaps or touches within a pixel (by its own connectivity). Every connected group of links must hold exactly
/// one part of each side; a part alone, or a group where parts split or merge, is counted
/// ([`OneSided`]). A lake on one side that the other side opens to the outside meets only that
/// side's outside background, which is no hole, so it is counted.
pub fn one_sided_parts(width: u32, height: u32, a: &[u8], b: &[u8]) -> OneSided {
    let ink = |c: &[u8]| -> Vec<bool> { c.iter().map(|&v| v >= 128).collect() };
    let (ia, ib) = (ink(a), ink(b));
    let (ba, bb): (Vec<bool>, Vec<bool>) = (ia.iter().map(|v| !v).collect(), ib.iter().map(|v| !v).collect());
    let mut out = OneSided::default();
    let (n, largest) = unmatched(width, height, &label(width, height, &ia, true), &label(width, height, &ib, true), true);
    out.components = n;
    out.largest = largest;
    let (n, largest) = unmatched(width, height, &label(width, height, &ba, false), &label(width, height, &bb, false), false);
    out.holes = n;
    out.largest = out.largest.max(largest);
    out
}

/// The topology of a `width × height` coverage at half coverage, by [`one_sided_parts`]'s
/// convention: its ink parts (8-connected) and its holes (4-connected background that does not
/// reach the rectangle's edge).
pub fn half_coverage_topology(width: u32, height: u32, coverage: &[u8]) -> (usize, usize) {
    let ink: Vec<bool> = coverage.iter().map(|&v| v >= 128).collect();
    let background: Vec<bool> = ink.iter().map(|v| !v).collect();
    (label(width, height, &ink, true).sizes.len() - 1, label(width, height, &background, false).sizes.len() - 1)
}

/// Parts of a set: per pixel its part's number (from 1), 0 outside the set or, for holes, in
/// background that reaches the edge; with each part's size.
struct Parts {
    label: Vec<u32>,
    sizes: Vec<usize>,
}

/// The parts of `set`: 8-connected for ink, 4-connected for background, of which only the parts
/// that do not reach the rectangle's edge (holes) are kept.
fn label(width: u32, height: u32, set: &[bool], ink: bool) -> Parts {
    let (w, h) = (i64::from(width), i64::from(height));
    let mut label = vec![0u32; set.len()];
    let mut sizes = vec![0usize];
    let mut scratch = vec![false; set.len()];
    for start in 0..set.len() {
        if scratch[start] || !set[start] {
            continue;
        }
        scratch[start] = true;
        let mut stack = vec![start];
        let mut members = Vec::new();
        let mut edge = false;
        while let Some(i) = stack.pop() {
            members.push(i);
            let (x, y) = (i as i64 % w, i as i64 / w);
            edge |= x == 0 || y == 0 || x == w - 1 || y == h - 1;
            for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1), (-1, -1), (1, -1), (-1, 1), (1, 1)] {
                if !ink && dx != 0 && dy != 0 {
                    continue;
                }
                let (nx, ny) = (x + dx, y + dy);
                if nx < 0 || ny < 0 || nx >= w || ny >= h {
                    continue;
                }
                let j = (ny * w + nx) as usize;
                if !scratch[j] && set[j] {
                    scratch[j] = true;
                    stack.push(j);
                }
            }
        }
        if ink || !edge {
            let n = sizes.len() as u32;
            sizes.push(members.len());
            for i in members {
                label[i] = n;
            }
        }
    }
    Parts { label, sizes }
}

/// The parts of `a` and `b` without a one-to-one partner (see [`one_sided_parts`]): how many, and
/// the largest, in pixels. A part is linked to the other side's parts within its connectivity of a
/// pixel (8 for ink, 4 for holes), so two distinct parts of one side are never linked through the
/// same pixel of an identical other side.
fn unmatched(width: u32, height: u32, a: &Parts, b: &Parts, ink: bool) -> (usize, usize) {
    let (w, h) = (i64::from(width), i64::from(height));
    let (na, nb) = (a.sizes.len(), b.sizes.len());
    // Union-find over a's parts (0..na) and b's (na..na + nb); a part is linked to each part of the
    // other side within its pixel's 3 × 3 neighbourhood.
    let mut parent: Vec<usize> = (0..na + nb).collect();
    fn find(p: &mut [usize], mut x: usize) -> usize {
        while p[x] != x {
            p[x] = p[p[x]];
            x = p[x];
        }
        x
    }
    for (this, other, offset, other_offset) in [(a, b, 0, na), (b, a, na, 0)] {
        for (i, &l) in this.label.iter().enumerate() {
            if l == 0 {
                continue;
            }
            let (x, y) = (i as i64 % w, i as i64 / w);
            for ny in (y - 1).max(0)..=(y + 1).min(h - 1) {
                for nx in (x - 1).max(0)..=(x + 1).min(w - 1) {
                    if !ink && nx != x && ny != y {
                        continue;
                    }
                    let m = other.label[(ny * w + nx) as usize];
                    if m != 0 {
                        let (p, q) = (find(&mut parent, offset + l as usize), find(&mut parent, other_offset + m as usize));
                        parent[p] = q;
                    }
                }
            }
        }
    }
    let mut groups: std::collections::BTreeMap<usize, (usize, usize, usize)> = std::collections::BTreeMap::new();
    for (k, &size) in a.sizes.iter().enumerate().skip(1) {
        let g = groups.entry(find(&mut parent, k)).or_default();
        g.0 += 1;
        g.2 = g.2.max(size);
    }
    for (k, &size) in b.sizes.iter().enumerate().skip(1) {
        let g = groups.entry(find(&mut parent, na + k)).or_default();
        g.1 += 1;
        g.2 = g.2.max(size);
    }
    let mut count = 0;
    let mut largest = 0;
    for (sa, sb, big) in groups.into_values() {
        if (sa, sb) != (1, 1) {
            // A part alone, or the parts of a split or merge beyond one pair.
            count += (sa + sb).saturating_sub(1).max(1);
            largest = largest.max(big);
        }
    }
    (count, largest)
}
