//! The delta between two versions of an outline (plan P1b-D3b): `Outline::delta` finds the edit
//! that splices the older version into the newer one, reading only near what differs, over ring
//! changes of every kind and in both directions (an edit and its undo); it holds as new vertices
//! only the chunks the newer version does not share; it gives `None`, never a wrong edit, where its
//! reading cannot find the edit; and its work does not grow with the coast.

use fantasymapcraft_brush_model::outline::{DeltaWork, OutlineEdit, Piece};
use fantasymapcraft_brush_model::{Outline, Owner};
use fantasymapcraft_geom::{MultiPolygon, Polygon, Ring};

use crate::splice::{apply, bites, comb, edits, sized, spans_for, structure};
use crate::{id, pt};

/// The vertices an edit carries as new ones, and its pieces of old rings.
fn carried(edit: &OutlineEdit) -> (usize, usize) {
    let pieces = edit.rings.iter().flat_map(|r| &r.pieces);
    let new = pieces.clone().map(|p| if let Piece::New { points, .. } = p { points.len() } else { 0 }).sum();
    let old = pieces.filter(|p| matches!(p, Piece::Old { .. })).count();
    (new, old)
}

/// `newer`'s delta from `older`, checked: it splices `older` into an outline equal to `newer` in
/// every way it can be read, and carries as new vertices exactly those of the chunks only `newer`
/// holds (it shares with `older` what `newer` shares). The edit and its work.
fn delta_and_check(older: &Outline, newer: &Outline, what: &str) -> (OutlineEdit, DeltaWork) {
    let mut work = DeltaWork::default();
    let edit = newer.delta(older, &mut work).unwrap_or_else(|| panic!("{what}: no delta"));
    let (spliced, _) = older.splice(&edit).unwrap_or_else(|e| panic!("{what}: {e:?}"));
    assert!(spliced == *newer, "{what}: the delta splices to another outline");
    assert_eq!(serde_json::to_string(&spliced).unwrap(), serde_json::to_string(newer).unwrap(), "{what}: serialized form");
    assert!(structure(&spliced) == structure(newer), "{what}: the chunks and trees differ");
    let mut cw = Default::default();
    let own: usize = newer.compare(older, &mut cw).unwrap().newer_chunks().iter().map(|c| c.points().len()).sum();
    assert_eq!(carried(&edit).0, own, "{what}: new vertices other than the chunks only the newer version holds");
    (edit, work)
}

/// Every edit of the splice test's comb coast (rings made, lost, split, joined, turned to a new
/// start; holes made, filled and moved to another polygon; owners changing along an edge), each
/// version made sharing what it can with the one before: its delta from the one before splices to
/// it, and so does the delta back (its undo); and versions made apart, sharing nothing, give a
/// delta of new vertices only.
#[test]
fn the_delta_between_two_versions_splices_one_into_the_other_both_ways() {
    for seed in [1u64, 2] {
        let mut region = comb(8);
        let mut outline = Outline::new(region.clone(), spans_for(&region, None, Owner::Entry(id(1)))).unwrap();
        let (mut moved, mut replaced, mut removed, mut old_pieces) = (0usize, 0usize, 0usize, 0usize);
        for (k, (body, op)) in edits(seed).into_iter().enumerate() {
            let next_region = apply(&region, &body, op);
            let next = Outline::new_sharing(next_region.clone(), spans_for(&next_region, Some(&outline), Owner::Entry(id(10 + k as u64))), &outline).unwrap();
            for (what, older, newer) in [("forward", &outline, &next), ("back", &next, &outline)] {
                let (edit, _) = delta_and_check(older, newer, &format!("seed {seed}, edit {k}, {what}"));
                moved += edit.moved.len();
                replaced += edit.rings.iter().filter(|r| r.replaces.is_some()).count();
                removed += edit.removed.len();
                old_pieces += carried(&edit).1;
            }
            (region, outline) = (next_region, next);
        }
        assert!(
            moved >= 2 && replaced >= 10 && removed >= 2 && old_pieces >= 10,
            "seed {seed}: {moved} moved, {replaced} replaced, {removed} removed, {old_pieces} old pieces"
        );
    }
    // Apart: nothing shared, so every vertex of the newer one travels.
    let (a, b) = (comb(6), apply(&comb(6), &crate::splice::round(600, 190, 90.0), fantasymapcraft_geom::BoolOp::Union));
    let older = Outline::new(a.clone(), spans_for(&a, None, Owner::Entry(id(1)))).unwrap();
    let newer = Outline::new(b.clone(), spans_for(&b, None, Owner::Entry(id(1)))).unwrap();
    let (edit, _) = delta_and_check(&older, &newer, "apart");
    assert_eq!((carried(&edit), edit.removed.len()), ((newer.vertex_count(), 0), older.ring_count()));
}

/// An unchanged hole that moves between two polygons whose outer rings did not change is not
/// found by reading near what changed (no ring changed): the delta is `None`, never an empty edit,
/// and its caller writes the outline whole. So is a delta whose versions read the same rings in
/// another order.
#[test]
fn a_change_the_delta_cannot_find_near_what_changed_gives_none() {
    let limits = fantasymapcraft_base::Limits::default();
    let square = |x: i64, y: i64, s: i64| Ring::new([pt(x, y), pt(x + s, y), pt(x + s, y + s), pt(x, y + s)], &limits).unwrap();
    let (a, c, hole) = (square(0, 0, 1 << 20), square(4 << 20, 0, 1 << 20), square(1 << 16, 1 << 16, 1 << 12));
    let first = MultiPolygon::new([Polygon::new(a.clone(), [hole.clone()]), Polygon::new(c.clone(), [])]);
    let second = MultiPolygon::new([Polygon::new(a, []), Polygon::new(c, [hole])]);
    let older = Outline::new(first.clone(), spans_for(&first, None, Owner::Entry(id(1)))).unwrap();
    let newer = Outline::new_sharing(second.clone(), spans_for(&second, Some(&older), Owner::Entry(id(1))), &older).unwrap();
    assert!(older != newer);
    let mut cw = Default::default();
    assert!(newer.compare(&older, &mut cw).unwrap().same(), "the test needs versions holding the same rings");
    assert!(newer.delta(&older, &mut DeltaWork::default()).is_none());
}

/// §5's locality for the delta: the splice test's bites on coasts of 15k, 60k and 250k vertices
/// carry about as many new vertices and old pieces, and read about as much, counter by counter
/// (§5's *flat*); and far fewer vertices than the coast has.
#[test]
fn a_deltas_size_and_work_do_not_grow_with_the_coast() {
    let mut per_size = Vec::new();
    for vertices in [15_000usize, 60_000, 250_000] {
        let region = sized(vertices);
        let outline = Outline::new(region.clone(), spans_for(&region, None, Owner::Entry(id(1)))).unwrap();
        let mut counters = Vec::new();
        for (body, op) in bites() {
            let next_region = apply(&region, &body, op);
            let next = Outline::new_sharing(next_region.clone(), spans_for(&next_region, Some(&outline), Owner::Entry(id(2))), &outline).unwrap();
            let (edit, work) = delta_and_check(&outline, &next, &format!("{vertices} vertices"));
            let (new, old) = carried(&edit);
            assert!(new * 20 < outline.vertex_count(), "{vertices}: {new} new vertices");
            counters.push([("new vertices", new as u64), ("old pieces", old as u64), ("read", work.compare.nodes), ("found", work.find.total())]);
        }
        per_size.push(counters);
    }
    crate::splice::assert_flat("60k against 15k", &per_size[0], &per_size[1]);
    crate::splice::assert_flat("250k against 15k", &per_size[0], &per_size[2]);
}
