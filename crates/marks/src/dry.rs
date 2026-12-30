//! Dry ink, tile by tile (CONCEPT §2.4, §2.8, B.3): the finished shapes of one ribbon's lattice
//! look, and when a tile may show them.
//!
//! **Ink shapes.** For a tile (or a rectangle of tiles), [`ink_shapes`] contours the **stable**
//! samples at every level of the look ([`crate::contour`]), fits the rings
//! ([`crate::fit`]), cuts every fitted edge where it crosses a tile line, builds the region of each
//! level by the nonzero rule and keeps what lies in the tile: one canonical `MultiPolygon` per
//! level, `S_k,i` of B.4. A brush without a deposit has the one level of its silhouette
//! (`{f > 0}`, tone 1); a brush with one has its levels (`{f ≥ threshold}`) and, for the nesting
//! check and for callers, the silhouette beside them. Scratch pages (the provisional tail) are
//! never read.
//!
//! **What a tile depends on.** Contours are fitted per block (64 × 64 cells) with the vertices on
//! block lines fixed, so a tile's shapes are a function of the samples in the pages its blocks read
//! ([`crate::tile::pages_read`]) and nothing else: recomputing only the tiles that read a dirty page
//! ([`crate::tile::tiles_reading`]) gives what computing every tile afresh gives, and since the
//! samples already hold the whole stroke so far, that is the whole-stroke result at the cost of the
//! pages that changed (spike S5's body-first drying).
//!
//! **Tiles join exactly.** The cut points on tile lines are the exact intersection of an integer
//! edge with the line, rounded half to even, so neighbouring tiles cut an edge they share at the
//! same grid point; [`ink_shapes_in`] over a rectangle of tiles makes the same cuts. The union of
//! the tiles' shapes is therefore the rectangle's shape, as integer polygons. (The cuts move the
//! fitted edge by at most half a quantum toward the grid; the shapes include that.)
//!
//! **What rounding may not change** (B.3: no ring removed, merged or un-nested, the nesting check
//! repeated after rounding). Each level's region is built from its rounded, cut rings and checked
//! in exact integers: every ring still has area; the region's signed area is the sum of its
//! rings' (so no two rings overlap, cross or cancel, and no hole has left its ring); the region's
//! boundary, measured along the axes, is as long as its rings' together (so no edge of one ring
//! has come to lie on another's or on another part of its own, which would merge two rings, open
//! a hole or split a ring); each level lies inside the one below it and the lowest inside the
//! silhouette. A computation that fails a check is refused
//! ([`BrushError::RoundingChangedTopology`]): contour detail closer than the grid can hold, rare
//! at the pitches the recipes use. A ring that encloses no area before rounding (the level met
//! along lattice lines only) is not ink and is left out ([`crate::ContourStats::empty`]). Rings
//! that touch at single points after rounding keep their interiors apart and pass: the checks
//! cannot tell such a touch from one the contour already had, and it merges no ink.
//!
//! **The map's edge.** Rings may reach past the map by the halo; they are built and clipped under
//! the widest limits, and the clipped shapes are then checked against the map's.
//!
//! **Bounds**, checked before the work they size: the tile on the map; the cells read
//! ([`DryBudget::max_cells`], before any sample is read; the blocks to read are found from the
//! pages held when the rectangle has more blocks than that, so a large rectangle over few samples
//! costs no more than they do); the contour's vertices and rings as they are found, before
//! fitting; each region build and clip within the boolean budget, before its sweep. One check
//! follows the work, because it measures the result: the recipe's `max_vertices_per_mu`, read as
//! vertices per level per map unit of tile side.

use std::ops::Range;

use fantasymapcraft_base::{Limits, ObjectId, QUANTA_PER_MU};
use fantasymapcraft_brush_model::recipe::Budget;
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GeomError, GridPoint, GridRect, MultiPolygon, Polygon, Ring, boolean};

use crate::contour::{ContourBudget, ContourStats, Level, Samples, contour};
use crate::fit::{FitStats, fit, twice_area};
use crate::look::{LatticeSeg, Look};
use crate::tile::{TILE_SIDE, TileKey, TileRange, blocks_of};
use fantasymapcraft_brush::BrushError;

/// The most lattice cells one dry computation reads by default.
pub const DEFAULT_MAX_TILE_CELLS: u64 = 1 << 22;
/// The most contour vertices one dry computation finds, over all levels, by default.
pub const DEFAULT_MAX_CONTOUR_VERTICES: u64 = 1 << 21;
/// The most rings one dry computation finds, over all levels, by default.
pub const DEFAULT_MAX_RINGS: u64 = 1 << 16;

/// What one dry computation may cost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DryBudget {
    /// Most lattice cells read (whole blocks with a page among their four).
    pub max_cells: u64,
    /// Most contour vertices, over all levels, before fitting.
    pub max_contour_vertices: u64,
    /// Most rings, over all levels.
    pub max_rings: u64,
    /// Most vertices per level per map unit of tile side (the recipe's budget).
    pub max_vertices_per_mu: u32,
    /// The budget of each region build and clip.
    pub boolean: BooleanBudget,
}

impl DryBudget {
    /// The default budgets with a recipe's own vertex budget.
    pub fn of(recipe: &Budget) -> Self {
        Self {
            max_cells: DEFAULT_MAX_TILE_CELLS,
            max_contour_vertices: DEFAULT_MAX_CONTOUR_VERTICES,
            max_rings: DEFAULT_MAX_RINGS,
            max_vertices_per_mu: recipe.max_vertices_per_mu,
            boolean: BooleanBudget::default(),
        }
    }
}

/// One level's ink.
#[derive(Clone, Debug, PartialEq)]
pub struct LevelShape {
    pub level: Level,
    /// The level's tone, 0 to 1.
    pub tone: f64,
    pub shape: MultiPolygon,
}

/// What a dry computation did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DryStats {
    pub contour: ContourStats,
    pub fit: FitStats,
    /// Vertices of the shapes, over all levels and the silhouette.
    pub vertices: u64,
}

/// One ribbon's ink in a tile or rectangle of tiles.
#[derive(Clone, Debug, PartialEq)]
pub struct InkShapes {
    /// The rough silhouette `{f > 0}`: the one drawn level of a brush without a deposit, the outer
    /// bound of the levels of a brush with one.
    pub silhouette: MultiPolygon,
    /// The levels drawn, lowest first, each inside the one before and all inside the silhouette.
    pub levels: Vec<LevelShape>,
    pub stats: DryStats,
}

impl InkShapes {
    /// Whether no level has ink.
    pub fn is_empty(&self) -> bool {
        self.silhouette.is_empty() && self.levels.iter().all(|l| l.shape.is_empty())
    }
}

/// The exact intersection of edge `p → q` with the line `x = at` (or `y = at` when `vertical` is
/// false), rounded half to even: the same point whichever way the edge runs.
fn cut(p: GridPoint, q: GridPoint, at: i64, on_x: bool) -> GridPoint {
    let (p, q) = if (p.x, p.y) <= (q.x, q.y) { (p, q) } else { (q, p) };
    let (pa, pb, qa, qb) = if on_x { (p.x, p.y, q.x, q.y) } else { (p.y, p.x, q.y, q.x) };
    // b = pb + (qb − pb)·(at − pa) / (qa − pa), exactly, then rounded half to even.
    let mut den = i128::from(qa) - i128::from(pa);
    let mut num = i128::from(pb) * den + (i128::from(qb) - i128::from(pb)) * (i128::from(at) - i128::from(pa));
    if den < 0 {
        (num, den) = (-num, -den);
    }
    let (fl, rem) = (num.div_euclid(den), num.rem_euclid(den));
    let b = match (2 * rem).cmp(&den) {
        std::cmp::Ordering::Less => fl,
        std::cmp::Ordering::Greater => fl + 1,
        std::cmp::Ordering::Equal => fl + fl.rem_euclid(2),
    };
    let b = i64::try_from(b).unwrap_or(pb);
    if on_x { GridPoint::new(at, b) } else { GridPoint::new(b, at) }
}

/// The tile lines strictly between `a` and `b`.
fn lines_between(a: i64, b: i64) -> impl Iterator<Item = i64> {
    let (lo, hi) = (a.min(b), a.max(b));
    let first = lo.div_euclid(TILE_SIDE) + 1;
    (first..).map(|k| k.saturating_mul(TILE_SIDE)).take_while(move |&x| x < hi)
}

/// A ring with every edge cut where it crosses a tile line (see the [module](self) docs).
fn cut_at_tiles(ring: &[GridPoint], cap: usize) -> Result<Vec<GridPoint>, BrushError> {
    let mut out = Vec::with_capacity(ring.len());
    for (n, &p) in ring.iter().enumerate() {
        let q = ring.get(n + 1).or(ring.first()).copied().unwrap_or(p);
        out.push(p);
        // Each cut as (its parameter along p → q as a fraction, the point).
        let mut cuts: Vec<((i128, i128), GridPoint)> = Vec::new();
        let param = |num: i64, den: i64| {
            let (n, d) = (i128::from(num), i128::from(den));
            if d < 0 { (-n, -d) } else { (n, d) }
        };
        for x in lines_between(p.x, q.x) {
            cuts.push((param(x - p.x, q.x - p.x), cut(p, q, x, true)));
        }
        for y in lines_between(p.y, q.y) {
            cuts.push((param(y - p.y, q.y - p.y), cut(p, q, y, false)));
        }
        cuts.sort_by(|(a, pa), (b, pb)| (a.0 * b.1).cmp(&(b.0 * a.1)).then(pa.cmp(pb)));
        for (_, c) in cuts {
            if out.last() != Some(&c) && c != q {
                out.push(c);
            }
        }
        if out.len() > cap {
            return Err(fantasymapcraft_geom::GeomError::TooManyVertices { cap }.into());
        }
    }
    Ok(out)
}

/// The length of a ring's boundary measured along the axes (`|dx| + |dy|` per edge): exact, and
/// unchanged when an edge is split at a point or joined with a collinear neighbour, so a region's
/// boundary has the length of its rings' only when no edge of one ring lies on another's.
fn boundary_length(ring: &[GridPoint]) -> i128 {
    let n = ring.len();
    (0..n)
        .map(|i| {
            let (p, q) = (ring.get(i).copied().unwrap_or_default(), ring.get((i + 1) % n).copied().unwrap_or_default());
            (i128::from(q.x) - i128::from(p.x)).abs() + (i128::from(q.y) - i128::from(p.y)).abs()
        })
        .sum()
}

/// The rectangle as a region; `None` when it is empty.
fn rect_region(rect: GridRect, limits: &Limits) -> Result<Option<MultiPolygon>, BrushError> {
    let (a, b) = (rect.min(), rect.max());
    if a.x >= b.x || a.y >= b.y {
        return Ok(None);
    }
    let ring = Ring::new([a, GridPoint::new(a.x, b.y), b, GridPoint::new(b.x, a.y)], limits)?;
    Ok(Some(MultiPolygon::new([Polygon::new(ring, [])])))
}

/// The ink of one ribbon in `tile`, from `samples` drawn with `look` (see the [module](self)
/// docs).
pub fn ink_shapes(samples: &impl Samples, look: &Look, tile: TileKey, limits: &Limits, budget: &DryBudget) -> Result<InkShapes, BrushError> {
    ink_shapes_in(samples, look, TileRange::one(tile), limits, budget)
}

/// The ink of one ribbon in a rectangle of tiles, computed in one piece: the union of its tiles'
/// [`ink_shapes`], exactly.
pub fn ink_shapes_in(samples: &impl Samples, look: &Look, range: TileRange, limits: &Limits, budget: &DryBudget) -> Result<InkShapes, BrushError> {
    let rect = range.rect().ok_or(BrushError::Geom(fantasymapcraft_geom::GeomError::NotOnGrid))?;
    // The part of the rectangle on the map; a rectangle wholly off it has no ink.
    let max = limits.max_extent_quanta();
    let clipped = GridRect::new(
        GridPoint::new(rect.min().x.clamp(-max, max), rect.min().y.clamp(-max, max)),
        GridPoint::new(rect.max().x.clamp(-max, max), rect.max().y.clamp(-max, max)),
    );
    let mut levels = vec![Level::SILHOUETTE];
    let tones: Vec<(f32, f64)> = if look.has_deposit() { look.levels() } else { Vec::new() };
    levels.extend(tones.iter().map(|&(t, _)| Level::at_least(t)));
    let empty = || InkShapes {
        silhouette: MultiPolygon::empty(),
        levels: if look.has_deposit() {
            tones.iter().map(|&(t, tone)| LevelShape { level: Level::at_least(t), tone, shape: MultiPolygon::empty() }).collect()
        } else {
            vec![LevelShape { level: Level::SILHOUETTE, tone: 1.0, shape: MultiPolygon::empty() }]
        },
        stats: DryStats::default(),
    };
    let Some(window) = rect_region(clipped, limits)? else { return Ok(empty()) };
    let blocks = blocks_of(range, look.pitch()).ok_or(BrushError::NoLattice)?;
    let cbudget = ContourBudget { max_cells: budget.max_cells, max_vertices: budget.max_contour_vertices, max_rings: budget.max_rings };
    let (loops, contour_stats) = contour(samples, look.pitch(), blocks, &levels, &cbudget)?;
    let ((i0, i1), (j0, j1)) = blocks.cells();
    let h = f64::from(look.pitch());
    let border = [i0 as f64 * h, i1 as f64 * h, j0 as f64 * h, j1 as f64 * h];
    let (fitted, fit_stats) = fit(&loops, look.pitch(), border)?;

    // Rings may reach past the map by the halo; they are built on the widest map and clipped to
    // this one.
    let wide = Limits::default().with_max_extent_mu(fantasymapcraft_base::limits::MAX_EXTENT_MU_CEILING).unwrap_or(*limits);
    let side_mu = (TILE_SIDE / QUANTA_PER_MU) as u64;
    let allowed = u64::from(budget.max_vertices_per_mu).saturating_mul(side_mu).saturating_mul(range.count());
    let mut stats = DryStats { contour: contour_stats, fit: fit_stats, vertices: 0 };
    let mut shapes = Vec::with_capacity(fitted.len());
    for rings in &fitted {
        let near: Vec<&Vec<GridPoint>> = rings.iter().filter(|r| GridRect::bounding(r.iter().copied()).is_some_and(|b| b.intersects(&clipped))).collect();
        let mut cut = Vec::with_capacity(near.len());
        for r in near {
            cut.push(cut_at_tiles(r, budget.boolean.max_vertices)?);
        }
        // The arrangement the rounded rings must keep (see the module docs): every ring keeps its
        // area, and the region is exactly the rings' signed areas added up, so no two overlap,
        // cross or cancel; and its boundary is every ring's whole boundary, so no two rings share
        // an edge.
        let (mut sum, mut length) = (0i128, 0i128);
        for r in &cut {
            let ring = match Ring::new(r.iter().copied(), &wide) {
                Ok(ring) => ring,
                Err(GeomError::ZeroArea | GeomError::TooFewVertices) => return Err(BrushError::RoundingChangedTopology),
                Err(e) => return Err(e.into()),
            };
            sum += twice_area(ring.points());
            length += boundary_length(ring.points());
        }
        let region = MultiPolygon::from_loops(&cut, &wide, &budget.boolean)?;
        if region.rings().map(|r| twice_area(r.points())).sum::<i128>() != sum || region.rings().map(|r| boundary_length(r.points())).sum::<i128>() != length {
            return Err(BrushError::RoundingChangedTopology);
        }
        let inside = region.bounds().is_none_or(|b| clipped.contains(b.min()) && clipped.contains(b.max()));
        // Clipped under the limits that admit the rings; the result lies in `clipped`, on this map.
        let shape = if inside { region } else { boolean(&region, &window, BoolOp::Intersection, &wide, &budget.boolean)? };
        for p in shape.rings().flat_map(|r| r.points()) {
            p.check(limits)?;
        }
        let vertices = shape.rings().map(|r| r.points().len() as u64).sum::<u64>();
        if vertices > allowed {
            return Err(BrushError::OverVertexBudget { vertices, allowed });
        }
        stats.vertices += vertices;
        // The nesting check, repeated on the rounded shapes: each level inside the one below.
        if let Some(below) = shapes.last()
            && !shape.is_empty()
            && !boolean(&shape, below, BoolOp::Difference, limits, &budget.boolean)?.is_empty()
        {
            return Err(BrushError::RoundingChangedTopology);
        }
        shapes.push(shape);
    }
    let mut shapes = shapes.into_iter();
    let silhouette = shapes.next().unwrap_or_default();
    let levels = if look.has_deposit() {
        tones.iter().zip(shapes).map(|(&(t, tone), shape)| LevelShape { level: Level::at_least(t), tone, shape }).collect()
    } else {
        vec![LevelShape { level: Level::SILHOUETTE, tone: 1.0, shape: silhouette.clone() }]
    };
    Ok(InkShapes { silhouette, levels, stats })
}

/// A tile's dry result as the engine keeps it: what it was computed from (CONCEPT §2.8).
#[derive(Clone, Debug, PartialEq)]
pub struct DryTile {
    pub tile: TileKey,
    pub ribbon: ObjectId,
    /// How many of the stroke's stable segments its samples included: the sampled ones
    /// ([`crate::Sampler::waiting`]'s start) when the store was read.
    pub segments: usize,
    /// The view of the target the result was composed on, as the engine numbers it.
    pub base: u64,
    pub shapes: InkShapes,
}

impl DryTile {
    /// Records that the result also stands for segments up to `segments`: call it when the pages
    /// the tile reads were not dirtied while those segments were sampled.
    pub fn advance(&mut self, segments: usize) {
        self.segments = self.segments.max(segments);
    }
}

/// The end of a stroke in progress: tiles within `reach` (quanta) of `at` are never ready before
/// seal. `reach` is the end taper's length (CONCEPT §2.8), or more. It is not the safety bound for
/// provisional ink: that is [`SwapView::provisional`], which holds every tile the tail reaches,
/// wherever it goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TipZone {
    pub at: [f64; 2],
    pub reach: f64,
}

/// What the ink-swap predicate reads, per stroke and frame.
#[derive(Clone, Copy, Debug)]
pub struct SwapView<'a> {
    pub ribbon: ObjectId,
    pub base: u64,
    /// The stroke's final segments, in order ([`crate::Sampler::segments`]).
    pub segments: &'a [LatticeSeg],
    /// The stroke's provisional geometry before seal: every segment of ink that can still change
    /// (the tail of [`crate::Sampler::tail`], with the Hand's provisional knots, the predicted tip
    /// and the out-taper). A tile any of them reaches, with the halo, is not ready. Empty once
    /// sealed.
    pub provisional: &'a [LatticeSeg],
    /// The look's halo ([`Look::halo`]).
    pub halo: f64,
    /// The stroke's end before seal; `None` once sealed.
    pub tip: Option<TipZone>,
}

fn seg_dist2(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
    let (ex, ey) = (p[0] - a[0] - t * dx, p[1] - a[1] - t * dy);
    ex * ex + ey * ey
}

fn orient(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

/// Whether a segment's ink can reach `rect`: its axis lies within its larger radius plus `halo` of
/// the rectangle. Conservative: the capsule's ink lies within that distance of its axis, so no
/// segment that reaches is missed; one that tapers may be counted though it stops short (the tile
/// then waits for [`DryTile::advance`]).
fn reaches(seg: &LatticeSeg, halo: f64, rect: &GridRect) -> bool {
    let c = &seg.capsule;
    let grow = c.r0.max(c.r1) + halo;
    if grow.is_nan() {
        return true;
    }
    let (min, max) = (rect.min(), rect.max());
    let (x0, y0, x1, y1) = (min.x as f64, min.y as f64, max.x as f64, max.y as f64);
    let within = |p: [f64; 2]| x0 <= p[0] && p[0] <= x1 && y0 <= p[1] && p[1] <= y1;
    if within(c.a) || within(c.b) {
        return true;
    }
    let corners = [[x0, y0], [x0, y1], [x1, y1], [x1, y0]];
    for (n, &p) in corners.iter().enumerate() {
        let q = corners.get(n + 1).copied().unwrap_or([x0, y0]);
        // The axis crosses a side of the rectangle (touching is found by the distances below).
        if orient(c.a, c.b, p) * orient(c.a, c.b, q) < 0.0 && orient(p, q, c.a) * orient(p, q, c.b) < 0.0 {
            return true;
        }
    }
    let nearest = |p: [f64; 2]| {
        let (dx, dy) = ((x0 - p[0]).max(p[0] - x1).max(0.0), (y0 - p[1]).max(p[1] - y1).max(0.0));
        dx * dx + dy * dy
    };
    let d2 = corners.iter().map(|&p| seg_dist2(p, c.a, c.b)).chain([nearest(c.a), nearest(c.b)]).fold(f64::INFINITY, f64::min);
    d2 <= grow * grow
}

/// The ink-swap predicate (CONCEPT §2.8): whether `tile` may show its dry result. True only when
/// the result is of this ribbon on this base view, includes every final segment whose halo reaches
/// the tile, no provisional segment's halo reaches it, and, before seal, the tile is outside the
/// tip zone. The tip zone alone is not enough: a provisional tail can turn back through tiles far
/// from the end. Cost: the provisional segments and the final segments the result does not
/// include, usually a few.
pub fn ready(tile: &DryTile, view: &SwapView<'_>) -> bool {
    if tile.ribbon != view.ribbon || tile.base != view.base {
        return false;
    }
    let Some(rect) = tile.tile.rect() else { return false };
    if let Some(tip) = view.tip {
        let (min, max) = (rect.min(), rect.max());
        let dx = (min.x as f64 - tip.at[0]).max(tip.at[0] - max.x as f64).max(0.0);
        let dy = (min.y as f64 - tip.at[1]).max(tip.at[1] - max.y as f64).max(0.0);
        // A distance or reach that is not a number counts as within.
        if (dx * dx + dy * dy).partial_cmp(&(tip.reach * tip.reach)) != Some(std::cmp::Ordering::Greater) {
            return false;
        }
    }
    if view.provisional.iter().any(|s| reaches(s, view.halo, &rect)) {
        return false;
    }
    let missing: Range<usize> = tile.segments.min(view.segments.len())..view.segments.len();
    !view.segments.get(missing).unwrap_or(&[]).iter().any(|s| reaches(s, view.halo, &rect))
}
