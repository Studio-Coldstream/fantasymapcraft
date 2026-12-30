//! The dry body against the exact union of tapered capsules, its canonical form and its bounds.

use fantasymapcraft_base::{Limits, Mu};
use fantasymapcraft_brush::{BodyBudget, BrushError, Chain, ChainVertex, body, ribbon_body};
use fantasymapcraft_brush_model::recipe::{Length, Nib};
use fantasymapcraft_brush_model::{Device, Knot, Recipe};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GeomError, GridPoint, MultiPolygon, Ring, boolean};

use crate::{Q, build, depth, dry, inside, land_rough, line, ribbon, solid_rough, spiral, zigzag};
use fantasymapcraft_base::canon::canon_sin_cos;

fn strokes() -> Vec<(&'static str, Recipe, Vec<Knot>)> {
    vec![
        ("zigzag, solid", solid_rough(), zigzag(14)),
        ("zigzag, dry", dry(), zigzag(9)),
        ("crossing loop, solid", solid_rough(), spiral(40, 1.4, 50.0 * Q as f64)),
        ("crossing loop, land", land_rough(), spiral(24, 1.2, 90.0 * Q as f64)),
        ("tap", land_rough(), zigzag(1)),
        ("short dash", dry(), line(2, 3 * Q, |_| 65_535)),
    ]
}

/// A disc of the reference: centre and radius, in quanta.
type Disc = ([f64; 2], f64);

/// The exact body as its definition has it, with no closed form: the discs swept along each
/// segment. `reach(p)` is `max over segments and s of (r(s) − |p − c(s)|)` by direct search (the
/// function is concave in `s`): positive inside the union, and outside it the distance to it, negated.
struct Reference {
    segments: Vec<(Disc, Disc)>,
}

impl Reference {
    fn of(chain: &Chain) -> Self {
        let disc = |v: &ChainVertex| ([v.pos.x as f64, v.pos.y as f64], v.radius);
        let segments = match &chain.vertices[..] {
            [only] => vec![(disc(only), disc(only))],
            many => many.windows(2).map(|w| (disc(&w[0]), disc(&w[1]))).collect(),
        };
        Self { segments }
    }

    /// The bounds of all the discs: `(min, max)`.
    fn bounds(&self) -> ([f64; 2], [f64; 2]) {
        let discs = self.segments.iter().flat_map(|&(a, b)| [a, b]);
        discs.fold(([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]), |(lo, hi), (c, r)| {
            ([lo[0].min(c[0] - r), lo[1].min(c[1] - r)], [hi[0].max(c[0] + r), hi[1].max(c[1] + r)])
        })
    }

    fn reach(&self, p: [f64; 2]) -> f64 {
        let mut best = f64::NEG_INFINITY;
        for &((a, r0), (b, r1)) in &self.segments {
            let at = |f: f64| {
                let (cx, cy) = (a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f);
                r0 + (r1 - r0) * f - ((p[0] - cx) * (p[0] - cx) + (p[1] - cy) * (p[1] - cy)).sqrt()
            };
            // No disc of this segment can beat the best so far: along it the value changes by at
            // most its length plus its change of radius.
            if at(0.0).max(at(1.0)) + ((b[0] - a[0]) * (b[0] - a[0]) + (b[1] - a[1]) * (b[1] - a[1])).sqrt() + (r1 - r0).abs() < best {
                continue;
            }
            let (mut lo, mut hi) = (0.0f64, 1.0f64);
            for _ in 0..60 {
                let (m1, m2) = (lo + (hi - lo) / 3.0, hi - (hi - lo) / 3.0);
                if at(m1) < at(m2) { lo = m1 } else { hi = m2 }
            }
            best = best.max(at(lo)).max(at(0.0)).max(at(1.0));
        }
        best
    }

    /// Points of the union's boundary no further than `spacing` apart along it: every end circle
    /// and every pair of outer tangent lines, sampled from the reference's own radii and lengths,
    /// less the points that lie inside the union.
    fn boundary(&self, spacing: f64) -> Vec<[f64; 2]> {
        let mut points = Vec::new();
        let circle = |points: &mut Vec<[f64; 2]>, (c, r): Disc| {
            let n = ((std::f64::consts::TAU * r / spacing).ceil() as u32).max(16);
            for i in 0..n {
                let (sin, cos) = canon_sin_cos(f64::from(i) / f64::from(n));
                points.push([c[0] + r * cos, c[1] + r * sin]);
            }
        };
        if let Some(&(first, _)) = self.segments.first() {
            circle(&mut points, first);
        }
        for &((a, r0), (b, r1)) in &self.segments {
            circle(&mut points, (b, r1));
            let len = ((b[0] - a[0]) * (b[0] - a[0]) + (b[1] - a[1]) * (b[1] - a[1])).sqrt();
            let k = if len > 0.0 { (r1 - r0) / len } else { 1.0 };
            if k.abs() >= 1.0 {
                continue; // One end disc holds the other: no tangent lines.
            }
            // The outer tangents touch both circles where their normal is −k·e ± sqrt(1 − k²)·e⊥.
            let (e, side) = ([(b[0] - a[0]) / len, (b[1] - a[1]) / len], (1.0 - k * k).sqrt());
            for sign in [-1.0, 1.0] {
                let n = [-k * e[0] - sign * side * e[1], -k * e[1] + sign * side * e[0]];
                let (from, to) = ([a[0] + r0 * n[0], a[1] + r0 * n[1]], [b[0] + r1 * n[0], b[1] + r1 * n[1]]);
                let steps = ((len / spacing).ceil() as u32).max(1);
                for i in 0..=steps {
                    let f = f64::from(i) / f64::from(steps);
                    points.push([from[0] + (to[0] - from[0]) * f, from[1] + (to[1] - from[1]) * f]);
                }
            }
        }
        points.retain(|&p| self.reach(p) <= 1e-6);
        points
    }
}

/// The distance from `p` to the polygons' outline.
fn to_outline(region: &MultiPolygon, p: [f64; 2]) -> f64 {
    let mut best = f64::INFINITY;
    for ring in region.rings() {
        for (a, b) in ring.edges() {
            let (a, b) = ([a.x as f64, a.y as f64], [b.x as f64, b.y as f64]);
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let f = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
            let (qx, qy) = (a[0] + dx * f - p[0], a[1] + dy * f - p[1]);
            best = best.min((qx * qx + qy * qy).sqrt());
        }
    }
    best
}

/// Chains made by hand for what a drawn stroke rarely isolates.
fn shapes() -> Vec<(&'static str, Chain)> {
    vec![
        ("thin protrusion from a blob", chain(vec![vertex(0, 0, 6000.0), vertex(9000, 500, 260.0), vertex(30_000, 700, 260.0), vertex(52_000, -3000, 300.0)])),
        ("needle that narrows to nothing", chain(vec![vertex(0, 0, 3000.0), vertex(40_000, 9000, 0.0)])),
        ("contained end discs", chain(vec![vertex(0, 0, 7000.0), vertex(2500, 0, 900.0), vertex(4000, 1500, 5200.0), vertex(15_000, 1500, 1500.0)])),
        (
            "passes over each other",
            chain(vec![vertex(0, 0, 2500.0), vertex(20_000, 0, 2500.0), vertex(1000, 1200, 3000.0), vertex(21_000, -1500, 1800.0), vertex(8000, 9000, 2200.0)]),
        ),
        ("end caps of one short segment", chain(vec![vertex(-700, 300, 4000.0), vertex(900, -200, 3500.0)])),
        ("one disc", chain(vec![vertex(123, -456, 5000.0)])),
    ]
}

/// The grid's rounding of vertices and of the union's crossings, in quanta.
const SLACK: f64 = 2.0;

/// Refuses with a reason unless `$ok`.
macro_rules! ensure {
    ($ok:expr, $($why:tt)*) => {
        let ok: bool = $ok;
        if !ok {
            return Err(format!($($why)*));
        }
    };
}

/// The spacing of the interior probes for a reference: τ, or coarser for a large stroke so that
/// its extent takes at most 250 probes a side.
fn interior_spacing(reference: &Reference, tau: f64) -> f64 {
    let (min, max) = reference.bounds();
    tau.max((max[0] - min[0]).max(max[1] - min[1]) / 250.0)
}

/// Measures `region` against the exact union of `chain`'s capsules, as regions, both ways; `Err`
/// says what is further apart than the contract allows.
///
/// - **Exact boundary → polygons:** every point of the reference boundary is in the polygons or
///   within τ of their outline. A protrusion, cap or pass that the body dropped fails here.
/// - **Exact interior → polygons:** every probe of a grid over the reference's bounds that lies
///   inside the exact union is in the polygons or within τ of their outline. A hole in the body
///   fails here, though its outline lies inside the reference; the grid finds any hole whose
///   middle is more than τ plus the grid's spacing from its edge.
/// - **Polygons → exact:** every point of the polygons' outline is in the exact union or within
///   the grid's rounding of it, by the searched distance and by the nearest reference point.
fn measure(name: &str, chain: &Chain, region: &MultiPolygon, tau: f64) -> Result<(), String> {
    let reference = Reference::of(chain);
    // Sampling comes from the reference: a quarter of τ along every circle and tangent.
    let spacing = tau / 4.0;
    let boundary = reference.boundary(spacing);
    let widest = chain.vertices.iter().map(|v| v.radius).fold(0.0, f64::max);
    ensure!(boundary.len() as f64 > widest / spacing, "{name}: {} reference points", boundary.len());
    // The distance from a point to the polygons as a region: 0 inside (rounding the point to the
    // grid moves it under a quantum).
    let to_region = |p: [f64; 2]| {
        let grid = GridPoint::new(p[0].round() as i64, p[1].round() as i64);
        let d = to_outline(region, p);
        if inside(region, grid) && d > 1.0 { 0.0 } else { d }
    };

    let (mut furthest, mut uncovered) = (0.0f64, 0);
    for &p in &boundary {
        let d = to_region(p);
        ensure!(d <= tau + SLACK, "{name}: the exact boundary at {p:?} is {d} from the body, τ = {tau}");
        furthest = furthest.max(d);
        uncovered += usize::from(d > 0.0);
    }
    // The polygons are inscribed, so most of the exact boundary lies just outside them.
    ensure!(uncovered * 2 > boundary.len() && furthest > 0.0, "{name}: {uncovered} of {} reference points outside the body", boundary.len());

    let step = interior_spacing(&reference, tau);
    let (min, max) = reference.bounds();
    let (mut within, mut y) = (0, min[1] + step / 3.0);
    while y < max[1] {
        let mut x = min[0] + step / 3.0;
        while x < max[0] {
            if reference.reach([x, y]) > 0.0 {
                let d = to_region([x, y]);
                ensure!(d <= tau + SLACK, "{name}: the exact interior at {:?} is {d} from the body, τ = {tau}", [x, y]);
                within += 1;
            }
            x += step;
        }
        y += step;
    }
    ensure!(within >= 20, "{name}: {within} interior probes");

    let mut probes = 0;
    for ring in region.rings() {
        for (a, b) in ring.edges() {
            for f in [0.0, 0.25, 0.5, 0.75] {
                let p = [a.x as f64 + (b.x - a.x) as f64 * f, a.y as f64 + (b.y - a.y) as f64 * f];
                let out = -reference.reach(p);
                ensure!(out <= SLACK, "{name}: the body's outline at {p:?} is {out} outside the exact union");
                if out > 0.0 {
                    let nearest = boundary.iter().map(|q| ((q[0] - p[0]) * (q[0] - p[0]) + (q[1] - p[1]) * (q[1] - p[1])).sqrt()).fold(f64::INFINITY, f64::min);
                    ensure!(nearest <= SLACK + spacing, "{name}: the body's outline at {p:?} is {nearest} from the reference boundary");
                }
                probes += 1;
            }
        }
    }
    ensure!(probes >= 12, "{name}: {probes} outline probes");
    Ok(())
}

/// Strokes and hand-made chains with their bodies and τ in quanta.
fn cases() -> Vec<(&'static str, Chain, MultiPolygon, f64)> {
    let limits = Limits::default();
    let budget = BodyBudget { max_chain_vertices: 4096, max_disc_vertices: 4096, max_vertices_per_mu: 65_536, boolean: BooleanBudget::default() };
    let mut cases = Vec::new();
    for (name, recipe, knots) in strokes() {
        let built = build(&ribbon(knots, 1.0, Device::Pen), &recipe, None);
        cases.push((name, built.chain, built.body, built.evaluator.tolerance().0 * Q as f64));
    }
    for (name, chain) in shapes() {
        for tolerance in [Mu(0.25), Mu(0.02)] {
            let region = body(&chain, Nib::Round, tolerance, &limits, &budget).unwrap();
            cases.push((name, chain.clone(), region, tolerance.0 * Q as f64));
        }
    }
    cases
}

/// The Hausdorff contract (CONCEPT B.1, B.6): the produced polygons and the exact union of the
/// capsules are within τ of each other as regions, measured against a reference built from the
/// definition (not from `capsule_depth`, and not from the polygons): see [`measure`].
///
/// The distance is between regions, not between outlines: where two passes meet at a shallow
/// angle the outlines' corners can be further apart than τ while the regions are not (B.2).
#[test]
fn the_body_is_within_tolerance_of_the_exact_union_both_ways() {
    for (name, chain, region, tau) in cases() {
        if let Err(why) = measure(name, &chain, &region, tau) {
            panic!("{why}");
        }
    }
}

/// The measure sees what it must: a hole punched in the middle of a body, whose outline lies
/// wholly inside the exact union, is found by the interior probes; and so is a body that lost
/// its last segment, by the boundary probes.
#[test]
fn a_hole_or_a_missing_piece_in_the_body_is_measured() {
    let limits = Limits::default();
    let budget = BooleanBudget::default();
    let (mut holes, mut cuts) = (0, 0);
    for (name, chain, region, tau) in cases() {
        // A square hole around the widest vertex, large enough for the interior grid and well
        // inside that vertex's disc.
        let widest = chain.vertices.iter().copied().max_by(|a, b| a.radius.total_cmp(&b.radius)).unwrap();
        let half = (tau + SLACK + 2.0 * interior_spacing(&Reference::of(&chain), tau)).ceil();
        if widest.radius > 1.5 * half + tau {
            let (c, h) = (widest.pos, half as i64);
            let square = MultiPolygon::from_loops(
                &[[GridPoint::new(c.x - h, c.y - h), GridPoint::new(c.x + h, c.y - h), GridPoint::new(c.x + h, c.y + h), GridPoint::new(c.x - h, c.y + h)]],
                &limits,
                &budget,
            )
            .unwrap();
            let punched = boolean(&region, &square, BoolOp::Difference, &limits, &budget).unwrap();
            assert_eq!(punched.twice_area(), region.twice_area() - square.twice_area(), "{name}: the hole is wholly inside the body");
            let found = measure(name, &chain, &punched, tau).expect_err(name);
            assert!(found.contains("the exact interior"), "{name}: {found}");
            holes += 1;
        }
        // The body of the chain without its last vertex, against the whole chain.
        if chain.vertices.len() > 2 {
            let shorter = Chain { vertices: chain.vertices[..chain.vertices.len() - 1].to_vec(), stable_segments: 0 };
            let fine = BodyBudget { max_chain_vertices: 4096, max_disc_vertices: 4096, max_vertices_per_mu: 65_536, boolean: budget };
            let cut = body(&shorter, Nib::Round, Mu(tau / Q as f64), &limits, &fine).unwrap();
            if cut != region {
                let found = measure(name, &chain, &cut, tau).expect_err(name);
                assert!(found.contains("the exact boundary"), "{name}: {found}");
                cuts += 1;
            }
        }
    }
    assert!(holes >= 6 && cuts >= 6, "{holes} bodies punched, {cuts} cut short");
}

/// The closed form agrees with the polygons point by point: a point deeper than τ in a capsule
/// (`capsule_depth`) is in the polygons, and a point of the polygons is not outside the capsules.
/// (This is not the distance check; that is the test above.)
#[test]
fn points_deep_in_a_capsule_are_in_the_body() {
    for (name, recipe, knots) in strokes() {
        let built = build(&ribbon(knots, 1.0, Device::Pen), &recipe, None);
        let tau = built.evaluator.tolerance().0 * Q as f64;
        let bounds = built.body.bounds().unwrap();
        let (min, max) = (bounds.min(), bounds.max());
        let step = ((max.x - min.x).max(max.y - min.y) / 150).max(1);
        let (mut deep, mut shell, mut out) = (0, 0, 0);
        for x in (min.x - 4 * step..=max.x + 4 * step).step_by(step as usize) {
            for y in (min.y - 4 * step..=max.y + 4 * step).step_by(step as usize) {
                // Off the lattice of disc vertices, so no probe sits on an outline.
                let p = GridPoint::new(x + 1, y + 3);
                let (d, within) = (depth(&built.chain, p), inside(&built.body, p));
                if d > tau + SLACK {
                    assert!(within, "{name}: {p:?} is {d} deep in a capsule but not in the body");
                    deep += 1;
                } else if d < -SLACK {
                    assert!(!within, "{name}: {p:?} is in the body but {d} outside every capsule");
                    out += 1;
                } else {
                    shell += 1;
                }
            }
        }
        assert!(deep > 100 && out > 100 && shell > 0, "{name}: {deep} inside, {shell} in the tolerance band, {out} outside");
    }
}

/// B.6 "Order": every ring starts at its smallest vertex with no repeated or collinear vertex,
/// outer rings run counter-clockwise and holes clockwise, and rings and polygons are sorted.
#[test]
fn every_body_ring_is_canonical() {
    let limits = Limits::default();
    let mut holes = 0;
    for (name, recipe, knots) in strokes() {
        let region = build(&ribbon(knots, 1.0, Device::Pen), &recipe, None).body;
        assert!(!region.is_empty(), "{name}");
        for polygon in region.polygons() {
            assert!(polygon.outer().twice_area() > 0, "{name}: outer ring counter-clockwise");
            assert!(polygon.holes().iter().all(|h| h.twice_area() < 0), "{name}: holes clockwise");
            assert!(polygon.holes().windows(2).all(|w| w[0] < w[1]), "{name}: holes sorted");
            holes += polygon.holes().len();
        }
        for ring in region.rings() {
            assert_eq!(Ring::new(ring.points().iter().copied(), &limits).as_ref(), Ok(ring), "{name}: start vertex and cleaning");
        }
        assert_eq!(MultiPolygon::new(region.polygons().iter().cloned()), region, "{name}: polygons sorted");
    }
    assert!(holes > 0, "the thin crossing loop encloses a hole");
}

fn vertex(x: i64, y: i64, radius: f64) -> ChainVertex {
    ChainVertex { pos: GridPoint::new(x, y), u: 0.0, t_ms: 0.0, pressure: 1.0, speed: 0.0, size: 1.0, load: 1.0, roughness: 1.0, radius }
}

fn chain(vertices: Vec<ChainVertex>) -> Chain {
    Chain { vertices, stable_segments: 0 }
}

/// What is too large, off the map or not a number is refused with a reason, and before the work:
/// each refusal below is given a chain whose union would otherwise be refused for another reason.
#[test]
fn bodies_out_of_bounds_are_refused_before_work() {
    let limits = Limits::default();
    let edge = limits.max_extent_quanta();
    let budget = BodyBudget { max_chain_vertices: 64, max_disc_vertices: 256, max_vertices_per_mu: 65_536, boolean: BooleanBudget::default() };
    let tau = Mu(0.25);
    let ok = chain(vec![vertex(0, 0, 4096.0), vertex(9000, 0, 2048.0)]);
    assert!(body(&ok, Nib::Round, tau, &limits, &budget).is_ok());

    // A union that cannot run: no vertex is allowed. Whatever is refused first was checked first.
    let no_union = BodyBudget { boolean: BooleanBudget { max_vertices: 0, max_segment_pairs: 0, ..BooleanBudget::default() }, ..budget };
    let refused = |c: &Chain, nib: Nib, tau: Mu, b: &BodyBudget| body(c, nib, tau, &limits, b).unwrap_err();
    assert_eq!(refused(&ok, Nib::Round, tau, &no_union), BrushError::Geom(GeomError::TooManyVertices { cap: 0 }));
    assert_eq!(refused(&ok, Nib::Ellipse { aspect: 0.5, angle: 0.0 }, tau, &no_union), BrushError::UnsupportedNib);
    for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert_eq!(refused(&ok, Nib::Round, Mu(bad), &no_union), BrushError::InvalidTolerance);
    }
    let long = chain((0..65).map(|i| vertex(i * 5000, 0, 2048.0)).collect());
    assert_eq!(refused(&long, Nib::Round, tau, &no_union), BrushError::TooManyVertices { cap: 64 });
    for bad in [-1.0, f64::NAN, f64::INFINITY, 1e300] {
        assert_eq!(refused(&chain(vec![vertex(0, 0, 100.0), vertex(900, 0, bad)]), Nib::Round, tau, &no_union), BrushError::BadRadius, "{bad}");
    }
    // A disc that reaches past the map's edge, though its centre is on the map; and a centre off it.
    let over_edge = chain(vec![vertex(0, 0, 100.0), vertex(edge - 50, 0, 100.0)]);
    assert!(matches!(refused(&over_edge, Nib::Round, tau, &no_union), BrushError::Geom(GeomError::OutsideExtent(_))));
    assert!(body(&chain(vec![vertex(0, 0, 100.0), vertex(edge - 100, 0, 100.0)]), Nib::Round, tau, &limits, &budget).is_ok());
    let off = chain(vec![vertex(i64::MAX, i64::MIN, 100.0)]);
    assert!(matches!(refused(&off, Nib::Round, tau, &no_union), BrushError::Geom(GeomError::OutsideExtent(_))));
    // A disc that needs more vertices than its budget for this tolerance.
    let fine = chain(vec![vertex(0, 0, 4_000_000.0)]);
    assert!(matches!(refused(&fine, Nib::Round, Mu(0.001), &no_union), BrushError::Geom(GeomError::Disc(_))));

    // The union's own budget, and the recipe's outline budget for the stroke's extent.
    let few_pairs = BodyBudget { boolean: BooleanBudget { max_vertices: 1 << 20, max_segment_pairs: 3, ..BooleanBudget::default() }, ..budget };
    assert_eq!(refused(&ok, Nib::Round, tau, &few_pairs), BrushError::Geom(GeomError::TooComplex { cap: 3 }));
    let sparse = BodyBudget { max_vertices_per_mu: 1, ..budget };
    assert!(body(&ok, Nib::Round, Mu(0.01), &limits, &budget).is_ok());
    assert!(matches!(refused(&ok, Nib::Round, Mu(0.01), &sparse), BrushError::OverVertexBudget { vertices, allowed } if vertices > allowed && allowed > 0));

    // A whole ribbon: its knots and recipe are checked first, and its spine keeps to the budget.
    let stroke = ribbon(zigzag(30), 1.0, Device::Pen);
    let recipe = solid_rough();
    let run = |r: &fantasymapcraft_brush_model::Ribbon, recipe: &Recipe, b: &BodyBudget| ribbon_body(r, recipe, Mu(0.0), None, &limits, b);
    assert!(matches!(run(&stroke, &recipe, &BodyBudget { max_chain_vertices: 20, ..budget }), Err(BrushError::TooManyVertices { cap: 20 })));
    let mut off_map = stroke.clone();
    off_map.parts[0].knots[3].x = edge + 1;
    assert!(matches!(run(&off_map, &recipe, &no_union), Err(BrushError::Model(_))));
    let mut backwards = stroke.clone();
    backwards.parts[0].knots[3].u = 0;
    assert!(matches!(run(&backwards, &recipe, &no_union), Err(BrushError::Model(_))));
    let mut huge = recipe.clone();
    huge.body.size = Length::MapUnits(f64::NAN);
    assert!(matches!(run(&stroke, &huge, &no_union), Err(BrushError::Model(_))));
    for bad in [-1.0, f64::NAN, f64::INFINITY] {
        assert_eq!(ribbon_body(&stroke, &recipe, Mu(bad), None, &limits, &no_union), Err(BrushError::InvalidTolerance));
    }
}

/// A stroke thinner than the grid covers nothing; that is an empty body, not an error.
#[test]
fn a_stroke_thinner_than_the_grid_has_an_empty_body() {
    let limits = Limits::default();
    let recipe = solid_rough();
    let hairline = ribbon(line(4, 2, |_| 65_535), 1e-5, Device::Pen);
    let region = ribbon_body(&hairline, &recipe, Mu(0.0), None, &limits, &BodyBudget::of(&recipe.budget)).unwrap();
    assert!(region.is_empty());
    // A larger minimum feature only coarsens: the same stroke at a readable size is still drawn.
    let coarse = ribbon_body(&ribbon(zigzag(6), 1.0, Device::Pen), &recipe, Mu(8.0), None, &limits, &BodyBudget::of(&recipe.budget)).unwrap();
    let fine = build(&ribbon(zigzag(6), 1.0, Device::Pen), &recipe, None).body;
    assert!(!coarse.is_empty() && coarse.rings().map(|r| r.points().len()).sum::<usize>() < fine.rings().map(|r| r.points().len()).sum::<usize>());
}
