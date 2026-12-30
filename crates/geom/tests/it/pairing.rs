//! The pairing rule at a point where a region's boundary touches itself (P1b-O1b): every boolean
//! pairs the edges there by the edges at that point alone, so the rings do not depend on the order
//! of the input, on how many rings meet there, or on geometry far away.

use fantasymapcraft_base::Limits;
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, MultiPolygon, Ring, boolean};

use crate::restricted::{Outcome, compare};
use crate::{pt, rect, region, ring};

fn op(a: &MultiPolygon, b: &MultiPolygon, op: BoolOp) -> MultiPolygon {
    boolean(a, b, op, &Limits::default(), &BooleanBudget::default()).unwrap()
}

/// Whether `p` lies strictly inside the edge `a → b`.
fn within(a: GridPoint, b: GridPoint, p: GridPoint) -> bool {
    let (ex, ey, wx, wy) = (b.x - a.x, b.y - a.y, p.x - a.x, p.y - a.y);
    let t = ex as i128 * wx as i128 + ey as i128 * wy as i128;
    ex as i128 * wy as i128 == ey as i128 * wx as i128 && t > 0 && t < ex as i128 * ex as i128 + ey as i128 * ey as i128
}

/// Each pass of a ring through `at`: the vertices before and after it, or the ends of the edge it
/// passes straight along (canonical rings keep no straight-through vertex), sorted.
fn passes_of(r: &Ring, at: GridPoint) -> Vec<(GridPoint, GridPoint)> {
    let p = r.points();
    let n = p.len();
    let mut found: Vec<(GridPoint, GridPoint)> = (0..n).filter(|&i| p[i] == at).map(|i| (p[(i + n - 1) % n], p[(i + 1) % n])).collect();
    found.extend(r.edges().filter(|&(a, b)| within(a, b, at)));
    found
}

fn passes(m: &MultiPolygon, at: GridPoint) -> Vec<(GridPoint, GridPoint)> {
    let mut found: Vec<(GridPoint, GridPoint)> = m.rings().flat_map(|r| passes_of(r, at)).collect();
    found.sort();
    found
}

/// The rings that pass `at`.
fn rings_through(m: &MultiPolygon, at: GridPoint) -> usize {
    m.rings().filter(|r| !passes_of(r, at).is_empty()).count()
}

/// Three islands that meet at the origin.
fn three_islands() -> Vec<Ring> {
    vec![ring(&[(0, 0), (1000, 0), (1000, 500)]), ring(&[(0, 0), (-500, 1000), (-1000, 1000)]), ring(&[(0, 0), (-500, -1000), (500, -1000)])]
}

/// A square of land and three lakes that meet at the origin: the square first, then the lakes.
fn three_lakes() -> Vec<Ring> {
    vec![
        ring(&[(-5000, -5000), (5000, -5000), (5000, 5000), (-5000, 5000)]),
        ring(&[(0, 0), (-3000, 1000), (-3000, -1000)]),
        ring(&[(0, 0), (3000, -1000), (3000, 1000)]),
        ring(&[(0, 0), (1000, 3000), (-1000, 3000)]),
    ]
}

/// The region of a case: its first ring's land less the others' (each made from its loops).
fn land_of(rings: &[Ring], lakes: bool) -> MultiPolygon {
    if lakes { op(&region(&rings[..1]), &region(&rings[1..]), BoolOp::Difference) } else { region(rings) }
}

/// Every order of `items`.
fn permutations<T: Clone>(items: &[T]) -> Vec<Vec<T>> {
    if items.len() <= 1 {
        return vec![items.to_vec()];
    }
    let mut out = Vec::new();
    for i in 0..items.len() {
        let mut rest = items.to_vec();
        let first = rest.remove(i);
        for mut tail in permutations(&rest) {
            tail.insert(0, first.clone());
            out.push(tail);
        }
    }
    out
}

/// The rings that meet at a point are the same whatever order the loops are given in and wherever
/// each loop starts, so whatever order the engine meets the edges at the point in.
#[test]
fn a_touching_point_is_paired_the_same_whatever_the_order_of_the_input() {
    for (rings, lakes) in [(three_islands(), false), (three_lakes(), true)] {
        let reference = land_of(&rings, lakes);
        let (fixed, moved) = if lakes { (1, &rings[1..]) } else { (0, &rings[..]) };
        for order in permutations(moved) {
            for shift in 0..3 {
                let loops: Vec<Vec<GridPoint>> = order
                    .iter()
                    .enumerate()
                    .map(|(k, r)| {
                        let mut points = r.points().to_vec();
                        let n = points.len();
                        points.rotate_left((shift + k) % n);
                        points
                    })
                    .collect();
                let them = MultiPolygon::from_loops(&loops, &Limits::default(), &BooleanBudget::default()).unwrap();
                let got = if lakes { op(&region(&rings[..fixed]), &them, BoolOp::Difference) } else { them };
                assert_eq!(got, reference, "loops in order {order:?}, starts shifted by {shift}");
            }
        }
        // A union made in either order, and with its operands split otherwise.
        let (first, rest) = (region(&rings[..1]), region(&rings[1..]));
        assert_eq!(op(&first, &rest, BoolOp::Union), op(&rest, &first, BoolOp::Union));
    }
}

/// Where more than two rings meet, each wedge of land keeps its two edges together: three islands
/// that meet at a point stay three rings, and three lakes that meet at a point are one ring that
/// passes it three times (the land between two lakes joins their shores).
#[test]
fn more_than_two_rings_meet_at_one_point() {
    let origin = pt(0, 0);
    let islands = region(&three_islands());
    assert_eq!((islands.polygons().len(), rings_through(&islands, origin), passes(&islands, origin).len()), (3, 3, 3));
    let lakes = land_of(&three_lakes(), true);
    assert_eq!((lakes.polygons().len(), rings_through(&lakes, origin), passes(&lakes, origin).len()), (1, 1, 3));
    assert_eq!(lakes.rings().count(), 2, "the coast, and the lakes as one ring");
}

/// Nesting four deep (an island in a lake of an island in a lake of the land), each ring touching
/// the one around it at a point, one of them in the middle of a straight edge: edits far from
/// every touching point, among them a channel that turns the outer lake's shore into coast, pair
/// none of those points otherwise, and the restricted path gives the whole-ring result.
#[test]
fn nesting_keeps_its_pairing_under_far_edits() {
    let poly = |points: &[(i64, i64)]| region(&[ring(points)]);
    let land = rect(-4000, -4000, 8000, 8000);
    let lake = rect(-3000, -3000, 6000, 6000);
    let island = poly(&[(3000, 0), (0, 2500), (-2500, 0), (0, -2500)]);
    let inner_lake = poly(&[(-2500, 0), (-500, -700), (-500, 700)]);
    let inner_island = poly(&[(-500, 0), (-1200, 200), (-1200, -200)]);
    let a = op(&op(&op(&op(&land, &lake, BoolOp::Difference), &island, BoolOp::Union), &inner_lake, BoolOp::Difference), &inner_island, BoolOp::Union);
    let touching = [pt(3000, 0), pt(-2500, 0), pt(-500, 0)];
    for at in touching {
        assert_eq!(passes(&a, at).len(), 2, "the boundary passes {at:?} twice");
    }
    let edits = [
        (rect(20_000, 20_000, 1000, 1000), BoolOp::Union),
        (rect(-2900, -4500, 100, 1600), BoolOp::Difference),
        (rect(3500, 3500, 100, 100), BoolOp::Difference),
        (rect(-2900, 2800, 5800, 100), BoolOp::Union),
    ];
    for (edit, o) in &edits {
        let after = op(&a, edit, *o);
        assert_ne!(after, a);
        for at in touching {
            assert_eq!(passes(&after, at), passes(&a, at), "{o:?} of {:?} re-paired {at:?}", edit.bounds());
        }
        for log2 in [6, 8, 10] {
            assert_eq!(compare(&a, edit, *o, log2, 1), Outcome::Equal, "{o:?} of {:?}, cells of 2^{log2}", edit.bounds());
        }
    }
}

/// Review of #152, final verify: an island in a lake that touches all four of the lake's corners.
/// Every vertex of the lake lies on the island, so the lake's place is decided by the middle of
/// one of its edges: it is a hole of the land, never of the island (the island's own area would be
/// less than nothing). In every orientation and at several offsets, made by difference and union,
/// by xor, and from loops.
#[test]
fn a_hole_whose_vertices_all_lie_on_an_island_stays_in_the_land() {
    let limits = Limits::default();
    let land = [(-5000, -5000), (5000, -5000), (5000, 5000), (-5000, 5000)];
    let lake = [(0, 0), (1000, 0), (1000, 1000), (0, 1000)];
    let island = [(0, 0), (500, 100), (1000, 0), (900, 500), (1000, 1000), (500, 900), (0, 1000), (100, 500)];
    for turn in 0..8 {
        for offset in [0, 37, 1000, -4321] {
            let moved = |points: &[(i64, i64)]| -> Ring {
                let at = points.iter().map(|&(x, y)| {
                    let (x, y) = if turn & 1 == 1 { (y, x) } else { (x, y) };
                    let (x, y) = (if turn & 2 == 2 { -x } else { x }, if turn & 4 == 4 { -y } else { y });
                    pt(x + offset, y - offset)
                });
                Ring::new(at, &limits).unwrap()
            };
            let one = |r: Ring| MultiPolygon::new([fantasymapcraft_geom::Polygon::new(r, [])]);
            let (l, w, i) = (one(moved(&land)), one(moved(&lake)), one(moved(&island)));
            let loops = [
                moved(&land).with_winding(fantasymapcraft_geom::Winding::CounterClockwise),
                moved(&lake).with_winding(fantasymapcraft_geom::Winding::Clockwise),
                moved(&island).with_winding(fantasymapcraft_geom::Winding::CounterClockwise),
            ];
            let made = [
                ("difference, union", op(&op(&l, &w, BoolOp::Difference), &i, BoolOp::Union)),
                ("xor", op(&op(&l, &w, BoolOp::Xor), &i, BoolOp::Xor)),
                ("loops", MultiPolygon::from_loops(&loops, &limits, &BooleanBudget::default()).unwrap()),
            ];
            for (how, m) in made {
                let far = op(&m, &rect(offset - 4000, -offset - 4000, 100, 100), BoolOp::Difference);
                for (when, m) in [("made", m), ("after a far edit", far)] {
                    let here = format!("turn {turn}, offset {offset}, {how}, {when}");
                    assert!(m.polygons().iter().all(|p| p.twice_area() > 0), "{here}: a polygon with less than no area");
                    let mut holes: Vec<usize> = m.polygons().iter().map(|p| p.holes().len()).collect();
                    holes.sort_unstable();
                    assert_eq!(holes.last(), Some(&holes.iter().sum::<usize>()), "{here}: every hole is the land's");
                    let largest = m.polygons().iter().max_by_key(|p| p.outer().twice_area()).unwrap();
                    assert!(largest.holes().iter().any(|h| h.points().len() == 4), "{here}: the lake is a hole of the land");
                }
            }
        }
    }
}

/// A continent with a detailed coast and many lakes, and one more lake whose island touches its
/// shore at a point (where the rule pairs otherwise than the engine): the lakes stay in the
/// continent without being tested against its long coast, so the boolean is never refused for the
/// work of placing them, here or after a far edit.
#[test]
fn a_continent_with_many_lakes_and_a_touching_island_is_regrouped_within_the_budget() {
    for (v, lakes) in [(250_000, 14), (100_000, 40)] {
        let w = 4_000_000;
        let mut coast: Vec<(i64, i64)> = (0..v).map(|i| (i * w / v, -(i % 2) * 50)).collect();
        coast.extend([(w, 0), (w, w), (0, w)]);
        let land = region(&[ring(&coast)]);
        let holes: Vec<Ring> = (0..lakes)
            .map(|j| {
                let (x, y) = (100_000 + (j % 20) * 150_000, 100_000 + (j / 20) * 150_000);
                ring(&[(x, y), (x + 10_000, y), (x + 10_000, y + 10_000), (x, y + 10_000)])
            })
            .collect();
        let base = op(&land, &region(&holes), BoolOp::Difference);
        for (k, (lx, ly)) in [(2_000_000, 3_000_000), (2_040_000, 3_000_000)].into_iter().enumerate() {
            let lake = rect(lx, ly, 20_000, 20_000);
            // An island touching the lake's west shore at its middle, or at its corner.
            let island = if k == 0 {
                region(&[ring(&[(lx, ly + 10_000), (lx + 10_000, ly + 5_000), (lx + 10_000, ly + 15_000)])])
            } else {
                region(&[ring(&[(lx, ly), (lx + 10_000, ly + 3_000), (lx + 3_000, ly + 10_000)])])
            };
            let with = op(&op(&base, &lake, BoolOp::Difference), &island, BoolOp::Union);
            let after = op(&with, &rect(5_000_000, 2_000_000, 20_000, 20_000), BoolOp::Union);
            for m in [with, after] {
                let continent = m.polygons().iter().max_by_key(|p| p.outer().twice_area()).unwrap();
                assert_eq!(continent.holes().len() as i64, lakes + 1, "{v} vertices, {lakes} lakes, island {k}");
                assert!(m.polygons().iter().all(|p| p.twice_area() > 0));
            }
        }
    }
}
