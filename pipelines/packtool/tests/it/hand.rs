//! The hand kit's primitives, each by its own relation (R4 plan §3.2). E1 for each (same seed,
//! same bytes; another seed, other geometry; canonical and in the box) is `generators`' on the
//! kit theme's specimens.

use fantasymapcraft_base::Seed;
use fantasymapcraft_geom::{BoolOp, GridPoint, GridRect, MultiPolygon};
use packtool::hand::crown::{Crown, crown, shade};
use packtool::hand::hatch::{HATCH_WEIGHT, hatch};
use packtool::hand::pen::pen_line;
use packtool::hand::ridge::ridgeline;
use packtool::hand::ring::{MAX_GAPS, ring};
use packtool::hand::roof::hip_roof;
use packtool::hand::stipple::stipple;
use packtool::hand::{Hand, HandError, combine, covers, rect, region};
use packtool::rng::Stream;

fn rng(seed: u64) -> Stream {
    Stream::new("test.hand", Seed(seed))
}

/// How tall `mark` is within a strip 64 quanta wide around `x`.
fn height_at(mark: &MultiPolygon, x: i64) -> i64 {
    let strip = rect(GridPoint::new(x - 32, -100_000), GridPoint::new(x + 32, 100_000)).unwrap();
    combine(mark, &strip, BoolOp::Intersection).unwrap().bounds().map_or(0, |b| b.max().y - b.min().y)
}

fn area(region: &MultiPolygon) -> i128 {
    region.twice_area()
}

/// Signed distance to the filled region boundary, in quanta (negative inside). Boundary distance uses clamped segment
/// projections; even/odd crossings include holes and disconnected polygons. `geom` exposes
/// no point-to-polygon distance helper. Work in floating point so edge probes are not snapped.
fn signed_distance(within: &MultiPolygon, p: [f64; 2]) -> f64 {
    let mut inside = false;
    let mut nearest = f64::INFINITY;
    for ring in within.rings() {
        let points = ring.points();
        for (a, b) in points.iter().zip(points.iter().cycle().skip(1)).take(points.len()) {
            let a = [a.x as f64, a.y as f64];
            let b = [b.x as f64, b.y as f64];
            let d = [b[0] - a[0], b[1] - a[1]];
            let t = (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / (d[0] * d[0] + d[1] * d[1])).clamp(0.0, 1.0);
            nearest = nearest.min((p[0] - a[0] - t * d[0]).hypot(p[1] - a[1] - t * d[1]));
            if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + (p[1] - a[1]) * d[0] / d[1] {
                inside = !inside;
            }
        }
    }
    if inside { -nearest } else { nearest }
}

/// Lower and upper bounds on the maximum outward distance over every output edge.
/// Signed boundary distance is 1-Lipschitz: endpoints at distances da, db on an edge
/// of length l bound its entire interior by (da + db + l) / 2. Subdivide until the
/// maximum is enclosed to 0.001 quantum AND the two-quantum limit is certified.
/// An unresolved boundary case fails conservatively rather than accepting an unseen spur.
fn overhang(output: &MultiPolygon, within: &MultiPolygon) -> (f64, f64) {
    let mut lower: f64 = 0.0;
    let mut upper: f64 = 0.0;
    for ring in output.rings() {
        let points = ring.points();
        for (a, b) in points.iter().zip(points.iter().cycle().skip(1)).take(points.len()) {
            let a = [a.x as f64, a.y as f64];
            let b = [b.x as f64, b.y as f64];
            let mut pending = vec![(a, b, signed_distance(within, a), signed_distance(within, b), 0)];
            while let Some((a, b, da, db, depth)) = pending.pop() {
                lower = lower.max(da).max(db);
                let bound = ((da + db + (b[0] - a[0]).hypot(b[1] - a[1])) / 2.0).max(0.0);
                if (bound <= lower + 0.001 && (bound <= 2.0 || lower > 2.0)) || depth == 40 {
                    upper = upper.max(bound);
                } else {
                    let middle = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
                    let dm = signed_distance(within, middle);
                    pending.push((a, middle, da, dm, depth + 1));
                    pending.push((middle, b, dm, db, depth + 1));
                }
            }
        }
    }
    (lower, upper)
}

#[test]
fn the_overhang_checker_rejects_a_thin_long_spur_and_an_edge_crossing_a_hole() {
    // Authored here: a one-quantum-wide spur extends 100 quanta beyond a square.
    let square = rect(GridPoint::new(0, 0), GridPoint::new(100, 100)).unwrap();
    let spur = rect(GridPoint::new(99, 50), GridPoint::new(200, 51)).unwrap();
    let output = combine(&square, &spur, BoolOp::Union).unwrap();
    let outside = combine(&output, &square, BoolOp::Difference).unwrap();
    let bounds = outside.bounds().unwrap();
    assert!(outside.twice_area() < 4 * i128::from(bounds.max().x - bounds.min().x), "the former area check admitted this spur");
    assert!(overhang(&output, &square).0 > 2.0);
    let near = rect(GridPoint::new(99, 50), GridPoint::new(101, 51)).unwrap();
    assert!(overhang(&near, &square).1 <= 2.0);

    let hole = rect(GridPoint::new(40, 40), GridPoint::new(60, 60)).unwrap();
    let within = combine(&square, &hole, BoolOp::Difference).unwrap();
    let bridge = rect(GridPoint::new(20, 49), GridPoint::new(80, 50)).unwrap();
    assert!(bridge.rings().flat_map(|r| r.points()).all(|p| covers(&within, *p)));
    assert!(overhang(&bridge, &within).0 > 2.0, "vertices inside must not hide an edge outside");
}

#[test]
fn a_pen_line_is_narrower_near_its_ends_than_in_its_middle() {
    let hand = Hand::default();
    let (a, b) = (GridPoint::new(0, 8000), GridPoint::new(20000, 8000));
    for seed in 1..=16 {
        let mark = pen_line(&hand, &mut rng(seed), &[a, b]).unwrap();
        let middle = height_at(&mark, 10000);
        for end in [1000, 19000] {
            assert!(height_at(&mark, end) < middle, "seed {seed}: the line is as wide at x = {end} as in its middle");
        }
        // And it starts and ends where it was put.
        let bounds = mark.bounds().unwrap();
        assert!(bounds.min().x <= a.x + 2 && bounds.max().x >= b.x - 2, "seed {seed}: the line does not reach its ends");
    }
}

#[test]
fn hatch_strokes_start_on_their_guide_run_down_the_fall_and_come_in_clusters() {
    let hand = Hand::default();
    let y = 4000;
    let guide = [GridPoint::new(1000, y), GridPoint::new(20000, y)];
    for seed in 1..=8 {
        let h = hatch(&hand, &mut rng(seed), &guide, [0.0, 1.0], [1200.0, 2400.0]).unwrap();
        assert!(h.strokes.len() > 4, "seed {seed}: too few strokes to judge");
        for [start, end] in &h.strokes {
            assert!((start.y - y).abs() <= 1, "seed {seed}: a stroke does not start on the guide");
            assert!(end.y > start.y + 600, "seed {seed}: a stroke does not run down the fall");
        }
        // Nothing above the guide but the stroke's own pen width.
        let top = h.region.bounds().unwrap().min().y;
        assert!(f64::from(i32::try_from(y - top).unwrap()) <= hand.weight * HATCH_WEIGHT, "seed {seed}: hatching above its guide");
        // Clusters: some neighbours a spacing apart, some at least twice that.
        let mut xs: Vec<i64> = h.strokes.iter().map(|s| s[0].x).collect();
        xs.sort_unstable();
        let gaps: Vec<f64> = xs.windows(2).map(|w| (w[1] - w[0]) as f64).collect();
        let spacing = hand.hatch_spacing;
        assert!(gaps.iter().any(|&g| g < 1.25 * spacing), "seed {seed}: no two strokes in a cluster");
        assert!(gaps.iter().any(|&g| g > 2.0 * spacing), "seed {seed}: no gap between clusters");
    }
}

#[test]
fn stipple_dots_keep_their_spacing_inside_their_region_and_more_room_holds_more() {
    let hand = Hand::default();
    let disc = |r: f64| {
        let ring =
            fantasymapcraft_geom::disc(GridPoint::new(8000, 8000), fantasymapcraft_base::Mu(r / 1024.0), hand.tolerance(), 1024, &Default::default()).unwrap();
        region(&[ring]).unwrap()
    };
    let (small, large) = (disc(3000.0), disc(6000.0));
    let mut largest: f64 = 0.0;
    let mut largest_bound: f64 = 0.0;
    for seed in 1..=6 {
        let s = stipple(&hand, &mut rng(seed), &small, 4096).unwrap();
        let l = stipple(&hand, &mut rng(seed), &large, 4096).unwrap();
        assert!(s.dots.len() > 10 && l.dots.len() > s.dots.len(), "seed {seed}: a larger region did not hold more dots");
        for (dots, within) in [(&s.dots, &small), (&l.dots, &large)] {
            for (i, p) in dots.iter().enumerate() {
                assert!(covers(within, *p), "seed {seed}: a dot outside its region");
                for q in &dots[i + 1..] {
                    let (dx, dy) = ((p.x - q.x) as f64, (p.y - q.y) as f64);
                    assert!(dx * dx + dy * dy >= hand.stipple * hand.stipple, "seed {seed}: two dots closer than the stipple spacing");
                }
            }
        }
        for (dots, within) in [(&s.region, &small), (&l.region, &large)] {
            let (measured, bound) = overhang(dots, within);
            largest = largest.max(measured);
            largest_bound = largest_bound.max(bound);
            assert!(
                bound <= 2.0,
                "seed {seed}, radius {}: outward overhang {measured:.6}..{bound:.6} quanta exceeds two",
                within.bounds().unwrap().max().x - 8000
            );
        }
    }
    eprintln!("largest real stipple overhang: {largest:.6}..{largest_bound:.6} quanta");
}

/// A region narrower than a dot: the dots are cut to it, none paints beside it.
#[test]
fn stipple_in_a_narrow_region_paints_only_inside_it() {
    let hand = Hand::default();
    let strip = rect(GridPoint::new(4000, 1000), GridPoint::new(4000 + (hand.weight / 2.0) as i64, 12000)).unwrap();
    for seed in 1..=4 {
        let s = stipple(&hand, &mut rng(seed), &strip, 4096).unwrap();
        assert!(!s.region.is_empty(), "seed {seed}: no dots to judge");
        assert!(combine(&s.region, &strip, BoolOp::Difference).unwrap().is_empty(), "seed {seed}: a dot paints outside the strip");
    }
}

#[test]
fn stipple_with_no_budget_places_no_dot() {
    let hand = Hand::default();
    let square = rect(GridPoint::new(0, 0), GridPoint::new(8000, 8000)).unwrap();
    for seed in 1..=4 {
        let s = stipple(&hand, &mut rng(seed), &square, 0).unwrap();
        assert!(s.dots.is_empty() && s.region.is_empty(), "seed {seed}: a budget of none placed a dot");
    }
}

#[test]
fn a_crown_encloses_each_of_its_discs_and_dips_between_them() {
    let hand = Hand::default();
    let centre = GridPoint::new(8000, 8000);
    for seed in 1..=8 {
        let c = crown(&hand, &mut rng(seed), centre, 5000.0, 7).unwrap();
        assert_eq!(c.discs().len(), 8, "the core and seven lobes");
        for d in c.discs() {
            let d = region(std::slice::from_ref(d)).unwrap();
            assert!(combine(&d, c.region(), BoolOp::Difference).unwrap().is_empty(), "seed {seed}: a disc pokes out of the crown");
        }
        // Scalloped: the outline reaches the full radius on each lobe and dips inwards between
        // each two neighbours (lobes are made in order round the centre). With lobes of at most
        // 42 % of the radius at least 0.6 of their share apart, a lobe reaches at most 0.95 of the
        // radius along the line halfway between it and its neighbour.
        let unit = |d: &fantasymapcraft_geom::Ring| {
            let b = d.bounds();
            let (x, y) = (((b.min().x + b.max().x) / 2 - centre.x) as f64, ((b.min().y + b.max().y) / 2 - centre.y) as f64);
            let l = (x * x + y * y).sqrt();
            [x / l, y / l]
        };
        let along = |u: [f64; 2], r: f64| GridPoint::new(centre.x + (u[0] * r) as i64, centre.y + (u[1] * r) as i64);
        let lobes: Vec<[f64; 2]> = c.discs()[1..].iter().map(unit).collect();
        for (i, a) in lobes.iter().enumerate() {
            let b = lobes[(i + 1) % lobes.len()];
            assert!(covers(c.region(), along(*a, 0.98 * 5000.0)), "seed {seed}: lobe {i} does not reach the crown's radius");
            let (x, y) = (a[0] + b[0], a[1] + b[1]);
            let l = (x * x + y * y).sqrt();
            assert!(!covers(c.region(), along([x / l, y / l], 0.97 * 5000.0)), "seed {seed}: no dip between lobes {i} and {}", (i + 1) % lobes.len());
        }
    }
}

/// A crown of `lobes` lobes, each `share` of `radius`, evenly round `centre` from `turn` (in
/// turns), with the core `crown` gives it: a crown whose lobes are as sparse or as dense as asked.
fn even_crown(hand: &Hand, centre: GridPoint, radius: f64, lobes: u32, share: f64, turn: f64) -> Crown {
    let r = radius * share;
    let mut circles = vec![(centre, radius * 0.62)];
    for i in 0..lobes {
        let a = std::f64::consts::TAU * (turn + f64::from(i) / f64::from(lobes));
        circles.push((GridPoint::new(centre.x + ((radius - r) * a.cos()).round() as i64, centre.y + ((radius - r) * a.sin()).round() as i64), r));
    }
    Crown::of(hand, circles).unwrap()
}

/// Every concave corner of `region`'s outline: where it turns inwards, which on a union of discs
/// is where two discs' circles meet (two lobes, or a lobe and the core).
fn notches(region: &MultiPolygon) -> Vec<GridPoint> {
    let mut out = Vec::new();
    for polygon in region.polygons() {
        // Canonical rings keep the inside on the same side: a corner turns the outer ring's way
        // round (the sign of its area) where it is convex, the other way where it is concave.
        let concave = polygon.outer().twice_area().signum();
        for ring in polygon.rings() {
            let p = ring.points();
            for i in 0..p.len() {
                let (a, b, c) = (p[(i + p.len() - 1) % p.len()], p[i], p[(i + 1) % p.len()]);
                let turn = i128::from(c.x - b.x) * i128::from(a.y - b.y) - i128::from(a.x - b.x) * i128::from(c.y - b.y);
                if turn.signum() == concave {
                    out.push(b);
                }
            }
        }
    }
    out
}

/// The shade is what a copy of the crown moved towards the light leaves of it. Moved as it is,
/// the copy's notch (between two lobes, or between a lobe and the core where lobes are sparse)
/// lands inside the crown and leaves a corner of the shade exactly there: a pointed wedge into the
/// shade on the far side, a thin sliver on the light's side. Rounded, every notch of the copy is
/// inside it, clear of its outline: where any notch of the outline moves to is not shaded, and no
/// corner of the shade is within the hand's flattening tolerance of it (the discs themselves are
/// drawn only that close to their circles, so a corner nearer than that is one at the notch).
/// Each lobe facing away from the light still has its crescent, each lobe facing it none.
#[test]
fn a_crowns_shade_is_a_crescent_on_each_far_lobe_with_no_wedge_at_the_notches() {
    let hand = Hand::default();
    let light = hand.light().unwrap();
    let (centre, radius) = (GridPoint::new(8000, 8000), 5000.0);
    let depth = radius * 0.2;
    let by = GridPoint::new((light[0] * depth).round() as i64, (light[1] * depth).round() as i64);
    let tolerance = hand.tolerance * 1024.0;
    let dist = |p: GridPoint, q: GridPoint| (((p.x - q.x) as f64).powi(2) + ((p.y - q.y) as f64).powi(2)).sqrt();
    let mut crowns = Vec::new();
    for seed in 1..=16 {
        for lobes in [3, 4, 6, 9, 12] {
            crowns.push((format!("seed {seed}, {lobes} lobes"), crown(&hand, &mut rng(seed), centre, radius, lobes).unwrap()));
        }
    }
    // Sparse crowns at both ends of the lobes' size, each turned eight ways against the light.
    for lobes in [3, 4] {
        for share in [0.30, 0.42] {
            for k in 0..8 {
                let turn = f64::from(k) / 8.0 / f64::from(lobes);
                crowns.push((format!("{lobes} even lobes of {share} turned {turn:.3}"), even_crown(&hand, centre, radius, lobes, share, turn)));
            }
        }
    }
    let (mut checked, mut far_lobes) = (0, 0);
    for (name, c) in &crowns {
        let s = shade(&hand, c, depth).unwrap();
        let corners: Vec<GridPoint> = s.rings().flat_map(|r| r.points().to_vec()).collect();
        let notches = notches(c.region());
        assert!(notches.len() >= c.circles().len() - 1, "{name}: fewer notches ({}) than lobes", notches.len());
        for notch in notches {
            let moved = GridPoint::new(notch.x + by.x, notch.y + by.y);
            assert!(!covers(&s, moved), "{name}: where the notch at {notch:?} moves to is shaded (a wedge or sliver)");
            let near = corners.iter().map(|q| dist(*q, moved)).fold(f64::INFINITY, f64::min);
            assert!(near > tolerance, "{name}: the shade has a corner {near:.0} quanta from where the notch at {notch:?} moves to");
            checked += 1;
        }
        for &(at, r) in &c.circles()[1..] {
            let u = [(at.x - centre.x) as f64, (at.y - centre.y) as f64];
            let l = (u[0] * u[0] + u[1] * u[1]).sqrt();
            let facing = (u[0] * light[0] + u[1] * light[1]) / l;
            let edge = GridPoint::new(at.x + (u[0] / l * (r - depth / 8.0)) as i64, at.y + (u[1] / l * (r - depth / 8.0)) as i64);
            if facing < -0.5 {
                far_lobes += 1;
                assert!(covers(&s, edge), "{name}: a lobe facing away from the light has no shade at its edge");
            } else if facing > 0.5 {
                assert!(!covers(&s, edge), "{name}: a lobe facing the light is shaded at its edge");
            }
        }
    }
    assert!(checked > 600 && far_lobes > 150, "too few notches ({checked}) or far lobes ({far_lobes}) were checked");
}

/// `shade` fills the core's dip between two close lobes with the triangle from their centres to
/// the core's, which is sound only for crowns shaped as `crown` makes them, so `Crown::of` refuses
/// any other arrangement. The reviews' two: lobes apart from the core (two far lobes with a small
/// one between them, whose fill would swallow the small lobe's shade at (4700, 700)), and lobes
/// that all overlap the core yet leave a pocket a rounding disc of 150 fits in (a small lobe at
/// the core's centre, two outer lobes with room between them and the core: the fill would
/// swallow shade at (1175, 300), lit from below at depth 300). Lobes out of order round the
/// centre, or too few, are refused too; so are both again under a hand of loose tolerance, whose
/// slack must not admit other shapes (verify3: lobes a fifth of their size, all apart from the
/// core; lobes a twentieth of the radius too small); and `shade` refuses a depth whose rounding
/// disc could lie in the dip between the core's circle and two lobes.
#[test]
fn a_crown_not_shaped_as_crown_makes_it_is_refused() {
    let hand = Hand::default();
    let g = GridPoint::new;
    let refused = |circles: Vec<(GridPoint, f64)>| matches!(Crown::of(&hand, circles), Err(HandError::Parameter(_)));
    assert!(
        refused(vec![(g(0, 0), 1000.0), (g(10000, 0), 1000.0), (g(5000, 1000), 500.0), (g(10000, 3000), 1000.0)]),
        "lobes apart from the core were accepted"
    );
    assert!(
        refused(vec![(g(0, 0), 1000.0), (g(1500, -900), 800.0), (g(1500, 900), 800.0), (g(0, 0), 100.0)]),
        "a crown with a pocket in the core's dip was accepted"
    );
    let (centre, radius) = (GridPoint::new(8000, 8000), 5000.0);
    let even = even_crown(&hand, centre, radius, 4, 0.30, 0.1);
    let circles = even.circles().to_vec();
    assert!(Crown::of(&hand, circles.clone()).is_ok(), "a crown as `crown` makes it was refused");
    let loose = Hand { tolerance: 1.0, ..Hand::default() };
    let loose_refused = |circles: Vec<(GridPoint, f64)>| matches!(Crown::of(&loose, circles), Err(HandError::Parameter(_)));
    assert!(Crown::of(&loose, circles.clone()).is_ok(), "a loose hand refused a crown as `crown` makes it");
    assert!(
        loose_refused(vec![(g(0, 0), 1000.0), (g(1500, 0), 100.0), (g(0, 1500), 100.0), (g(-1500, -1500), 100.0)]),
        "a loose hand accepted lobes apart from the core"
    );
    let mut small = circles.clone();
    for (at, r) in &mut small[1..] {
        let (dx, dy) = ((at.x - centre.x) as f64, (at.y - centre.y) as f64);
        let (now, then) = (radius - *r, radius - (*r - radius * 0.05));
        *at = GridPoint::new(centre.x + (dx * then / now).round() as i64, centre.y + (dy * then / now).round() as i64);
        *r -= radius * 0.05;
    }
    assert!(loose_refused(small), "a loose hand accepted lobes smaller than `crown` makes them");
    assert!(refused(circles[..3].to_vec()), "a crown of two lobes was accepted");
    let mut backwards = circles.clone();
    backwards[1..].reverse();
    assert!(refused(backwards), "lobes in the reverse order round the centre were accepted");
    // Its lobes' centres are 0.70 of the radius out, 0.08 past the core: rounding discs of less
    // than that are refused, of more accepted.
    assert!(matches!(shade(&hand, &even, radius * 0.1), Err(HandError::Parameter(_))), "a rounding disc that fits the dip was accepted");
    assert!(shade(&hand, &even, radius * 0.2).is_ok(), "a rounding disc too large for the dip was refused");
}

#[test]
fn a_ridgeline_keeps_its_ends_runs_in_order_and_stays_within_its_bound() {
    let (a, b) = (GridPoint::new(1000, 6000), GridPoint::new(15000, 6000));
    let (amplitude, roughness) = (2500.0, 0.55);
    for seed in 1..=8 {
        let line = ridgeline(&mut rng(seed), a, b, amplitude, roughness, 6).unwrap();
        assert_eq!((line.first(), line.last()), (Some(&a), Some(&b)), "seed {seed}: the ends moved");
        assert!(line.len() > 32, "seed {seed}: six rounds made too few points");
        assert!(line.windows(2).all(|w| w[0].x < w[1].x), "seed {seed}: the ridge doubles back");
        let bound = amplitude / (1.0 - roughness) + 1.0;
        assert!(line.iter().all(|p| ((p.y - 6000) as f64).abs() <= bound), "seed {seed}: a point strays past the bound");
        assert!(line.iter().any(|p| (p.y - 6000).abs() > 200), "seed {seed}: the ridge is flat");
    }
}

#[test]
fn a_hip_roof_tiles_its_footprint_and_is_lit_on_the_lights_side() {
    let hand = Hand::default();
    let away = Hand { light: [1.0, 1.0], ..Hand::default() };
    for (w, h) in [(9000, 5000), (4001, 7333), (6000, 6000)] {
        let foot = GridRect::new(GridPoint::new(1000, 2000), GridPoint::new(1000 + w, 2000 + h));
        let whole = rect(foot.min(), foot.max()).unwrap();
        let roof = hip_roof(&hand, &mut rng(1), foot).unwrap();
        let sum: i128 = roof.faces.iter().map(|f| area(&f.region)).sum();
        assert_eq!(sum, area(&whole), "{w}x{h}: the faces' areas do not add up to the footprint");
        let union = combine(&roof.lit, &roof.shaded, BoolOp::Union).unwrap();
        assert_eq!(union, whole, "{w}x{h}: lit and shaded faces do not cover the footprint exactly");
        assert!(roof.ridge.iter().all(|&p| covers(&whole, p)), "{w}x{h}: the ridge leaves the footprint");
        let flipped = hip_roof(&away, &mut rng(1), foot).unwrap();
        assert!(!roof.lit.is_empty() && !roof.shaded.is_empty(), "{w}x{h}: a roof all lit or all shaded");
        assert_eq!((flipped.lit, flipped.shaded), (roof.shaded, roof.lit), "{w}x{h}: the light from the other side does not swap lit and shaded");
    }
}

/// Work is counted before anything is drawn: too many gaps, or arcs whose points and pen samples
/// add up past the budget though each alone is within it, are refused.
#[test]
fn a_ring_refuses_work_past_its_budget_before_drawing() {
    let hand = Hand::default();
    let many: Vec<[f64; 2]> = (0..=MAX_GAPS).map(|i| i as f64 / (MAX_GAPS + 1) as f64).map(|t| [t + 0.001, t + 0.002]).collect();
    assert!(matches!(ring(&hand, &mut rng(1), GridPoint::new(8000, 8000), 5000.0, &many), Err(HandError::TooLarge(_))), "more gaps than the cap were drawn");
    let fine = Hand { step: 8.0, ..Hand::default() };
    let forty: Vec<[f64; 2]> = (0..40).map(|i| f64::from(i) / 40.0).map(|t| [t, t + 0.002]).collect();
    let r = ring(&fine, &mut rng(1), GridPoint::new(50_000, 50_000), 40_000.0, &forty);
    assert!(matches!(r, Err(HandError::TooLarge(_))), "arcs past the budget together were drawn");
}

#[test]
fn a_rings_gaps_are_gaps_and_its_arcs_are_drawn() {
    let hand = Hand::default();
    let (centre, radius) = (GridPoint::new(8000, 8000), 5000.0);
    let on = |turn: f64| {
        let (s, c) = fantasymapcraft_base::canon::canon_sin_cos(turn);
        GridPoint::new(8000 + (radius * c) as i64, 8000 + (radius * s) as i64)
    };
    let gaps = [[0.10, 0.18], [0.55, 0.62]];
    for seed in 1..=8 {
        let band = ring(&hand, &mut rng(seed), centre, radius, &gaps).unwrap();
        assert_eq!(band.polygons().len(), gaps.len(), "seed {seed}: not one arc between each two gaps");
        for [from, to] in gaps {
            assert!(!covers(&band, on((from + to) / 2.0)), "seed {seed}: the gap at {from}..{to} is drawn over");
        }
        for turn in [0.35, 0.85] {
            assert!(covers(&band, on(turn)), "seed {seed}: the arc at {turn} is not drawn");
        }
    }
    let full = ring(&hand, &mut rng(1), centre, radius, &[]).unwrap();
    assert!([0.14, 0.35, 0.585, 0.85].into_iter().all(|t| covers(&full, on(t))) && !covers(&full, centre), "a ring with no gaps is not a closed band");
}
