//! A cell index changed with its region by the edges that changed (`CellIndex::replace`, plan
//! P1b-O4a): it holds what a fresh index of the new region holds, and a change that does not fit
//! is refused with the index as it was.

use std::collections::{BTreeMap, BTreeSet};

use fantasymapcraft_base::Limits;
use fantasymapcraft_geom::index::Stretch;
use fantasymapcraft_geom::{BoolOp, BooleanBudget, CellIndex, CellSize, GeomError, GridPoint, MultiPolygon, boolean};

use crate::restricted::torture;
use crate::{Rng, region, star};

type Edge = (GridPoint, GridPoint);

/// Each ring's edges, in order.
fn ring_edges(m: &MultiPolygon) -> Vec<Vec<Edge>> {
    m.rings().map(|r| r.edges().collect()).collect()
}

/// The change from `old` to `new` as `replace` takes it, read from both regions whole: the edges
/// of `old` that `new` lacks, and every run of `new`'s edges that are new or whose neighbours
/// changed, between the unchanged edges around it (a ring with none is a closed stretch).
pub fn change(old: &MultiPolygon, new: &MultiPolygon) -> (Vec<Edge>, Vec<Stretch>) {
    let mut around: BTreeMap<Edge, (Edge, Edge)> = BTreeMap::new();
    for ring in ring_edges(old) {
        let n = ring.len();
        for (k, &e) in ring.iter().enumerate() {
            around.insert(e, (ring[(k + n - 1) % n], ring[(k + 1) % n]));
        }
    }
    let new_edges: BTreeSet<Edge> = ring_edges(new).into_iter().flatten().collect();
    let removed = around.keys().filter(|e| !new_edges.contains(e)).copied().collect();
    let mut stretches = Vec::new();
    for ring in ring_edges(new) {
        let n = ring.len();
        let changed: Vec<bool> = (0..n).map(|k| around.get(&ring[k]) != Some(&(ring[(k + n - 1) % n], ring[(k + 1) % n]))).collect();
        let Some(start) = (0..n).find(|&k| !changed[k]) else {
            stretches.push(Stretch::Closed(ring.iter().map(|e| e.0).collect()));
            continue;
        };
        let mut k = start;
        while k < start + n {
            if !changed[(k + 1) % n] {
                k += 1;
                continue;
            }
            // `k` is unchanged and the next is not: a stretch from it to the next unchanged edge.
            let mut points = vec![ring[k % n].0, ring[k % n].1];
            let mut j = k + 1;
            while changed[j % n] {
                points.push(ring[j % n].1);
                j += 1;
            }
            points.push(ring[j % n].1);
            stretches.push(Stretch::Open(points));
            k = j;
        }
    }
    (removed, stretches)
}

fn whole(a: &MultiPolygon, b: &MultiPolygon, op: BoolOp) -> MultiPolygon {
    boolean(a, b, op, &Limits::default(), &BooleanBudget::default()).unwrap()
}

/// Carries `index` from `old` to `new` and checks it holds what a fresh index of `new` holds, its
/// rings linked as `new`'s are, and that it tells whether `new` is as the pairing rule leaves it
/// as a fresh build tells. The work of the change.
fn carry(index: &mut CellIndex, old: &MultiPolygon, new: &MultiPolygon, what: &str) -> u64 {
    let (removed, stretches) = change(old, new);
    let (work, paired) = index.replace_telling(&removed, &stretches, &Limits::default()).unwrap_or_else(|e| panic!("{what}: {e:?}"));
    let (fresh, fresh_paired) = CellIndex::build_telling(new, index.size(), &Limits::default()).unwrap();
    assert_eq!(paired, fresh_paired, "{what}: whether the new region is paired");
    assert!(index.contents() == fresh.contents(), "{what}: the carried index differs from a fresh one");
    assert_eq!(&index.region(&Limits::default()).unwrap(), new, "{what}: the carried index's rings");
    work.total()
}

/// On the K1 torture's regions and edits (touching points, long edges, holes, rings made and
/// lost), and over sequences of edits on one index, the carried index equals a fresh one.
#[test]
fn a_carried_index_equals_a_fresh_one() {
    for seed in 0..120 {
        let case = torture(seed, 0, 0);
        let new = whole(&case.a, &case.b, case.op);
        let mut index = CellIndex::build(&case.a, CellSize::new(case.log2).unwrap(), &Limits::default()).unwrap();
        carry(&mut index, &case.a, &new, &format!("seed {seed}"));
        // And back: an undo is a change like any other.
        carry(&mut index, &new, &case.a, &format!("seed {seed}, back"));
    }
    for seed in 0..20 {
        let mut rng = Rng::new(7000 + seed);
        let mut a = MultiPolygon::empty();
        let mut index = CellIndex::build(&a, CellSize::new(rng.int(5, 10) as u32).unwrap(), &Limits::default()).unwrap();
        for step in 0..15 {
            let (x, y) = (rng.int(-2000, 2000), rng.int(-2000, 2000));
            let b = region(&[star(&mut rng, x, y, 1500)]);
            let next = whole(&a, &b, if step % 3 == 2 { BoolOp::Difference } else { BoolOp::Union });
            carry(&mut index, &a, &next, &format!("sequence {seed}, step {step}"));
            a = next;
        }
    }
}

/// A change whose edges are not held, or that leaves a held edge without a neighbour, is refused
/// and the index is as it was.
#[test]
fn a_change_that_does_not_fit_is_refused_with_the_index_as_it_was() {
    let case = torture(4, 0, 0);
    let new = whole(&case.a, &case.b, case.op);
    let (removed, stretches) = change(&case.a, &new);
    assert!(!removed.is_empty() && !stretches.is_empty(), "the case changes the region");
    let mut index = CellIndex::build(&case.a, CellSize::new(case.log2).unwrap(), &Limits::default()).unwrap();
    let before = index.contents();
    let far = (GridPoint::new(9_999_999, 9_999_999), GridPoint::new(9_999_999, 9_999_998));
    let wrong: [(&str, Vec<Edge>, Vec<Stretch>); 4] = [
        ("an edge that is not held", [removed.clone(), vec![far]].concat(), stretches.clone()),
        ("an edge named twice", [removed.clone(), removed[..1].to_vec()].concat(), stretches.clone()),
        ("edges taken away with nothing in their place", removed.clone(), vec![]),
        ("a stretch too short", removed.clone(), [stretches.clone(), vec![Stretch::Open(vec![far.0, far.1])]].concat()),
    ];
    for (what, removed, stretches) in wrong {
        assert_eq!(index.replace(&removed, &stretches, &Limits::default()), Err(GeomError::Mismatch), "{what}");
        assert!(index.contents() == before, "{what}: the index changed");
    }
}

/// Twice the signed area of the ring through `p` (positive for an outer ring).
fn twice(p: &[GridPoint]) -> i128 {
    p.iter().zip(p.iter().cycle().skip(1)).map(|(a, b)| i128::from(b.x) * i128::from(a.y) - i128::from(a.x) * i128::from(b.y)).sum()
}

/// The polygon of `edge`'s ring in `region`, by its place among the polygons.
fn polygon_of(region: &MultiPolygon, edge: Edge) -> Option<usize> {
    region.polygons().iter().position(|p| std::iter::once(p.outer()).chain(p.holes()).any(|r| r.edges().any(|e| e == edge)))
}

/// A restricted edit (plan P1b-O4b) says what it changed as the region's own geometry: the change
/// takes a fresh index of the old region to the edited one, and its undo takes the edited index
/// back to the old one, both equal to fresh indexes; and the face it reports outside each new hole
/// wholly in the window is bounded by a ring of the polygon that holds the hole. On the K1 case
/// list at every offset and on the torture.
#[test]
fn a_restricted_edit_tells_its_change_and_how_to_take_it_back() {
    use crate::restricted::{EXPANSION, cases, offsets};
    use fantasymapcraft_geom::{Face, restricted_edit};
    let mut all = Vec::new();
    for (ox, oy) in [(0, 0), (1, 2), (2, 1), (3, 3)] {
        all.extend(cases(8, offsets(256)[ox], offsets(256)[oy]));
        all.extend((0..60).map(|seed| torture(seed, offsets(1 << 10)[ox], offsets(1 << 10)[oy])));
    }
    let (mut edits, mut holes) = (0, 0);
    for case in all {
        let what = format!("{}: {}", case.group, case.name);
        let size = CellSize::new(case.log2).unwrap();
        let old = CellIndex::build(&case.a, size, &Limits::default()).unwrap();
        let mut index = old.clone();
        let edit = match restricted_edit(&mut index, &case.b, case.op, EXPANSION, &Limits::default(), &BooleanBudget::default()) {
            Ok(edit) => edit,
            // Refused as the restricted boolean refuses; never because its change could not be read.
            Err(e) => {
                assert_ne!(e, GeomError::Mismatch, "{what}: the change could not be read");
                continue;
            }
        };
        edits += 1;
        let new = whole(&case.a, &case.b, case.op);
        let fresh_new = CellIndex::build(&new, size, &Limits::default()).unwrap();
        assert!(index.contents() == fresh_new.contents(), "{what}: the edited index");
        let mut replayed = old.clone();
        replayed.replace(&edit.change.removed, &edit.change.stretches, &Limits::default()).unwrap_or_else(|e| panic!("{what}: the change: {e:?}"));
        assert!(replayed.contents() == fresh_new.contents(), "{what}: the change replayed on the old index");
        assert_eq!(edit.change.is_identity(&edit.undo), case.a == new, "{what}: whether anything changed");
        index.replace(&edit.undo.removed, &edit.undo.stretches, &Limits::default()).unwrap_or_else(|e| panic!("{what}: the undo: {e:?}"));
        assert!(index.contents() == old.contents(), "{what}: the undo");
        let closed_holes = edit.change.stretches.iter().filter(|s| matches!(s, Stretch::Closed(p) if twice(p) < 0)).count();
        assert_eq!(edit.faces.len(), closed_holes, "{what}: a face for every new hole wholly in the window");
        for (&k, face) in &edit.faces {
            let Some(Stretch::Closed(points)) = edit.change.stretches.get(k) else { panic!("{what}: a face of an open stretch") };
            let edge = (points[0], points[1 % points.len()]);
            holes += 1;
            match *face {
                Face::Edge(a, b) => assert_eq!(polygon_of(&new, (a, b)), polygon_of(&new, edge), "{what}: the face around a new hole"),
                Face::Outside => panic!("{what}: a hole outside every ring"),
            }
        }
    }
    // Edits one after another on one index, whose slots are taken back and given out again.
    for seed in 0..20 {
        let mut rng = Rng::new(9100 + seed);
        let size = CellSize::new(rng.int(5, 10) as u32).unwrap();
        let mut a = MultiPolygon::empty();
        let mut index = CellIndex::build(&a, size, &Limits::default()).unwrap();
        for step in 0..15 {
            let (x, y) = (rng.int(-2000, 2000), rng.int(-2000, 2000));
            let b = region(&[star(&mut rng, x, y, 1500)]);
            let op = if step % 3 == 2 { BoolOp::Difference } else { BoolOp::Union };
            let what = format!("sequence {seed}, step {step}");
            let before = index.clone();
            let edit = match restricted_edit(&mut index, &b, op, EXPANSION, &Limits::default(), &BooleanBudget::default()) {
                Ok(edit) => edit,
                Err(e) => {
                    assert_ne!(e, GeomError::Mismatch, "{what}: the change could not be read");
                    a = whole(&a, &b, op);
                    index = CellIndex::build(&a, size, &Limits::default()).unwrap();
                    continue;
                }
            };
            edits += 1;
            let next = whole(&a, &b, op);
            assert!(index.contents() == CellIndex::build(&next, size, &Limits::default()).unwrap().contents(), "{what}: the edited index");
            let mut replayed = before.clone();
            replayed.replace(&edit.change.removed, &edit.change.stretches, &Limits::default()).unwrap_or_else(|e| panic!("{what}: the change: {e:?}"));
            assert!(replayed.contents() == index.contents(), "{what}: the change replayed");
            let mut undone = index.clone();
            undone.replace(&edit.undo.removed, &edit.undo.stretches, &Limits::default()).unwrap_or_else(|e| panic!("{what}: the undo: {e:?}"));
            assert!(undone.contents() == before.contents(), "{what}: the undo");
            a = next;
        }
    }
    println!("{edits} edits, {holes} new holes");
    assert!(edits > 600 && holes > 20, "{edits} edits, {holes} new holes");
}

/// Review of #167, P2-1: a ring that passes its smallest point twice (a pinch at its lowest-left
/// vertex), which a restricted edit takes and gives back unchanged, reads as unchanged: its change
/// and its undo name it by one canonical rotation, whichever slot each walk started from. Points
/// from the review's probe (seed 140, entry 22), in quanta, each `y` less 65,536 (a cell corner).
pub fn pinched_at_its_least_point() -> (MultiPolygon, MultiPolygon) {
    let shift = |v: &[(i64, i64)]| v.iter().map(|&(x, y)| (x, y - 65_536)).collect::<Vec<_>>();
    let outer = shift(&[
        (-8, -7),
        (-8, 5),
        (-7, 5),
        (-8, 6),
        (-6, 5),
        (-6, 0),
        (-5, 0),
        (-3, 7),
        (-2, 6),
        (-1, 7),
        (-1, 5),
        (-2, 5),
        (1, 2),
        (1, 5),
        (3, 5),
        (3, 9),
        (10, 9),
        (10, 1),
        (7, 1),
        (7, -1),
        (6, -7),
        (5, -5),
        (0, -1),
        (-1, -1),
        (-4, -3),
        (-4, -4),
        (-8, -7),
        (-7, -4),
        (-7, -3),
    ]);
    let land = region(&[crate::ring(&outer)]);
    let body = region(&[crate::ring(&shift(&[(7, -3), (13, -3), (13, -1), (7, -1)]))]);
    (land, body)
}

#[test]
fn a_ring_pinched_at_its_least_point_given_back_unchanged_is_unchanged() {
    use crate::restricted::EXPANSION;
    use fantasymapcraft_geom::restricted_edit;
    let (land, body) = pinched_at_its_least_point();
    assert_eq!(whole(&land, &body, BoolOp::Difference), land, "the body takes nothing away");
    let mut index = CellIndex::build(&land, CellSize::new(16).unwrap(), &Limits::default()).unwrap();
    let edit = restricted_edit(&mut index, &body, BoolOp::Difference, EXPANSION, &Limits::default(), &BooleanBudget::default()).unwrap();
    assert!(edit.change.is_identity(&edit.undo), "an unchanged ring reads as changed: {:?} against {:?}", edit.change.stretches, edit.undo.stretches);
}

/// Codex's verify of #167: an index carried to a region that is not as the pairing rule leaves it
/// says so, from the points the change touched: two holes meeting at a vertex of each, and a lake
/// whose corner touches the coast inside one of its edges (the coast has no vertex there), each
/// stored as two rings and carried there from their paired form (one ring), and back; and a coast
/// whose edge is moved onto a lake's corner, the lake unchanged (found as a vertex inside a new
/// edge).
#[test]
fn a_carry_to_a_region_the_pairing_rule_would_join_tells_so() {
    use fantasymapcraft_geom::{Polygon, Ring};
    let limits = Limits::default();
    let size = CellSize::new(12).unwrap();
    let ring = |v: &[(i64, i64)]| Ring::new(v.iter().map(|&(x, y)| GridPoint::new(x, y)), &limits).unwrap();
    let outer = |bottom: i64| ring(&[(-5000, bottom), (15_000, bottom), (15_000, 5000), (-5000, 5000)]);
    let lake = || ring(&[(0, -5000), (-1000, -3000), (1000, -3000)]);
    let paired_form = |m: &MultiPolygon| CellIndex::build(m, size, &limits).unwrap().region(&limits).unwrap();
    let holes = MultiPolygon::new([Polygon::new(outer(-5000), [ring(&[(0, 0), (-3000, 0), (-3000, -1000)]), ring(&[(0, 0), (3000, -1000), (3000, 0)])])]);
    let touching = MultiPolygon::new([Polygon::new(outer(-5000), [lake()])]);
    let cases = [
        ("holes meeting at a vertex", paired_form(&holes), holes),
        ("a lake touching the coast inside an edge", paired_form(&touching), touching.clone()),
        ("a coast moved onto a lake's corner", MultiPolygon::new([Polygon::new(outer(-6000), [lake()])]), touching),
    ];
    for (what, paired, unpaired) in cases {
        assert!(!CellIndex::build_telling(&unpaired, size, &limits).unwrap().1, "{what}: the build pairs the stored form");
        assert!(CellIndex::build_telling(&paired, size, &limits).unwrap().1, "{what}: the form carried from is paired");
        let mut index = CellIndex::build(&paired, size, &limits).unwrap();
        let (removed, stretches) = change(&paired, &unpaired);
        let (_, told) = index.replace_telling(&removed, &stretches, &limits).unwrap();
        assert!(!told, "{what}: carried to the stored form");
        let (removed, stretches) = change(&unpaired, &paired);
        let (_, told) = index.replace_telling(&removed, &stretches, &limits).unwrap();
        assert!(told, "{what}: carried back");
    }
}
