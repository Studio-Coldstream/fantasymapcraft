//! Splicing an outline (plan P1b-O4a): `Outline::splice` gives the outline `Outline::new` makes of
//! the new region and spans, in every way it can be read and node for node, over ring changes of
//! every kind; it refuses an edit that does not describe a canonical outline; and its work does
//! not grow with the coast.

use std::collections::BTreeMap;
use std::sync::Arc;

use fantasymapcraft_base::{Limits, Mu};
use fantasymapcraft_brush_model::outline::{
    CarryWork, CompareWork, EditRefusal, Home, NodeVisit, OutlineCells, OutlineEdit, OutlineNode, Piece, RingEdit, RingRef, SpliceWork,
};
use fantasymapcraft_brush_model::{BrushModelError, Outline, Owner, OwnerSpan};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, MultiPolygon, Polygon, Ring, boolean, disc};

use crate::{id, pt, span, square};

const MU: i64 = 1024;

/// A comb coast: `teeth` teeth 1024 map units long, a vertex every 4 map units, one every 256 map
/// units and 128 thick, on a spine at x = −128 (over many chunk cells).
pub fn comb(teeth: i64) -> MultiPolygon {
    let jitter = |t: i64, i: i64, salt: i64| (t.wrapping_mul(7919) ^ i.wrapping_mul(104_729) ^ salt.wrapping_mul(1_299_709)).rem_euclid(2 * MU + 1) - MU;
    let mut points = Vec::new();
    for t in 0..teeth {
        for i in 0..=256 {
            points.push(pt(i * 4 * MU + jitter(t, i, 1) / 2, t * 256 * MU + jitter(t, i, 2) * 8));
        }
        for i in (0..=256).rev() {
            points.push(pt(i * 4 * MU + jitter(t, i, 3) / 2, (t * 256 + 128) * MU + jitter(t, i, 4) * 8));
        }
    }
    points.extend([pt(-128 * MU, teeth * 256 * MU), pt(-128 * MU, -64 * MU)]);
    MultiPolygon::from_loops(&[Ring::new(points, &Limits::default()).unwrap()], &Limits::default(), &BooleanBudget::default()).unwrap()
}

/// A disc of `radius` map units at `(x, y)` map units.
pub fn round(x: i64, y: i64, radius: f64) -> MultiPolygon {
    let ring = disc(pt(x * MU, y * MU), Mu(radius), Mu(0.25), 64, &Limits::default()).unwrap();
    MultiPolygon::new([Polygon::new(ring, [])])
}

/// A rectangle, in map units.
fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> MultiPolygon {
    let ring = Ring::new([pt(x0 * MU, y0 * MU), pt(x1 * MU, y0 * MU), pt(x1 * MU, y1 * MU), pt(x0 * MU, y1 * MU)], &Limits::default()).unwrap();
    MultiPolygon::new([Polygon::new(ring, [])])
}

pub fn apply(region: &MultiPolygon, body: &MultiPolygon, op: BoolOp) -> MultiPolygon {
    boolean(region, body, op, &Limits::default(), &BooleanBudget::default()).unwrap()
}

/// A segment number for an edge, from its ends.
fn segment_of(a: GridPoint, b: GridPoint) -> u32 {
    ((a.x ^ (b.y << 3) ^ (a.y << 7) ^ b.x).rem_euclid(1 << 20)) as u32
}

/// Spans for `region`: an edge `before` has keeps its spans; a new one is owned by `owner`, and
/// one in three new edges whose middle is on the grid changes owner there.
pub fn spans_for(region: &MultiPolygon, before: Option<&Outline>, owner: Owner) -> Vec<Vec<OwnerSpan>> {
    let mut kept: BTreeMap<(GridPoint, GridPoint), Vec<OwnerSpan>> = BTreeMap::new();
    if let Some(o) = before {
        for ring in o.rings() {
            for (a, b, spans) in ring.edge_spans() {
                kept.insert((a, b), spans.to_vec());
            }
        }
    }
    region
        .rings()
        .map(|r| {
            r.edges()
                .flat_map(|(a, b)| {
                    if let Some(s) = kept.get(&(a, b)) {
                        return s.clone();
                    }
                    let seg = segment_of(a, b);
                    let mid = pt((a.x + b.x) / 2, (a.y + b.y) / 2);
                    let on_grid = (a.x + b.x).rem_euclid(2) == 0 && (a.y + b.y).rem_euclid(2) == 0 && mid != a && mid != b;
                    if on_grid && seg.is_multiple_of(3) { vec![span(a, owner, seg), span(mid, Owner::Entry(id(99)), seg)] } else { vec![span(a, owner, seg)] }
                })
                .collect()
        })
        .collect()
}

/// What the outline holds, node by node, as a walk meets it: each tree node's size, width and
/// height, each ring's length and role, each chunk's points.
pub fn structure(o: &Outline) -> Vec<String> {
    let mut out = Vec::new();
    o.visit_nodes(&mut |n| {
        out.push(match n {
            OutlineNode::Index(_) => "index".to_owned(),
            OutlineNode::Rings(t) => format!("rings {} {} {}", t.len(), t.width(), t.height()),
            OutlineNode::Ring(r) => format!("ring {} {}", r.len(), r.is_outer()),
            OutlineNode::Chunks(t) => format!("chunks {} {} {}", t.len(), t.width(), t.height()),
            OutlineNode::Chunk(c) => format!("chunk {:?} {}", c.points(), c.spans().len()),
        });
        NodeVisit::Descend
    });
    out
}

/// The address of every node `o` holds.
fn addresses(o: &Outline) -> std::collections::BTreeSet<usize> {
    let mut out = std::collections::BTreeSet::new();
    o.visit_nodes(&mut |n| {
        out.insert(n.addr());
        NodeVisit::Descend
    });
    out
}

/// Splices `before` into the outline of `region` with `spans` and checks that it is the one
/// `Outline::new` makes, in every way: equality, serialized form, `Debug`, node for node. The
/// spliced outline, and the splice's work.
pub fn splice_and_check(before: &Outline, region: &MultiPolygon, spans: Vec<Vec<OwnerSpan>>, what: &str) -> (Outline, SpliceWork) {
    let expected = Outline::new(region.clone(), spans).unwrap();
    let edit = OutlineEdit::between(before, &expected);
    let (spliced, work) = before.splice(&edit).unwrap_or_else(|e| panic!("{what}: {e:?} for {edit:?}"));
    assert!(spliced == expected, "{what}: the spliced outline differs");
    assert_eq!(serde_json::to_string(&spliced).unwrap(), serde_json::to_string(&expected).unwrap(), "{what}: serialized form");
    assert_eq!(format!("{spliced:?}"), format!("{expected:?}"), "{what}: Debug");
    assert!(structure(&spliced) == structure(&expected), "{what}: the chunks and trees differ");
    assert_eq!(work.trees.fell_back, 0, "{what}: a tree was built whole");
    // It shares with the outline before it all that a build sharing what it can would.
    let shared = Outline::new_sharing(region.clone(), expected.to_spans(), before).unwrap();
    // Re-sharing stored chunks must preserve content, canonical structure and all sharing
    // available from a fresh build, across the same ring and owner changes.
    let (reshared, bytes) = expected.reshare_within(before, u64::MAX).unwrap();
    assert!(reshared == shared, "{what}: re-sharing changed the outline");
    assert_eq!(structure(&reshared), structure(&shared), "{what}: re-sharing changed the trees");
    let old_nodes = addresses(before);
    assert_eq!(
        addresses(&reshared).intersection(&old_nodes).count(),
        addresses(&shared).intersection(&old_nodes).count(),
        "{what}: re-sharing lost shared nodes"
    );
    assert!(expected.reshare_within(before, bytes - 1).is_err(), "{what}: sharing past its cap was accepted");
    let (old, by_splice, by_sharing) = (addresses(before), addresses(&spliced), addresses(&shared));
    let (new_by_splice, new_by_sharing) = (by_splice.difference(&old).count(), by_sharing.difference(&old).count());
    assert!(new_by_splice <= new_by_sharing, "{what}: {new_by_splice} new nodes by the splice, {new_by_sharing} by a sharing build");
    (spliced, work)
}

/// The edits of the test: the comb's teeth bridged (a lake), cut (an island), a far island, an
/// island in the lake, the spine notched at the ring's first vertex (its start moves), the far
/// island taken away, an island with a lake bridged to the coast (the lake moves to the coast's
/// polygon), and the lake filled; then seeded discs anywhere on the coast.
pub fn edits(seed: u64) -> Vec<(MultiPolygon, BoolOp)> {
    use BoolOp::{Difference as Remove, Union as Add};
    let mut out = vec![
        (round(600, 190, 90.0), Add),
        (rect(790, 470, 810, 690), Remove),
        (round(3000, 3000, 60.0), Add),
        (round(600, 190, 30.0), Remove),
        (round(600, 190, 12.0), Add),
        (round(-128, -64, 20.0), Remove),
        (round(3000, 3000, 80.0), Remove),
        (round(2000, 1300, 100.0), Add),
        (round(2000, 1300, 40.0), Remove),
        (rect(1000, 1280, 1910, 1320), Add),
        (round(2000, 1300, 45.0), Add),
    ];
    let mut z = seed;
    let mut next = |m: i64| {
        z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut v = z;
        v = (v ^ (v >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        v = (v ^ (v >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((v ^ (v >> 31)) % m as u64) as i64
    };
    for _ in 0..30 {
        let (x, y, r) = (next(1300) - 150, next(2000) - 100, 5 + next(120));
        out.push((round(x, y, r as f64), if next(2) == 0 { Add } else { Remove }));
    }
    out
}

/// Every edit of a comb coast, each spliced from the outline the splice before made (so splices
/// build on splices), gives the outline `Outline::new` makes: rings made, lost, split, joined and
/// turned to a new start, holes made, filled and moved to another polygon, spans changing owner
/// along an edge; on two seeds.
#[test]
fn a_spliced_outline_is_the_one_new_makes() {
    for seed in [1u64, 2] {
        let mut region = comb(8);
        let mut outline = Outline::new(region.clone(), spans_for(&region, None, Owner::Entry(id(1)))).unwrap();
        let (mut rings_seen, mut moved_holes, mut rotated) = (0usize, 0usize, 0usize);
        for (k, (body, op)) in edits(seed).into_iter().enumerate() {
            let next = apply(&region, &body, op);
            let spans = spans_for(&next, Some(&outline), Owner::Entry(id(10 + k as u64)));
            let expected = Outline::new(next.clone(), spans.clone()).unwrap();
            let edit = OutlineEdit::between(&outline, &expected);
            moved_holes += edit.moved.len();
            let first = |o: &Outline| o.rings().next().and_then(|r| r.first());
            rotated += usize::from(first(&outline) != first(&expected) && outline.ring_count() == expected.ring_count());
            let (spliced, _) = splice_and_check(&outline, &next, spans, &format!("seed {seed}, edit {k}"));
            rings_seen = rings_seen.max(spliced.ring_count());
            (region, outline) = (next, spliced);
        }
        assert!(rings_seen >= 4 && moved_holes >= 1 && rotated >= 1, "seed {seed}: {rings_seen} rings, {moved_holes} moved holes, {rotated} new starts");
    }
}

/// A square ring of side `s` at `(x, y)`, counter-clockwise (`y` down), as points.
fn square_points(x: i64, y: i64, s: i64) -> Vec<GridPoint> {
    vec![pt(x, y), pt(x, y + s), pt(x + s, y + s), pt(x + s, y)]
}

/// An edit that does not describe a canonical outline is refused, never applied: a straight-
/// through vertex, spans that do not follow the edges, a ring that turns against its role, a hole
/// left without a polygon, a piece past its ring, two equal outer rings, a ring named twice.
#[test]
fn an_edit_that_does_not_describe_a_canonical_outline_is_refused() {
    let limits = Limits::default();
    let land = Polygon::new(Ring::new(square_points(0, 0, 1000), &limits).unwrap(), [Ring::new(square_points(400, 400, 100), &limits).unwrap()]);
    let island = Polygon::new(Ring::new(square_points(5000, 0, 100), &limits).unwrap(), []);
    let region = MultiPolygon::new([land, island]);
    let owner = Owner::Entry(id(1));
    let outline = Outline::new(region.clone(), spans_for(&region, None, owner)).unwrap();
    let new_ring = |points: Vec<GridPoint>| {
        let spans: Vec<OwnerSpan> = points.iter().map(|&p| span(p, owner, 0)).collect();
        Piece::New { points, spans }
    };
    let add = |pieces: Vec<Piece>, home: Home| OutlineEdit { removed: vec![], rings: vec![RingEdit { replaces: None, home, pieces }], moved: vec![] };
    let refused = |e: &Result<_, BrushModelError>, why: EditRefusal| matches!(e, Err(BrushModelError::EditRefused { reason }) if *reason == why);
    // A third square far away is fine.
    let fine = outline.splice(&add(vec![new_ring(square_points(9000, 0, 100))], Home::Outer));
    assert!(fine.is_ok(), "{:?}", fine.err());
    let mut straight = square_points(9000, 0, 100);
    straight.insert(1, pt(9000, 50));
    assert_eq!(outline.splice(&add(vec![new_ring(straight)], Home::Outer)).map(|_| ()), Err(BrushModelError::NotCanonical), "a straight-through vertex");
    let mut misaligned = new_ring(square_points(9000, 0, 100));
    if let Piece::New { spans, .. } = &mut misaligned {
        spans[1].from = pt(9001, 101);
    }
    assert_eq!(outline.splice(&add(vec![misaligned], Home::Outer)).map(|_| ()), Err(BrushModelError::SpansMisaligned), "spans off their edges");
    let mut clockwise = square_points(9000, 0, 100);
    clockwise.reverse();
    assert!(refused(&outline.splice(&add(vec![new_ring(clockwise)], Home::Outer)), EditRefusal::WrongWinding), "an outer ring that turns clockwise");
    let lone = OutlineEdit { removed: vec![0], rings: vec![], moved: vec![] };
    assert!(refused(&outline.splice(&lone), EditRefusal::OrphanHole), "the land goes, its lake stays without a polygon");
    let past = add(vec![Piece::Old { ring: 2, from: 0, len: 5 }], Home::Outer);
    assert!(refused(&outline.splice(&past), EditRefusal::PieceTooLong), "a piece longer than its ring");
    let twin = add(vec![Piece::Old { ring: 2, from: 0, len: 4 }], Home::Outer);
    assert!(refused(&outline.splice(&twin), EditRefusal::SameRings), "a second ring equal to the island");
    let twice = OutlineEdit { removed: vec![2], rings: vec![], moved: vec![(1, Home::HoleOf(RingRef::Old(2)))] };
    assert!(refused(&outline.splice(&twice), EditRefusal::HomeGoes), "a hole moved into a ring that goes");
    let both = OutlineEdit { removed: vec![2, 2], rings: vec![], moved: vec![] };
    assert!(refused(&outline.splice(&both), EditRefusal::NamedTwice), "a ring removed twice");
    let unknown = OutlineEdit { removed: vec![3], rings: vec![], moved: vec![] };
    assert!(refused(&outline.splice(&unknown), EditRefusal::UnknownRing), "a ring the outline does not have");
    let role = OutlineEdit {
        removed: vec![],
        rings: vec![RingEdit { replaces: Some(1), home: Home::Outer, pieces: vec![new_ring(square_points(9000, 0, 100))] }],
        moved: vec![],
    };
    assert!(refused(&outline.splice(&role), EditRefusal::RoleChanged), "an outer ring in a hole's place");
    let mut lake = square_points(9020, 20, 10);
    lake.reverse();
    let not_outer = add(vec![new_ring(lake)], Home::HoleOf(RingRef::Old(1)));
    assert!(refused(&outline.splice(&not_outer), EditRefusal::HomeNotOuter), "a hole in a hole");
    let outer_moves = OutlineEdit { removed: vec![], rings: vec![], moved: vec![(2, Home::HoleOf(RingRef::Old(0)))] };
    assert!(refused(&outline.splice(&outer_moves), EditRefusal::NotAHoleMove), "an outer ring moved as a hole");
}

/// The coast of about `vertices` vertices for the work test: the comb with as many teeth.
pub fn sized(vertices: usize) -> MultiPolygon {
    comb((vertices / 514).max(4) as i64)
}

/// A splice's counters, by name.
fn splice_counters(w: &SpliceWork) -> [(&'static str, u64); 5] {
    [("vertices", w.vertices), ("chunks", w.chunks), ("tree reads", w.trees.read), ("tree nodes made", w.trees.made), ("ring steps", w.rings)]
}

/// A carry's counters, by name.
fn carry_counters(w: &CarryWork) -> [(&'static str, u64); 7] {
    [
        ("nodes", w.nodes),
        ("vertices", w.vertices),
        ("index lookups", w.index.lookups),
        ("index splicing", w.index.splicing),
        ("index maintenance", w.index.maintenance),
        ("index depth", w.index.depth),
        ("rebuilt", w.rebuilt),
    ]
}

/// §5's *flat*, per counter: for each edit, its value on the largest workload is at most 1.25 times
/// its value on the smallest, plus 64.
pub fn assert_flat<const N: usize>(what: &str, small: &[[(&'static str, u64); N]], large: &[[(&'static str, u64); N]]) {
    for (k, (s, l)) in small.iter().zip(large).enumerate() {
        for ((name, a), (_, b)) in s.iter().zip(l) {
            assert!(*b <= a + a / 4 + 64, "{what}, edit {k}: {name} {a} on the smallest, {b} on the largest ({small:?} against {large:?})");
        }
    }
}

/// The edits of the work tests: a bite out of the fourth tooth's tip, and land added beside it.
pub fn bites() -> [(MultiPolygon, BoolOp); 2] {
    [(round(1000, 3 * 256 + 64, 30.0), BoolOp::Difference), (round(700, 3 * 256 + 192, 20.0), BoolOp::Union)]
}

/// §5's locality of work for the splice: the same edits on coasts of 15k, 60k and 250k vertices
/// read and make about as much, counter by counter (§5's *flat*).
#[test]
fn the_work_of_a_splice_does_not_grow_with_the_coast() {
    let mut per_size = Vec::new();
    for vertices in [15_000usize, 60_000, 250_000] {
        let region = sized(vertices);
        let outline = Outline::new(region.clone(), spans_for(&region, None, Owner::Entry(id(1)))).unwrap();
        let mut counters = Vec::new();
        for (body, op) in bites() {
            let next = apply(&region, &body, op);
            let spans = spans_for(&next, Some(&outline), Owner::Entry(id(2)));
            let (_, work) = splice_and_check(&outline, &next, spans, &format!("{vertices} vertices"));
            counters.push(splice_counters(&work));
        }
        per_size.push(counters);
    }
    assert_flat("60k against 15k", &per_size[0], &per_size[1]);
    assert_flat("250k against 15k", &per_size[0], &per_size[2]);
}

/// A coast (the comb with a block of land on its spine) whose polygon holds `lakes` lakes, and
/// `islands` islands off it, all far from the work tests' edits.
fn with_lakes_and_islands(lakes: usize, islands: usize) -> MultiPolygon {
    let side = |k: usize| (k as f64).sqrt().ceil().max(1.0) as i64;
    let mut region = apply(&comb(4), &rect(-5000, -4000, -100, 1024), BoolOp::Union);
    let square = |x: i64, y: i64, s: i64| {
        let ring =
            Ring::new([pt(x * MU, y * MU), pt(x * MU, (y + s) * MU), pt((x + s) * MU, (y + s) * MU), pt((x + s) * MU, y * MU)], &Limits::default()).unwrap();
        Polygon::new(ring, [])
    };
    let n = side(lakes);
    let lake_bodies = MultiPolygon::new((0..lakes as i64).map(|k| square(-4800 + (k % n) * 120, -3900 + (k / n) * 120, 20)));
    region = apply(&region, &lake_bodies, BoolOp::Difference);
    let m = side(islands);
    let island_bodies = MultiPolygon::new((0..islands as i64).map(|k| square(-20_000 + (k % m) * 120, -20_000 + (k / m) * 120, 20)));
    apply(&region, &island_bodies, BoolOp::Union)
}

/// The splice's and the carry's work do not grow with the holes of the polygon an edit changes,
/// nor with the rings of the outline: the work tests' edits on a coast with 4, 64 and 1,024 lakes
/// in its polygon, and with as many islands off it, read and make about as much, counter by counter
/// (fix round 1: a replaced polygon's holes were deleted and put back one by one).
#[test]
fn the_work_of_an_edit_does_not_grow_with_the_lakes_or_islands() {
    for (what, lakes, islands) in [("lakes", true, false), ("islands", false, true)] {
        let mut splices = Vec::new();
        let mut carries = Vec::new();
        for count in [4usize, 64, 1024] {
            let region = with_lakes_and_islands(if lakes { count } else { 0 }, if islands { count } else { 0 });
            let outline = Outline::new(region.clone(), spans_for(&region, None, Owner::Entry(id(1)))).unwrap();
            assert!(outline.ring_count() > count, "{what}: {count} were made");
            let mut cells = OutlineCells::new(&outline, cell_size(), &Limits::default()).unwrap();
            let (mut s, mut c) = (Vec::new(), Vec::new());
            for (body, op) in bites() {
                let next = apply(&region, &body, op);
                let spans = spans_for(&next, Some(&outline), Owner::Entry(id(2)));
                let (spliced, work) = splice_and_check(&outline, &next, spans, &format!("{count} {what}"));
                s.push(splice_counters(&work));
                c.push(carry_counters(&cells.carry(&spliced).unwrap()));
                c.push(carry_counters(&cells.carry(&outline).unwrap()));
            }
            splices.push(s);
            carries.push(c);
        }
        // Each count against the one 16 times smaller, as §5's 250k coast is 17 times its 15k one.
        for (small, large) in [(0, 1), (1, 2)] {
            assert_flat(&format!("splice, {what}, size {large} against {small}"), &splices[small], &splices[large]);
            assert_flat(&format!("carry, {what}, size {large} against {small}"), &carries[small], &carries[large]);
        }
    }
}

/// The cells of the carried index's test: 64 map units.
fn cell_size() -> fantasymapcraft_geom::CellSize {
    fantasymapcraft_geom::CellSize::new(16).unwrap()
}

/// Checks that `cells` holds what a fresh index of its outline holds, built whole each time.
fn assert_fresh(cells: &OutlineCells, what: &str) {
    let fresh = fantasymapcraft_geom::CellIndex::build(&cells.outline().to_region(), cell_size(), &Limits::default()).unwrap();
    assert!(cells.index().contents() == fresh.contents(), "{what}: the carried index differs from a fresh one");
}

/// A cell index carried along every version of the comb's edits (each made by a splice), then back
/// to the first version step by step (undo) and forward again in one jump (redo), holds after each
/// carry what a fresh index of that version holds, and is never built whole; its bytes stay within
/// twice a fresh index's.
#[test]
fn a_carried_cell_index_equals_a_fresh_one() {
    let mut region = comb(8);
    let first = Outline::new(region.clone(), spans_for(&region, None, Owner::Entry(id(1)))).unwrap();
    let mut versions = vec![first.clone()];
    let mut cells = OutlineCells::new(&first, cell_size(), &Limits::default()).unwrap();
    for (k, (body, op)) in edits(3).into_iter().enumerate() {
        let next = apply(&region, &body, op);
        let spans = spans_for(&next, versions.last(), Owner::Entry(id(10 + k as u64)));
        let (spliced, _) = splice_and_check(versions.last().unwrap(), &next, spans, &format!("edit {k}"));
        let work = cells.carry(&spliced).unwrap();
        assert_eq!(work.rebuilt, 0, "edit {k}: built whole");
        assert_fresh(&cells, &format!("edit {k}"));
        versions.push(spliced);
        region = next;
    }
    for (k, v) in versions.iter().enumerate().rev() {
        assert_eq!(cells.carry(v).unwrap().rebuilt, 0, "undo to {k}");
        assert_fresh(&cells, &format!("undo to {k}"));
    }
    let last = versions.last().unwrap();
    assert_eq!(cells.carry(last).unwrap().rebuilt, 0, "redo all");
    assert_fresh(&cells, "redo all");
    let fresh = OutlineCells::new(last, cell_size(), &Limits::default()).unwrap();
    assert!(cells.heap_bytes() <= 2 * fresh.heap_bytes(), "{} bytes carried, {} fresh", cells.heap_bytes(), fresh.heap_bytes());
}

/// An index moved to a version holding the very region in other allocations
/// (`OutlineCells::carry_to_same`, what a deep edit hands back through its final sharing, #341)
/// describes that version and holds what a fresh index of it holds; to a version of another region
/// it is not moved, and still describes the one it did: an edit's, and one of the same rings and
/// vertex counts with one vertex moved (review of the fix, nit 3: the points are compared, not only
/// the counts).
#[test]
fn an_index_moves_to_an_equal_outline_as_it_is_and_never_to_another() {
    let region = comb(8);
    let first = Outline::new(region.clone(), spans_for(&region, None, Owner::Entry(id(1)))).unwrap();
    let mut cells = OutlineCells::new(&first, cell_size(), &Limits::default()).unwrap();
    let equal = Outline::new(region.clone(), spans_for(&region, None, Owner::Entry(id(2)))).unwrap();
    assert!(!Arc::ptr_eq(equal.shared_index(), first.shared_index()), "the versions share their allocation");
    assert!(cells.carry_to_same(&equal).unwrap(), "not moved to a version of the same region");
    assert!(Arc::ptr_eq(cells.outline().shared_index(), equal.shared_index()), "the index describes another version");
    assert_fresh(&cells, "moved to an equal version");
    let (body, op) = edits(1).remove(0);
    let next = apply(&region, &body, op);
    let edited = Outline::new(next.clone(), spans_for(&next, None, Owner::Entry(id(3)))).unwrap();
    let mut points: Vec<GridPoint> = first.rings().next().unwrap().points().collect();
    points[128].y += MU;
    let moved = MultiPolygon::from_loops(&[Ring::new(points, &Limits::default()).unwrap()], &Limits::default(), &BooleanBudget::default()).unwrap();
    let moved = Outline::new(moved.clone(), spans_for(&moved, None, Owner::Entry(id(4)))).unwrap();
    let counts = |o: &Outline| (o.polygons().len(), o.ring_count(), o.vertex_count());
    assert_eq!(counts(&moved), counts(&first), "one vertex moved changes no count");
    for (other, what) in [(&edited, "an edit"), (&moved, "one vertex moved")] {
        assert!(!cells.carry_to_same(other).unwrap(), "{what}: moved to a version of another region");
        assert!(Arc::ptr_eq(cells.outline().shared_index(), equal.shared_index()), "{what}: an index not moved describes another version");
        assert_fresh(&cells, &format!("{what}: not moved"));
    }
}

/// §5's locality of work for the carried index: the same edits on coasts of 15k, 60k and 250k
/// vertices, each carried there and back, cost the carry about as much, counter by counter (§5's
/// *flat*), and the index stays equal to a fresh one.
#[test]
fn the_work_of_carrying_the_index_does_not_grow_with_the_coast() {
    let mut per_size = Vec::new();
    for vertices in [15_000usize, 60_000, 250_000] {
        let region = sized(vertices);
        let outline = Outline::new(region.clone(), spans_for(&region, None, Owner::Entry(id(1)))).unwrap();
        let mut cells = OutlineCells::new(&outline, cell_size(), &Limits::default()).unwrap();
        let mut counters = Vec::new();
        for (body, op) in bites() {
            let next = apply(&region, &body, op);
            let spans = spans_for(&next, Some(&outline), Owner::Entry(id(2)));
            let (spliced, _) = splice_and_check(&outline, &next, spans, &format!("{vertices} vertices"));
            let there = cells.carry(&spliced).unwrap();
            assert_eq!(there.rebuilt, 0);
            counters.push(carry_counters(&there));
            // And back.
            counters.push(carry_counters(&cells.carry(&outline).unwrap()));
        }
        assert_fresh(&cells, &format!("{vertices} vertices"));
        per_size.push(counters);
    }
    assert_flat("60k against 15k", &per_size[0], &per_size[1]);
    assert_flat("250k against 15k", &per_size[0], &per_size[2]);
}

/// Seeded sequences of random boolean edits (discs, batches of discs, bars that join and cut
/// rings, bites at the coast's first vertex, everything taken away and grown again) on a coast with
/// islands and a lake, 32 seeds: each splice from the one before is what the edit asked for (the
/// region the boolean gives, with its spans) and the outline `Outline::new` makes, node for node;
/// the cell index carried along equals a fresh one, also after a jump back to an earlier version.
#[test]
fn seeded_random_boolean_edits_splice_to_what_they_ask_for() {
    use BoolOp::{Difference as Remove, Union as Add};
    let base = apply(&apply(&comb(3), &round(600, 190, 90.0), Add), &round(2000, 400, 60.0), Add);
    let base = apply(&base, &round(2000, 400, 20.0), Remove);
    for seed in 0..32u64 {
        let mut z = seed.wrapping_mul(0x2545_F491_4F6C_DD1D) ^ 0x51;
        let mut next = |m: i64| {
            z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut v = z;
            v = (v ^ (v >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            v = (v ^ (v >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            ((v ^ (v >> 31)) % m.max(1) as u64) as i64
        };
        let mut region = base.clone();
        let mut outline = Outline::new(region.clone(), spans_for(&region, None, Owner::Entry(id(1)))).unwrap();
        let mut versions = vec![outline.clone()];
        let mut cells = OutlineCells::new(&outline, cell_size(), &Limits::default()).unwrap();
        for k in 0..12 {
            let (x, y) = (next(2600) - 300, next(1200) - 200);
            let (body, op) = match next(8) {
                0 => {
                    let mut batch = round(x, y, 10.0 + next(60) as f64);
                    for _ in 0..1 + next(8) {
                        batch = apply(&batch, &round(next(2600) - 300, next(1200) - 200, 5.0 + next(40) as f64), Add);
                    }
                    (batch, if next(2) == 0 { Add } else { Remove })
                }
                1 => (rect(x, y, x + 20 + next(1500), y + 4 + next(12)), if next(2) == 0 { Add } else { Remove }),
                2 => (round(-128, -64, 10.0 + next(40) as f64), Remove),
                3 if k > 6 => (rect(-1000, -1000, 4000, 2000), Remove),
                3 => (rect(-200, -100, -100 + next(300), 1000), Add),
                _ => (round(x, y, 5.0 + next(120) as f64), if next(2) == 0 { Add } else { Remove }),
            };
            let asked = apply(&region, &body, op);
            let spans = spans_for(&asked, Some(&outline), Owner::Entry(id(10 + k as u64)));
            let what = format!("seed {seed}, edit {k}");
            let (spliced, _) = splice_and_check(&outline, &asked, spans, &what);
            assert_eq!(spliced.to_region(), asked, "{what}: not the region asked for");
            assert_eq!(cells.carry(&spliced).unwrap().rebuilt, 0, "{what}: built whole");
            assert_fresh(&cells, &what);
            versions.push(spliced.clone());
            (region, outline) = (asked, spliced);
        }
        let back = &versions[next(versions.len() as i64) as usize];
        assert_eq!(cells.carry(back).unwrap().rebuilt, 0, "seed {seed}: jump back");
        assert_fresh(&cells, &format!("seed {seed}, jump back"));
    }
}

/// Edits made at random (pieces of random rings at random places, random new vertices, random
/// homes, rings removed and moved at random) are refused, or give an outline that is canonical:
/// the one `Outline::new` makes of its own region and spans, node for node. Never a panic.
#[test]
fn a_random_edit_is_refused_or_gives_a_canonical_outline() {
    let mut region = apply(&apply(&comb(3), &round(600, 190, 90.0), BoolOp::Union), &round(3000, 300, 50.0), BoolOp::Union);
    for (body, op) in [(round(3000, 300, 20.0), BoolOp::Difference), (round(2000, 1000, 60.0), BoolOp::Union), (round(2000, 1000, 15.0), BoolOp::Difference)] {
        region = apply(&region, &body, op);
    }
    let outline = Outline::new(region.clone(), spans_for(&region, None, Owner::Entry(id(1)))).unwrap();
    let rings: Vec<usize> = outline.rings().map(|r| r.len()).collect();
    let mut z = 77u64;
    let mut next = |m: usize| {
        z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut v = z;
        v = (v ^ (v >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        v = (v ^ (v >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((v ^ (v >> 31)) % m.max(1) as u64) as usize
    };
    let (mut accepted, mut refused) = (0, 0);
    for _ in 0..3000 {
        let mut edit = OutlineEdit::default();
        for _ in 0..1 + next(2) {
            let mut pieces = Vec::new();
            for _ in 0..1 + next(3) {
                if next(2) == 0 {
                    let ring = next(rings.len() + 1);
                    let n = rings.get(ring).copied().unwrap_or(5);
                    pieces.push(Piece::Old { ring, from: next(n + 1), len: next(n + 2) });
                } else {
                    let points: Vec<GridPoint> = (0..1 + next(4)).map(|_| pt(next(4000) as i64 * MU - 500 * MU, next(4000) as i64 * MU - 500 * MU)).collect();
                    let spans = points.iter().map(|&p| span(p, Owner::Entry(id(5)), 0)).collect();
                    pieces.push(Piece::New { points, spans });
                }
            }
            let home = match next(3) {
                0 => Home::Outer,
                1 => Home::HoleOf(RingRef::Old(next(rings.len() + 1))),
                _ => Home::HoleOf(RingRef::New(next(2))),
            };
            let replaces = (next(2) == 0).then(|| next(rings.len() + 1));
            edit.rings.push(RingEdit { replaces, home, pieces });
        }
        if next(3) == 0 {
            edit.removed.push(next(rings.len() + 1));
        }
        if next(4) == 0 {
            edit.moved.push((next(rings.len() + 1), Home::HoleOf(RingRef::Old(next(rings.len() + 1)))));
        }
        match outline.splice(&edit) {
            Err(_) => refused += 1,
            Ok((o, _)) => {
                accepted += 1;
                let again = Outline::new(o.to_region(), o.to_spans()).unwrap_or_else(|e| panic!("{e:?}: not canonical: {edit:?}"));
                assert!(again == o && structure(&again) == structure(&o), "not canonical: {edit:?}");
            }
        }
    }
    assert!(accepted > 0 && refused > 0, "{accepted} accepted, {refused} refused");
}

/// Issue #161: placing the rings of an edit that cuts many islands in two reads the rings that go
/// by binary search, never by a walk along them. Two rows of `n` islands each; a bar takes the
/// middle out of every island of the first row, so `n` outer rings go and `2n` new ones are placed
/// among the `n` that stay. The ring steps grow as `n log² n`, not `n²`.
#[test]
fn the_rings_an_edit_cuts_are_placed_by_binary_search() {
    let steps = |n: i64| {
        let square = |x: i64, y: i64| Polygon::new(Ring::new(square_points(x * MU, y * MU, 20 * MU), &Limits::default()).unwrap(), []);
        let islands = MultiPolygon::new((0..n).flat_map(|k| [square(k * 40, 0), square(k * 40, 100)]));
        let region = apply(&MultiPolygon::empty(), &islands, BoolOp::Union);
        let outline = Outline::new(region.clone(), spans_for(&region, None, Owner::Entry(id(1)))).unwrap();
        let next = apply(&region, &rect(-10, 8, n * 40, 12), BoolOp::Difference);
        assert_eq!(next.polygons().len() as i64, 3 * n, "{n}: every island of the first row is cut in two");
        let spans = spans_for(&next, Some(&outline), Owner::Entry(id(2)));
        splice_and_check(&outline, &next, spans, &format!("{n} islands cut")).1.rings
    };
    let (few, many) = (steps(128), steps(1024));
    // Eight times the islands: n log² n grows about 11.4 times, n² 64 times.
    assert!(many <= 16 * few, "{many} ring steps for 1,024 islands cut, {few} for 128");
}

/// An outline holding one allocation twice (two equal rings, built whole, share one ring and its
/// chunks) cannot be compared once a splice opens the copies: `compare` gives `None`, and a
/// carried cell index falls back to reading the new version whole (built again, `rebuilt` says
/// so) and then holds what a fresh index holds. Splicing one twin away is the splice that opens
/// them; the splice itself works, as it shares by content without comparing addresses.
#[test]
fn a_splice_opening_a_duplicate_holding_outline_gives_none_and_the_carry_rebuilds() {
    let owner = Owner::Entry(id(1));
    let ring = Ring::new(square_points(0, 0, 1000), &Limits::default()).unwrap();
    let region = MultiPolygon::new([Polygon::new(ring.clone(), []), Polygon::new(ring, [])]);
    let before = Outline::new(region.clone(), spans_for(&region, None, owner)).unwrap();
    assert!(before.compare(&Outline::empty(), &mut CompareWork::default()).is_none(), "the twins alone give no comparison");
    let mut cells = OutlineCells::new(&before, cell_size(), &Limits::default()).unwrap();
    let edit = OutlineEdit { removed: vec![1], rings: vec![], moved: vec![] };
    let (after, _) = before.splice(&edit).unwrap();
    assert_eq!(after, Outline::new(square(0, 0, 1000), spans_for(&square(0, 0, 1000), None, owner)).unwrap(), "one twin went");
    assert!(after.compare(&before, &mut CompareWork::default()).is_none(), "opening the copies gives no comparison");
    assert!(before.compare(&after, &mut CompareWork::default()).is_none());
    let work = cells.carry(&after).unwrap();
    assert_eq!(work.rebuilt, 1, "the carry read the new version whole");
    assert_fresh(&cells, "after removing a twin");
}
