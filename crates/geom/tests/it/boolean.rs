//! Booleans: relations between the four operations, canonical output, refusals and goldens.

use fantasymapcraft_base::limits::MAX_EXTENT_MU_CEILING;
use fantasymapcraft_base::{Limits, Mu};
use fantasymapcraft_geom::{
    BoolOp, BooleanBudget, DEFAULT_MAX_VERTICES, GeomError, GridPoint, KERNEL_MAX, MultiPolygon, Polygon, Ring, boolean, boolean_bound, disc, loops_bound,
};

use crate::canonical::assert_canonical;
use crate::{Rng, blocky, pt, rect, region, ring, star};

fn op(a: &MultiPolygon, b: &MultiPolygon, op: BoolOp) -> MultiPolygon {
    boolean(a, b, op, &Limits::default(), &BooleanBudget::default()).unwrap()
}

/// Twice the area of a sliver one quantum wide along every edge of `a` and `b`: how far snapping
/// crossings to the grid can move an area.
fn snap_slack(a: &MultiPolygon, b: &MultiPolygon) -> i128 {
    a.rings().chain(b.rings()).flat_map(Ring::edges).map(|(p, q)| 2 * i128::from((q.x - p.x).abs() + (q.y - p.y).abs())).sum()
}

/// On rectilinear regions every crossing is on the grid, so the identities between the operations
/// hold exactly in quanta², and union and difference relate to their inputs exactly.
#[test]
fn area_identities_hold_exactly_on_the_grid() {
    let mut rng = Rng::new(1);
    for _ in 0..300 {
        let (a, b) = (blocky(&mut rng, 1000), blocky(&mut rng, 1000));
        let [u, i, d, x] = [BoolOp::Union, BoolOp::Intersection, BoolOp::Difference, BoolOp::Xor].map(|o| op(&a, &b, o));
        let e = op(&b, &a, BoolOp::Difference);
        let area = MultiPolygon::twice_area;
        assert_eq!(area(&u) + area(&i), area(&a) + area(&b));
        assert_eq!(area(&d) + area(&i), area(&a));
        assert_eq!(area(&d) + area(&e), area(&x));
        assert_eq!(area(&u) - area(&i), area(&x));
        // The union contains both inputs; the difference is disjoint from the subtrahend.
        assert!(op(&a, &u, BoolOp::Difference).is_empty());
        assert!(op(&b, &u, BoolOp::Difference).is_empty());
        assert!(op(&d, &b, BoolOp::Intersection).is_empty());
    }
}

/// Off the grid, crossings are snapped: the identities and containments hold within a sliver of
/// one quantum along the edges.
#[test]
fn relations_hold_within_a_quantum_off_the_grid() {
    let mut rng = Rng::new(2);
    for _ in 0..200 {
        let a = region(&[star(&mut rng, 0, 0, 5000)]);
        let (bx, by) = (rng.int(-3000, 3000), rng.int(-3000, 3000));
        let b = region(&[star(&mut rng, bx, by, 5000)]);
        let [u, i, d] = [BoolOp::Union, BoolOp::Intersection, BoolOp::Difference].map(|o| op(&a, &b, o));
        let slack = snap_slack(&a, &b);
        let area = MultiPolygon::twice_area;
        assert!((area(&u) + area(&i) - area(&a) - area(&b)).abs() <= slack);
        assert!(area(&u) >= area(&a).max(area(&b)) - slack);
        assert!(area(&op(&a, &u, BoolOp::Difference)) <= slack);
        assert!(area(&op(&d, &b, BoolOp::Intersection)) <= slack);
    }
}

/// Results are canonical, and so the same for either order of the symmetric operations and for
/// any rotation or direction of the input rings.
#[test]
fn results_are_canonical_and_independent_of_operand_order() {
    let mut rng = Rng::new(3);
    for _ in 0..200 {
        let a = region(&[star(&mut rng, 0, 0, 4000)]);
        let b = region(&[star(&mut rng, 1500, -500, 4000), star(&mut rng, -2000, 1000, 2000)]);
        for o in [BoolOp::Union, BoolOp::Intersection, BoolOp::Xor] {
            let r = op(&a, &b, o);
            assert_eq!(r, op(&b, &a, o), "{o:?}");
            r.rings().for_each(assert_canonical);
            assert_eq!(region(&r.rings().cloned().collect::<Vec<_>>()), r, "{o:?} is not stable");
        }
    }
}

#[test]
fn a_difference_cuts_a_hole_and_nested_rings_become_islands() {
    let d = op(&rect(0, 0, 100, 100), &rect(30, 30, 40, 40), BoolOp::Difference);
    assert_eq!(d.polygons().len(), 1);
    assert_eq!(d.polygons()[0].holes().len(), 1);
    assert_eq!(d.twice_area(), 2 * (100 * 100 - 40 * 40));
    let island = op(&d, &rect(40, 40, 20, 20), BoolOp::Union);
    assert_eq!(island.polygons().len(), 2);
    assert_eq!(island.twice_area(), d.twice_area() + 2 * 20 * 20);
}

#[test]
fn work_past_the_budget_is_refused_before_the_sweep() {
    // A comb of 50 teeth across a comb of 50 teeth: thousands of edge pairs could cross.
    let comb = |vertical: bool| {
        let mut pts = vec![(0, 0)];
        for t in 0..50 {
            pts.extend([(t * 20, 1000), (t * 20 + 10, 1000), (t * 20 + 10, 0)]);
        }
        let pts: Vec<(i64, i64)> = pts.into_iter().map(|(x, y)| if vertical { (x, y) } else { (y, x) }).collect();
        region(&[ring(&pts)])
    };
    let (a, b) = (comb(true), comb(false));
    let small = BooleanBudget { max_segment_pairs: 1000, ..BooleanBudget::default() };
    assert_eq!(boolean(&a, &b, BoolOp::Union, &Limits::default(), &small), Err(GeomError::TooComplex { cap: 1000 }));
    assert!(boolean(&a, &b, BoolOp::Union, &Limits::default(), &BooleanBudget::default()).is_ok());
}

/// The engine's working memory is bounded before the sweep (#271): at the bound the operation
/// runs, one byte under it it is refused, whatever the operation, for `from_loops` too; the bound
/// counts the crossings (two marks each) and grows with them.
#[test]
fn work_past_the_memory_cap_is_refused_before_the_sweep() {
    let comb = |vertical: bool| {
        let mut pts = vec![(0, 0)];
        for t in 0..50 {
            pts.extend([(t * 20, 1000), (t * 20 + 10, 1000), (t * 20 + 10, 0)]);
        }
        let pts: Vec<(i64, i64)> = pts.into_iter().map(|(x, y)| if vertical { (x, y) } else { (y, x) }).collect();
        region(&[ring(&pts)])
    };
    let (a, b) = (comb(true), comb(false));
    let bound = boolean_bound(&a, &b, &BooleanBudget::default()).unwrap();
    // 50 teeth across 50 teeth, two long edges each: about 4 crossings per pair of teeth, 2 marks
    // each (a few meet at a shared corner instead).
    assert!(bound.marks > 2 * 4 * 49 * 49, "{bound:?}");
    let apart = boolean_bound(&a, &rect(5000, 5000, 10, 10), &BooleanBudget::default()).unwrap();
    assert!(apart.marks == 0 && apart.bytes() < bound.bytes());
    for o in [BoolOp::Union, BoolOp::Intersection, BoolOp::Difference, BoolOp::Xor] {
        let at = BooleanBudget { max_bytes: bound.bytes(), ..BooleanBudget::default() };
        assert!(boolean(&a, &b, o, &Limits::default(), &at).is_ok());
        let under = BooleanBudget { max_bytes: bound.bytes() - 1, ..BooleanBudget::default() };
        assert_eq!(boolean(&a, &b, o, &Limits::default(), &under), Err(GeomError::TooMuchMemory { needed: bound.bytes(), cap: bound.bytes() - 1 }));
    }
    let loops: Vec<&Ring> = a.rings().chain(b.rings()).collect();
    let as_loops = loops_bound(&loops, &BooleanBudget::default()).unwrap();
    assert_eq!(as_loops.bytes(), bound.bytes());
    let under = BooleanBudget { max_bytes: as_loops.bytes() - 1, ..BooleanBudget::default() };
    assert!(matches!(MultiPolygon::from_loops(&loops, &Limits::default(), &under), Err(GeomError::TooMuchMemory { .. })));
    // The bound refuses as the operation does past the pair cap.
    let small = BooleanBudget { max_segment_pairs: 1000, ..BooleanBudget::default() };
    assert_eq!(boolean_bound(&a, &b, &small), Err(GeomError::TooComplex { cap: 1000 }));
}

/// Every map extent `Limits` accepts is one the engine computes: geometry at the corners of the
/// widest map combines, and the map's own extent is checked again.
#[test]
fn every_accepted_extent_fits_the_engine() {
    assert!(Limits::default().with_max_extent_mu(MAX_EXTENT_MU_CEILING + 1).is_err());
    let wide = Limits::default().with_max_extent_mu(MAX_EXTENT_MU_CEILING).unwrap();
    let m = wide.max_extent_quanta();
    assert!(m <= KERNEL_MAX);
    let corners = MultiPolygon::new([Polygon::new(Ring::new([pt(-m, -m), pt(m, -m), pt(m, m), pt(-m, m)], &wide).unwrap(), [])]);
    let u = boolean(&corners, &rect(0, 0, 1, 1), BoolOp::Union, &wide, &BooleanBudget::default()).unwrap();
    assert_eq!(u, corners);
    assert!(matches!(boolean(&corners, &rect(0, 0, 1, 1), BoolOp::Union, &Limits::default(), &BooleanBudget::default()), Err(GeomError::OutsideExtent(_))));
}

/// The vertex budget is checked by counting, before anything sized by the input is allocated:
/// a million references to one ring describe two billion vertices, whose edge boxes alone would
/// need over 64 GiB, so preparing them first would abort the test.
#[test]
fn a_huge_input_is_refused_before_anything_sized_by_it_is_allocated() {
    let ring = disc(pt(0, 0), Mu(1000.0), Mu(0.001), 4096, &Limits::default()).unwrap();
    assert!(ring.points().len() > 2000);
    let loops: Vec<&Ring> = vec![&ring; 1 << 20];
    let err = MultiPolygon::from_loops(&loops, &Limits::default(), &BooleanBudget::default());
    assert_eq!(err, Err(GeomError::TooManyVertices { cap: DEFAULT_MAX_VERTICES }));
    // Empty loops count too.
    let empty: Vec<Vec<GridPoint>> = vec![Vec::new(); 10];
    let budget = BooleanBudget { max_vertices: 9, ..BooleanBudget::default() };
    assert_eq!(MultiPolygon::from_loops(&empty, &Limits::default(), &budget), Err(GeomError::TooManyVertices { cap: 9 }));
    // And the operations: two squares are eight vertices.
    let budget = BooleanBudget { max_vertices: 7, ..BooleanBudget::default() };
    assert_eq!(boolean(&rect(0, 0, 1, 1), &rect(5, 5, 1, 1), BoolOp::Union, &Limits::default(), &budget), Err(GeomError::TooManyVertices { cap: 7 }));
}

/// Goldens: these exact vertices must come out on every target (architecture §4.3). The second
/// and third have crossings off the grid, so they pin the engine's snapping too.
#[test]
fn goldens() {
    let points = |m: &MultiPolygon| m.rings().map(|r| r.points().iter().map(|p| (p.x, p.y)).collect::<Vec<_>>()).collect::<Vec<_>>();
    let u = op(&rect(0, 0, 10, 10), &rect(5, 5, 10, 10), BoolOp::Union);
    assert_eq!(points(&u), vec![vec![(0, 0), (0, 10), (5, 10), (5, 15), (15, 15), (15, 5), (10, 5), (10, 0)]]);
    let tri = region(&[ring(&[(0, 0), (7, 3), (2, 9)])]);
    let i = op(&tri, &rect(1, 1, 5, 5), BoolOp::Intersection);
    assert_eq!(points(&i), vec![vec![(1, 1), (1, 6), (4, 6), (6, 4), (6, 3), (2, 1)]]);
    let x = op(&tri, &rect(1, 1, 5, 5), BoolOp::Xor);
    assert_eq!(
        points(&x),
        vec![
            vec![(0, 0), (1, 5), (1, 1), (2, 1)],
            vec![(1, 6), (2, 9), (4, 6)],
            vec![(2, 1), (6, 3), (6, 1)],
            vec![(4, 6), (6, 6), (6, 4)],
            vec![(6, 3), (6, 4), (7, 3)]
        ]
    );
}
