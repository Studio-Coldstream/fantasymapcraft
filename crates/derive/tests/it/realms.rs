//! Realms in the list (R5 LI3; E4.3): an area that is the intent within the land after every land
//! edit, translucent, borders drawn once whichever realm is drawn first, colours reported when the
//! look gives none.

use std::sync::Arc;

use fantasymapcraft_base::{Limits, ObjectId};
use fantasymapcraft_derive::{Built, Notice, Paint, PathStyle};
use fantasymapcraft_doc::{Bookkeeping, CoreKind, Map, ObjectContent, Payload, Realm, RefId};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, MultiPolygon, Polygon, Ring, boolean};

use super::lines::{LOOK, MU, groups_of, inside, p, paths};
use super::{add, build, look, new_map, region, square};

pub fn realm(intent: MultiPolygon, colour: &str) -> ObjectContent {
    ObjectContent::new("Realm", Payload::Realm(Realm { colour: RefId::new(colour).unwrap(), parent: None, intent }))
}

pub fn poly(points: &[(f64, f64)]) -> MultiPolygon {
    MultiPolygon::new([Polygon::new(Ring::new(points.iter().map(|&(x, y)| p(x, y)), &Limits::default()).unwrap(), [])])
}

/// The realm's drawn area: the fill directly in its group.
pub fn area(built: &Built, id: ObjectId) -> Option<Arc<MultiPolygon>> {
    groups_of(built, id)
        .into_iter()
        .filter(|(_, clip)| clip.is_none())
        .flat_map(|(g, _)| paths(g))
        .find(|(_, s, _)| *s == PathStyle::Fill)
        .map(|(g, _, _)| Arc::clone(g))
}

/// The border bands the list draws: fills in a realm's groups clipped to land.
fn borders(built: &Built, realms: &[ObjectId]) -> Vec<Arc<MultiPolygon>> {
    realms
        .iter()
        .flat_map(|&id| groups_of(built, id))
        .filter(|(_, clip)| clip.is_some())
        .flat_map(|(g, _)| paths(g).into_iter().filter(|(_, s, _)| *s == PathStyle::Fill).map(|(g, _, _)| Arc::clone(g)).collect::<Vec<_>>())
        .collect()
}

fn minus(a: &MultiPolygon, b: &MultiPolygon) -> MultiPolygon {
    boolean(a, b, BoolOp::Difference, &Limits::default(), &BooleanBudget::default()).unwrap()
}

#[test]
fn a_realm_stays_inside_land_after_land_edits() {
    let mut bk = Bookkeeping::default();
    let map = new_map(&mut bk);
    let island = poly(&[(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)]);
    let (map, land) = add(&map, CoreKind::WorldLand, region(&mut bk, island.clone()), &mut bk);
    // The realm's intent reaches well out to sea on three sides.
    let intent = poly(&[(30.0, -40.0), (140.0, -40.0), (140.0, 140.0), (30.0, 140.0)]);
    let (mut map, id) = add(&map, CoreKind::WorldRealms, realm(intent.clone(), "realm_1"), &mut bk);
    let mut lake: Option<ObjectId> = None;
    // Each edit, and the land (less lakes) it leaves.
    let edits: Vec<(&str, MultiPolygon, Option<MultiPolygon>)> = vec![
        ("as drawn", island.clone(), None),
        ("shrunk", poly(&[(10.0, 10.0), (60.0, 10.0), (60.0, 60.0), (10.0, 60.0)]), None),
        ("grown past the intent", poly(&[(-50.0, -50.0), (200.0, -50.0), (200.0, 200.0), (-50.0, 200.0)]), None),
        ("with a lake", island.clone(), Some(poly(&[(50.0, 40.0), (70.0, 40.0), (70.0, 60.0), (50.0, 60.0)]))),
        ("a jagged coast", poly(&[(0.0, 0.0), (45.0, 7.0), (80.0, -3.0), (97.0, 33.0), (88.0, 71.0), (101.0, 98.0), (35.0, 91.0), (3.0, 60.0)]), None),
        ("moved off the intent", poly(&[(-90.0, 0.0), (-10.0, 0.0), (-10.0, 80.0), (-90.0, 80.0)]), None),
    ];
    for (what, shore, water) in edits {
        map = map.with_object(land, region(&mut bk, shore.clone()), &mut bk).unwrap();
        let dry = match (&water, lake) {
            (Some(w), None) => {
                let (m, l) = add(&map, CoreKind::WorldWater, region(&mut bk, w.clone()), &mut bk);
                map = m;
                lake = Some(l);
                minus(&shore, w)
            }
            (None, Some(l)) => {
                map = map.without_object(l).unwrap();
                lake = None;
                shore.clone()
            }
            _ => shore.clone(),
        };
        let built = build(&map, &look(LOOK));
        let shown = area(&built, id);
        let expected = boolean(&intent, &dry, BoolOp::Intersection, &Limits::default(), &BooleanBudget::default()).unwrap();
        match shown {
            Some(a) => {
                assert!(minus(&a, &dry).is_empty(), "{what}: the realm covers water");
                assert!(minus(&expected, &a).is_empty(), "{what}: land inside the intent is not in the realm");
            }
            None => {
                assert!(expected.is_empty(), "{what}: the realm is not drawn over its land");
                assert!(built.notices.iter().any(|n| matches!(n, Notice::EmptyRealms { count: 1, .. })), "{what}: an empty realm is not reported");
            }
        }
    }
    // Land comes back under the intent: the realm shows again.
    map = map.with_object(land, region(&mut bk, island.clone()), &mut bk).unwrap();
    assert!(area(&build(&map, &look(LOOK)), id).is_some_and(|a| !a.is_empty()));
}

#[test]
fn a_realm_is_translucent_and_a_colour_the_look_lacks_is_reported() {
    let mut bk = Bookkeeping::default();
    let map = new_map(&mut bk);
    let (map, _) = add(&map, CoreKind::WorldLand, square(&mut bk, 0, 0, 100 * MU), &mut bk);
    let (map, id) = add(&map, CoreKind::WorldRealms, realm(poly(&[(10.0, 10.0), (50.0, 10.0), (50.0, 50.0)]), "realm_4"), &mut bk);
    let built = build(&map, &look(LOOK));
    let fill = groups_of(&built, id).into_iter().flat_map(|(g, _)| paths(g)).find(|(_, s, _)| *s == PathStyle::Fill).map(|(_, _, paint)| paint);
    let Some(Paint::Solid(c)) = fill else { panic!("no fill: {fill:?}") };
    assert!(c.0[3] < 255 && c.0[3] > 0, "the realm is not translucent: {c}");
    assert!(built.notices.iter().any(|n| matches!(n, Notice::RealmColour { role } if role == "realm_4")), "{:?}", built.notices);
}

/// A pack with a print look: the lines look's styles over [`super::list::PRINT_PALETTE`].
fn print_pack() -> fantasymapcraft_pack::Pack {
    let look = LOOK.replacen("id = \"lines\"", "id = \"lines-print\"", 1).replacen("mode = \"world\"\n", "mode = \"world\"\npalette = \"print\"\n", 1);
    let files: [(&str, &[u8]); 3] = [
        ("pack.toml", super::MANIFEST.as_bytes()),
        ("palettes/print.toml", super::list::PRINT_PALETTE.as_bytes()),
        ("looks/lines-print.toml", look.as_bytes()),
    ];
    fantasymapcraft_pack::Pack::load(&files, &fantasymapcraft_pack::PackLimits::default()).unwrap()
}

#[test]
fn a_print_look_draws_each_patterned_realm_in_its_print_grey() {
    use fantasymapcraft_derive::{Budget, CancelToken, Fonts, InOrder, Lod, NoProgress, Partition, View, ViewId, Work, build_display_list};
    use fantasymapcraft_pack::{ItemId, Role};

    let mut bk = Bookkeeping::default();
    let map = new_map(&mut bk);
    let (map, _) = add(&map, CoreKind::WorldLand, square(&mut bk, 0, 0, 100 * MU), &mut bk);
    let (map, west) = add(&map, CoreKind::WorldRealms, realm(poly(&[(10.0, 10.0), (45.0, 10.0), (45.0, 50.0)]), "realm_1"), &mut bk);
    let (map, east) = add(&map, CoreKind::WorldRealms, realm(poly(&[(55.0, 10.0), (90.0, 10.0), (90.0, 50.0)]), "realm_2"), &mut bk);
    let packs = [Arc::new(print_pack())];
    let look = packs[0].look(&ItemId::new("lines-print").unwrap()).unwrap().clone();
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let view = View { id: ViewId(1), map: &map, packs: &packs, fonts: Fonts::none(), workers: &InOrder };
    let built = build_display_list(view, &look, Lod::FULL, super::extent(), &Partition::none(), &mut work).unwrap();
    for (id, grey, role) in [(west, 90, Role::Realm1), (east, 150, Role::Realm2)] {
        // Its area and its band; its borders (fills clipped to land) are in the layer's ink.
        let drawn: Vec<(PathStyle, Paint)> = groups_of(&built, id)
            .into_iter()
            .flat_map(|(g, clip)| paths(g).into_iter().filter(move |(_, s, _)| clip.is_none() || *s != PathStyle::Fill).map(|(_, s, p)| (s, p)))
            .collect();
        assert!(drawn.iter().any(|(s, _)| *s == PathStyle::Fill), "{}: no area drawn", role.as_str());
        assert!(drawn.iter().any(|(s, _)| *s != PathStyle::Fill), "{}: no band drawn", role.as_str());
        for (_, paint) in drawn {
            let Paint::Solid(c) = paint else { panic!("{}: not a solid paint: {paint:?}", role.as_str()) };
            assert_eq!(&c.0[..3], &[grey; 3], "{} is not drawn in its print grey", role.as_str());
            assert!(c.0[3] < 255 && c.0[3] > 0, "{}: the realm is not translucent: {c}", role.as_str());
        }
        assert!(built.notices.contains(&Notice::PatternGrey { role }), "{}: the grey is not reported: {:?}", role.as_str(), built.notices);
    }
    assert!(!built.notices.iter().any(|n| matches!(n, Notice::RealmColour { .. })), "a stand-in colour is used: {:?}", built.notices);
}

/// Two realms either side of a zigzag cut across an island, sharing it vertex for vertex, added
/// in `order`.
fn split_map(order: [usize; 2]) -> (Map, [ObjectId; 2]) {
    let mut bk = Bookkeeping::default();
    let map = new_map(&mut bk);
    let (mut map, _) = add(&map, CoreKind::WorldLand, square(&mut bk, 0, 0, 100 * MU), &mut bk);
    let cut = [(50.0, -20.0), (40.0, 30.0), (60.0, 70.0), (50.0, 120.0)];
    let left: Vec<(f64, f64)> = [(-20.0, 120.0), (-20.0, -20.0)].into_iter().chain(cut).collect();
    let right: Vec<(f64, f64)> = [(120.0, -20.0), (120.0, 120.0)].into_iter().chain(cut.into_iter().rev()).collect();
    let halves = [poly(&left), poly(&right)];
    let mut ids = [ObjectId::from_raw(1).unwrap(); 2];
    for k in order {
        let (m, id) = add(&map, CoreKind::WorldRealms, realm(halves[k].clone(), if k == 0 { "realm_1" } else { "realm_2" }), &mut bk);
        map = m;
        ids[k] = id;
    }
    (map, ids)
}

#[test]
fn a_shared_border_is_drawn_once_and_the_same_from_either_side() {
    // Points on the shared border (mid-edge, off any vertex) and beside it.
    let on = [(45.0, 5.0), (50.0, 50.0), (55.0, 95.0)];
    let probes: Vec<(f64, f64)> = on.iter().flat_map(|&(x, y)| [-0.3, -0.1, 0.0, 0.1, 0.3].map(|dx| (x + dx, y))).collect();
    let mut seen = Vec::new();
    for order in [[0, 1], [1, 0]] {
        let (map, ids) = split_map(order);
        let built = build(&map, &look(LOOK));
        let bands = borders(&built, &ids);
        for &(x, y) in &on {
            let n = bands.iter().filter(|b| inside(b, x * MU as f64, y * MU as f64)).count();
            assert_eq!(n, 1, "the border at ({x}, {y}) is drawn {n} times (order {order:?})");
        }
        seen.push(probes.iter().map(|&(x, y)| bands.iter().any(|b| inside(b, x * MU as f64, y * MU as f64))).collect::<Vec<bool>>());
        // Each realm shows on its own side only.
        let [a, b] = ids.map(|id| area(&built, id).unwrap());
        assert!(inside(&a, 20.0 * MU as f64, 50.0 * MU as f64) && inside(&b, 80.0 * MU as f64, 50.0 * MU as f64));
        assert!(boolean(&a, &b, BoolOp::Intersection, &Limits::default(), &BooleanBudget::default()).unwrap().is_empty());
    }
    assert_eq!(seen[0], seen[1], "the border is drawn differently depending on which realm is drawn first");
    assert!(seen[0].iter().any(|&b| !b), "the probes beside the border are all inside it");
}

/// A jagged ring of `n` points round (`cx`, `cy`) with radii `r` (map units): its radius waves
/// at three seeded scales and every point moves in or out by up to 0.2 map units, so the ring
/// stays star-shaped (simple) and its edges cross any line at points off the grid.
pub fn jagged(n: usize, (cx, cy): (f64, f64), (rx, ry): (f64, f64), seed: u64) -> Vec<fantasymapcraft_geom::GridPoint> {
    let mut s = seed;
    let mut unit = move || {
        // SplitMix64.
        s = s.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = s;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    };
    let waves: Vec<(f64, f64, f64)> = [(3.0, 0.03), (11.0, 0.01), (37.0, 0.004)].iter().map(|&(f, a)| (f, a, unit())).collect();
    (0..n)
        .map(|i| {
            let t = i as f64 / n as f64;
            let (sin, cos) = fantasymapcraft_base::canon::canon_sin_cos(t);
            let k = 1.0 + waves.iter().map(|&(f, a, phase)| a * fantasymapcraft_base::canon::canon_sin_cos(f * t + phase).0).sum::<f64>();
            let d = (unit() - 0.5) * 0.4;
            p(cx + (rx * k + d) * cos, cy + (ry * k + d) * sin)
        })
        .collect()
}

/// A region of the loops' non-zero union.
fn body(loops: &[Vec<fantasymapcraft_geom::GridPoint>]) -> MultiPolygon {
    MultiPolygon::from_loops(loops, &Limits::default(), &BooleanBudget::default()).unwrap()
}

/// #337: a realm's area is worked out against the land around it, cut far enough out that every
/// edge near the realm is whole, so each tile draws a realm's polygons exactly as the whole land
/// gives them: across tile edges, for a realm over several tiles and the coast's long slanted
/// edges (the cut has to grow past them), one on two distant islands, one inside the land; and a
/// tile never says a realm near it with land is empty.
#[test]
fn a_realm_is_drawn_from_the_land_around_it_as_from_the_whole_land() {
    use fantasymapcraft_derive::Partition;
    use fantasymapcraft_geom::{GridPoint, GridRect};
    let mut bk = Bookkeeping::default();
    let map = new_map(&mut bk);
    // A jagged coast, an island of long slanted edges east of it, and two islands far apart.
    let coast = body(&[jagged(3000, (0.0, 0.0), (300.0, 200.0), 1)]);
    let slanted = poly(&[(330.0, -170.0), (560.0, -90.0), (530.0, 240.0), (340.0, 120.0)]);
    let islands = body(&[jagged(60, (-820.0, 700.0), (25.0, 25.0), 2), jagged(60, (820.0, 700.0), (25.0, 25.0), 3)]);
    let mut map = map;
    for b in [&coast, &slanted, &islands] {
        map = add(&map, CoreKind::WorldLand, region(&mut bk, b.clone()), &mut bk).0;
    }
    let land = MultiPolygon::new(coast.polygons().iter().chain(slanted.polygons()).chain(islands.polygons()).cloned());
    let square = |x: f64, y: f64, h: f64| vec![(x - h, y - h), (x + h, y - h), (x + h, y + h), (x - h, y + h)];
    let two_shores =
        MultiPolygon::new([square(-820.0, 700.0, 40.0), square(820.0, 700.0, 40.0)].iter().flat_map(|s| poly(s).polygons().to_vec()).collect::<Vec<_>>());
    let intents = [
        ("across", poly(&[(-220.0, -260.0), (450.0, -200.0), (420.0, 180.0), (-250.0, 90.0)])),
        ("two shores", two_shores),
        ("inland", poly(&[(-150.0, -40.0), (-60.0, -30.0), (-70.0, 50.0), (-160.0, 40.0)])),
        ("over a long edge", poly(&[(500.0, 0.0), (620.0, 10.0), (615.0, 100.0), (505.0, 95.0)])),
        // Within the land margin of the tile west of it, and not in it: that tile must not say it
        // is empty.
        ("small", poly(&[(140.0, 20.0), (160.0, 22.0), (158.0, 40.0), (141.0, 38.0)])),
    ];
    let mut realms = Vec::new();
    for (name, intent) in &intents {
        let (m, id) = add(&map, CoreKind::WorldRealms, realm(intent.clone(), "realm_1"), &mut bk);
        map = m;
        let whole = boolean(intent, &land, BoolOp::Intersection, &Limits::default(), &BooleanBudget::default()).unwrap();
        assert!(!whole.is_empty(), "the {name} realm has land");
        realms.push((*name, id, whole));
    }
    let look = look(LOOK);
    let empty = |built: &Built| built.notices.iter().any(|n| matches!(n, Notice::EmptyRealms { .. }));
    let built = build(&map, &look);
    assert!(!empty(&built), "a realm with land is reported empty");
    for (name, id, whole) in &realms {
        assert_eq!(area(&built, *id).as_deref(), Some(whole), "the whole map draws the {name} realm unlike the whole land");
    }
    // Tiles of 128 map units over the map; the polygons of a realm's area that meet a tile.
    let side = 128 * MU;
    let mut seen = [0usize; 5];
    for ty in -8..8 {
        for tx in -8..8 {
            let tile = GridRect::new(GridPoint::new(tx * side, ty * side), GridPoint::new((tx + 1) * side, (ty + 1) * side));
            let built = super::build_in(&map, &look, tile, &Partition::none());
            assert!(!empty(&built), "a tile at ({tx}, {ty}) reports a realm with land as empty");
            for (k, (name, id, whole)) in realms.iter().enumerate() {
                let meets = |p: &&Polygon| p.rings().any(|r| r.bounds().intersects(&tile));
                let drawn = area(&built, *id);
                let drawn: Vec<&Polygon> = drawn.iter().flat_map(|a| a.polygons().iter().filter(meets)).collect();
                let want: Vec<&Polygon> = whole.polygons().iter().filter(meets).collect();
                assert_eq!(drawn, want, "the tile at ({tx}, {ty}) draws the {name} realm unlike the whole land");
                seen[k] += usize::from(!want.is_empty());
            }
        }
    }
    assert!(seen[0] >= 4 && seen[1] >= 2 && seen.iter().all(|&n| n >= 1), "too few tiles compared: {seen:?}");
}

/// A map with a land region of each of `rings` (quanta, as given: neither cleaned up by a
/// boolean nor checked simple) and one realm of the rectangle `intent` (quanta); the realm's area
/// as the whole list draws it, and as the whole land gives it.
fn realm_over(rings: &[&[(i64, i64)]], intent: (i64, i64, i64, i64)) -> (Built, Option<Arc<MultiPolygon>>, MultiPolygon) {
    use fantasymapcraft_geom::GridPoint;
    let at = |&(x, y): &(i64, i64)| GridPoint::new(x, y);
    let regions: Vec<MultiPolygon> =
        rings.iter().map(|r| MultiPolygon::new([Polygon::new(Ring::new(r.iter().map(at), &Limits::default()).unwrap(), [])])).collect();
    let land = MultiPolygon::new(regions.iter().flat_map(|r| r.polygons().iter().cloned()));
    let (x0, y0, x1, y1) = intent;
    let intent = MultiPolygon::new([Polygon::new(Ring::new([(x0, y0), (x1, y0), (x1, y1), (x0, y1)].iter().map(at), &Limits::default()).unwrap(), [])]);
    let mut bk = Bookkeeping::default();
    let mut map = new_map(&mut bk);
    for r in &regions {
        map = add(&map, CoreKind::WorldLand, region(&mut bk, r.clone()), &mut bk).0;
    }
    let (map, id) = add(&map, CoreKind::WorldRealms, realm(intent.clone(), "realm_1"), &mut bk);
    let built = build(&map, &look(LOOK));
    let drawn = area(&built, id);
    (built, drawn, boolean(&intent, &land, BoolOp::Intersection, &Limits::default(), &BooleanBudget::default()).unwrap())
}

/// Codex's self-crossing coast (#345 review round 1): a small lobe at (0, 0)–(12289, 12289) and a
/// large one, of opposite turn, at (−100000, −100000)–(0, 0).
const LOBES: [(i64, i64); 6] = [(12289, 0), (12289, 12289), (0, 12289), (0, -100000), (-100000, -100000), (-100000, 0)];

/// #345 review round 1 (P1): a self-crossing coast, which outline validation accepts, cut at the
/// first margin leaves two lobes of equal and opposite winding, a ring of no area. That is not
/// empty land: the cut grows past it, and the realm inside the near lobe keeps its whole intent.
#[test]
fn a_realm_on_a_self_crossing_coast_keeps_the_land_a_cut_would_cancel() {
    let (built, drawn, whole) = realm_over(&[&LOBES], (4096, 4096, 6144, 6144));
    assert!(!whole.is_empty(), "the realm lies on the whole land");
    assert_eq!(drawn.as_deref(), Some(&whole), "the realm is drawn unlike the whole land");
    assert!(!built.notices.iter().any(|n| matches!(n, Notice::EmptyRealms { .. })), "a realm on land is reported empty");
}

/// #345 review round 1: a cut that keeps more of a self-crossing coast's small lobe than of its
/// large one turns the ring the other way, and `Polygon::new` would turn it back, changing the sign
/// of its winding. Where another region lies over the small lobe, the whole land's windings cancel
/// there (no land); turned, they would add up. The cut is not taken, and the realm there stays
/// without land, as on the whole land.
#[test]
fn a_cut_that_turns_a_coast_ring_is_not_taken() {
    let over: [(i64, i64); 4] = [(0, 0), (12289, 0), (12289, 12289), (0, 12289)];
    let (_, drawn, whole) = realm_over(&[&LOBES, &over], (10000, 10000, 12000, 12000));
    assert!(whole.is_empty(), "the whole land has land under the realm");
    assert_eq!(drawn.as_deref().cloned().unwrap_or_default(), whole, "the realm is drawn unlike the whole land");
}

/// #345 review round 1 (P3): where the first cut crosses a shallow coast edge, its crossing rounds
/// onto the line of the edge before it, so the corner between them turns straight-through and
/// canonical rings drop it. Here that corner shows in the realm's area: the coast near the realm
/// would not be the land's, so the cut is not taken. (The realm spans x from −7 to 10 quanta, so
/// the first cut falls at x = 16395 = 3 × 5465, and the edge from (0, 0) at a slope of 0.33334
/// crosses it at (16395, 5465), on the slope of 1/3 of the edge before.)
#[test]
fn a_cut_that_leaves_a_coast_vertex_straight_through_is_not_taken() {
    let ring = [(-30000, -10000), (0, 0), (100000, 33334), (100000, -100000), (-30000, -100000)];
    let (_, drawn, whole) = realm_over(&[&ring], (-7, -5, 10, 5));
    assert!(whole.rings().any(|r| r.points().contains(&fantasymapcraft_geom::GridPoint::new(0, 0))), "the coast's corner is not in the realm's area");
    assert_eq!(drawn.as_deref(), Some(&whole), "the realm is drawn unlike the whole land");
}

/// A realm whose parts touch along an edge and at a corner is drawn without the border between
/// its own parts (an edge one realm has twice lies inside it), its outer borders drawn; that
/// omission is not reported.
#[test]
fn a_touching_realm_is_drawn_without_the_border_between_its_own_parts_and_says_nothing() {
    let mut bk = Bookkeeping::default();
    let map = new_map(&mut bk);
    let (map, _) = add(&map, CoreKind::WorldLand, square(&mut bk, 0, 0, 100 * MU), &mut bk);
    let parts = [
        [(10.0, 10.0), (30.0, 10.0), (30.0, 30.0), (10.0, 30.0)],
        [(30.0, 10.0), (50.0, 10.0), (50.0, 30.0), (30.0, 30.0)],
        [(50.0, 30.0), (70.0, 30.0), (70.0, 50.0), (50.0, 50.0)],
    ];
    let intent = MultiPolygon::new(parts.map(|ring| Polygon::new(Ring::new(ring.map(|(x, y)| p(x, y)), &Limits::default()).unwrap(), [])));
    let (map, id) = add(&map, CoreKind::WorldRealms, realm(intent, "realm_2"), &mut bk);
    let built = build(&map, &look(LOOK));
    assert!(area(&built, id).is_some_and(|a| !a.is_empty()), "the touching realm is not drawn: {:?}", built.notices);
    let drawn_borders = borders(&built, &[id]);
    assert!(!drawn_borders.is_empty(), "the touching realm has no borders");
    assert!(drawn_borders.iter().all(|b| !inside(b, 30.0 * MU as f64, 20.0 * MU as f64)), "a border is drawn between the realm's own parts");
    assert!(drawn_borders.iter().any(|b| inside(b, 20.0 * MU as f64, 10.0 * MU as f64)), "the realm's outer border is not drawn");
    assert!(
        !built.notices.iter().any(|n| matches!(n, Notice::BordersNotDrawn { .. })),
        "the omitted border between its own parts is reported: {:?}",
        built.notices
    );
}
