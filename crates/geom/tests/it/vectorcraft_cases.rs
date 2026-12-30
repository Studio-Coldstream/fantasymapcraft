//! Cross-check cases for the booleans, taken from the polygon cases of VectorCraft's path-operation
//! tests (the cases, not the harness): coordinates in map units, areas in map units², checked on
//! the grid here.
//!
//! Cases adapted from storytold/vectorcraft 1759064, `crates/pathops/tests/it/ops.rs` and
//! `crates/pathops/tests/it/regressions.rs` (MIT OR Apache-2.0; notices in
//! `third_party/vectorcraft/`).

use fantasymapcraft_base::{Limits, Mu};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, MultiPolygon, Ring, boolean, disc};
use kurbo::{BezPath, Shape};

use crate::{pt, region};

const Q: f64 = 1024.0;

/// A ring through points in map units.
fn poly(points: &[(f64, f64)]) -> Ring {
    Ring::new(points.iter().map(|&(x, y)| pt((x * Q) as i64, (y * Q) as i64)), &Limits::default()).unwrap()
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> MultiPolygon {
    region(&[poly(&[(x, y), (x + w, y), (x + w, y + h), (x, y + h)])])
}

fn op(a: &MultiPolygon, b: &MultiPolygon, o: BoolOp) -> MultiPolygon {
    boolean(a, b, o, &Limits::default(), &BooleanBudget::default()).unwrap()
}

/// The area in map units².
fn area(m: &MultiPolygon) -> f64 {
    m.twice_area() as f64 / 2.0 / (Q * Q)
}

fn vertices(m: &MultiPolygon) -> usize {
    m.rings().map(|r| r.points().len()).sum()
}

#[test]
fn rectangles() {
    let (a, b) = (rect(0.0, 0.0, 10.0, 10.0), rect(5.0, 5.0, 10.0, 10.0));
    let u = op(&a, &b, BoolOp::Union);
    assert_eq!((area(&u), u.polygons().len(), vertices(&u)), (175.0, 1, 8));
    let i = op(&a, &b, BoolOp::Intersection);
    assert_eq!((area(&i), vertices(&i)), (25.0, 4));
    let d = op(&a, &b, BoolOp::Difference);
    assert_eq!((area(&d), vertices(&d)), (75.0, 6));
    assert_eq!(area(&op(&a, &b, BoolOp::Xor)), 150.0);
}

#[test]
fn disjoint_union_keeps_both() {
    let u = op(&rect(0.0, 0.0, 1.0, 1.0), &rect(5.0, 5.0, 1.0, 1.0), BoolOp::Union);
    assert_eq!((u.polygons().len(), area(&u)), (2, 2.0));
}

#[test]
fn a_minus_a_is_empty_and_a_union_a_is_a() {
    let c = region(&[disc(pt(3 * 1024, 4 * 1024), Mu(7.0), Mu(0.01), 4096, &Limits::default()).unwrap()]);
    assert!(op(&c, &c, BoolOp::Difference).is_empty());
    let r = rect(1.0, 2.0, 3.0, 4.0);
    let u = op(&r, &r, BoolOp::Union);
    assert_eq!((vertices(&u), area(&u)), (4, 12.0));
}

#[test]
fn hole_from_difference() {
    let d = op(&rect(0.0, 0.0, 10.0, 10.0), &rect(3.0, 3.0, 4.0, 4.0), BoolOp::Difference);
    assert_eq!((d.rings().count(), area(&d)), (2, 84.0));
}

/// Two nested rings turning the same way: under the non-zero rule the inner one is not a hole.
#[test]
fn nested_rings_of_one_direction_fill_under_non_zero() {
    let p = region(&[poly(&[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)]), poly(&[(3.0, 3.0), (7.0, 3.0), (7.0, 7.0), (3.0, 7.0)])]);
    assert_eq!(area(&p), 100.0);
    assert_eq!(area(&op(&p, &rect(20.0, 0.0, 1.0, 1.0), BoolOp::Union)), 101.0);
}

/// A figure eight (a bow tie): as a ring it has no net area and is refused (canonical form), but
/// as a loop it fills both of its lobes.
#[test]
fn a_figure_eight_fills_both_loops() {
    let eight: Vec<_> = [(0, 0), (10, 10), (10, 0), (0, 10)].iter().map(|&(x, y)| pt(x * 1024, y * 1024)).collect();
    assert!(Ring::new(eight.iter().copied(), &Limits::default()).is_err());
    let n = MultiPolygon::from_loops(&[eight], &Limits::default(), &BooleanBudget::default()).unwrap();
    assert_eq!((n.polygons().len(), area(&n)), (2, 50.0));
}

/// VectorCraft #5478: an operand that crosses itself, meeting another along its crossings.
#[test]
fn a_self_crossing_operand_gets_the_exact_areas() {
    let a = region(&[poly(&[(3.0, 1.0), (3.0, 3.0), (0.0, 1.0)])]);
    let b = region(&[poly(&[(3.0, 0.0), (0.0, 2.0), (3.0, 2.0), (0.0, 0.0), (0.0, 1.0)])]);
    // One crossing of b's own edges, (1, 2/3), is off the grid and snapped.
    assert_eq!(area(&a), 3.0);
    assert!((area(&b) - 2.5).abs() < 1e-3);
    for (o, want) in [(BoolOp::Union, 4.375), (BoolOp::Intersection, 1.125), (BoolOp::Difference, 1.875), (BoolOp::Xor, 3.25)] {
        let got = area(&op(&a, &b, o));
        assert!((got - want).abs() < 1e-3, "{o:?}: {got}, want {want}");
    }
}

/// A strip whose top edge rises by less than a quantum and ends level with where an arc meets a
/// horizontal edge of a second contour: every tilt keeps the strip's area.
#[test]
fn almost_horizontal_edge_meeting_an_arc_end() {
    for dy in [1e-14, 1e-12, 1e-10, 1e-8, 1e-7, 5e-7, 9e-7] {
        let svg = format!("M10,10 L20,10 L20,16 C19,18 18,19 17,20 L11,20 Z M0,21 L0,20 L11,20 L13,20.9 L16,{} L37,20 L37,21 Z", 20.0 - dy);
        let bp = BezPath::from_svg(&svg).unwrap();
        let want = bp.area().abs();
        let got = area(&MultiPolygon::from_bezpath(&bp, Mu(0.001), 4096, &Limits::default(), &BooleanBudget::default()).unwrap());
        assert!((got - want).abs() <= 0.01, "rise {dy}: area {got}, want {want}");
    }
}
