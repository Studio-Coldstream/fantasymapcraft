//! `stroke_outline`: the region a path with a width covers. With round caps and joins its edge is everywhere half a width from the path,
//! whatever the path does; the straight caps and joins are what SVG says they are.

use fantasymapcraft_base::canon::canon_sin_cos;
use fantasymapcraft_base::{Limits, Mu, QUANTA_PER_MU};
use fantasymapcraft_geom::{
    BoolOp, BooleanBudget, GeomError, GridPoint, MultiPolygon, OUTLINE_ROUNDING, Polygon, Ring, StrokeCap, StrokeJoin, StrokeStyle, boolean, stroke_outline,
};

const MITER: StrokeJoin = StrokeJoin::Miter { limit: 4.0 };

fn at(points: &[(i64, i64)]) -> Vec<GridPoint> {
    points.iter().map(|&(x, y)| GridPoint::new(x, y)).collect()
}

fn mu(quanta: f64) -> Mu {
    Mu(quanta / QUANTA_PER_MU as f64)
}

/// `path` stroked `width` quanta wide, its rounds within `t` quanta.
fn stroked(path: &[GridPoint], closed: bool, width: f64, t: f64, cap: StrokeCap, join: StrokeJoin) -> MultiPolygon {
    stroke_outline(path, closed, &StrokeStyle { width: mu(width), cap, join }, mu(t), &Limits::default(), &BooleanBudget::default()).unwrap()
}

fn region(points: &[(i64, i64)]) -> MultiPolygon {
    MultiPolygon::new([Polygon::new(Ring::new(at(points), &Limits::default()).unwrap(), [])])
}

/// Whether `inner` lies in `outer` but for slivers: where edges cross at a point off the grid, each union rounds them its own way.
fn within(inner: &MultiPolygon, outer: &MultiPolygon) -> bool {
    boolean(inner, outer, BoolOp::Difference, &Limits::default(), &BooleanBudget::default()).unwrap().rings().all(thin)
}

/// Whether a ring is a sliver: no more area than a step or two along its length.
pub(crate) fn thin(ring: &Ring) -> bool {
    let length: f64 = ring.edges().map(|(a, b)| to_segment([a.x as f64, a.y as f64], b, b)).sum();
    (ring.twice_area().unsigned_abs() as f64) <= 4.0 * length
}

fn to_segment(p: [f64; 2], a: GridPoint, b: GridPoint) -> f64 {
    let (a, b) = ([a.x as f64, a.y as f64], [b.x as f64, b.y as f64]);
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let length = dx * dx + dy * dy;
    let t = if length > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / length).clamp(0.0, 1.0) } else { 0.0 };
    let (x, y) = (a[0] + t * dx - p[0], a[1] + t * dy - p[1]);
    (x * x + y * y).sqrt()
}

/// The points of the region's edge: its corners and the middles between them.
fn edge(region: &MultiPolygon) -> Vec<[f64; 2]> {
    let ends = region.rings().flat_map(|r| r.edges());
    ends.flat_map(|(a, b)| [[a.x as f64, a.y as f64], [(a.x + b.x) as f64 / 2.0, (a.y + b.y) as f64 / 2.0]]).collect()
}

/// The hard paths: sharp corners, crossing and touching itself, points doubled, back over itself, bends tighter than the width, many
/// points, and the far ends of the grid. Each with whether it is closed, and its width.
fn hard() -> Vec<(&'static str, Vec<GridPoint>, bool, f64)> {
    let round = |n: u32, of: f64, r: &dyn Fn(f64) -> f64| -> Vec<GridPoint> {
        let point = |i: u32| {
            let (sin, cos) = canon_sin_cos(f64::from(i) / of);
            GridPoint::new((r(f64::from(i)) * cos) as i64, (r(f64::from(i)) * sin) as i64)
        };
        (0..n).map(point).collect()
    };
    let k = 1 << 20;
    vec![
        ("sharp corners", at(&[(0, 0), (20_000, 2_500), (0, 5_000), (20_000, 9_000), (4_000, 20_000)]), false, 2_400.0),
        ("crosses itself", at(&[(0, 0), (20_000, 15_000), (20_000, 0), (0, 15_000)]), true, 2_600.0),
        ("a star", at(&[(10_000, 0), (16_000, 19_000), (0, 7_000), (20_000, 7_000), (4_000, 19_000)]), true, 1_500.0),
        ("doubled points", at(&[(0, 0), (0, 0), (9_000, 3_000), (9_000, 3_000), (18_000, 0), (18_000, 0)]), false, 3_000.0),
        ("back over itself", at(&[(0, 0), (15_000, 4_000), (3_000, 800), (15_000, 4_000), (10_000, 9_000)]), false, 2_400.0),
        ("there and back, closed", at(&[(0, 0), (9_000, 2_000)]), true, 2_000.0),
        ("a bend tighter than the width", round(25, 32.0, &|_| 600.0), false, 3_000.0),
        ("a ring", round(200, 200.0, &|_| 9_000.0), true, 1_000.0),
        ("a spiral of many points", round(3_000, 250.0, &|i| 2_000.0 + 10.0 * i), false, 1_200.0),
        ("nearly straight", at(&[(415_356, 213_656), (422_175, 196_608), (425_984, 187_086), (440_000, 150_000)]), false, 30_000.0),
        ("the ends of the grid", at(&[(-9 * k, -9 * k), (9 * k, 9 * k), (9 * k, -9 * k)]), false, k as f64),
        ("two steps wide", at(&[(0, 0), (500, 200), (900, 0)]), false, 2.0),
    ]
}

/// Everywhere on its edge the round stroke is half a width from the path, within what its docs say, and the path is in it: so it is the
/// stroke, with no cut, hole or lump. Either way along the path it is the same, and as good as the same twice.
#[test]
fn a_round_strokes_edge_is_half_its_width_from_the_path_however_the_path_runs() {
    for (name, path, closed, width) in hard() {
        let (r, t) = (width / 2.0, (width / 1_000.0).max(0.25));
        let outline = stroked(&path, closed, width, t, StrokeCap::Round, StrokeJoin::Round);
        let mut segments: Vec<_> = path.windows(2).map(|w| (w[0], w[1])).collect();
        segments.extend(closed.then(|| (path[path.len() - 1], path[0])));
        assert!(!outline.is_empty(), "{name}");
        for p in edge(&outline) {
            let d = segments.iter().map(|&(a, b)| to_segment(p, a, b)).fold(f64::INFINITY, f64::min);
            assert!(d >= r - t - OUTLINE_ROUNDING && d <= r + OUTLINE_ROUNDING, "{name}: {p:?} is {d} from the path, not {r} within {t}");
        }
        if width > 100.0 {
            let thin = stroked(&path, closed, 2.0, 0.25, StrokeCap::Butt, StrokeJoin::Bevel);
            assert!(within(&thin, &outline), "{name}: the path is in its stroke");
        }
        let turned: Vec<GridPoint> = path.iter().rev().copied().collect();
        assert_eq!(stroked(&turned, closed, width, t, StrokeCap::Round, StrokeJoin::Round), outline, "{name}: the other way along");
    }
}

/// A right angle with each cap and join, against the shapes drawn by hand.
#[test]
fn straight_caps_and_joins_are_the_shapes_svg_says() {
    let path = at(&[(0, 0), (10_000, 0), (10_000, 8_000)]);
    let stroked = |cap, join| stroked(&path, false, 2_000.0, 1.0, cap, join);
    let mitered = region(&[(0, -1_000), (11_000, -1_000), (11_000, 8_000), (9_000, 8_000), (9_000, 1_000), (0, 1_000)]);
    assert_eq!(stroked(StrokeCap::Butt, MITER), mitered);
    let bevelled = region(&[(0, -1_000), (10_000, -1_000), (11_000, 0), (11_000, 8_000), (9_000, 8_000), (9_000, 1_000), (0, 1_000)]);
    assert_eq!(stroked(StrokeCap::Butt, StrokeJoin::Bevel), bevelled);
    let square = region(&[(-1_000, -1_000), (11_000, -1_000), (11_000, 9_000), (9_000, 9_000), (9_000, 1_000), (-1_000, 1_000)]);
    assert_eq!(stroked(StrokeCap::Square, MITER), square);
    // A right angle's miter is √2 half widths long: a limit below that cuts it.
    assert_eq!(stroked(StrokeCap::Butt, StrokeJoin::Miter { limit: 1.4 }), bevelled);
    assert_eq!(stroked(StrokeCap::Butt, StrokeJoin::Miter { limit: 1.42 }), mitered);
    // Closed, every corner is joined and no end is capped.
    let frame = super::outline::stroked(&at(&[(0, 0), (9_000, 0), (9_000, 9_000), (0, 9_000)]), true, 2_000.0, 1.0, StrokeCap::Square, MITER);
    let [outer, inner] = [
        region(&[(-1_000, -1_000), (10_000, -1_000), (10_000, 10_000), (-1_000, 10_000)]),
        region(&[(1_000, 1_000), (8_000, 1_000), (8_000, 8_000), (1_000, 8_000)]),
    ];
    assert_eq!(frame, boolean(&outer, &inner, BoolOp::Difference, &Limits::default(), &BooleanBudget::default()).unwrap());
}

/// On the hard paths each cap and join covers what the plainer one does: a bevel is in the round join, and that in the miter where none is
/// cut; a butt end in the round one, that in the square one. And a corner too sharp for the limit is cut straight, not at the limit.
#[test]
fn plainer_caps_and_joins_lie_in_the_fuller_ones() {
    for (name, path, closed, width) in hard() {
        let stroked = |cap, join| stroked(&path, closed, width, (width / 1_000.0).max(0.25), cap, join);
        let bevel = stroked(StrokeCap::Butt, StrokeJoin::Bevel);
        assert!(within(&bevel, &stroked(StrokeCap::Butt, StrokeJoin::Round)), "{name}: bevel in round");
        assert!(within(&bevel, &stroked(StrokeCap::Butt, MITER)), "{name}: bevel in miter");
        let round = stroked(StrokeCap::Round, StrokeJoin::Bevel);
        assert!(within(&bevel, &round) && within(&bevel, &stroked(StrokeCap::Square, StrokeJoin::Bevel)), "{name}: butt in round and square");
    }
    let sharp = at(&[(0, 0), (20_000, 1_000), (0, 2_000)]);
    let [cut, bevel] = [MITER, StrokeJoin::Bevel].map(|join| stroked(&sharp, false, 1_000.0, 1.0, StrokeCap::Butt, join));
    assert_eq!(cut, bevel);
}

/// A path that turns back by all but a hair: its sides meet very far out, where they do, and a limit that allows that draws it (the
/// cosine of the turn is then -1 to the last digit, and says nothing). At the limit, just under it and just over it, and either way along.
#[test]
fn a_miter_at_a_near_reversal_reaches_where_its_sides_meet() {
    let reach = |path: &[(i64, i64); 3], limit: f64| {
        let mitered = |path: &[GridPoint]| stroked(path, false, 2.0, 0.25, StrokeCap::Butt, StrokeJoin::Miter { limit });
        let (path, mut turned) = (at(path), at(path));
        turned.reverse();
        let outline = mitered(&path);
        assert_eq!(mitered(&turned), outline, "the other way along");
        outline.rings().flat_map(|r| r.points()).map(|p| p.x).max().unwrap()
    };
    // Turned back but for 1 in 100 million: the sides meet 200 million half widths out, on to the right.
    let hair = [(-100_000_000, 0), (0, 0), (-100_000_000, 1)];
    for (limit, x) in [(3e8, 200_000_000), (2.000_000_01e8, 200_000_000), (1.999_999_99e8, 0)] {
        assert!((reach(&hair, limit) - x).abs() <= 2, "a limit of {limit} reaches {}, not {x}", reach(&hair, limit));
    }
    // A turn whose miter is exactly 17/8 half widths long.
    let exact = [(-289_000, 0), (0, 0), (-161_000, 240_000)];
    let wide = |limit: f64| stroked(&at(&exact), false, 20_000.0, 1.0, StrokeCap::Butt, StrokeJoin::Miter { limit });
    let bevel = stroked(&at(&exact), false, 20_000.0, 1.0, StrokeCap::Butt, StrokeJoin::Bevel);
    assert_eq!(wide(2.125_f64.next_down()), bevel);
    let tip = edge(&wide(2.125)).iter().map(|p| (p[0] * p[0] + p[1] * p[1]).sqrt()).filter(|d| *d < 100_000.0).fold(0.0, f64::max);
    assert!((tip - 21_250.0).abs() <= OUTLINE_ROUNDING, "the tip is {tip} from the corner");
    assert_eq!(wide(2.125), wide(1e300));
}

/// Widths that are numbers but no width of anything on a map, up to the largest there is: refused as outside the map, whatever the ends.
#[test]
fn a_width_far_past_the_map_is_refused_before_anything_is_worked_out_with_it() {
    let quarter = 4_611_686_018_427_387_904.0; // 2^62
    for width in [1e10, quarter, 3.0 * quarter, 1e30, f64::MAX / 2048.0] {
        for (cap, join) in [(StrokeCap::Square, StrokeJoin::Bevel), (StrokeCap::Butt, MITER)] {
            let style = StrokeStyle { width: mu(width), cap, join };
            let refused = stroke_outline(&at(&[(0, 0), (1, 0)]), false, &style, Mu(0.1), &Limits::default(), &BooleanBudget::default());
            assert!(matches!(refused, Err(GeomError::OutsideExtent(_) | GeomError::NotOnGrid)), "{width} {cap:?}: {refused:?}");
        }
    }
}

/// Corners a step or two from straight, at every slope: no cut runs in to the path (the engine's own stroke leaves some, #481's kind).
/// The first is one of those.
#[test]
fn a_nearly_straight_corner_leaves_no_cut() {
    let mut seed = 488u64;
    let mut int = |lo: i64, hi: i64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        lo + (seed % (hi - lo) as u64) as i64
    };
    let mut paths = vec![([(-46_151, 36_262), (0, 0), (46_150, -36_261)], 80_000.0)];
    while paths.len() < 1_000 {
        let (dx, dy) = (int(-60_000, 60_000), int(-60_000, 60_000));
        if dx.abs().max(dy.abs()) >= 20_000 {
            let turn = [-2, -1, 1, 2][int(0, 4) as usize];
            paths.push(([(-dx, -dy), (0, 0), (dx + turn, dy - turn)], [2_048.0, 9_000.0, 30_000.0][int(0, 3) as usize]));
        }
    }
    for (path, width) in paths {
        for join in [StrokeJoin::Bevel, MITER, StrokeJoin::Round] {
            let outline = stroked(&at(&path), false, width, 8.0, StrokeCap::Butt, join);
            // Its ends are far from the corner, and its sides half a width.
            let near = edge(&outline).iter().map(|p| (p[0] * p[0] + p[1] * p[1]).sqrt()).fold(f64::INFINITY, f64::min);
            assert!(near >= width / 2.0 - 8.0 - OUTLINE_ROUNDING || near >= 20_000.0, "{path:?} {width} {join:?}: an edge {near} from the corner");
        }
    }
}

#[test]
fn a_dot_shows_with_a_round_cap_alone_and_bad_numbers_and_budgets_are_refused() {
    let (limits, budget) = (Limits::default(), BooleanBudget::default());
    let style = StrokeStyle { width: Mu(2.0), cap: StrokeCap::Round, join: StrokeJoin::Round };
    let dot = at(&[(5_000, 5_000), (5_000, 5_000)]);
    for closed in [false, true] {
        assert_eq!(stroked(&dot, closed, 2_048.0, 1.0, StrokeCap::Round, MITER).rings().count(), 1);
        assert!([StrokeCap::Butt, StrokeCap::Square].iter().all(|cap| stroked(&dot, closed, 2_048.0, 1.0, *cap, StrokeJoin::Round).is_empty()));
        assert!(stroked(&[], closed, 2_048.0, 1.0, StrokeCap::Round, StrokeJoin::Round).is_empty());
    }
    let line = at(&[(0, 0), (9_000, 0), (9_000, 9_000)]);
    let refused = |style: StrokeStyle, tolerance: Mu, budget: &BooleanBudget| stroke_outline(&line, false, &style, tolerance, &limits, budget).unwrap_err();
    for width in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert_eq!(refused(StrokeStyle { width: Mu(width), ..style }, Mu(0.1), &budget), GeomError::InvalidWidth);
    }
    for limit in [0.5, f64::NAN, f64::INFINITY] {
        assert_eq!(refused(StrokeStyle { join: StrokeJoin::Miter { limit }, ..style }, Mu(0.1), &budget), GeomError::InvalidMiterLimit);
    }
    assert_eq!(refused(style, Mu(0.0), &budget), GeomError::InvalidTolerance);
    assert_eq!(refused(style, Mu(0.1), &BooleanBudget { max_vertices: 12, ..budget }), GeomError::TooManyVertices { cap: 12 });
    assert!(matches!(refused(style, Mu(0.1), &BooleanBudget { max_segment_pairs: 5, ..budget }), GeomError::TooComplex { .. }));
    assert!(matches!(refused(style, Mu(0.1), &BooleanBudget { max_bytes: 100, ..budget }), GeomError::TooMuchMemory { .. }));
    assert!(stroke_outline(&line, false, &StrokeStyle { width: Mu(1e9), ..style }, Mu(100.0), &limits, &budget).is_err(), "past the map's extent");
}
