use super::*;
use fantasymapcraft_base::canon::canon_sin_cos;
use fantasymapcraft_base::limits::MAX_EXTENT_MU_CEILING;
use fantasymapcraft_base::{Explain, Limits, ObjectId, QUANTA_PER_MU};
use fantasymapcraft_doc::{Bookkeeping, CoreKind, LayerTarget, Payload, Realm};
use fantasymapcraft_engine::{ParamType, ToolError};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridPoint, MultiPolygon, boolean};
use fantasymapcraft_tools::realm::DrawRealm;
use fantasymapcraft_tools::realm::cut;
use std::collections::BTreeSet;

fn realm(s: &Session, raw: u64) -> (String, Realm) {
    let o = s.map().unwrap().object(ObjectId::from_raw(raw).unwrap()).unwrap();
    match o.payload() {
        Payload::Realm(r) => (o.name().to_owned(), r.clone()),
        other => panic!("not a realm: {other:?}"),
    }
}

/// Every realm id of the map.
fn realms(s: &Session) -> Vec<u64> {
    let map = s.map().unwrap();
    let core = map.layer(CoreKind::WorldRealms).unwrap();
    core.nodes.iter().flat_map(|n| n.objects()).filter(|&&id| matches!(map.object(id).unwrap().payload(), Payload::Realm(_))).map(|id| id.raw()).collect()
}

fn draw(r: &Registry, s: &mut Session, params: Value) -> u64 {
    call(r, s, "realm.draw", params).unwrap().value["ids"]["object"].as_u64().unwrap()
}

/// The widest limits a map may have, as a cut's frame may reach.
fn widest() -> Limits {
    Limits::default().with_max_extent_mu(MAX_EXTENT_MU_CEILING).unwrap()
}

fn op(a: &MultiPolygon, b: &MultiPolygon, op: BoolOp) -> MultiPolygon {
    boolean(a, b, op, &widest(), &BooleanBudget::default()).unwrap()
}

/// Asserts what makes a split exact: two parts with no area in common that make up the intent
/// noded at the cut, which is under a quantum from the intent, and one border shared edge for edge.
fn assert_exact(intent: &MultiPolygon, halves: &cut::Halves, what: &str) {
    assert!(!halves.left.is_empty() && !halves.right.is_empty(), "{what}: a part is empty");
    assert!(op(&halves.left, &halves.right, BoolOp::Intersection).is_empty(), "{what}: the parts overlap");
    assert_eq!(op(&halves.left, &halves.right, BoolOp::Union), halves.noded, "{what}: the parts do not make up the noded intent");
    // Noding moves the outline by under a quantum where the cut crosses it.
    let moved = op(&halves.noded, intent, BoolOp::Xor).twice_area();
    let perimeter: f64 = intent
        .rings()
        .flat_map(|r| r.edges())
        .map(|(a, b)| {
            let (dx, dy) = ((a.x - b.x) as f64, (a.y - b.y) as f64);
            (dx * dx + dy * dy).sqrt()
        })
        .sum();
    assert!((moved as f64) <= 2.0 * perimeter, "{what}: noding moved the outline by more than a quantum");
    // The shared border: the same edges in both, run in opposite directions.
    let left = border(&halves.left, &halves.noded);
    let right: BTreeSet<_> = border(&halves.right, &halves.noded).into_iter().map(|(a, b)| (b, a)).collect();
    assert!(!left.is_empty(), "{what}: no shared border");
    assert_eq!(left, right, "{what}: the parts' borders differ");
}

/// Whether `p` lies on the segment `u`–`w`.
fn on_edge(u: GridPoint, w: GridPoint, p: GridPoint) -> bool {
    let cross =
        (i128::from(w.x) - i128::from(u.x)) * (i128::from(p.y) - i128::from(u.y)) - (i128::from(w.y) - i128::from(u.y)) * (i128::from(p.x) - i128::from(u.x));
    cross == 0 && u.x.min(w.x) <= p.x && p.x <= u.x.max(w.x) && u.y.min(w.y) <= p.y && p.y <= u.y.max(w.y)
}

/// The edges of `region` that do not run along an edge of `whole` (the cut's), as directed pairs,
/// vertex for vertex: two parts share their border exactly when these match.
fn border(region: &MultiPolygon, whole: &MultiPolygon) -> BTreeSet<(GridPoint, GridPoint)> {
    region.rings().flat_map(|r| r.edges()).filter(|&(a, b)| !whole.rings().flat_map(|r| r.edges()).any(|(u, w)| on_edge(u, w, a) && on_edge(u, w, b))).collect()
}

/// SplitMix64, for seeded shapes.
struct Stream(u64);
impl Stream {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    /// An integer in `lo..hi`.
    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next() % (hi - lo) as u64) as i64
    }
}

/// A star-shaped ring round `(cx, cy)` in quanta, its corners at odd places off the grid lines.
fn star(st: &mut Stream, cx: i64, cy: i64, corners: usize) -> Vec<GridPoint> {
    (0..corners)
        .map(|k| {
            let (sin, cos) = canon_sin_cos((k as f64 + st.range(0, 400) as f64 / 1000.0) / corners as f64);
            let radius = st.range(40_000, 100_000) as f64;
            GridPoint::new(cx + (radius * cos) as i64 + st.range(0, 997), cy + (radius * sin) as i64 + st.range(0, 991))
        })
        .collect()
}

#[test]
fn a_split_shares_one_border_exactly() {
    let limits = widest();
    let budget = BooleanBudget::default();
    let mut st = Stream(0x5711_7000);
    let mut split = 0;
    for case in 0..200 {
        // A star, sometimes with a hole or an island beside it, and a cut across it through its
        // middle at a random angle, sometimes bent once inside, sometimes ending inside it.
        let (cx, cy) = (st.range(-1_000_000, 1_000_000), st.range(-1_000_000, 1_000_000));
        let corners = st.range(5, 40) as usize;
        let mut loops = vec![star(&mut st, cx, cy, corners)];
        if case % 3 == 1 {
            let mut hole = star(&mut st, cx, cy, 7).into_iter().map(|p| GridPoint::new(cx + (p.x - cx) / 4, cy + (p.y - cy) / 4)).collect::<Vec<_>>();
            hole.reverse();
            loops.push(hole);
        }
        if case % 3 == 2 {
            loops.push(star(&mut st, cx + 300_000, cy, 6));
        }
        let intent = MultiPolygon::from_loops(&loops, &limits, &budget).unwrap();
        let (sin, cos) = canon_sin_cos(st.range(0, 1000) as f64 / 1000.0);
        let reach = if case % 4 == 3 { 20_000.0 } else { 150_000.0 };
        let (dx, dy) = ((cos * reach) as i64, (sin * reach) as i64);
        let mut line = vec![GridPoint::new(cx - dx + st.range(0, 13), cy - dy + st.range(0, 17)), GridPoint::new(cx + dx, cy + dy)];
        if case % 2 == 0 {
            line.insert(1, GridPoint::new(cx + st.range(-9_000, 9_000), cy + st.range(-9_000, 9_000)));
        }
        let Ok(halves) = cut::split(&intent, &line, 1, &budget) else { continue };
        split += 1;
        assert_exact(&intent, &halves, &format!("case {case}"));
    }
    assert!(split > 150, "only {split} of 200 seeded cuts divided their realm");

    // The hard places, in quanta: a square, a slanted triangle, a square with a hole, a square at
    // the widest coordinate a map may have (the frame cannot reach past it).
    let p = |x: i64, y: i64| GridPoint::new(x, y);
    let square = vec![p(0, 0), p(10_000, 0), p(10_000, 10_000), p(0, 10_000)];
    let slanted = vec![p(0, 0), p(10_007, 3_001), p(2_999, 9_013)];
    let hole = vec![p(3_000, 3_000), p(3_000, 7_000), p(7_000, 7_000), p(7_000, 3_000)];
    let c = limits.max_extent_quanta();
    let edge = vec![p(c - 10_000, c - 10_000), p(c, c - 10_000), p(c, c), p(c - 10_000, c)];
    type Case = (&'static str, Vec<Vec<GridPoint>>, Vec<GridPoint>);
    let cases: [Case; 9] = [
        ("through two vertices", vec![square.clone()], vec![p(-100, -100), p(5_000, 5_000)]),
        ("through a vertex and across an edge", vec![slanted.clone()], vec![p(-1_000, -1_000), p(5_000, 5_000)]),
        ("out through a corner", vec![square.clone()], vec![p(5_000, -100), p(5_000, 5_000), p(10_000, 10_000)]),
        ("crossing one edge twice", vec![square.clone()], vec![p(2_000, -500), p(3_000, 4_000), p(4_000, -500)]),
        ("within a quantum of a corner", vec![slanted.clone()], vec![p(10_006, -100), p(10_006, 6_000)]),
        ("across a hole", vec![square.clone(), hole], vec![p(-100, 2_000), p(10_100, 8_101)]),
        ("ends inside", vec![slanted], vec![p(3_000, 2_000), p(4_000, 5_000)]),
        ("at the widest coordinate", vec![edge.clone()], vec![p(c - 7_000, c - 8_000), p(c - 3_000, c - 1_000)]),
        ("along the widest coordinate's corner", vec![edge], vec![p(c - 5_000, c - 5_000), p(c - 1, c - 1)]),
    ];
    for (what, loops, line) in cases {
        let intent = MultiPolygon::from_loops(&loops, &limits, &budget).unwrap();
        let halves = cut::split(&intent, &line, 1, &budget).unwrap_or_else(|e| panic!("{what}: {}", e.message().english()));
        assert_exact(&intent, &halves, what);
    }
    // A corner that only touches the cut (a notch's tip on it) would be a corner of one part and
    // not of the other, whose border runs straight through it: refused by name.
    let notch = vec![p(0, 0), p(100, 0), p(100, 100), p(60, 100), p(50, 50), p(40, 100), p(0, 100)];
    let notch = MultiPolygon::from_loops(&[notch], &limits, &budget).unwrap();
    let refused = cut::split(&notch, &[p(-10, 50), p(110, 50)], 1, &budget).unwrap_err();
    assert!(refused.message().english().contains("only touches it"), "{}", refused.message().english());
    // Cuts aimed exactly through a corner of a star: every one accepted is exact, and corners that
    // only touch the cut are among those refused.
    let (mut exact, mut touching) = (0, 0);
    for case in 0..300 {
        let (cx, cy) = (st.range(-1_000_000, 1_000_000), st.range(-1_000_000, 1_000_000));
        let corners = st.range(5, 30) as usize;
        let ring = star(&mut st, cx, cy, corners);
        let at = ring[st.range(0, ring.len() as i64) as usize];
        let intent = MultiPolygon::from_loops(&[ring], &limits, &budget).unwrap();
        let (sin, cos) = canon_sin_cos(st.range(0, 1000) as f64 / 1000.0);
        let (dx, dy) = ((cos * 1_000.0) as i64, (sin * 1_000.0) as i64);
        let line = [GridPoint::new(at.x - 300 * dx, at.y - 300 * dy), at, GridPoint::new(at.x + 300 * dx, at.y + 300 * dy)];
        match cut::split(&intent, &line, 1, &budget) {
            Ok(halves) => {
                assert_exact(&intent, &halves, &format!("aimed case {case}"));
                exact += 1;
            }
            Err(e) => touching += usize::from(e.message().english().contains("only touches it")),
        }
    }
    assert!(exact > 100 && touching > 0, "{exact} exact, {touching} refused at a touching corner, of 300 aimed cuts");

    // Through the command: a square realm and a slanted cut give two realms whose intents meet
    // along the same edges and together are the square exactly (its edges hold the crossings).
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    let square = draw(&r, &mut s, json!({"name":"Avalon","colour":"realm_2","rings":[[[0,0],[100,0],[100,100],[0,100]]]}));
    let whole = realm(&s, square).1.intent;
    let done = call(&r, &mut s, "realm.split", json!({"id":square,"cut":[[-10,37.3],[45.1,52.7],[113.3,60.9]],"name":"Lyonesse"})).unwrap();
    // Drawn since LI3: not reported as undrawn.
    assert!(!done.notices.iter().any(|m| m.english().contains("not drawn")), "{:?}", done.notices);
    let new = done.value["new"].as_u64().unwrap();
    assert_eq!(realms(&s).len(), 2);
    let ((kept_name, kept), (new_name, other)) = (realm(&s, square), realm(&s, new));
    assert_eq!((kept_name.as_str(), new_name.as_str()), ("Avalon", "Lyonesse"));
    assert!(kept.intent.twice_area() >= other.intent.twice_area(), "the realm did not keep the larger part");
    assert_ne!(kept.colour, other.colour, "the new realm took the same colour");
    assert_eq!(op(&kept.intent, &other.intent, BoolOp::Union), whole);
    let b: BTreeSet<_> = border(&other.intent, &whole).into_iter().map(|(a, b)| (b, a)).collect();
    assert_eq!(border(&kept.intent, &whole), b);
}

#[test]
fn a_cut_may_start_and_end_inside_the_realm() {
    // An island, and a realm drawn loosely over it, well out to sea: a cut from shore to shore ends
    // in the sea, inside the realm's shape but outside what it shows (D101).
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    fill(&mut s, json!([[[20, 20], [80, 20], [80, 80], [20, 80]]]));
    let kingdom = draw(&r, &mut s, json!({"name":"Avalon","colour":"realm_2","rings":[[[0,0],[100,0],[100,100],[0,100]]]}));
    let whole = realm(&s, kingdom).1.intent;
    let new = call(&r, &mut s, "realm.split", json!({"id":kingdom,"cut":[[10,30.3],[90,61.7]]})).unwrap().value["new"].as_u64().unwrap();
    let (kept, other) = (realm(&s, kingdom).1.intent, realm(&s, new).1.intent);
    assert_eq!(op(&kept, &other, BoolOp::Union), whole, "the parts do not make up the realm");
    assert!(op(&kept, &other, BoolOp::Intersection).is_empty(), "the parts overlap");
    let b: BTreeSet<_> = border(&other, &whole).into_iter().map(|(a, b)| (b, a)).collect();
    assert_eq!(border(&kept, &whole), b, "the parts' borders differ");
    // A realm drawn to the map's edge, where no cut can end outside it, can be cut.
    let edge = 1_000_000;
    let world = draw(&r, &mut s, json!({"name":"Everything","colour":"realm_3","rings":[[[-edge,-edge],[edge,-edge],[edge,edge],[-edge,edge]]]}));
    let new = call(&r, &mut s, "realm.split", json!({"id":world,"cut":[[-10,-500],[10,500]]})).unwrap().value["new"].as_u64().unwrap();
    assert!(!realm(&s, new).1.intent.is_empty() && !realm(&s, world).1.intent.is_empty());
}

#[test]
fn a_cut_with_its_ends_inside_slanted_edges_is_exact() {
    // An inside end's continuation meets a slanted edge between grid points: that contact is
    // rounded once, and the cut ends there. Reported case (quanta), then seeded triangles and
    // stars with both ends of the cut inside.
    let limits = widest();
    let budget = BooleanBudget::default();
    let p = |x: i64, y: i64| GridPoint::new(x, y);
    let triangle = MultiPolygon::from_loops(&[vec![p(0, 0), p(102_407, 31_747), p(29_701, 92_171)]], &limits, &budget).unwrap();
    let halves = cut::split(&triangle, &[p(30_206, 32_888), p(54_648, 27_408)], 1, &budget).unwrap_or_else(|e| panic!("{}", e.message().english()));
    assert_exact(&triangle, &halves, "the reported triangle");
    let mut st = Stream(0x1D_E4D5);
    let (mut exact, mut refused) = (0, Vec::new());
    for case in 0..400 {
        let (cx, cy) = (st.range(-1_000_000, 1_000_000), st.range(-1_000_000, 1_000_000));
        let ring = if case % 2 == 0 {
            vec![
                p(cx + st.range(-90_000, -40_000), cy + st.range(-90_000, -40_000)),
                p(cx + st.range(40_000, 90_000), cy + st.range(-30_000, 30_000)),
                p(cx + st.range(-30_000, 30_000), cy + st.range(40_000, 90_000)),
            ]
        } else {
            let corners = st.range(5, 30) as usize;
            star(&mut st, cx, cy, corners)
        };
        let intent = MultiPolygon::from_loops(&[ring], &limits, &budget).unwrap();
        // Both ends near the middle; those with an end outside are left out.
        let line = [p(cx + st.range(-15_000, 15_000), cy + st.range(-15_000, 15_000)), p(cx + st.range(-15_000, 15_000), cy + st.range(-15_000, 15_000))];
        let inside = |q: GridPoint| cut::spot(&intent, i128::from(q.x), i128::from(q.y), 1) == cut::Spot::Inside;
        if line[0] == line[1] || !line.iter().all(|&q| inside(q)) {
            continue;
        }
        match cut::split(&intent, &line, 1, &budget) {
            Ok(halves) => {
                assert_exact(&intent, &halves, &format!("inside case {case}"));
                exact += 1;
            }
            Err(e) => refused.push(format!("case {case}: {}", e.message().english())),
        }
    }
    // Only a cut passing within a quantum or two of a corner may be refused, and that is rare.
    assert!(refused.iter().all(|r| r.contains("too close to a corner") || r.contains("only touches it")), "{refused:?}");
    assert!(refused.len() <= 4 && exact > 300, "{exact} exact, {} refused: {refused:?}", refused.len());
}

#[test]
fn a_cut_divides_a_realm_only_where_it_is_drawn() {
    // D101 refined: an end inside is continued only until it leaves the realm; one outside may not
    // be continued into it; a cut drawn wholly outside does not cut it.
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    let square = draw(&r, &mut s, json!({"name":"Square","colour":"realm_1","rings":[[[0,0],[100,0],[100,100],[0,100]]]}));
    // A C round a bay open to the right: arms y 0–30 and 70–100, joined at x 0–30.
    let c = draw(&r, &mut s, json!({"name":"Crescent","colour":"realm_2","rings":[[[200,0],[300,0],[300,30],[230,30],[230,70],[300,70],[300,100],[200,100]]]}));
    let before = hash(&s);
    for (id, cut, says) in [
        (square, json!([[150, 50], [200, 50]]), "farther out"),
        (square, json!([[150, 150], [200, 160]]), "does not cross"),
        (c, json!([[260, 40], [260, 20]]), "farther out"),
        (c, json!([[250, 50], [260, 50]]), "farther out"),
    ] {
        let refused = call(&r, &mut s, "realm.split", json!({"id":id,"cut":cut})).unwrap_err();
        assert!(refused.message().english().contains(says), "{cut}: {}", refused.message().english());
        assert_eq!(hash(&s), before);
    }
    // Across the lower arm from below, ending inside it: the continuation stops at the bay, the
    // upper arm is untouched, and each realm is in one part.
    let whole = realm(&s, c).1.intent;
    let done = call(&r, &mut s, "realm.split", json!({"id":c,"cut":[[260,-10],[260,20]]})).unwrap();
    let new = done.value["new"].as_u64().unwrap();
    let (kept, tip) = (realm(&s, c).1.intent, realm(&s, new).1.intent);
    assert_eq!(op(&kept, &tip, BoolOp::Union), whole);
    assert_eq!((kept.polygons().len(), tip.polygons().len()), (1, 1), "the cut reached the other arm");
    let upper = MultiPolygon::from_loops(
        &[[
            GridPoint::from_mu(fantasymapcraft_base::Mu(230.0), fantasymapcraft_base::Mu(70.0)).unwrap(),
            GridPoint::from_mu(fantasymapcraft_base::Mu(300.0), fantasymapcraft_base::Mu(70.0)).unwrap(),
            GridPoint::from_mu(fantasymapcraft_base::Mu(300.0), fantasymapcraft_base::Mu(100.0)).unwrap(),
            GridPoint::from_mu(fantasymapcraft_base::Mu(230.0), fantasymapcraft_base::Mu(100.0)).unwrap(),
        ]],
        &widest(),
        &BooleanBudget::default(),
    )
    .unwrap();
    assert!(op(&upper, &kept, BoolOp::Difference).is_empty(), "the upper arm left the realm");
    assert!(!done.notices.iter().any(|m| m.english().contains("separate parts")));
}

#[test]
fn provinces_nest_at_most_64_deep() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    let ring = json!([[[0, 0], [10, 0], [10, 10]]]);
    // A chain of provinces: the 64th below the top is allowed, one more is refused by name.
    let mut chain = vec![draw(&r, &mut s, json!({"name":"Top","colour":"realm_1","rings":ring}))];
    for _ in 0..64 {
        let parent = *chain.last().unwrap();
        chain.push(draw(&r, &mut s, json!({"name":"Province","colour":"realm_2","parent":parent,"rings":ring})));
    }
    let before = hash(&s);
    let refused = call(&r, &mut s, "realm.draw", json!({"name":"Deeper","colour":"realm_3","parent":chain[64],"rings":ring})).unwrap_err();
    assert!(refused.message().english().contains("64 deep"), "{}", refused.message().english());
    assert_eq!(hash(&s), before);
    // The deepest merges with a realm apart: no loop, and nothing nests deeper.
    let apart = draw(&r, &mut s, json!({"name":"Apart","colour":"realm_4","rings":[[[50,50],[60,50],[60,60]]]}));
    call(&r, &mut s, "realm.merge", json!({"realm":chain[64],"with":apart})).unwrap();
    // Folding the top of one chain into the bottom of another would nest its provinces too deep:
    // refused by name, not as a loop.
    let other = draw(&r, &mut s, json!({"name":"Other","colour":"realm_5","rings":ring}));
    let mut below = vec![other];
    for _ in 0..5 {
        let parent = *below.last().unwrap();
        below.push(draw(&r, &mut s, json!({"name":"Below","colour":"realm_6","parent":parent,"rings":ring})));
    }
    let before = hash(&s);
    let refused = call(&r, &mut s, "realm.merge", json!({"realm":chain[60],"with":other})).unwrap_err();
    assert!(refused.message().english().contains("64 deep"), "{}", refused.message().english());
    assert_eq!(hash(&s), before);
    call(&r, &mut s, "realm.merge", json!({"realm":chain[1],"with":other})).unwrap();
    assert_eq!(realm(&s, below[1]).1.parent, Some(ObjectId::from_raw(chain[1]).unwrap()));
}

#[test]
fn realm_commands_are_each_one_undo_step() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    let a = draw(&r, &mut s, json!({"name":"North","colour":"realm_1","rings":[[[0,0],[100,0],[100,100],[0,100]]]}));
    let b = draw(&r, &mut s, json!({"name":"South","colour":"realm_3","rings":[[[0,100],[100,100],[100,200],[0,200]]]}));
    for (name, params) in [
        ("realm.draw", json!({"name":"Isles","colour":"realm_5","parent":a,"rings":[[[10,10],[30,10],[20,30]],[[50,50],[70,50],[60,70]]]})),
        ("realm.split", json!({"id":a,"cut":[[50,-10],[50,110]]})),
        ("realm.merge", json!({"realm":a,"with":b})),
    ] {
        let before = hash(&s);
        call(&r, &mut s, name, params.clone()).unwrap();
        let after = hash(&s);
        assert_ne!(after, before, "{params} changed nothing");
        call(&r, &mut s, "history.undo", json!({})).unwrap();
        assert_eq!(hash(&s), before, "undoing {params} did not restore the map");
        call(&r, &mut s, "history.redo", json!({})).unwrap();
        assert_eq!(hash(&s), after, "redoing {params} did not give its result back");
        call(&r, &mut s, "history.undo", json!({})).unwrap();
    }
}

#[test]
fn a_split_moves_only_provinces_wholly_in_the_new_part_and_undo_restores_them() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    let parent = draw(&r, &mut s, json!({"name":"Realm","colour":"realm_1","rings":[[[0,0],[100,0],[100,100],[0,100]]]}));
    let mut provinces = Vec::new();
    // Cut at x=30: the smaller western part is new. Both sides touch the cut.
    // The last province extends outside the realm: containment uses intent, not visible area.
    for rings in [
        json!([[[10, 10], [30, 10], [30, 30], [10, 30]]]),
        json!([[[30, 40], [80, 40], [80, 60], [30, 60]]]),
        json!([[[20, 70], [40, 70], [40, 90], [20, 90]]]),
        json!([[[-10, 40], [20, 40], [20, 60], [-10, 60]]]),
    ] {
        provinces.push(draw(&r, &mut s, json!({"name":"Province","colour":"realm_2","parent":parent,"rings":rings})));
    }
    let before = hash(&s);
    let done = call(&r, &mut s, "realm.split", json!({"id":parent,"cut":[[30,-10],[30,110]]})).unwrap();
    let new = done.value["new"].as_u64().unwrap();
    assert_eq!(done.value["provinces_moved"], 1);
    for (i, &province) in provinces.iter().enumerate() {
        let expected = if i == 0 { new } else { parent };
        assert_eq!(realm(&s, province).1.parent, Some(ObjectId::from_raw(expected).unwrap()));
    }
    let after = hash(&s);
    call(&r, &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before);
    for &province in &provinces {
        assert_eq!(realm(&s, province).1.parent, Some(ObjectId::from_raw(parent).unwrap()));
    }
    call(&r, &mut s, "history.redo", json!({})).unwrap();
    assert_eq!(hash(&s), after);
    let refused = call(&r, &mut s, "realm.split", json!({"id":parent,"cut":[[200,-10],[200,110]]}));
    assert!(refused.is_err());
    assert_eq!(hash(&s), after, "a refused split moved provinces");
}

#[test]
fn a_split_then_a_merge_gives_the_realm_back() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    let parent = draw(&r, &mut s, json!({"name":"Empire","colour":"realm_1","rings":[[[-50,-50],[300,-50],[300,300],[-50,300]]]}));
    let a = draw(&r, &mut s, json!({"name":"March","colour":"realm_4","parent":parent,"rings":[[[0,0],[200,0],[200,150],[120,150],[120,200],[0,200]]]}));
    let before = hash(&s);
    for cut in [json!([[-10, 90], [210, 95.5]]), json!([[60.2, -5], [70, 100], [61, 210]]), json!([[-5, -5], [205, 205]])] {
        let mut t = s.clone();
        let new = call(&r, &mut t, "realm.split", json!({"id":a,"cut":cut})).unwrap().value["new"].as_u64().unwrap();
        assert_eq!(realm(&t, new).1.parent, Some(ObjectId::from_raw(parent).unwrap()), "the new realm left the parent");
        call(&r, &mut t, "realm.merge", json!({"realm":a,"with":new})).unwrap();
        assert_eq!(hash(&t), before, "splitting along {cut} and merging back did not give the realm back");
    }
}

#[test]
fn a_merge_covers_both_and_takes_the_provinces() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    let a = draw(&r, &mut s, json!({"name":"West","colour":"realm_1","rings":[[[0,0],[100,0],[100,100],[0,100]]]}));
    let b = draw(&r, &mut s, json!({"name":"East","colour":"realm_2","rings":[[[80,20],[180,20],[180,80],[80,80]]]}));
    let far = draw(&r, &mut s, json!({"name":"Isle","colour":"realm_3","rings":[[[400,400],[450,400],[450,450]]]}));
    let province = draw(&r, &mut s, json!({"name":"Fen","colour":"realm_5","parent":b,"rings":[[[150,30],[170,30],[170,50]]]}));
    let (wa, wb) = (realm(&s, a).1.intent, realm(&s, b).1.intent);
    let done = call(&r, &mut s, "realm.merge", json!({"realm":a,"with":b})).unwrap();
    let merged = realm(&s, a).1;
    assert_eq!(realm(&s, a).0, "West");
    for part in [&wa, &wb] {
        assert!(op(part, &merged.intent, BoolOp::Difference).is_empty(), "the merged realm does not cover both");
    }
    assert!(!realms(&s).contains(&b));
    assert_eq!(realm(&s, province).1.parent, Some(ObjectId::from_raw(a).unwrap()), "the province did not move to the merged realm");
    assert_eq!(done.value["parts"], 1);
    // Realms apart merge into one realm of two parts, and the outcome says so.
    let done = call(&r, &mut s, "realm.merge", json!({"realm":a,"with":far})).unwrap();
    assert_eq!(done.value["parts"], 2);
    assert!(done.notices.iter().any(|m| m.english().contains("2 separate parts")));
    // A province merged with its realm takes the realm's parent; a merge that would make a realm
    // its own province is refused.
    let top = draw(&r, &mut s, json!({"name":"Crown","colour":"realm_6","rings":[[[0,300],[100,300],[100,400]]]}));
    let mid = draw(&r, &mut s, json!({"name":"Duchy","colour":"realm_7","parent":top,"rings":[[[10,310],[90,310],[90,390]]]}));
    let low = draw(&r, &mut s, json!({"name":"County","colour":"realm_8","parent":mid,"rings":[[[20,320],[80,320],[80,380]]]}));
    let before = hash(&s);
    let refused = call(&r, &mut s, "realm.merge", json!({"realm":low,"with":top})).unwrap_err();
    assert!(refused.message().english().contains("province of itself"), "{refused:?}");
    assert_eq!(hash(&s), before);
    call(&r, &mut s, "realm.merge", json!({"realm":mid,"with":top})).unwrap();
    assert_eq!(realm(&s, mid).1.parent, None);
    assert_eq!(realm(&s, low).1.parent, Some(ObjectId::from_raw(mid).unwrap()));
}

#[test]
fn a_cut_that_does_not_cross_the_realm_cleanly_is_refused() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    // A U: two arms joined at the bottom.
    let u = draw(&r, &mut s, json!({"name":"Horseshoe","colour":"realm_1","rings":[[[0,0],[30,0],[30,70],[70,70],[70,0],[100,0],[100,100],[0,100]]]}));
    let before = hash(&s);
    for (cut, says) in [
        (json!([[200, 0], [200, 100]]), "does not cross"),
        (json!([[-10, 10], [10, -10]]), "does not cross"),
        (json!([[-10, 50], [110, 60], [110, 40], [-10, 55]]), "itself"),
        (json!([[-10, 0], [110, 0]]), "along an edge"),
        // Continued straight back from its start, the cut runs into its own last segment.
        (json!([[50, 50], [80, 50], [80, 80], [20, 80], [20, 30]]), "itself"),
        // Drawn wholly in the gap, outside the realm: continued, it would cut both arms (D101).
        (json!([[40, 30], [60, 30]]), "farther out"),
    ] {
        let refused = call(&r, &mut s, "realm.split", json!({"id":u,"cut":cut})).unwrap_err();
        assert!(refused.message().english().contains(says), "{cut}: {}", refused.message().english());
        assert_eq!(hash(&s), before);
    }
    // Across both arms: the arms' tips are one side of the cut, one realm of two parts, and the
    // outcome says so. A cut with its ends inside the arms is continued only to their outer edges,
    // and divides the realm the same way (D101).
    for cut in [json!([[-10, 30], [110, 30]]), json!([[10, 30], [90, 30]])] {
        let mut t = s.clone();
        let done = call(&r, &mut t, "realm.split", json!({"id":u,"cut":cut})).unwrap();
        let new = done.value["new"].as_u64().unwrap();
        assert_eq!(realm(&t, new).1.intent.polygons().len() + realm(&t, u).1.intent.polygons().len(), 3, "{cut}");
        assert!(done.notices.iter().any(|m| m.english().contains("2 separate parts")), "{cut}: no notice of the parts");
    }
}

#[test]
fn a_cut_that_joins_a_hole_to_another_edge_does_not_divide() {
    // A square with a hole, in quanta. A cut that only joins the hole to the outer edge, or to
    // another hole, leaves the realm in one piece wherever it is moved, and says so; none of these
    // passes within 500 quanta of a corner.
    let limits = widest();
    let budget = BooleanBudget::default();
    let p = |x: i64, y: i64| GridPoint::new(x, y);
    let outer = vec![p(0, 0), p(10_000, 0), p(10_000, 10_000), p(0, 10_000)];
    let hole = vec![p(4_000, 4_000), p(4_000, 6_000), p(6_000, 6_000), p(6_000, 4_000)];
    let second = vec![p(1_000, 4_000), p(1_000, 6_000), p(2_000, 6_000), p(2_000, 4_000)];
    for (what, loops, line) in [
        ("from outside, its end inside continued to the hole", vec![outer.clone(), hole.clone()], vec![p(5_000, -5_000), p(5_000, 2_000)]),
        ("from the hole's edge to outside", vec![outer.clone(), hole.clone()], vec![p(5_000, 4_000), p(5_000, -5_000)]),
        ("between two holes, its ends inside continued to each", vec![outer, hole, second], vec![p(2_500, 5_000), p(3_500, 5_000)]),
    ] {
        let intent = MultiPolygon::from_loops(&loops, &limits, &budget).unwrap();
        let refused = cut::split(&intent, &line, 1, &budget).unwrap_err().message().english();
        assert!(refused.contains("does not divide"), "{what}: {refused}");
    }
}

#[test]
fn a_lake_to_lake_cut_crossing_the_lake_names_the_cause_without_changing_the_map() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    let id = draw(
        &r,
        &mut s,
        json!({"name":"Lake realm","colour":"realm_1","rings":[
            [[0,0],[100,0],[100,100],[0,100]], [[40,40],[40,60],[60,60],[60,40]]
        ]}),
    );
    let before = hash(&s);
    // A pocket above the lake, across its interior, then a pocket below it. The rest of the
    // realm lies on both sides; moving this cut a little cannot make it divide the realm in two.
    for cut in [json!([[45, 40], [45, 20], [50, 20], [50, 80], [55, 80], [55, 60]]), json!([[45, 39], [45, 20], [50, 20], [50, 80], [55, 80], [55, 61]])] {
        let message = call(&r, &mut s, "realm.split", json!({"id":id,"cut":cut})).unwrap_err().message().english();
        assert_eq!(hash(&s), before);
        assert!(message.contains("crosses a hole") && message.contains("does not divide"), "{message}");
        assert!(message.contains("edge") && message.contains("around the hole"), "{message}");
        assert!(!message.contains("corner"), "{message}");
    }
}

/// A realm whose lake, the diamond `(0,50) (40,30) (60,50) (40,70)`, touches its outer edge at
/// `(0,50)`, so its outline is one pinched ring. Our own geometry: merging two halves closes it.
fn pinched_lake(r: &Registry, s: &mut Session) -> u64 {
    let id = draw(
        r,
        s,
        json!({"name":"North","colour":"realm_1","rings":[
            [[0,0],[100,0],[100,50],[60,50],[40,30],[0,50]]
        ]}),
    );
    let other = draw(
        r,
        s,
        json!({"name":"South","colour":"realm_1","rings":[
            [[0,50],[40,70],[60,50],[100,50],[100,100],[0,100]]
        ]}),
    );
    call(r, s, "realm.merge", json!({"realm":id,"with":other})).unwrap();
    assert_eq!(realm(s, id).1.intent.rings().count(), 1);
    id
}

#[test]
fn a_cut_crossing_a_pinched_lake_names_the_hole_without_changing_the_map() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    let id = pinched_lake(&r, &mut s);
    let before = hash(&s);
    for line in [
        json!([[30, 35], [30, 20], [45, 20], [45, 80], [50, 80], [50, 60]]),
        // Starting at the pinch itself is distinct: four boundary directions meet there.
        json!([[0, 50], [20, 10], [50, 10], [50, 90], [55, 90], [55, 55]]),
        // The first segment passes through the pinch, with its endpoint outside the realm.
        json!([[-10, 70], [20, 10], [50, 10], [50, 90], [55, 90], [55, 55]]),
    ] {
        let message = call(&r, &mut s, "realm.split", json!({"id":id,"cut":line})).unwrap_err().message().english();
        assert_eq!(hash(&s), before);
        assert!(message.contains("crosses a hole") && message.contains("around the hole"), "{line}: {message}");
    }
}

#[test]
fn a_cut_crossing_a_pinched_lake_still_names_the_hole_when_moved_a_little() {
    // Hooks across the pinched lake, each leaving a pocket on either side of it. Their ends lie
    // inside the realm, pointing at the lake, so each is continued to its shore. Moving their
    // points a quantum or two in any direction leaves the same topology, so the refusal must
    // keep naming the hole, never a corner.
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    let id = pinched_lake(&r, &mut s);
    let before = hash(&s);
    let quantum = 1.0 / QUANTA_PER_MU as f64;
    let mut st = Stream(0x204);
    for line in [
        [[30.0, 30.0], [30.0, 20.0], [45.0, 20.0], [45.0, 80.0], [50.0, 80.0], [50.0, 65.0]],
        [[35.0, 28.0], [35.0, 15.0], [25.0, 15.0], [25.0, 85.0], [20.0, 85.0], [20.0, 65.0]],
    ] {
        for _ in 0..8 {
            let moved: Vec<[f64; 2]> = line.iter().map(|&[x, y]| [x + st.range(-2, 3) as f64 * quantum, y + st.range(-2, 3) as f64 * quantum]).collect();
            let message = call(&r, &mut s, "realm.split", json!({"id":id,"cut":moved})).unwrap_err().message().english();
            assert_eq!(hash(&s), before);
            assert!(message.contains("crosses a hole") && !message.contains("corner"), "{moved:?}: {message}");
        }
    }
}

#[test]
fn a_cut_that_rounding_makes_run_into_itself_names_the_corner_not_the_hole() {
    // Cuts in quanta that end within a quantum of a lake's vertex: rounding the start's contact
    // with the shore and a crossing near that vertex makes the noded cut cross itself where no
    // vertex is. Each divides the realm exactly (the same cut on a grid 256 times finer does), so
    // it is refused for the corner, never as crossing the hole, and a move of a quantum divides it
    // (#220).
    let limits = widest();
    let budget = BooleanBudget::default();
    let p = |x: i64, y: i64| GridPoint::new(x, y);
    let cases = [
        // A lake pinched at the left edge; the last segment runs inside it just below its north-east shore.
        (vec![p(0, 0), p(97, 0), p(97, 89), p(0, 89), p(0, 41), p(37, 63), p(59, 44), p(33, 23), p(0, 41)], [p(51, 55), p(71, 44), p(18, 79), p(59, 44)]),
        // A diamond lake pinched at the left edge; the cut ends a quantum from its top vertex.
        (vec![p(0, 0), p(100, 0), p(100, 100), p(0, 100), p(0, 50), p(40, 70), p(60, 50), p(40, 30), p(0, 50)], [p(62, 38), p(67, 19), p(51, 83), p(41, 70)]),
    ];
    for (ring, line) in cases {
        let intent = MultiPolygon::from_loops(std::slice::from_ref(&ring), &limits, &budget).unwrap();
        let refused = cut::split(&intent, &line, 1, &budget).unwrap_err().message().english();
        assert!(refused.contains("too close to a corner") && !refused.contains("hole"), "{line:?}: {refused}");
        let k = 256;
        let fine = MultiPolygon::from_loops(&[ring.iter().map(|q| p(q.x * k, q.y * k)).collect::<Vec<_>>()], &limits, &budget).unwrap();
        let halves = cut::split(&fine, &line.map(|q| p(q.x * k, q.y * k)), 1, &budget).unwrap_or_else(|e| panic!("{line:?} finer: {}", e.message().english()));
        assert_exact(&fine, &halves, &format!("{line:?} finer"));
        let moved =
            (0..81).map(|i| [line[0], p(line[1].x + i % 3 - 1, line[1].y + i / 3 % 3 - 1), p(line[2].x + i / 9 % 3 - 1, line[2].y + i / 27 % 3 - 1), line[3]]);
        let divides = moved.filter_map(|m| cut::split(&intent, &m, 1, &budget).ok().map(|h| (m, h))).next();
        let (m, halves) = divides.unwrap_or_else(|| panic!("{line:?}: no move of a quantum divides it"));
        assert_exact(&intent, &halves, &format!("{m:?}"));
    }
}

#[test]
fn a_lake_crossing_with_thousands_of_crossings_on_one_drawn_segment_still_names_the_hole() {
    // The lake-to-lake hook of `a_lake_to_lake_cut_crossing_the_lake_names_the_cause_without_changing_the_map`
    // 400 times larger, in quanta, with 3,998 islands a quantum high in the lake on its vertical
    // segment. Every crossing is a grid point, so nothing is rounded and the cut cannot run into
    // itself; the sub-edges of one drawn segment are never compared with each other, so their
    // thousands of pairs do not make the arrangement uncertain (#220).
    let limits = widest();
    let budget = BooleanBudget::default();
    let p = |x: i64, y: i64| GridPoint::new(x, y);
    let mut loops =
        vec![vec![p(0, 0), p(40_000, 0), p(40_000, 40_000), p(0, 40_000)], vec![p(16_000, 16_000), p(16_000, 24_000), p(24_000, 24_000), p(24_000, 16_000)]];
    loops.extend((0..3_998).map(|i| {
        let y = 16_002 + 2 * i;
        vec![p(19_500, y), p(20_500, y), p(20_500, y + 1), p(19_500, y + 1)]
    }));
    let intent = MultiPolygon::from_loops(&loops, &limits, &budget).unwrap();
    let line = [p(18_000, 16_000), p(18_000, 8_000), p(20_000, 8_000), p(20_000, 32_000), p(22_000, 32_000), p(22_000, 24_000)];
    let refused = cut::split(&intent, &line, 1, &budget).unwrap_err().message().english();
    assert!(refused.contains("crosses a hole") && !refused.contains("corner"), "{refused}");
}

#[test]
fn a_cut_from_a_lake_back_to_the_same_lake_divides() {
    // A square with a lake, in quanta. A cut from the lake back to the same lake cuts off the
    // pocket between them, as the same cut from the coast back to the coast would: the rest of the
    // realm is the face whose outer edge the cut never touches (#180).
    let limits = widest();
    let budget = BooleanBudget::default();
    let p = |x: i64, y: i64| GridPoint::new(x, y);
    let rect = |x0: i64, y0: i64, x1: i64, y1: i64| vec![p(x0, y0), p(x1, y0), p(x1, y1), p(x0, y1)];
    // A hole is wound the other way, so the loops' winding is zero in it.
    let hole = |x0: i64, y0: i64, x1: i64, y1: i64| rect(x0, y0, x1, y1).into_iter().rev().collect::<Vec<_>>();
    let region = |loops: &[Vec<GridPoint>]| MultiPolygon::from_loops(loops, &limits, &budget).unwrap();
    let outer = rect(0, 0, 10_000, 10_000);
    let lake = hole(4_000, 4_000, 6_000, 6_000);
    let pocket = region(&[rect(4_500, 2_000, 5_500, 4_000)]);
    // Round the lake from its top edge back to it: a C holding the lake and an island in it, which
    // the cut does not touch, so it stays with the larger part.
    let c = [p(4_500, 6_500), p(4_500, 8_000), p(2_000, 8_000), p(2_000, 2_000), p(8_000, 2_000), p(8_000, 8_000), p(5_500, 8_000), p(5_500, 6_500)];
    let island = rect(4_500, 4_500, 5_500, 5_500);
    let notch_and_island = region(&[rect(4_500, 6_000, 5_500, 8_000), island.clone()]);
    let round = op(&region(&[rect(2_000, 2_000, 8_000, 8_000)]), &notch_and_island, BoolOp::Difference);
    let cases = [
        (
            "ends inside, continued to the lake",
            vec![outer.clone(), lake.clone()],
            vec![p(4_500, 3_500), p(4_500, 2_000), p(5_500, 2_000), p(5_500, 3_500)],
            pocket.clone(),
        ),
        (
            "ends on the lake's edge",
            vec![outer.clone(), lake.clone()],
            vec![p(4_500, 4_000), p(4_500, 2_000), p(5_500, 2_000), p(5_500, 4_000)],
            pocket.clone(),
        ),
        (
            "an island in the lake",
            vec![outer.clone(), hole(3_000, 4_000, 7_000, 6_000), rect(6_000, 4_500, 6_500, 5_500)],
            vec![p(4_500, 3_500), p(4_500, 2_000), p(5_500, 2_000), p(5_500, 3_500)],
            pocket.clone(),
        ),
        ("round the lake and its island", vec![outer.clone(), lake.clone(), island], c.to_vec(), round),
        (
            "a second lake in the pocket",
            vec![outer, lake, hole(4_800, 2_500, 5_200, 3_000)],
            vec![p(4_500, 3_500), p(4_500, 2_000), p(5_500, 2_000), p(5_500, 3_500)],
            op(&pocket, &region(&[rect(4_800, 2_500, 5_200, 3_000)]), BoolOp::Difference),
        ),
    ];
    for (what, loops, line, cut_off) in cases {
        let intent = region(&loops);
        let halves = cut::split(&intent, &line, 1, &budget).unwrap_or_else(|e| panic!("{what}: {}", e.message().english()));
        assert_exact(&intent, &halves, what);
        let (small, large) = if halves.left.twice_area() < halves.right.twice_area() { (&halves.left, &halves.right) } else { (&halves.right, &halves.left) };
        assert_eq!(*small, op(&cut_off, &intent, BoolOp::Intersection), "{what}: the part cut off is not the pocket");
        assert_eq!(*large, op(&intent, &cut_off, BoolOp::Difference), "{what}: the rest is not the realm without the pocket");
    }
    // Seeded stars with a star-shaped lake, cut by a U from the lake back to it within 37,000
    // quanta of the middle, its ends inside: short, the long way round the lake, or round a second
    // lake. Each divides exactly, and the part cut off lies within the U's reach.
    let mut st = Stream(0x0180_1A4E);
    let at = |cx: i64, cy: i64, turn: f64, r: f64| {
        let (sin, cos) = canon_sin_cos(turn);
        p(cx + (r * cos) as i64, cy + (r * sin) as i64)
    };
    let mut tried = 0;
    for case in 0..150 {
        let (cx, cy) = (st.range(-1_000_000, 1_000_000), st.range(-1_000_000, 1_000_000));
        let corners = st.range(5, 30) as usize;
        let mut loops = vec![star(&mut st, cx, cy, corners)];
        let n = st.range(5, 20);
        let mut lake: Vec<GridPoint> =
            (0..n).map(|k| at(cx, cy, (k as f64 + st.range(0, 400) as f64 / 1000.0) / n as f64, st.range(10_000, 25_000) as f64)).collect();
        lake.reverse();
        loops.push(lake);
        let t1 = st.range(0, 1000) as f64 / 1000.0;
        let t2 = t1 + if case % 3 == 1 { st.range(600, 950) } else { st.range(30, 300) } as f64 / 1000.0;
        if case % 3 == 2 {
            let m = at(cx, cy, (t1 + t2) / 2.0, 33_000.0);
            loops.push(hole(m.x - 700, m.y - 700, m.x + 700, m.y + 700));
        }
        let mut line = vec![at(cx, cy, t1, 30_000.0)];
        line.extend((0..=8).map(|k| at(cx, cy, t1 + (t2 - t1) * k as f64 / 8.0, 36_000.0)));
        line.push(at(cx, cy, t2, 30_000.0));
        let intent = region(&loops);
        // A star's edge can dip inside the U's radius: such a case would cross the coast, which is
        // not what this sweep is about.
        if !line.iter().all(|&q| cut::spot(&intent, i128::from(q.x), i128::from(q.y), 1) == cut::Spot::Inside) {
            continue;
        }
        tried += 1;
        let halves = cut::split(&intent, &line, 1, &budget).unwrap_or_else(|e| panic!("lake case {case}: {}", e.message().english()));
        assert_exact(&intent, &halves, &format!("lake case {case}"));
        let small = if halves.left.twice_area() < halves.right.twice_area() { &halves.left } else { &halves.right };
        let reach = region(&[rect(cx - 37_000, cy - 37_000, cx + 37_000, cy + 37_000)]);
        assert!(op(small, &reach, BoolOp::Difference).is_empty(), "lake case {case}: the part cut off reaches past the U");
    }
    assert!(tried >= 100, "only {tried} of 150 lake cases kept their U inside the realm");
}

#[test]
fn a_cut_that_degenerates_near_a_corner_says_so() {
    // Cuts with both ends outside, passing a few quanta from a corner (cases seeded sweeps found),
    // in quanta. Across a star, the face traced after noding runs along both sides of a cut
    // sub-edge, though a realm without holes has nothing such a cut could join to its edge.
    // Across a star with a hole, past a corner of the hole, a sub-edge leads into the realm from
    // one end and out of it from the other: it crosses the hole's edge where noding made no
    // vertex, and seems to join the hole to the outer edge. Each is refused for the corner, not as
    // a cut that cannot divide, and moved 5 quanta along x it divides the realm (#148).
    let limits = widest();
    let budget = BooleanBudget::default();
    let p = |x: i64, y: i64| GridPoint::new(x, y);
    let cases = [
        (
            vec![vec![
                p(858_340, -326_982),
                p(819_741, -253_888),
                p(747_684, -297_444),
                p(685_636, -316_013),
                p(690_033, -386_916),
                p(764_673, -423_779),
                p(819_897, -385_495),
            ]],
            [p(670_755, -401_486), p(969_045, -369_504)],
        ),
        (
            vec![vec![
                p(-347_487, -524_407),
                p(-376_935, -514_795),
                p(-391_998, -483_728),
                p(-418_708, -438_221),
                p(-460_209, -481_898),
                p(-491_533, -498_572),
                p(-470_977, -538_334),
                p(-478_713, -590_366),
                p(-430_476, -579_367),
                p(-411_140, -593_682),
                p(-386_677, -567_649),
                p(-350_111, -564_252),
            ]],
            [p(-332_968, -554_892), p(-624_456, -625_840)],
        ),
        (
            vec![
                vec![
                    p(-996_320, 899_576),
                    p(-973_718, 923_896),
                    p(-953_809, 951_832),
                    p(-928_728, 965_681),
                    p(-890_992, 943_393),
                    p(-870_585, 942_355),
                    p(-837_226, 937_895),
                    p(-841_759, 906_524),
                    p(-803_385, 889_981),
                    p(-816_972, 854_235),
                    p(-845_517, 833_374),
                    p(-858_933, 808_434),
                    p(-881_448, 780_458),
                    p(-906_606, 831_167),
                    p(-923_367, 839_082),
                    p(-961_559, 824_900),
                    p(-956_447, 853_832),
                    p(-956_709, 875_664),
                ],
                vec![
                    p(-920_752, 884_652),
                    p(-915_266, 868_951),
                    p(-902_615, 866_029),
                    p(-890_959, 867_525),
                    p(-888_327, 877_845),
                    p(-894_426, 890_386),
                    p(-905_801, 889_597),
                ],
            ],
            [p(-1_088_845, 809_018), p(-722_749, 970_180)],
        ),
    ];
    for (loops, line) in cases {
        let intent = MultiPolygon::from_loops(&loops, &limits, &budget).unwrap();
        let refused = cut::split(&intent, &line, 1, &budget).unwrap_err().message().english();
        assert!(refused.contains("too close to a corner"), "{line:?}: {refused}");
        let moved = line.map(|q| p(q.x + 5, q.y));
        let halves = cut::split(&intent, &moved, 1, &budget).unwrap_or_else(|e| panic!("{moved:?}: {}", e.message().english()));
        assert_exact(&intent, &halves, &format!("{moved:?}"));
    }
}

#[test]
fn a_locked_realm_province_or_layer_refuses_every_realm_command() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    let a = draw(&r, &mut s, json!({"name":"West","colour":"realm_1","rings":[[[0,0],[100,0],[100,100],[0,100]]]}));
    let b = draw(&r, &mut s, json!({"name":"East","colour":"realm_2","rings":[[[100,0],[200,0],[200,100],[100,100]]]}));
    let province = draw(&r, &mut s, json!({"name":"Fen","colour":"realm_5","parent":b,"rings":[[[150,30],[170,30],[170,50]]]}));
    let lock = |map: &fantasymapcraft_doc::Map, raw: u64| {
        let id = ObjectId::from_raw(raw).unwrap();
        let mut content = map.object(id).unwrap().content().clone();
        content.locked = true;
        map.with_object(id, content, &mut Bookkeeping::default()).unwrap()
    };
    let map = s.map().unwrap();
    let layer = map.layer(CoreKind::WorldRealms).unwrap().insert_into;
    for (target, map) in [
        ("realm", lock(map, a)),
        ("province", lock(map, province)),
        ("layer", map.with_locked(LayerTarget::Node(layer), true).unwrap()),
        ("core", map.with_locked(LayerTarget::Core(CoreKind::WorldRealms), true).unwrap()),
    ] {
        let mut commands = vec![("realm.merge", json!({"realm":a,"with":b}))];
        if target == "province" {
            commands.push(("realm.split", json!({"id":b,"cut":[[150,110],[150,-10]]})));
        } else {
            commands.push(("realm.split", json!({"id":a,"cut":[[50,-10],[50,110]]})));
        }
        if target == "layer" || target == "core" {
            commands.push(("realm.draw", json!({"name":"New","colour":"realm_3","rings":[[[0,0],[10,0],[10,10]]]})));
        }
        for caller in [Caller::Ui, Caller::Cli, Caller::Mcp, Caller::Agent] {
            for (name, params) in &commands {
                let mut s = Session::with_map(map.clone(), None).unwrap();
                let before = hash(&s);
                let refused = r.invoke(&mut s, name, params.clone(), &Authority::without_files(caller), &CancelToken::new(), &NoProgress).unwrap_err();
                assert!(refused.message().english().contains("locked"), "{name} under a locked {target} was refused without naming the lock");
                assert_eq!(hash(&s), before);
            }
        }
    }
}

#[test]
fn hostile_realm_values_are_refused_before_any_work() {
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    let a = draw(&r, &mut s, json!({"name":"West","colour":"realm_1","rings":[[[0,0],[100,0],[100,100],[0,100]]]}));
    let before = hash(&s);
    let square = json!([[[0, 0], [10, 0], [10, 10], [0, 10]]]);
    let many: Vec<[f64; 2]> = (0..4097).map(|i| [f64::from(i), f64::from(i % 2)]).collect();
    let rings: Vec<Value> = (0..65).map(|_| json!([[0, 0], [1, 0], [1, 1]])).collect();
    let cut: Vec<[f64; 2]> = (0..257).map(|i| [f64::from(i), 0.0]).collect();
    for (name, params) in [
        ("realm.draw", json!({"name":"","colour":"realm_1","rings":square})),
        ("realm.draw", json!({"name":"n".repeat(257),"colour":"realm_1","rings":square})),
        ("realm.draw", json!({"name":"A","colour":"sea","rings":square})),
        ("realm.draw", json!({"name":"A","colour":"red","rings":square})),
        ("realm.draw", json!({"name":"A","colour":"realm_1","rings":[]})),
        ("realm.draw", json!({"name":"A","colour":"realm_1","rings":rings})),
        ("realm.draw", json!({"name":"A","colour":"realm_1","rings":[many]})),
        ("realm.draw", json!({"name":"A","colour":"realm_1","rings":[[[0,0],[1,0]]]})),
        ("realm.draw", json!({"name":"A","colour":"realm_1","rings":[[[0,0],[1e300,0],[0,1]]]})),
        ("realm.draw", json!({"name":"A","colour":"realm_1","parent":0,"rings":square})),
        ("realm.split", json!({"id":a,"cut":[[0,0]]})),
        ("realm.split", json!({"id":a,"cut":cut})),
        ("realm.split", json!({"id":a,"cut":[[0,-1e300],[0,1]]})),
        ("realm.split", json!({"id":a,"cut":[[-1,50],[101,50]],"colour":"blue"})),
        ("realm.merge", json!({"realm":a,"with":a})),
        ("realm.merge", json!({"realm":0,"with":a})),
    ] {
        let refused = call(&r, &mut s, name, params.clone()).unwrap_err();
        assert!(matches!(refused.error, ToolError::BadParams { .. }), "{name} {params} was not refused by its checks: {refused:?}");
    }
    let nan = DrawRealm { name: "A".into(), colour: "realm_1".into(), parent: None, rings: vec![vec![[0.0, 0.0], [f64::NAN, 0.0], [0.0, 1.0]]], layer: None };
    assert!(nan.check().is_err());
    // Refused by `run`, before anything is staged: rings that cross, a parent that is not a realm,
    // not a realm, outside the map.
    assert_eq!(hash(&s), before);
    let line = call(&r, &mut s, "route.draw", json!({"class":"road","steps":[[0,0],[10,10]]})).unwrap().value["ids"]["object"].as_u64().unwrap();
    let before = hash(&s);
    for (name, params) in [
        ("realm.draw", json!({"name":"Bow","colour":"realm_1","rings":[[[0,0],[10,10],[10,0],[0,10]]]})),
        ("realm.draw", json!({"name":"Two","colour":"realm_1","rings":[[[0,0],[10,0],[10,10],[0,10]],[[5,5],[15,5],[15,15],[5,15]]]})),
        ("realm.draw", json!({"name":"Spike","colour":"realm_1","rings":[[[0,0],[10,0],[20,0],[5,0],[5,10]]]})),
        ("realm.draw", json!({"name":"Kid","colour":"realm_1","parent":line,"rings":square})),
        ("realm.draw", json!({"name":"Far","colour":"realm_1","rings":[[[0,0],[2e6,0],[0,10]]]})),
        ("realm.split", json!({"id":line,"cut":[[-1,5],[20,5]]})),
        ("realm.merge", json!({"realm":a,"with":line})),
    ] {
        call(&r, &mut s, name, params.clone()).unwrap_err();
        assert_eq!(hash(&s), before, "{name} {params} changed the map");
    }
    // A comb of a thousand teeth and a zigzag cut of 255 segments across all of them: half a
    // million crossings, refused by count before they are made. The same comb turned a quarter
    // turn and laid over it crosses it four million times: the merge is refused before the union.
    let teeth = 1000;
    let x = |k: i32, right: bool| f64::from(2 * k + i32::from(right)) * 0.5;
    let mut comb = vec![[0.0, 0.0], [x(teeth - 1, true), 0.0]];
    for k in (0..teeth).rev() {
        comb.extend([[x(k, true), 1000.0], [x(k, false), 1000.0]]);
        if k > 0 {
            comb.extend([[x(k, false), 1.0], [x(k - 1, true), 1.0]]);
        }
    }
    let turned: Vec<[f64; 2]> = comb.iter().rev().map(|p| [p[1], p[0]]).collect();
    let comb = draw(&r, &mut s, json!({"name":"Comb","colour":"realm_2","rings":[comb]}));
    let turned = draw(&r, &mut s, json!({"name":"Turned","colour":"realm_3","rings":[turned]}));
    let zigzag: Vec<[f64; 2]> = (0..256).map(|i| [if i % 2 == 0 { -1.0 } else { x(teeth, true) }, 10.0 + f64::from(i) * 0.3]).collect();
    let before = hash(&s);
    let refused = call(&r, &mut s, "realm.split", json!({"id":comb,"cut":zigzag})).unwrap_err();
    assert!(refused.message().english().contains("too often"), "{}", refused.message().english());
    assert_eq!(hash(&s), before);
    let refused = call(&r, &mut s, "realm.merge", json!({"realm":comb,"with":turned})).unwrap_err();
    assert!(refused.message().english().contains("too complex"), "{}", refused.message().english());
    assert_eq!(hash(&s), before);
    // City and battle maps have no realms.
    let mut city = Session::new();
    call(&r, &mut city, "map.new", json!({"kind":"city"})).unwrap();
    assert!(matches!(call(&r, &mut city, "realm.draw", json!({"name":"A","colour":"realm_1","rings":square})).unwrap_err().error, ToolError::WrongMode { .. }));
}

/// Whether `(x, y)` (map units) lies in `region`, by its rings' winding.
fn covers(region: &MultiPolygon, x: f64, y: f64) -> bool {
    let (x, y) = (x * 1024.0, y * 1024.0);
    let mut winding = 0i64;
    for ring in region.rings() {
        for (a, b) in ring.edges() {
            let (ax, ay, bx, by) = (a.x as f64, a.y as f64, b.x as f64, b.y as f64);
            let side = (bx - ax) * (y - ay) - (x - ax) * (by - ay);
            if ay <= y && by > y && side > 0.0 {
                winding += 1;
            } else if ay > y && by <= y && side < 0.0 {
                winding -= 1;
            }
        }
    }
    winding != 0
}

#[test]
fn a_split_border_is_drawn_once() {
    use fantasymapcraft_derive::{Budget, Item, Lod, Partition, PathStyle, View, ViewId, Work, build_display_list};
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut s = session();
    fill(&mut s, json!([[[0, 0], [100, 0], [100, 100], [0, 100]]]));
    let whole = draw(&r, &mut s, json!({"name":"Avalon","colour":"realm_2","rings":[[[-20,-20],[120,-20],[120,120],[-20,120]]]}));
    call(&r, &mut s, "realm.split", json!({"id":whole,"cut":[[50.3,-40],[47.9,51.2],[52.6,140]]})).unwrap();
    let ids: Vec<ObjectId> = realms(&s).into_iter().map(|raw| ObjectId::from_raw(raw).unwrap()).collect();
    assert_eq!(ids.len(), 2);
    let map = s.map().unwrap();
    let look = fantasymapcraft_engine::looks::development(fantasymapcraft_doc::MapKind::World).unwrap();
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let built = build_display_list(
        View { id: ViewId(1), map, packs: &[], fonts: fantasymapcraft_derive::Fonts::none(), workers: &fantasymapcraft_derive::InOrder },
        &look,
        Lod::FULL,
        map.meta().extent,
        &Partition::none(),
        &mut work,
    )
    .unwrap();
    // The border bands: fills in a realm's groups clipped to the land.
    let mut bands: Vec<MultiPolygon> = Vec::new();
    let mut stack: Vec<&Item> = built.list.items().iter().collect();
    while let Some(item) = stack.pop() {
        if let Item::Group { object: Some(o), clip: Some(_), items, .. } = item
            && ids.contains(o)
        {
            bands.extend(items.iter().filter_map(|i| match i {
                Item::Path { geom, style: PathStyle::Fill, .. } => Some((**geom).clone()),
                _ => None,
            }));
        }
        if let Item::Group { items, .. } = item {
            stack.extend(items.iter());
        }
    }
    // On the shared border, between its vertices, on land: drawn exactly once.
    let on = |(ax, ay): (f64, f64), (bx, by): (f64, f64), y: f64| (ax + (bx - ax) * (y - ay) / (by - ay), y);
    for (x, y) in [on((50.3, -40.0), (47.9, 51.2), 25.0), on((47.9, 51.2), (52.6, 140.0), 75.0)] {
        let n = bands.iter().filter(|b| covers(b, x, y)).count();
        assert_eq!(n, 1, "the shared border at ({x}, {y}) is drawn {n} times");
    }
    // Away from it, inside either realm: no border.
    assert!(!bands.iter().any(|b| covers(b, 20.0, 50.0) || covers(b, 80.0, 50.0)));
}
