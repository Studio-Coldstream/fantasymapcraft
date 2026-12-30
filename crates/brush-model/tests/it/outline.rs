//! Outlines: spans follow their rings, and only canonical regions are read.

use fantasymapcraft_brush_model::{BrushModelError, Outline, Owner, OwnerSpan};

use crate::{id, owned, pt, span, square};

fn spans_of(o: &Outline) -> Vec<OwnerSpan> {
    o.to_spans()[0].clone()
}

#[test]
fn spans_must_follow_the_ring_edge_by_edge() {
    let region = square(0, 0, 1000);
    let base = spans_of(&owned(region.clone(), Owner::Entry(id(1))));
    let (a, b) = region.rings().next().unwrap().edges().next().unwrap();
    let along = |k: i64| pt(a.x + (b.x - a.x) * k / 10, a.y + (b.y - a.y) * k / 10);
    let with = |extra: &[OwnerSpan]| {
        let mut s = base.clone();
        s.splice(1..1, extra.iter().copied());
        Outline::new(region.clone(), vec![s])
    };
    let owner = Owner::Entry(id(2));
    assert!(with(&[span(along(3), owner, 0), span(along(7), owner, 1)]).is_ok(), "two changes of owner along one edge");

    let misaligned = [
        ("out of order", vec![span(along(7), owner, 0), span(along(3), owner, 1)]),
        ("at the edge's end", vec![span(b, owner, 0)]),
        ("repeated", vec![span(along(3), owner, 0), span(along(3), owner, 1)]),
        ("off the edge", vec![span(pt(along(5).x + 1, along(5).y + 1), owner, 0)]),
    ];
    for (what, extra) in misaligned {
        assert_eq!(with(&extra), Err(BrushModelError::SpansMisaligned), "{what}");
    }
    let mut short = base.clone();
    short.pop();
    assert_eq!(Outline::new(region.clone(), vec![short]), Err(BrushModelError::SpansMisaligned), "an edge without an owner");
    assert_eq!(Outline::new(region.clone(), vec![]), Err(BrushModelError::SpansMisaligned), "a ring without spans");
    let mut bad_t = base.clone();
    bad_t[2].interval.t = [0.5, f64::NAN];
    assert!(Outline::new(region.clone(), vec![bad_t]).is_err(), "a parameter that is not a number");
    let mut empty_t = base.clone();
    empty_t[2].interval.t = [0.5, 0.5];
    assert!(Outline::new(region, vec![empty_t]).is_err(), "a span from an empty source interval");
}

/// Over-budget lists are refused while they are read, before anything is built from them: the
/// item just past the cap is refused unread (here it is not even an item, which reading it would
/// have reported instead), and a region that is not canonical, read after, is never built.
#[test]
fn over_budget_input_is_refused_before_it_is_used() {
    use fantasymapcraft_brush_model::outline::MAX_OUTLINE_RINGS;
    use fantasymapcraft_brush_model::recipe::{MAX_CURVE_POINTS, MAX_DYNAMICS};
    use fantasymapcraft_brush_model::ribbon::MAX_KNOTS_PER_PART;
    use fantasymapcraft_brush_model::{Recipe, Ribbon};

    let over = |list: &mut serde_json::Value, item: serde_json::Value, cap: u64| {
        let mut items = vec![item; cap as usize];
        items.push(serde_json::json!("not an item"));
        *list = serde_json::Value::Array(items);
    };
    let refused_at_cap = |err: serde_json::Error| assert!(err.to_string().contains("more than"), "{err}");

    let not_canonical = r#"[{"outer":[[0,1000],[0,0],[1000,0],[1000,1000]]}]"#;
    let mut rings = vec!["[]"; MAX_OUTLINE_RINGS as usize];
    rings.push(r#""not a ring""#);
    let rings = rings.join(",");
    refused_at_cap(serde_json::from_str::<Outline>(&format!(r#"{{"spans":[{rings}],"region":{not_canonical}}}"#)).unwrap_err());

    let mut ribbon = serde_json::to_value(crate::ribbon(4)).unwrap();
    let knot = ribbon["parts"][0]["knots"][0].clone();
    over(&mut ribbon["parts"][0]["knots"], knot, MAX_KNOTS_PER_PART);
    refused_at_cap(serde_json::from_value::<Ribbon>(ribbon).unwrap_err());

    let recipe = serde_json::to_value(crate::land_fill()).unwrap();
    let map = serde_json::json!({ "input": "pressure", "output": "size", "curve": { "points": [[0.0, 0.0], [1.0, 1.0]] } });
    let mut many_maps = recipe.clone();
    over(&mut many_maps["dynamics"], map, MAX_DYNAMICS);
    refused_at_cap(serde_json::from_value::<Recipe>(many_maps).unwrap_err());
    let mut many_points = recipe;
    over(&mut many_points["hand"]["mouse"]["speed_to_pressure"]["points"], serde_json::json!([0.5, 0.5]), MAX_CURVE_POINTS);
    refused_at_cap(serde_json::from_value::<Recipe>(many_points).unwrap_err());
}

/// A polygon fill's body is held to the outline vertex budget in code as on the way in.
#[test]
fn a_fill_body_past_the_vertex_budget_is_refused() {
    use fantasymapcraft_base::{Limits, Seed};
    use fantasymapcraft_brush_model::outline::MAX_OUTLINE_VERTICES;
    use fantasymapcraft_brush_model::{Mode, PolygonEntry};
    use fantasymapcraft_geom::{MultiPolygon, Polygon, Ring};

    let limits = Limits::default();
    let triangles = MAX_OUTLINE_VERTICES as i64 / 3 + 1;
    let body = MultiPolygon::new((0..triangles).map(|i| Polygon::new(Ring::new([pt(i * 10, 0), pt(i * 10 + 5, 0), pt(i * 10, 5)], &limits).unwrap(), [])));
    let fill = PolygonEntry { id: id(3), brush: crate::brush("land.fill"), seed: Seed(1), mode: Mode::Add, body, tips: None };
    assert!(fill.validate(&limits).is_err());
    assert!(serde_json::from_str::<PolygonEntry>(&serde_json::to_string(&fill).unwrap()).is_err());
}

#[test]
fn only_canonical_regions_are_read() {
    let o = owned(square(0, 0, 1000), Owner::Entry(id(1)));
    let json = serde_json::to_value(&o).unwrap();
    assert_eq!(serde_json::from_value::<Outline>(json.clone()).unwrap(), o);
    let ring = json["region"][0]["outer"].as_array().unwrap().clone();

    // The same square written from another vertex, the other way round, or with a straight-through
    // vertex: each is the same region, but not its canonical form, so its spans would not line up.
    let mut rotated = ring.clone();
    rotated.rotate_left(1);
    let mut reversed = ring.clone();
    reversed.reverse();
    let mut straight = ring.clone();
    let mid = |k: usize| (ring[0][k].as_i64().unwrap() + ring[1][k].as_i64().unwrap()) / 2;
    straight.insert(1, serde_json::json!([mid(0), mid(1)]));
    for (what, outer) in [("rotated", rotated), ("reversed", reversed), ("straight-through", straight)] {
        let mut v = json.clone();
        v["region"][0]["outer"] = serde_json::Value::Array(outer);
        assert!(serde_json::from_value::<Outline>(v).is_err(), "{what}");
    }
    let mut far = json.clone();
    far["region"][0]["outer"][2] = serde_json::json!([1i64 << 40, 1000]);
    assert!(serde_json::from_value::<Outline>(far).is_err(), "off every map");
}

/// A long coast: one ring whose top runs `n` vertices east, 8 map units apart, at a jittered
/// height, and closes under itself, and an island far south of it; with `(at, by)` the top's
/// vertices from `at` replaced by `by`.
fn coast(n: i64, splice: Option<(i64, &[(i64, i64)])>) -> fantasymapcraft_geom::MultiPolygon {
    use fantasymapcraft_geom::{MultiPolygon, Polygon, Ring};
    const MU: i64 = 1024;
    let jitter = |i: i64| (i.wrapping_mul(7919) ^ (i >> 3)).rem_euclid(4096);
    let mut top: Vec<_> = (0..n).map(|i| pt(i * 8 * MU, 64 * MU + jitter(i))).collect();
    if let Some((at, by)) = splice {
        let new: Vec<_> = by.iter().map(|&(x, y)| pt(x, y)).collect();
        top.splice(at as usize..at as usize + 8, new);
    }
    top.extend([pt(n * 8 * MU, -64 * MU), pt(0, -64 * MU)]);
    let limits = fantasymapcraft_base::Limits::default();
    let island = Ring::new([pt(0, -4096 * MU), pt(512 * MU, -4096 * MU), pt(256 * MU, -3584 * MU)], &limits).unwrap();
    MultiPolygon::new([Polygon::new(Ring::new(top, &limits).unwrap(), []), Polygon::new(island, [])])
}

/// Every edge owned by one entry (segment numbers that do not depend on where the edge is, so a
/// splice changes no span away from it).
pub(crate) fn one_owner(region: &fantasymapcraft_geom::MultiPolygon) -> Vec<Vec<OwnerSpan>> {
    region.rings().map(|r| r.points().iter().map(|&p| span(p, Owner::Entry(id(1)), 0)).collect()).collect()
}

/// The addresses of every node `o` holds, by kind: (trees over rings, rings, trees over chunks,
/// chunks).
type Held = [std::collections::BTreeSet<usize>; 4];

fn held(o: &Outline) -> Held {
    use fantasymapcraft_brush_model::outline::{NodeVisit, OutlineNode};
    let mut out: Held = Default::default();
    o.visit_nodes(&mut |n| {
        let kind = match n {
            OutlineNode::Index(_) => None,
            OutlineNode::Rings(_) => Some(0),
            OutlineNode::Ring(_) => Some(1),
            OutlineNode::Chunks(_) => Some(2),
            OutlineNode::Chunk(_) => Some(3),
        };
        if let Some(k) = kind {
            out[k].insert(n.addr());
        }
        NodeVisit::Descend
    });
    out
}

/// The height of `o`'s tree over its rings, the greatest of its chunk trees', and the most
/// children any node has.
fn shape(o: &Outline) -> (usize, usize, usize) {
    use fantasymapcraft_brush_model::outline::{NodeVisit, OutlineNode};
    let (mut rings, mut chunks, mut widest) = (0, 0, 0);
    o.visit_nodes(&mut |n| {
        match n {
            OutlineNode::Rings(t) => (rings, widest) = (rings.max(t.height()), widest.max(t.width())),
            OutlineNode::Chunks(t) => (chunks, widest) = (chunks.max(t.height()), widest.max(t.width())),
            _ => {}
        }
        NodeVisit::Descend
    });
    (rings, chunks, widest)
}

/// The most new nodes an edit makes on one level of a tree (see `outline::chunk`'s docs: a cut
/// depends on the 5 keys before it and the one after, and blocks have 2 or more nodes but for a
/// single key between two runs, so the changed stretch of a level makes only a few new nodes
/// above it).
const NEW_PER_LEVEL: usize = 10;

/// What a splice into the longest ring of `before` made new in `after` (made with
/// `Outline::new_sharing`), against what it touched: (the positions in `after`'s longest ring of
/// the vertices it brought or whose edge it made, the position ranges of its chunks not shared,
/// the new nodes of each kind).
fn renewed(before: &Outline, after: &Outline) -> (Vec<usize>, Vec<std::ops::Range<usize>>, [usize; 4]) {
    use std::collections::BTreeSet;
    use std::sync::Arc;
    let points: BTreeSet<_> = before.rings().flat_map(|r| r.points()).collect();
    let edges: BTreeSet<_> = before.rings().flat_map(|r| r.edges()).collect();
    let ring = after.rings().max_by_key(|r| r.len()).unwrap();
    let touched = ring.edges().enumerate().filter(|(_, (a, b))| !points.contains(a) || !edges.contains(&(*a, *b))).map(|(i, _)| i).collect();
    let (old, new) = (held(before), held(after));
    let mut at = 0;
    let mut fresh = Vec::new();
    for c in ring.chunks() {
        let r = at..at + c.points().len();
        at = r.end;
        if !old[3].contains(&Arc::as_ptr(c).addr()) {
            fresh.push(r);
        }
    }
    let counts = std::array::from_fn(|k| new[k].difference(&old[k]).count());
    (touched, fresh, counts)
}

/// Every chunk `fresh` lies within one window of a touched position, and they hold at most the
/// touched span and a window on each side (never a coast-sized suffix).
fn local(what: &str, touched: &[usize], fresh: &[std::ops::Range<usize>]) {
    use fantasymapcraft_brush_model::outline::CHUNK_WINDOW;
    let (lo, hi) = (*touched.first().unwrap(), *touched.last().unwrap());
    let near = |r: &std::ops::Range<usize>| r.end + CHUNK_WINDOW > lo && r.start <= hi + CHUNK_WINDOW;
    assert!(fresh.iter().all(near), "{what}: new chunks at {fresh:?}, the splice touches {lo}..={hi}");
    let vertices: usize = fresh.iter().map(|r| r.len()).sum();
    assert!(vertices <= hi - lo + 1 + 4 * CHUNK_WINDOW, "{what}: {vertices} vertices in new chunks for {lo}..={hi} touched");
}

/// E12's chunk test (plan P1b §3.3): a splice into a long coast, made with
/// `Outline::new_sharing` from the outline before it, holds new only the chunks within a window
/// of what it touches (a vertex it brought or an edge it made), never the suffix of the coast
/// after it (as chunks of a fixed vertex count would), however many vertices it adds or takes
/// away; it makes new at most a few tree nodes per level, one ring and none of another ring, and no
/// node has more than `MAX_FANOUT` children; and the outline is the one `Outline::new` makes from the same region and spans.
#[test]
fn a_local_splice_unshares_only_the_chunks_it_touches() {
    const MU: i64 = 1024;
    let n = 20_000;
    let before_region = coast(n, None);
    let before = Outline::new(before_region.clone(), one_owner(&before_region)).unwrap();
    let more: Vec<(i64, i64)> = (0..24).map(|k| (10_000 * 8 * MU + k * MU / 3, 70 * MU + (k % 5) * 300)).collect();
    let fewer: Vec<(i64, i64)> = vec![(12_000 * 8 * MU + MU, 75 * MU)];
    for (what, splice) in [("more vertices", (10_000, more.as_slice())), ("fewer vertices", (12_000, fewer.as_slice()))] {
        let region = coast(n, Some(splice));
        let after = Outline::new_sharing(region.clone(), one_owner(&region), &before).unwrap();
        let fresh_made = Outline::new(region.clone(), one_owner(&region)).unwrap();
        assert_eq!(after, fresh_made, "{what}: sharing changes what the outline is");
        assert_eq!(serde_json::to_string(&after).unwrap(), serde_json::to_string(&fresh_made).unwrap());
        assert!(after.rings().map(|r| r.chunks().count()).max().unwrap() >= 100, "{what}: the coast is in too few chunks");
        let (touched, fresh, [rings_tree, rings, chunk_tree, _]) = renewed(&before, &after);
        local(what, &touched, &fresh);
        let (rings_height, chunks_height, widest) = shape(&after);
        assert!(widest <= fantasymapcraft_brush_model::outline::MAX_FANOUT, "{what}: a node of {widest} children");
        assert!(rings == 1 && rings_tree <= NEW_PER_LEVEL * rings_height, "{what}: {rings} new rings, {rings_tree} new nodes over them");
        assert!(chunk_tree <= NEW_PER_LEVEL * chunks_height, "{what}: {chunk_tree} new nodes of the coast's chunk tree, {chunks_height} high");
    }
}

/// P1b-O4c-b1: two versions compared through the nodes they share find exactly the rings and
/// chunks only one of them holds (what a walk of every node finds by address), lay a changed ring
/// out as its shared subtrees and its own chunks in ring order, and read a number of nodes that
/// follows what changed, not the coast: a few per level for each changed chunk.
#[test]
fn comparing_two_versions_finds_what_only_one_holds_reading_only_near_it() {
    use fantasymapcraft_brush_model::outline::{CompareWork, MAX_FANOUT, RingRun, SharedRun, TreeChildren};
    use std::collections::BTreeSet;
    use std::sync::Arc;
    const MU: i64 = 1024;
    let n = 60_000;
    let before_region = coast(n, None);
    let before = Outline::new(before_region.clone(), one_owner(&before_region)).unwrap();
    let more: Vec<(i64, i64)> = (0..24).map(|k| (30_000 * 8 * MU + k * MU / 3, 70 * MU + (k % 5) * 300)).collect();
    let region = coast(n, Some((30_000, more.as_slice())));
    let after = Outline::new_sharing(region.clone(), one_owner(&region), &before).unwrap();

    let mut same = CompareWork::default();
    assert!(before.compare(&before, &mut same).is_some_and(|c| c.same()) && same.nodes <= 2, "{same:?}");

    let mut work = CompareWork::default();
    let c = after.compare(&before, &mut work).unwrap();
    let (old, new) = (held(&before), held(&after));
    fn addrs<T>(v: &[&Arc<T>]) -> BTreeSet<usize> {
        v.iter().map(|a| Arc::as_ptr(a).addr()).collect()
    }
    let only = |k: usize, a: &[BTreeSet<usize>; 4], b: &[BTreeSet<usize>; 4]| -> BTreeSet<usize> { a[k].difference(&b[k]).copied().collect() };
    assert_eq!(addrs(c.newer_rings()), only(1, &new, &old));
    assert_eq!(addrs(c.older_rings()), only(1, &old, &new));
    assert_eq!(addrs(c.newer_chunks()), only(3, &new, &old));
    assert_eq!(addrs(c.older_chunks()), only(3, &old, &new));
    assert!(c.newer_rings().len() == 1 && !c.newer_chunks().is_empty());

    // The changed ring's runs are its chunks in order; a shared run is held by both versions.
    let ring = *c.newer_rings().first().unwrap();
    let mut runs_work = CompareWork::default();
    let runs = c.runs(ring, &mut runs_work);
    let mut laid: Vec<usize> = Vec::new();
    for r in &runs {
        match r {
            RingRun::Shared(SharedRun::Node(t)) => {
                assert!(old[2].contains(&r.addr()) && new[2].contains(&r.addr()) && c.is_shared(t));
                laid.extend(t.items().map(|x| Arc::as_ptr(x).addr()));
            }
            RingRun::Shared(SharedRun::Chunk(x)) => {
                assert!(old[3].contains(&r.addr()) && c.is_shared(x));
                laid.push(r.addr());
            }
            RingRun::Own(x) => {
                assert!(!old[3].contains(&r.addr()) && !c.is_shared(x));
                laid.push(r.addr());
            }
        }
    }
    let chunks: Vec<usize> = ring.chunk_tree().items().map(|x| Arc::as_ptr(x).addr()).collect();
    assert_eq!(laid, chunks);
    assert!(matches!(ring.chunk_tree().children(), TreeChildren::Nodes(_)));

    // What it read follows the changed chunks and the trees' heights, far under the coast's chunks.
    let (_, height, _) = shape(&after);
    let changed = c.newer_chunks().len() + c.older_chunks().len();
    let bound = 2 * MAX_FANOUT * height * (changed + 2);
    assert!(work.nodes <= bound as u64 && runs_work.nodes <= bound as u64, "{work:?} {runs_work:?}, bound {bound}");
    assert!((work.nodes as usize) * 2 < chunks.len(), "{work:?} for {} chunks", chunks.len());
}

/// P1b-O4c-b1 fix round 1: a ring both versions hold is one shared run, its whole chunk tree, read
/// no further: in a version compared with itself, and beside a ring an edit changed (where the ring
/// lies below the shared root of neither version's tree over rings, so is not one of the highest
/// shared nodes). What that reads, and what comparing a version with itself reads, does not grow
/// with the ring or the outline.
#[test]
fn a_ring_both_versions_hold_is_one_shared_run_read_no_further() {
    use fantasymapcraft_brush_model::outline::{CompareWork, RingNode, RingRun, SharedRun};
    use std::sync::Arc;
    const MU: i64 = 1024;
    // The coast with `islands` more islands in a row south of it, so that the tree over rings
    // has levels.
    let version = |n: i64, islands: i64, splice: Option<(i64, &[(i64, i64)])>, older: Option<&Outline>| {
        use fantasymapcraft_geom::{MultiPolygon, Polygon, Ring};
        let limits = fantasymapcraft_base::Limits::default();
        let row = (0..islands).map(|k| {
            let (x, y) = (k * 1024 * MU, -8192 * MU);
            Polygon::new(Ring::new([pt(x, y), pt(x + 512 * MU, y), pt(x + 256 * MU, y + 512 * MU)], &limits).unwrap(), [])
        });
        let region = MultiPolygon::new(coast(n, splice).polygons().iter().cloned().chain(row));
        match older {
            Some(o) => Outline::new_sharing(region.clone(), one_owner(&region), o).unwrap(),
            None => Outline::new(region.clone(), one_owner(&region)).unwrap(),
        }
    };
    // The one shared run of `ring`, the chunk tree held by both, and what reading it cost.
    let one_run = |c: &fantasymapcraft_brush_model::outline::Comparison<'_>, ring: &RingNode, both: [&Held; 2]| -> u64 {
        let mut work = CompareWork::default();
        let runs = c.runs(ring, &mut work);
        let [r] = runs.as_slice() else { panic!("{} runs for a ring both hold", runs.len()) };
        assert!(matches!(r, RingRun::Shared(SharedRun::Node(t)) if Arc::ptr_eq(t, ring.chunk_tree())), "{r:?}");
        assert!(both.iter().all(|h| h[2].contains(&r.addr())) && r.chunks() == ring.chunk_tree().len());
        work.nodes
    };
    let rings = |o: &Outline| -> Vec<Arc<RingNode>> { o.ring_tree().items().cloned().collect() };

    let (small, big) = (version(600, 2, None, None), version(60_000, 200, None, None));
    let mut costs = Vec::new();
    for o in [&small, &big] {
        let mut work = CompareWork::default();
        let c = o.compare(o, &mut work).unwrap();
        assert!(c.same());
        let held = held(o);
        let per_ring: Vec<u64> = rings(o).iter().map(|r| one_run(&c, r, [&held, &held])).collect();
        costs.push((work.nodes, per_ring));
    }
    let [(small_cost, small_runs), (big_cost, big_runs)] = costs.as_slice() else { unreachable!() };
    assert_eq!(small_cost, big_cost, "comparing a version with itself reads more as it grows");
    assert!(big_runs.iter().chain(small_runs).all(|w| w == &small_runs[1]), "{small_runs:?} {big_runs:?}");
    let ((small_rings, small_chunks, _), (big_rings, big_chunks, _)) = (shape(&small), shape(&big));
    assert!(big_rings > small_rings && big_chunks > small_chunks, "the larger outline is no deeper");

    // Beside an edit: every ring but the coast is untouched, and some lie below a shared node of
    // the tree over rings, so are not themselves among the highest shared nodes.
    let more: Vec<(i64, i64)> = (0..24).map(|k| (30_000 * 8 * MU + k * MU / 3, 70 * MU + (k % 5) * 300)).collect();
    let after = version(60_000, 200, Some((30_000, more.as_slice())), Some(&big));
    let mut work = CompareWork::default();
    let c = after.compare(&big, &mut work).unwrap();
    let (old, new) = (held(&big), held(&after));
    let untouched: Vec<Arc<RingNode>> = rings(&after).into_iter().filter(|r| old[1].contains(&Arc::as_ptr(r).addr())).collect();
    assert!(c.newer_rings().len() == 1 && untouched.len() + 1 == after.ring_tree().len());
    assert!(untouched.iter().any(|r| !c.is_shared(r)), "every untouched ring is one of the highest shared nodes");
    for r in &untouched {
        assert_eq!(one_run(&c, r, [&old, &new]), small_runs[1]);
    }
}

/// The old hash cut (1 in 128, before fix round 1) a test ring avoids, so that it has no content cut
/// of the old rule: only the cell (all its vertices lie in one) or the length cap could cut it.
fn old_hash_cut(x: i64, y: i64) -> bool {
    let mix = |mut z: u64| {
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };
    mix(mix(x.cast_unsigned().wrapping_add(0x9E37_79B9_7F4A_7C15)) ^ y.cast_unsigned()).is_multiple_of(128)
}

/// A ring of about `n` vertices inside one chunk cell, none on a cut of the old hash rule: a
/// jagged run east, 6 quanta apart, closed below it (so the ring, turned counter-clockwise, runs
/// it west from its east end); with one more vertex before the run's `back`th from its east end,
/// that many vertices after the ring's start.
fn one_cell_ring(n: i64, insert: Option<usize>) -> fantasymapcraft_geom::MultiPolygon {
    use fantasymapcraft_geom::{MultiPolygon, Polygon, Ring};
    let jag = |i: i64| 100_000 + (i.wrapping_mul(48_271) ^ (i >> 2)).rem_euclid(90_000);
    let mut run: Vec<_> = (0..n).map(|i| (i * 6, jag(i))).filter(|&(x, y)| !old_hash_cut(x, y)).map(|(x, y)| pt(x, y)).collect();
    if let Some(back) = insert {
        let at = run.len() - 1 - back;
        let (a, b) = (run[at], run[at + 1]);
        let p = (a.x + 3..b.x).map(|x| pt(x, 99_000 + (x % 7) * 11)).find(|p| !old_hash_cut(p.x, p.y)).unwrap();
        run.insert(at + 1, p);
    }
    let x_end = run.last().unwrap().x;
    run.extend([pt(x_end, 250_000), pt(0, 250_000)]);
    MultiPolygon::new([Polygon::new(Ring::new(run, &fantasymapcraft_base::Limits::default()).unwrap(), [])])
}

/// Fix round 1 (#145): a ring whose vertices never leave one chunk cell and never meet a content
/// cut of the old rule (the length cap alone cut it, counting from the cut before) still has cuts
/// that depend on nearby vertices only: inserting one vertex near its start renews only the
/// chunks within a window of it and a few tree nodes per level, not every chunk after it.
#[test]
fn a_ring_with_no_cell_or_hash_cut_still_renews_only_the_chunks_near_an_insert() {
    let n = 40_000;
    let region = one_cell_ring(n, None);
    let before = Outline::new(region.clone(), one_owner(&region)).unwrap();
    let region = one_cell_ring(n, Some(101));
    let after = Outline::new_sharing(region.clone(), one_owner(&region), &before).unwrap();
    assert_eq!(after, Outline::new(region.clone(), one_owner(&region)).unwrap());
    let chunks = after.rings().next().unwrap().chunks().count();
    assert!(chunks >= 64, "the ring is in {chunks} chunks");
    let (touched, fresh, [_, rings, chunk_tree, _]) = renewed(&before, &after);
    local("one insert", &touched, &fresh);
    let (_, height, _) = shape(&after);
    assert!(
        rings == 1 && chunk_tree <= NEW_PER_LEVEL * height,
        "{rings} new rings, {chunk_tree} new nodes of its chunk tree, {height} high, of {chunks} chunks"
    );
}

/// `n` triangles `(0, 0), (2i, 1), (2i, 2)` for `i` in `from..from + n`, as one region; or `n`
/// copies of the first.
pub(crate) fn fan(from: i64, n: i64, copies: bool) -> fantasymapcraft_geom::MultiPolygon {
    use fantasymapcraft_geom::{MultiPolygon, Polygon, Ring};
    let limits = fantasymapcraft_base::Limits::default();
    let triangle = |i: i64| Polygon::new(Ring::new([pt(0, 0), pt(2 * i, 1), pt(2 * i, 2)], &limits).unwrap(), []);
    MultiPolygon::new((from..from + n).map(|i| triangle(if copies { from } else { i })))
}

/// Fix round 2 (#145): rings whose first vertices are all equal (10,000 triangles sharing a corner,
/// Codex's input), and 10,000 copies of one triangle, get a ring tree whose cuts depend on nearby
/// content only: adding one ring at the front renews at most a few nodes per level, never every
/// node after it (as cutting a level every so many nodes did), no node has more than `MAX_FANOUT`
/// children, and the tree is no more than `MAX_DEPTH` high.
#[test]
fn rings_with_equal_first_vertices_or_equal_content_renew_only_a_few_tree_nodes_per_added_ring() {
    use fantasymapcraft_brush_model::outline::{MAX_DEPTH, MAX_FANOUT};
    for (what, before, after) in [("a fan", fan(2, 10_000, false), fan(1, 10_001, false)), ("copies", fan(2, 10_000, true), fan(2, 10_001, true))] {
        let before = Outline::new(before.clone(), one_owner(&before)).unwrap();
        let after = Outline::new_sharing(after.clone(), one_owner(&after), &before).unwrap();
        let (old, new) = (held(&before), held(&after));
        let renewed = new[0].difference(&old[0]).count();
        let (height, _, widest) = shape(&after);
        assert!(widest <= MAX_FANOUT && height <= MAX_DEPTH, "{what}: a node of {widest} children, {height} high");
        assert!(renewed <= NEW_PER_LEVEL * height, "{what}: {renewed} of {} ring-tree nodes new for one ring, {height} high", new[0].len());
        assert!(new[1].difference(&old[1]).count() <= 1, "{what}: more than the added ring is new");
    }
}

/// D146 (deep edits through the cells, PR 2): the vertices of the chunks whose boxes meet a
/// rectangle (`Outline::vertices_meeting`, what a deep edit's reservation reads as a step's window)
/// count every vertex inside it, and, found through the trees' boxes, only the few chunks around
/// it: on coasts of 15k and 60k vertices a window over a hundred of the top's vertices counts them
/// and at most a few chunks' more, and reads as many nodes on both; the island far south is counted
/// by a window over it, whole, and by no window over the coast.
#[test]
fn the_vertices_near_a_window_are_those_of_the_chunks_meeting_it() {
    use fantasymapcraft_brush_model::outline::{CHUNK_WINDOW, FindWork};
    use fantasymapcraft_geom::GridRect;
    const MU: i64 = 1024;
    let mut reads = Vec::new();
    for n in [15_000, 60_000] {
        let region = coast(n, None);
        let o = Outline::new(region.clone(), one_owner(&region)).unwrap();
        let inside = |r: GridRect| region.rings().flat_map(|ring| ring.points().iter().copied()).filter(|p| r.contains(*p)).count();
        let top = GridRect::new(pt(1000 * 8 * MU, 0), pt(1100 * 8 * MU, 128 * MU));
        let mut work = FindWork::default();
        let counted = o.vertices_meeting(top, &mut work);
        assert!(inside(top) > 50 && counted >= inside(top), "{n}: {counted} counted, {} inside", inside(top));
        assert!(counted <= inside(top) + 4 * CHUNK_WINDOW, "{n}: {counted} counted for {} inside", inside(top));
        reads.push(work.nodes);
        let island = GridRect::new(pt(-MU, -4097 * MU), pt(513 * MU, -3583 * MU));
        assert_eq!(o.vertices_meeting(island, &mut FindWork::default()), 3, "{n}: the island alone");
        let sea = GridRect::new(pt(0, -2048 * MU), pt(512 * MU, -1024 * MU));
        assert_eq!(o.vertices_meeting(sea, &mut FindWork::default()), 0, "{n}: open sea");
    }
    assert!(reads[1] <= reads[0] + 2 * MAX_READ_GROWTH, "the reads grew from {} to {}", reads[0], reads[1]);
}

/// What reading near a place may read more on a coast four times as long: a level of each tree.
const MAX_READ_GROWTH: u64 = 2 * fantasymapcraft_brush_model::outline::MAX_FANOUT as u64;
