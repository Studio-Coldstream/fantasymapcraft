//! The rolled sheet's surface (D239 RP1): each column keeps its paper's length (the paper does not
//! stretch across the roll), the flat sheet stays flat, the roll turns as asked and a looser one is
//! wider, its free ends flare open, and it is the same on every worker count and bounded on any
//! sheet.

use std::f64::consts::TAU;

use fantasymapcraft_base::{Limits, Parallel, QUANTA_PER_MU, Seed};
use fantasymapcraft_doc::{PaperParams, RollEdges, RollSurface};
use fantasymapcraft_geom::{BooleanBudget, GridPoint, GridRect, MultiPolygon};
use fantasymapcraft_paper::roll::{MAX_COLUMNS, Roll, beyond, mesh, rolls};

use crate::{InOrder, Reversed, Threads, make, page, paper};

fn surface(turns: f64, looseness: f64, flare: f64, edges: RollEdges) -> RollSurface {
    RollSurface { turns, looseness, taper: 0.0, skew: 0.3, waviness: 0.3, edges, corner_curl: 0.0, end_flare: [flare, flare], seed: Seed(5), whole_map: false }
}

const TOP_BOTTOM: RollEdges = RollEdges { top: true, bottom: true, left: false, right: false };
const TOP: RollEdges = RollEdges { top: true, bottom: false, left: false, right: false };

fn rolled(s: &RollSurface, pg: GridRect, parallel: &dyn Parallel) -> Vec<Roll> {
    let sheet = make(&paper(PaperParams { age: 0.4, edge_jaggedness: 0.3, edge_wear: 0.3, ..PaperParams::default() }, 4), pg);
    rolls(s, 0.5, pg, None, &sheet.outline, parallel)
}

/// The axis coordinate of column `j` of `roll`.
fn column(roll: &Roll, j: usize) -> f64 {
    let (a0, a1, cols) = roll.span();
    a0 + (a1 - a0) * j as f64 / (cols - 1) as f64
}

/// The highest the paper rises over the table at axis coordinate `a`.
fn height(roll: &Roll, a: f64) -> f64 {
    let (end, du) = (roll.paper_end(a), roll.sample_step());
    (0..=(end / du) as usize).map(|k| roll.p3(a, k as f64 * du)[2]).fold(0.0, f64::max)
}

#[test]
fn each_column_keeps_its_paper_length_and_the_flat_sheet_stays_flat() {
    let pg = page(0, 0, 1600, 1120);
    let made = rolled(&surface(1.2, 0.6, 0.5, TOP_BOTTOM), pg, &InOrder);
    assert_eq!(made.len(), 2, "a roll for each edge asked");
    for roll in &made {
        let (_, _, cols) = roll.span();
        let du = roll.sample_step();
        for j in (2..cols - 2).step_by(7) {
            let a = column(roll, j);
            let end = roll.paper_end(a);
            assert!(end > 0.0, "paper past the start line");
            let (mut walked, mut last) = (0.0, roll.p3(a, 0.0));
            for k in 1..=(end / du) as usize {
                let p = roll.p3(a, k as f64 * du);
                let d = [p[0] - last[0], p[1] - last[1], p[2] - last[2]];
                let step = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                assert!(step <= du * (1.0 + 1e-6), "the paper never stretches across the roll: {step} for {du}");
                walked += step;
                last = p;
                let n = roll.normal(a, k as f64 * du);
                assert!(((n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt() - 1.0).abs() < 1e-9, "a unit normal");
            }
            let length = (end / du).floor() * du;
            assert!(walked >= 0.97 * length, "nor does it shrink: {walked} of {length}");
            assert!(roll.theta(a, end) > 0.5 * TAU, "it rolls");
        }
        // The middle of the sheet lies flat, where it was.
        let q = QUANTA_PER_MU as f64;
        let mid = [800.0 * q, 560.0 * q];
        let (_, u) = roll.local(mid);
        assert!(u < 0.0, "the middle is inside the start line");
        assert_eq!(roll.point(mid), [mid[0], mid[1], 0.0], "the flat sheet stays flat");
        assert_eq!(roll.normal(0.0, -1.0), [0.0, 0.0, 1.0], "and faces up");
    }
}

#[test]
fn the_roll_turns_as_asked_and_a_looser_roll_is_wider() {
    let pg = page(0, 0, 1600, 1120);
    // The turns reached at the middle, over eight seeds: each roll varies by its seed (the onset
    // and the paper a turn takes), so the average is held to what was asked.
    let middle_turns = |turns: f64, seed: u64| {
        let s = RollSurface { seed: Seed(seed), ..surface(turns, 0.5, 0.0, TOP) };
        let [roll] = <[Roll; 1]>::try_from(rolled(&s, pg, &InOrder)).unwrap();
        let a = column(&roll, roll.span().2 / 2);
        roll.theta(a, roll.paper_end(a)) / TAU
    };
    let mut before = [0.0; 8];
    for turns in [0.4, 0.8, 1.2, 1.6] {
        let got: Vec<f64> = (1..=8).map(|seed| middle_turns(turns, seed)).collect();
        for (g, b) in got.iter().zip(&before) {
            assert!(g > b, "more turns roll further: {g} after {b}");
        }
        let mean = got.iter().sum::<f64>() / 8.0;
        assert!((0.85 * turns..1.1 * turns).contains(&mean), "{turns} turns asked, {mean} made on average");
        before.copy_from_slice(&got);
    }
    let wide = |looseness: f64| {
        let [roll] = <[Roll; 1]>::try_from(rolled(&surface(1.0, looseness, 0.0, TOP), pg, &InOrder)).unwrap();
        height(&roll, column(&roll, roll.span().2 / 2))
    };
    assert!(wide(1.0) > 1.5 * wide(0.0), "a loose roll stands higher than a hard one: {} and {}", wide(1.0), wide(0.0));
}

#[test]
fn the_free_ends_flare_open() {
    let pg = page(0, 0, 1600, 1120);
    let ends_over_middle = |flare: f64| {
        let [roll] = <[Roll; 1]>::try_from(rolled(&surface(1.0, 0.5, flare, TOP), pg, &InOrder)).unwrap();
        let cols = roll.span().2;
        let middle = height(&roll, column(&roll, cols / 2));
        (height(&roll, column(&roll, 2)) / middle, height(&roll, column(&roll, cols - 3)) / middle)
    };
    let (still, open) = (ends_over_middle(0.0), ends_over_middle(1.0));
    assert!(open.0 > still.0 * 1.15 && open.1 > still.1 * 1.15, "both ends open wider: {open:?} against {still:?}");
}

#[test]
fn the_rolls_are_the_same_on_every_worker_count_and_bounded_on_any_sheet() {
    let pg = page(-200, 300, 1400, 900);
    let all = RollEdges { top: true, bottom: true, left: true, right: true };
    let first = rolled(&surface(1.0, 0.4, 0.3, all), pg, &InOrder);
    assert_eq!(first.len(), 4);
    for parallel in [&Reversed as &dyn Parallel, &Threads(1), &Threads(8)] {
        assert_eq!(rolled(&surface(1.0, 0.4, 0.3, all), pg, parallel), first);
    }
    // A long, thin sheet rolled along its long edges and its short ones.
    let long = page(0, 0, 100_000, 1000);
    for roll in rolled(&surface(1.6, 1.0, 1.0, all), long, &Threads(8)) {
        let (_, _, cols) = roll.span();
        assert!(cols <= MAX_COLUMNS, "{cols} columns");
        let a = column(&roll, cols / 2);
        assert!(roll.theta(a, roll.paper_end(a)) > 0.5 * TAU, "it still rolls");
    }
}

#[test]
fn an_empty_or_tiny_page_or_a_degenerate_outline_gives_no_panic() {
    let s = surface(1.6, 1.0, 1.0, RollEdges { top: true, bottom: true, left: true, right: true });
    let outline = make(&paper(PaperParams::default(), 4), page(0, 0, 1000, 700)).outline;
    // A page of no size makes no rolls; a tiny one and a sliver of an outline roll without a fault.
    assert!(rolls(&s, 1.0, page(0, 0, 0, 0), None, &outline, &InOrder).is_empty());
    assert!(rolls(&s, 1.0, GridRect::new(GridPoint::new(0, 0), GridPoint::new(0, 5000)), None, &outline, &InOrder).is_empty());
    for roll in rolls(&s, 1.0, GridRect::new(GridPoint::new(0, 0), GridPoint::new(3, 3)), None, &outline, &InOrder) {
        let (a0, a1, _) = roll.span();
        assert!(a0.is_finite() && a1.is_finite() && roll.p3(0.5 * (a0 + a1), 1.0).iter().all(|v| v.is_finite()));
    }
    let sliver = MultiPolygon::from_loops(
        &[vec![GridPoint::new(0, 0), GridPoint::new(500_000, 0), GridPoint::new(500_000, 1)]],
        &Limits::default(),
        &BooleanBudget::default(),
    )
    .unwrap();
    for roll in rolls(&s, 1.0, page(0, 0, 1000, 700), None, &sliver, &InOrder) {
        let (a0, a1, _) = roll.span();
        let a = 0.5 * (a0 + a1);
        assert!(roll.p3(a, roll.paper_end(a)).iter().all(|v| v.is_finite()) && roll.normal(a, 1.0).iter().all(|v| v.is_finite()));
    }
}

/// The mesh's triangles' total area on the rolled sheet and on the flat one.
fn areas(m: &fantasymapcraft_paper::roll::RolledMesh) -> (f64, f64) {
    let (mut rolled, mut flat) = (0.0, 0.0);
    for t in &m.triangles {
        let [a, b, c] = t.map(|i| i as usize);
        let (p, q, r) = (m.positions[a], m.positions[b], m.positions[c]);
        let (u, v) = ([q[0] - p[0], q[1] - p[1], q[2] - p[2]], [r[0] - p[0], r[1] - p[1], r[2] - p[2]]);
        let x = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        rolled += 0.5 * (x[0] * x[0] + x[1] * x[1] + x[2] * x[2]).sqrt();
        let (f, g, h) = (m.flat[a], m.flat[b], m.flat[c]);
        flat += 0.5 * ((g[0] - f[0]) * (h[1] - f[1]) - (g[1] - f[1]) * (h[0] - f[0])).abs();
    }
    (rolled, flat)
}

#[test]
fn the_mesh_covers_the_sheet_and_keeps_its_area_when_rolled() {
    let pg = page(0, 0, 1600, 1120);
    let sheet = make(&paper(PaperParams { age: 0.4, edge_jaggedness: 0.3, edge_wear: 0.3, ..PaperParams::default() }, 4), pg);
    let q = QUANTA_PER_MU as f64;
    // Unrolled: flat where it was, covering the sheet but for its ragged edge's last cells.
    let flat = fantasymapcraft_paper::roll::mesh(&[], &sheet.outline, 2.0 * q, &InOrder).unwrap();
    assert!(flat.positions.iter().zip(&flat.flat).all(|(p, f)| p == &[f[0], f[1], 0.0]));
    let (_, covered) = areas(&flat);
    let whole = crate::area(&sheet.outline);
    assert!(covered <= whole && covered >= 0.97 * whole, "the cells inside cover the sheet: {covered} of {whole}");
    // With the cells its edge cuts, all of it.
    let (_, cut) = areas(&fantasymapcraft_paper::roll::RolledMesh { triangles: flat.rim.clone(), ..flat.clone() });
    assert!(covered + cut > whole && cut < 0.06 * whole, "and those along its edge the rest: {cut}");
    // No vertex past the sheet's bounds, where its picture ends.
    let bounds = sheet.outline.bounds().unwrap();
    let (lo, hi) = (bounds.min(), bounds.max());
    assert!(flat.flat.iter().all(|p| p[0] >= lo.x as f64 && p[0] <= hi.x as f64 && p[1] >= lo.y as f64 && p[1] <= hi.y as f64));
    // Rolled: the same cells, their area kept within the little the flare and taper stretch.
    let made = rolls(&surface(1.2, 0.6, 0.5, TOP_BOTTOM), 0.5, pg, None, &sheet.outline, &InOrder);
    let rolled = fantasymapcraft_paper::roll::mesh(&made, &sheet.outline, 2.0 * q, &InOrder).unwrap();
    assert_eq!((&rolled.triangles, &rolled.rim), (&flat.triangles, &flat.rim), "rolling moves the vertices, not the cells");
    let (on_roll, before) = areas(&rolled);
    assert!((on_roll / before - 1.0).abs() < 0.015, "the paper keeps its area: {on_roll} of {before}");
    let high = rolled.positions.iter().map(|p| p[2]).fold(0.0, f64::max);
    assert!(high > made[0].radius, "and stands up off the table: {high}");
    assert!(rolled.normals.iter().all(|n| ((n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt() - 1.0).abs() < 1e-9));
}

/// #809: merged, the flat sheet takes far fewer faces and the roll as many; the sheet covered is the
/// same, wound alike, and no crack opens: each side of a face is another's, or the sheet's edge as it
/// was before.
#[test]
fn the_flat_parts_cells_merge_without_a_crack() {
    use std::collections::BTreeMap;
    let pg = page(0, 0, 1600, 1120);
    let sheet = make(&paper(PaperParams { age: 0.4, edge_jaggedness: 0.3, edge_wear: 0.3, ..PaperParams::default() }, 4), pg);
    let made = rolls(&surface(1.2, 0.6, 0.5, TOP_BOTTOM), 0.5, pg, None, &sheet.outline, &InOrder);
    let fine = fantasymapcraft_paper::roll::mesh(&made, &sheet.outline, 4.0 * QUANTA_PER_MU as f64, &InOrder).unwrap();
    let merged = fantasymapcraft_paper::roll::RolledMesh { triangles: fine.merged(), ..fine.clone() };
    let flat = |t: &&[u32; 3]| t.iter().all(|&i| fine.positions[i as usize][2] == 0.0);
    let count = |m: &fantasymapcraft_paper::roll::RolledMesh| (m.triangles.iter().filter(flat).count(), m.triangles.iter().filter(|t| !flat(t)).count());
    let ((was_flat, was_rolled), (now_flat, now_rolled)) = (count(&fine), count(&merged));
    assert!(now_flat * 4 < was_flat && now_rolled == was_rolled, "{now_flat} of {was_flat} flat, {now_rolled} of {was_rolled} on the roll");
    let ((a, b), (c, d)) = (areas(&fine), areas(&merged));
    assert!((a / c - 1.0).abs() < 1e-9 && (b / d - 1.0).abs() < 1e-9, "the same area, flat and rolled");
    assert!(merged.triangles.iter().all(|t| {
        let [a, b, c] = t.map(|i| fine.flat[i as usize]);
        (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]) < 0.0
    }));
    // The sides only one face has: the sheet's own edge.
    let open = |m: &fantasymapcraft_paper::roll::RolledMesh| {
        let mut sides = BTreeMap::new();
        for t in m.triangles.iter().chain(&m.rim) {
            for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                *sides.entry((a, b)).or_insert(0) += 1;
            }
        }
        assert!(sides.values().all(|&n| n == 1), "no two faces on one side");
        sides.keys().filter(|&&(a, b)| !sides.contains_key(&(b, a))).copied().collect::<Vec<_>>()
    };
    assert_eq!(open(&merged), open(&fine));
}

#[test]
fn the_mesh_is_bounded_and_the_same_on_every_worker_count() {
    let pg = page(0, 0, 30_000, 20_000);
    let sheet = make(&paper(PaperParams { edge_jaggedness: 0.3, ..PaperParams::default() }, 4), pg);
    let made = rolls(&surface(1.0, 0.5, 0.3, TOP_BOTTOM), 0.5, pg, None, &sheet.outline, &Threads(8));
    let first = fantasymapcraft_paper::roll::mesh(&made, &sheet.outline, 1.0, &InOrder).unwrap();
    assert!(first.positions.len() <= fantasymapcraft_paper::roll::MAX_MESH_VERTICES && !first.triangles.is_empty(), "a coarser grid within the bound");
    for parallel in [&Reversed as &dyn Parallel, &Threads(8)] {
        assert_eq!(fantasymapcraft_paper::roll::mesh(&made, &sheet.outline, 1.0, parallel).as_ref(), Some(&first));
    }
    // Every triangle is wound alike on the flat sheet.
    assert!(first.triangles.iter().chain(&first.rim).all(|t| {
        let [a, b, c] = t.map(|i| first.flat[i as usize]);
        (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]) < 0.0
    }));
    // A banner a thousand times as long as it is wide still gets its mesh, coarser.
    let banner = MultiPolygon::from_loops(
        &[vec![GridPoint::new(0, 0), GridPoint::new(200_000_000, 0), GridPoint::new(200_000_000, 200_000), GridPoint::new(0, 200_000)]],
        &Limits::default(),
        &BooleanBudget::default(),
    )
    .unwrap();
    let long = fantasymapcraft_paper::roll::mesh(&[], &banner, 1.0, &InOrder).unwrap();
    assert!(long.positions.len() <= fantasymapcraft_paper::roll::MAX_MESH_VERTICES && !long.triangles.is_empty());
    assert!(
        fantasymapcraft_paper::roll::mesh(&made, &sheet.outline, 0.0, &InOrder).is_none()
            && fantasymapcraft_paper::roll::mesh(&made, &sheet.outline, f64::NAN, &InOrder).is_none()
    );
}

/// D330: however it is shaped, a roll that is more paper beyond the map covers none of it, and the map lies flat; the sheet reaches as
/// far as the roll takes, and a picture of what is said to be seen has all that stands up from the table.
#[test]
fn a_roll_beyond_the_map_covers_none_of_it() {
    let q = QUANTA_PER_MU as f64;
    let all = RollEdges { top: true, bottom: true, left: true, right: true };
    let sides = RollEdges { top: false, bottom: false, left: true, right: true };
    let shapes = [
        surface(1.2, 0.6, 0.5, TOP_BOTTOM),
        RollSurface { taper: 1.0, skew: 1.0, waviness: 1.0, ..surface(1.6, 1.0, 1.0, all) },
        RollSurface { taper: -1.0, skew: -1.0, waviness: 0.0, ..surface(0.4, 0.0, 0.0, all) },
        surface(1.6, 0.0, 0.3, sides),
        surface(0.4, 1.0, 1.0, TOP),
    ];
    assert!(beyond(&shapes[0], 0.5, page(0, 0, 1600, 1120), false).is_none(), "a map that runs into its rolls has its own page");
    for pg in [page(0, 0, 1600, 1120), page(-300, 200, 500, 2600)] {
        for (n, shape) in shapes.iter().enumerate() {
            let s = RollSurface { whole_map: true, ..shape.clone() };
            for (wear, clear, seed) in [(0.0, false, 1), (1.0, false, 2), (0.5, true, 3), (1.0, true, 4)] {
                let s = RollSurface { seed: Seed(seed), ..s.clone() };
                let what = format!("shape {n}, wear {wear}, clear {clear}, on {pg:?}");
                let b = beyond(&s, wear, pg, clear).unwrap();
                let at = |r: GridRect| [r.min().x, r.min().y, r.max().x, r.max().y].map(|v| v as f64);
                let ([x0, y0, x1, y1], [a0, b0, a1, b1], [u0, v0, u1, v1]) = (at(pg), at(b.sheet), at(b.seen));
                let larger = [b0 < y0, b1 > y1, a0 < x0, a1 > x1];
                assert_eq!(larger, [s.edges.top, s.edges.bottom, s.edges.left, s.edges.right], "larger where it rolls: {what}");
                let sheet = make(&paper(PaperParams { age: 0.4, edge_jaggedness: 0.3, edge_wear: 0.3, ..PaperParams::default() }, 4), b.sheet);
                let made = rolls(&s, wear, pg, Some(&b), &sheet.outline, &Threads(8));
                let m = mesh(&made, &sheet.outline, 8.0 * q, &Threads(8)).unwrap();
                for (p, f) in m.positions.iter().zip(&m.flat) {
                    // As it is drawn: height moves a point up and to the left.
                    let (x, y) = (p[0] - 0.2 * p[2], p[1] - 0.2 * p[2]);
                    let over = p[2] > 0.0 && x > x0 && x < x1 && y > y0 && y < y1;
                    assert!(!over, "{what}: {p:?} is drawn over the map");
                    assert!(x >= u0 && x <= u1 && y >= v0 && y <= v1, "{what}: {p:?} is not in the picture {:?}", b.seen);
                    if f[0] > x0 && f[0] < x1 && f[1] > y0 && f[1] < y1 {
                        assert_eq!(*p, [f[0], f[1], 0.0], "{what}: the map lies flat");
                    }
                }
                for roll in &made {
                    let a = column(roll, roll.span().2 / 2);
                    assert!(roll.theta(a, roll.paper_end(a)) > 0.8 * s.turns * TAU, "{what}: there is paper for its turns");
                }
            }
        }
    }
}
