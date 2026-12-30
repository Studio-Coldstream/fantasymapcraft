//! The dry body (CONCEPT §2.3, B.1, B.6): the region a stroke covers, as canonical polygons on the
//! grid.
//!
//! Each chain vertex gets B.6's canonical disc polygon for its radius (the vertex count of
//! `base::canon::disc_vertex_count`, positions from `canon_sin_cos`, rounded to the grid: the
//! points of `geom::disc`). Each segment's body is the convex hull of its two end polygons,
//! computed in integer arithmetic; when one polygon holds the other, that is the larger polygon
//! alone. The body is the non-zero union of the hulls through `geom`'s integer booleans, in
//! canonical ring order. A chain of one vertex is its disc.
//!
//! So the body lies inside the exact union of tapered capsules (B.1) and within τ of it, up to the
//! grid's rounding (half a quantum per coordinate, and the booleans' snapping of crossings).
//!
//! A radius too small for its polygon to enclose grid area (under about a quantum) stands as its
//! centre point in the hulls, and a hull without area adds nothing: a stroke thinner than the grid
//! has an empty body, which is not an error.
//!
//! **Bounds.** Checked before any polygon is made: the nib, the tolerance, the chain's vertex
//! count, every radius (finite, not negative, and its disc on the map), every disc's vertex count,
//! and the vertices the union will be given ([`union_input`]), with, under the union's byte cap
//! (a caller's reservation, #271b), their edge term at `geom::BYTES_PER_EDGE` each. The union then checks its own budget before its
//! sweep. One check can only follow the work, because it measures the result: the recipe's
//! `max_vertices_per_mu`, read as outline vertices per map unit of the stroke's extent (its
//! flattened length plus its largest diameter, rounded up to a whole map unit).

use fantasymapcraft_base::canon::{self, canon_sin_cos};
use fantasymapcraft_base::{Limits, Mu, QUANTA_PER_MU, Quanta};
use fantasymapcraft_brush_model::recipe::{Budget, Nib};
use fantasymapcraft_geom::{BYTES_PER_EDGE, BooleanBudget, GeomError, GridPoint, MAX_CURVE_POINTS, MultiPolygon};

use crate::chain::{Chain, ChainVertex};
use crate::{BrushError, Evaluator, OutTaper, Spine};
use fantasymapcraft_brush_model::{Device, Recipe, Ribbon};

/// The most points a spine may have by default.
pub const DEFAULT_MAX_CHAIN_VERTICES: u32 = 1 << 18;
/// The most vertices one disc polygon may have by default.
pub const DEFAULT_MAX_DISC_VERTICES: u32 = 4096;

/// What one body may cost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BodyBudget {
    /// Most vertices of the chain (points of the flattened spine).
    pub max_chain_vertices: u32,
    /// Most vertices of one disc polygon; a radius that needs more for the tolerance is refused.
    pub max_disc_vertices: u32,
    /// Most outline vertices per map unit of the stroke's extent (the recipe's budget).
    pub max_vertices_per_mu: u32,
    /// The budget of the union.
    pub boolean: BooleanBudget,
}

impl BodyBudget {
    /// The default budgets with a recipe's own vertex budget.
    pub fn of(recipe: &Budget) -> Self {
        Self {
            max_chain_vertices: DEFAULT_MAX_CHAIN_VERTICES,
            max_disc_vertices: DEFAULT_MAX_DISC_VERTICES,
            max_vertices_per_mu: recipe.max_vertices_per_mu,
            boolean: BooleanBudget::default(),
        }
    }
}

fn cross(o: GridPoint, a: GridPoint, b: GridPoint) -> i128 {
    let d = |p: i64, q: i64| i128::from(p) - i128::from(q);
    d(a.x, o.x) * d(b.y, o.y) - d(a.y, o.y) * d(b.x, o.x)
}

/// The convex hull of `points` (Andrew's monotone chain, exact in integers), without repeated or
/// collinear points. Fewer than three points come back when the hull has no area.
fn hull(mut points: Vec<GridPoint>) -> Vec<GridPoint> {
    points.sort_unstable();
    points.dedup();
    if points.len() < 3 {
        return points;
    }
    let mut out: Vec<GridPoint> = Vec::with_capacity(points.len() + 1);
    let add = |out: &mut Vec<GridPoint>, p: GridPoint, floor: usize| {
        while out.len() > floor
            && let [.., a, b] = *out.as_slice()
            && cross(a, b, p) <= 0
        {
            out.pop();
        }
        out.push(p);
    };
    for &p in &points {
        add(&mut out, p, 1);
    }
    let floor = out.len();
    for &p in points.iter().rev().skip(1) {
        add(&mut out, p, floor);
    }
    // The walk back ends on the first point again.
    out.pop();
    out
}

/// The body of one segment: the convex hull of its two end polygons (a tap gives its disc twice).
fn segment_hull(a: &[GridPoint], b: &[GridPoint]) -> Vec<GridPoint> {
    hull(a.iter().chain(b).copied().collect())
}

/// Whether a segment's hull encloses grid area: three or more points after repeated and collinear
/// points are dropped.
fn has_area(hull: &[GridPoint]) -> bool {
    hull.len() >= 3
}

/// Whether the segment from `a` (radius `ra`, quanta) to `b` (radius `rb`) adds area to the dry
/// body at flattening tolerance `tolerance`: the one rule for "this segment has area" (issue #55).
/// A tap is `a == b` with `ra == rb`.
///
/// It is [`body`]'s own rule, from the same pieces: each end's canonical disc polygon (a radius not
/// above 0 is its centre point; a radius too small to enclose grid area rounds to too few distinct
/// points), their convex hull in integer arithmetic without repeated or collinear points, and area
/// when three or more points remain. So [`body`] of the two-vertex chain is non-empty exactly when
/// this is true. **The wet pass must follow it**, so that a segment drawn wet is one that dries.
///
/// Refused as [`body`] refuses: a tolerance that is not finite and positive, a radius that is not a
/// finite, non-negative number, or a disc over `budget.max_disc_vertices`. The map's limits are not
/// checked here.
pub fn segment_has_area(a: GridPoint, ra: f64, b: GridPoint, rb: f64, tolerance: Mu, budget: &BodyBudget) -> Result<bool, BrushError> {
    let tau = tolerance.0 * QUANTA_PER_MU as f64;
    if !(tau.is_finite() && tau > 0.0) {
        return Err(BrushError::InvalidTolerance);
    }
    let vertex = |pos: GridPoint, radius: f64| ChainVertex { pos, u: 0.0, t_ms: 0.0, pressure: 0.0, speed: 0.0, size: 0.0, load: 0.0, roughness: 0.0, radius };
    let (va, vb) = (vertex(a, ra), vertex(b, rb));
    let mut discs = Vec::with_capacity(2);
    for v in [&va, &vb] {
        reach(v)?;
        discs.push(disc_points(v, disc_count(v, tau, budget)?)?);
    }
    let [da, db] = discs.as_slice() else { return Ok(false) };
    Ok(has_area(&segment_hull(da, db)))
}

/// The radius in whole quanta, rounded up; refused when it is not a finite, non-negative number.
fn reach(v: &ChainVertex) -> Result<i64, BrushError> {
    if !(v.radius.is_finite() && v.radius >= 0.0) {
        return Err(BrushError::BadRadius);
    }
    canon::to_grid(v.radius.ceil()).ok_or(BrushError::BadRadius)
}

/// The vertex count of the disc polygon of `v`, or 1 for a radius that is not positive.
fn disc_count(v: &ChainVertex, tolerance: f64, budget: &BodyBudget) -> Result<u32, BrushError> {
    if v.radius <= 0.0 {
        return Ok(1);
    }
    let cap = budget.max_disc_vertices.min(MAX_CURVE_POINTS);
    let n = canon::disc_vertex_count(v.radius, tolerance, cap).map_err(GeomError::from)?;
    // A canonical disc has at least 8 vertices, even when the budget is smaller.
    if n > cap { Err(GeomError::Disc(canon::DiscRefusal::OverBudget { cap }).into()) } else { Ok(n) }
}

/// The disc polygon of `v`: `n` points at turns `i/n`, as `geom::disc` places them.
fn disc_points(v: &ChainVertex, n: u32) -> Result<Vec<GridPoint>, BrushError> {
    if n < 2 {
        return Ok(vec![v.pos]);
    }
    let (cx, cy) = (v.pos.x as f64, v.pos.y as f64);
    (0..n)
        .map(|i| {
            let (sin, cos) = canon_sin_cos(f64::from(i) / f64::from(n));
            match (canon::to_grid(cx + v.radius * cos), canon::to_grid(cy + v.radius * sin)) {
                (Some(x), Some(y)) => Ok(GridPoint::new(x, y)),
                _ => Err(GeomError::NotOnGrid.into()),
            }
        })
        .collect()
}

/// The body of `chain` for a round `nib`, flattened within `tolerance` (τ): canonical polygons on
/// the grid. See the [module](self) docs for what it is and what is checked before the work.
///
/// Refused: a nib that is not round; a tolerance that is not finite and positive; a chain over
/// `budget.max_chain_vertices`; a radius that is not a finite, non-negative number; a disc that
/// reaches off the map or needs more than `budget.max_disc_vertices`; hulls or a union over
/// `budget.boolean`; a body with more outline vertices than `budget.max_vertices_per_mu` allows.
pub fn body(chain: &Chain, nib: Nib, tolerance: Mu, limits: &Limits, budget: &BodyBudget) -> Result<MultiPolygon, BrushError> {
    if !matches!(nib, Nib::Round) {
        return Err(BrushError::UnsupportedNib);
    }
    // × 1024 is exact (a power of two).
    let tau = tolerance.0 * QUANTA_PER_MU as f64;
    if !(tau.is_finite() && tau > 0.0) {
        return Err(BrushError::InvalidTolerance);
    }
    let vertices = &chain.vertices;
    let (loops, widest) = hull_loops(vertices, tau, limits, budget)?;
    let region = MultiPolygon::from_loops(&loops, limits, &budget.boolean)?;

    let length: f64 = vertices
        .windows(2)
        .map(|w| {
            let [a, b] = w else { return 0.0 };
            let (dx, dy) = ((b.pos.x - a.pos.x) as f64, (b.pos.y - a.pos.y) as f64);
            (dx * dx + dy * dy).sqrt()
        })
        .sum();
    let extent_mu = ((length + 2.0 * widest as f64) / QUANTA_PER_MU as f64).ceil().max(1.0);
    // At most 2²¹ map units (a chain on the map) times 2³² fits in a u64.
    let allowed = (extent_mu * f64::from(budget.max_vertices_per_mu)) as u64;
    let outline = region.rings().map(|r| r.points().len() as u64).sum::<u64>();
    if outline > allowed {
        return Err(BrushError::OverVertexBudget { vertices: outline, allowed });
    }
    Ok(region)
}

/// The vertices [`hull_loops`] gives the union for `vertices`, counted as it counts them before
/// any polygon is made (each vertex's disc goes into the hulls on both its sides), without making
/// any: what a caller that reserves the union's memory before the body is made counts it from
/// (#271b). Counts only: no polygon is made and none of `hull_loops`' other checks runs, so a
/// position off the map and a radius `hull_loops`' `reach` refuses are counted here, not refused.
/// A nonpositive radius contributes one disc point (two to this count), without validating
/// tolerance. Otherwise the radius must be finite and the scaled tolerance finite and positive,
/// and the disc must fit its vertex budget, as `disc_count` requires. Empty input returns zero
/// without validation.
pub fn union_input(vertices: &[ChainVertex], tolerance: Mu, budget: &BodyBudget) -> Result<u64, BrushError> {
    let tau = tolerance.0 * QUANTA_PER_MU as f64;
    vertices.iter().try_fold(0u64, |t, v| Ok(t.saturating_add(2 * u64::from(disc_count(v, tau, budget)?))))
}

/// The loops whose non-zero union is the body of `vertices` (one hull per segment, or the disc of a
/// single vertex; those without area left out) and the widest reach in quanta. `tau` is the
/// tolerance in quanta. Checked before any polygon is made: the vertex count, every radius, every
/// disc on the map and within its budget, and the vertices the union will be given (under a byte
/// cap, their edge term too).
pub fn hull_loops(vertices: &[ChainVertex], tau: f64, limits: &Limits, budget: &BodyBudget) -> Result<(Vec<Vec<GridPoint>>, i64), BrushError> {
    if u32::try_from(vertices.len()).map_or(true, |n| n > budget.max_chain_vertices) {
        return Err(BrushError::TooManyVertices { cap: budget.max_chain_vertices });
    }
    // Before any polygon: every disc on the map and within its budget, and the union's input.
    let mut counts = Vec::with_capacity(vertices.len());
    let (mut input, mut widest) = (0usize, 0i64);
    for v in vertices {
        let r = reach(v)?;
        v.pos.check(limits)?;
        for c in [v.pos.x, v.pos.y] {
            for edge in [c.checked_sub(r), c.checked_add(r)] {
                limits.check_coordinate(Quanta(edge.ok_or(BrushError::BadRadius)?)).map_err(GeomError::from)?;
            }
        }
        let n = disc_count(v, tau, budget)?;
        // An inner vertex's polygon goes into the hulls on both its sides.
        input = input.saturating_add(2 * n as usize);
        widest = widest.max(r);
        counts.push(n);
    }
    if input > budget.boolean.max_vertices {
        return Err(GeomError::TooManyVertices { cap: budget.boolean.max_vertices }.into());
    }
    // Under a byte cap (`budget.boolean.max_bytes`, a caller's reservation; #271b), the edge term
    // of the union's bound on that input, refused as `geom` refuses its bound: the bound's own
    // counting allocates within that term before `geom` can refuse it, and the polygons here
    // before that, so it is reserved first.
    let cap = budget.boolean.max_bytes;
    let needed = BYTES_PER_EDGE.saturating_mul(input as u64);
    if cap != u64::MAX && needed > cap {
        return Err(GeomError::TooMuchMemory { needed, cap }.into());
    }

    let discs = vertices.iter().zip(&counts).map(|(v, &n)| disc_points(v, n)).collect::<Result<Vec<_>, _>>()?;
    let mut loops: Vec<Vec<GridPoint>> = match discs.as_slice() {
        [only] => vec![segment_hull(only, only)],
        _ => discs.windows(2).filter_map(|w| if let [a, b] = w { Some(segment_hull(a, b)) } else { None }).collect(),
    };
    loops.retain(|l| has_area(l));
    Ok((loops, widest))
}

/// The body of a whole stored ribbon painted with `recipe` (CONCEPT §8, `body`): its linked parts
/// as one chain, with the recipe's end taper on its end. `out_taper` is the Hand's taper; it is
/// used for mouse and touch ribbons only. `min_feature` is the map's smallest feature size.
///
/// A ribbon moved since it was drawn ([`Overrides::moved`]) has the body it had, moved with it: it
/// is made where the ribbon was drawn and shifted, vertex for vertex.
///
/// [`Overrides::moved`]: fantasymapcraft_brush_model::Overrides::moved
///
/// The ribbon and the recipe are validated first; the refusals are those of [`Evaluator::new`],
/// [`Spine::push`], [`Evaluator::chain`] and [`body`].
pub fn ribbon_body(
    ribbon: &Ribbon,
    recipe: &Recipe,
    min_feature: Mu,
    out_taper: Option<&OutTaper<'_>>,
    limits: &Limits,
    budget: &BodyBudget,
) -> Result<MultiPolygon, BrushError> {
    ribbon.validate(limits)?;
    let evaluator = Evaluator::new(recipe, ribbon.draw_scale, &ribbon.overrides, min_feature)?;
    let spine = Spine::of_ribbon(ribbon, evaluator.tolerance(), budget.max_chain_vertices, limits)?;
    let out_taper = out_taper.filter(|_| matches!(ribbon.device, Device::Mouse | Device::Touch));
    let chain = evaluator.chain(&spine, out_taper)?;
    let [x, y] = ribbon.overrides.moved;
    if [x, y] == [0; 2] {
        return body(&chain, recipe.body.nib, evaluator.tolerance(), limits, budget);
    }
    Ok(body(&chain, recipe.body.nib, evaluator.tolerance(), &Limits::widest(), budget)?.moved(GridPoint::new(x, y), limits)?)
}
