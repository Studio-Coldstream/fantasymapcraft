//! Where a World road crosses a river (`build/crossings.rs`): a bridge over a river wide enough to
//! be a band, a ford over a narrower one, every crossing the road makes and none where it makes
//! none; worked out from the road and the rivers as they are, so the same in every tile and moving
//! with the road.

use fantasymapcraft_derive::{Built, Paint, PathStyle};
use fantasymapcraft_doc::{Bookkeeping, CoreKind, LineEnd, LineSide, Map, Payload, RiverBridge, RoadBridges, RouteClass, RouteStyle};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon};

use super::lines::{LOOK, groups_of, inside, p, paths, preset, recoloured, river, route, weights};
use super::{add, build, build_in, look, new_map, square};
use fantasymapcraft_derive::Partition;

/// A road 4 map units wide: a river at least 2 across is bridged, a narrower one forded.
fn road() -> RouteStyle {
    RouteStyle { casing_mu: 4.0, fill_mu: 3.0, dash: None }
}

/// Land from (0, 0) to (200, 200), a wide river west to east at y = 60 and a narrow one at y = 140,
/// each widening towards its mouth in the east; and the wide one.
fn rivers(bk: &mut Bookkeeping) -> (Map, fantasymapcraft_base::ObjectId) {
    let map = new_map(bk);
    let (map, _) = add(&map, CoreKind::WorldLand, square(bk, 0, 0, 200 * super::lines::MU), bk);
    let both = [LineEnd::Free, LineEnd::Free];
    let (map, wide) = add(&map, CoreKind::WorldWater, river(vec![p(10.0, 60.0), p(190.0, 60.0)], preset(0.0, 16.0), 2, LineSide::Last, both), bk);
    let (map, _) = add(&map, CoreKind::WorldWater, river(vec![p(10.0, 140.0), p(190.0, 140.0)], preset(0.0, 2.0), 2, LineSide::Last, both), bk);
    (map, wide)
}

/// What the list draws for `id`'s crossings: each bridge's deck, planks and parapets (a group of fills
/// whose last is in the Places layer's ink), each ford's gap (a group clipped to it, the water in
/// the Water layer's fill) and its stones (a group of a fill and a stroke in the ink).
#[derive(Debug, PartialEq)]
struct Drawn {
    bridges: Vec<(MultiPolygon, MultiPolygon)>,
    gaps: Vec<MultiPolygon>,
    stones: Vec<MultiPolygon>,
}

fn drawn(built: &Built, id: fantasymapcraft_base::ObjectId) -> Drawn {
    let solid = |hex: u32| Paint::Solid(fantasymapcraft_pack::Colour([(hex >> 16) as u8, (hex >> 8) as u8, hex as u8, 0xff]));
    let (ink, water) = (solid(0x4a3a2a), solid(0x9fb8b0));
    let mut out = Drawn { bridges: Vec::new(), gaps: Vec::new(), stones: Vec::new() };
    for (group, clip) in groups_of(built, id) {
        match (&paths(group)[..], clip) {
            ([.., (deck, PathStyle::Fill, _), (_, PathStyle::Fill, _), (parapets, PathStyle::Fill, i)], None) if *i == ink => {
                out.bridges.push((MultiPolygon::clone(deck), MultiPolygon::clone(parapets)))
            }
            ([(_, PathStyle::Fill, w), (_, PathStyle::Stroke { .. }, _)], Some(gap)) if *w == water => out.gaps.push(MultiPolygon::clone(&gap)),
            ([(stones, PathStyle::Fill, _), (_, PathStyle::Stroke { .. }, i)], None) if *i == ink => out.stones.push(MultiPolygon::clone(stones)),
            _ => {}
        }
    }
    out.bridges.sort_by_key(|b| b.0.bounds().map(|r| (r.min().y, r.min().x)));
    out.gaps.sort_by_key(|g| g.bounds().map(|r| (r.min().y, r.min().x)));
    out.stones.sort_by_key(|g| g.bounds().map(|r| (r.min().y, r.min().x)));
    out
}

fn at(x: f64, y: f64) -> (f64, f64) {
    let q = p(x, y);
    (q.x as f64, q.y as f64)
}

/// A road across both rivers has a bridge over the wide one and a ford over the narrow one, and
/// nothing else: as many crossings as rivers it crosses. A road between them, and one that ends in
/// the wide river, have none.
#[test]
fn a_road_has_a_bridge_over_a_wide_river_a_ford_over_a_narrow_one_and_no_other_crossing() {
    let mut bk = Bookkeeping::default();
    let (map, _) = rivers(&mut bk);
    let (map, across) = add(&map, CoreKind::WorldPlaces, route(vec![p(100.0, 20.0), p(100.0, 180.0)], RouteClass::Road, road()), &mut bk);
    let (map, between) = add(&map, CoreKind::WorldPlaces, route(vec![p(20.0, 100.0), p(180.0, 100.0)], RouteClass::Road, road()), &mut bk);
    let (map, ends) = add(&map, CoreKind::WorldPlaces, route(vec![p(150.0, 20.0), p(150.0, 60.0)], RouteClass::Trail, road()), &mut bk);
    let built = build(&map, &look(LOOK));
    let made = drawn(&built, across);
    assert_eq!((made.bridges.len(), made.gaps.len(), made.stones.len()), (1, 1, 1), "{made:?}");
    let (deck, parapets) = &made.bridges[0];
    let (x, y) = at(100.0, 60.0);
    assert!(inside(deck, x, y) && !inside(parapets, x, y), "the deck spans the wide river under the road");
    let (x, y) = at(100.0, 140.0);
    assert!(inside(&made.gaps[0], x, y), "the ford's gap is where the road crosses the narrow river");
    let stones = made.stones[0].bounds().unwrap();
    assert!(stones.min().y < p(0.0, 140.0).y && stones.max().y > p(0.0, 140.0).y, "its stones lie across the river: {stones:?}");
    assert!(stones.max().y - stones.min().y < p(0.0, 12.0).y, "and near it");
    for none in [between, ends] {
        assert_eq!(drawn(&built, none), Drawn { bridges: Vec::new(), gaps: Vec::new(), stones: Vec::new() }, "no crossing for {none:?}");
    }
}

/// A river that is not shown is not crossed, whichever way it is hidden: the road is drawn as if the river were not there, in the whole map,
/// in a tile and in a list that keeps to a room alike; and once it is shown again its crossing is as before (#1014).
#[test]
fn a_road_runs_on_over_a_river_that_is_not_shown() {
    use fantasymapcraft_derive::{Budget, CancelToken, Fonts, InOrder, Item, Lod, NoProgress, View, ViewId, Work, build_display_list};
    use fantasymapcraft_doc::LayerTarget;
    let mut bk = Bookkeeping::default();
    let (map, _) = add(&new_map(&mut bk), CoreKind::WorldLand, square(&mut bk, 0, 0, 200 * super::lines::MU), &mut bk);
    let both = [LineEnd::Free, LineEnd::Free];
    let course = |y: f64, wide: f64| river(vec![p(10.0, y), p(190.0, y)], preset(0.0, wide), 2, LineSide::Last, both);
    let (map, _) = add(&map, CoreKind::WorldWater, course(140.0, 2.0), &mut bk);
    let (map, group) = map.with_new_node(CoreKind::WorldWater, None, "Old rivers", true, &mut bk).unwrap();
    let (map, layer) = map.with_new_node(CoreKind::WorldWater, Some(group), "Wide", false, &mut bk).unwrap();
    let cross = || route(vec![p(100.0, 20.0), p(100.0, 180.0)], RouteClass::Road, road());
    let (without, id) = add(&map, CoreKind::WorldPlaces, cross(), &mut bk);
    let (with, _) = without.with_new_object(CoreKind::WorldWater, Some(layer), course(60.0, 16.0), &mut bk).unwrap();
    let list = |map: &Map, region: GridRect, room: bool| {
        let cancel = CancelToken::new();
        let work = Work::new(Budget::default(), &cancel, &NoProgress);
        let mut work = if room { work.in_room(1 << 32) } else { work };
        let view = View { id: ViewId(1), map, packs: &[], fonts: Fonts::none(), workers: &InOrder };
        build_display_list(view, &look(LOOK), Lod::FULL, region, &Partition::none(), &mut work).unwrap()
    };
    let of_the_road = |built: &Built| -> Vec<Item> { groups_of(built, id).into_iter().map(|(g, _)| g.clone()).collect() };
    let whole = GridRect::new(GridPoint::new(-1 << 20, -1 << 20), GridPoint::new(1 << 20, 1 << 20));
    let tile = GridRect::new(p(90.0, 40.0), p(110.0, 80.0));
    for region in [whole, tile] {
        for room in [false, true] {
            let shown = list(&with, region, room);
            assert_eq!(drawn(&shown, id).bridges.len(), 1);
            for (how, hidden) in [
                ("its layer", with.with_visible(LayerTarget::Node(layer), false).unwrap()),
                ("its group", with.with_visible(LayerTarget::Node(group), false).unwrap()),
                ("at 0 %", with.with_node_opacity(layer, 0).unwrap()),
            ] {
                let built = list(&hidden, region, room);
                assert_eq!(of_the_road(&built), of_the_road(&list(&without, region, room)), "{how}, in {region:?}, room {room}");
                assert!(drawn(&built, id).bridges.is_empty() && (region == tile || drawn(&built, id).gaps.len() == 1), "the river shown is still forded");
                assert!(!built.notices.iter().any(|n| matches!(n, fantasymapcraft_derive::Notice::NoBridge { .. })), "{:?}", built.notices);
                let again = hidden.with_visible(LayerTarget::Node(layer), true).unwrap().with_visible(LayerTarget::Node(group), true).unwrap();
                let again = list(&again.with_node_opacity(layer, 100).unwrap(), region, room);
                assert_eq!(drawn(&again, id), drawn(&shown, id), "{how}, shown again");
            }
        }
    }
}

/// Two tiles that each hold part of a bridge and of a ford draw them as the whole map does: the
/// rivers they are worked out from are the map's, not the tile's.
#[test]
fn every_tile_draws_the_crossings_the_whole_map_draws() {
    let mut bk = Bookkeeping::default();
    let (map, wide) = rivers(&mut bk);
    let (map, id) = add(&map, CoreKind::WorldPlaces, route(vec![p(100.0, 20.0), p(100.0, 180.0)], RouteClass::Road, road()), &mut bk);
    let built_whole = build(&map, &look(LOOK));
    let whole = drawn(&built_whole, id);
    let tile = |r: GridRect| drawn(&build_in(&map, &look(LOOK), r, &Partition::none()), id);
    let west = GridRect::new(GridPoint::new(-1 << 20, -1 << 20), GridPoint::new(p(99.5, 0.0).x, 1 << 20));
    let east = GridRect::new(GridPoint::new(p(100.5, 0.0).x, -1 << 20), GridPoint::new(1 << 20, 1 << 20));
    assert_eq!(tile(west), whole, "the west tile");
    assert_eq!(tile(east), whole, "the east tile");
    // A tile holding the bridge only.
    let north = GridRect::new(GridPoint::new(-1 << 20, -1 << 20), GridPoint::new(1 << 20, p(0.0, 100.0).y));
    let only = tile(north);
    assert_eq!((&only.bridges, only.gaps.len()), (&whole.bridges, 0));
    // A strip holding only the end of the deck on the north bank, and none of the river.
    let top = whole.bridges[0].0.bounds().unwrap().min().y;
    let strip = GridRect::new(GridPoint::new(-1 << 20, top), GridPoint::new(1 << 20, top + p(0.0, 0.25).y));
    let river =
        groups_of(&built_whole, wide).iter().flat_map(|(g, _)| paths(g)).find_map(|(m, s, _)| (s == PathStyle::Fill).then(|| MultiPolygon::clone(m))).unwrap();
    let (x0, x1) = (p(80.0, 0.0).x, p(120.0, 0.0).x);
    let dry = (x0..=x1).step_by(64).all(|x| (top..=top + p(0.0, 0.25).y).step_by(16).all(|y| !inside(&river, x as f64, y as f64)));
    assert!(dry, "the strip holds none of the river near the road");
    assert_eq!(tile(strip).bridges, whole.bridges, "a tile with the deck's end and no river draws the bridge");
}

/// A road moved keeps its crossings where it now crosses: nothing is stored, so the bridge and the
/// ford are worked out again from the road as it is.
#[test]
fn a_moved_road_keeps_its_crossings_where_it_now_crosses() {
    let mut bk = Bookkeeping::default();
    let (map, _) = rivers(&mut bk);
    let (before, id) = add(&map, CoreKind::WorldPlaces, route(vec![p(100.0, 20.0), p(100.0, 180.0)], RouteClass::Road, road()), &mut bk);
    let moved = before.with_object(id, route(vec![p(130.0, 20.0), p(130.0, 180.0)], RouteClass::Road, road()), &mut bk).unwrap();
    let (was, now) = (drawn(&build(&before, &look(LOOK)), id), drawn(&build(&moved, &look(LOOK)), id));
    assert_eq!((now.bridges.len(), now.gaps.len()), (1, 1), "{now:?}");
    let (x, y) = at(130.0, 60.0);
    let (ox, oy) = at(100.0, 60.0);
    assert!(inside(&now.bridges[0].0, x, y) && !inside(&now.bridges[0].0, ox, oy), "the bridge moved with the road");
    assert!(inside(&was.bridges[0].0, ox, oy));
    let (x, y) = at(130.0, 140.0);
    assert!(inside(&now.gaps[0], x, y), "and the ford");
}

/// Codex on #894: the thinnest road a map takes still crosses (its stones are no thinner than the
/// narrowest line a style takes, so its style is not refused).
#[test]
fn the_thinnest_road_still_crosses_the_rivers() {
    let mut bk = Bookkeeping::default();
    let (map, _) = rivers(&mut bk);
    let thin = RouteStyle { casing_mu: fantasymapcraft_doc::line::MIN_ROUTE_WIDTH_MU, fill_mu: fantasymapcraft_doc::line::MIN_ROUTE_WIDTH_MU, dash: None };
    let (map, id) = add(&map, CoreKind::WorldPlaces, route(vec![p(100.0, 20.0), p(100.0, 180.0)], RouteClass::Road, thin), &mut bk);
    let built = build(&map, &look(LOOK));
    let made = drawn(&built, id);
    assert_eq!(made.bridges.len() + made.gaps.len(), 2, "both rivers crossed: {made:?} {:?}", built.notices);
}

/// Codex on #894: a crossing search is charged to the build's work as it reads and builds, a
/// failed or stopped one included: out of work part way, it stops with the build's error, and a
/// cancelled build is not searched.
#[test]
fn a_crossing_search_is_charged_to_the_work_and_stops_with_it() {
    use fantasymapcraft_derive::build::crossings_of;
    use fantasymapcraft_derive::{Budget, CancelToken, DeriveError, NoProgress, Work};
    use fantasymapcraft_doc::Payload;
    let mut bk = Bookkeeping::default();
    let map = new_map(&mut bk);
    let ring =
        fantasymapcraft_geom::Ring::new([p(10.0, 50.0), p(190.0, 50.0), p(190.0, 70.0), p(10.0, 70.0)], &fantasymapcraft_base::Limits::default()).unwrap();
    let area = MultiPolygon::new([fantasymapcraft_geom::Polygon::new(ring.with_winding(fantasymapcraft_geom::Winding::CounterClockwise), [])]);
    let water = fantasymapcraft_lines::bridge::Water::new(area, &fantasymapcraft_lines::LinesBudget::default()).unwrap();
    let road = route(vec![p(100.0, 20.0), p(100.0, 180.0)], RouteClass::Road, road());
    let Payload::Line(line) = road.payload else { panic!() };
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let full = crossings_of(&map, &line, &look(LOOK), &water, &mut work).unwrap().unwrap().unwrap();
    assert_eq!(full.bridges.len(), 1);
    let cost = work.spent();
    assert!(cost > full.read, "what was read and what was built: {cost} for {} edges read", full.read);
    // Each allowance short of the whole stops the search: never a result, never past it.
    for short in [cost / 4, cost / 2, cost - 1] {
        let mut work = Work::new(Budget::new(short).unwrap(), &cancel, &NoProgress);
        let got = crossings_of(&map, &line, &look(LOOK), &water, &mut work);
        assert!(matches!(got, Err(DeriveError::OverBudget { .. })), "{short} of {cost}: {:?}", got.map(|_| ()));
        assert!(work.spent() <= short);
    }
    cancel.cancel();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    assert!(matches!(crossings_of(&map, &line, &look(LOOK), &water, &mut work), Err(DeriveError::Cancelled)));
}

/// Codex on #894: each bridge's shadow reads the river near it, and is charged its points before
/// the work, so many bridges over one detailed river spend that river's points each; out of work
/// or cancelled, the shadow fails with the build's error.
#[test]
fn many_bridge_shadows_over_one_detailed_river_are_charged_to_the_work() {
    use fantasymapcraft_base::{Limits, Mu};
    use fantasymapcraft_derive::build::{bridge_shadow, crossings_of};
    use fantasymapcraft_derive::{Budget, CancelToken, DeriveError, NoProgress, Work};
    use fantasymapcraft_doc::Payload;
    use fantasymapcraft_geom::{Polygon, Ring, Winding};
    use fantasymapcraft_lines::LinesBudget;
    use fantasymapcraft_lines::bridge::{BridgeStyle, Water};
    let mut bk = Bookkeeping::default();
    let map = new_map(&mut bk);
    // A river from x = 90 to 110, its west bank a zigzag of `detail` points.
    let river = |detail: usize| {
        let mut pts: Vec<GridPoint> = (0..detail).map(|i| p(90.0 + 0.1 * (i % 2) as f64, 190.0 - 180.0 * i as f64 / (detail - 1) as f64)).collect();
        pts.extend([p(110.0, 10.0), p(110.0, 190.0)]);
        let ring = Ring::new(pts, &Limits::default()).unwrap().with_winding(Winding::CounterClockwise);
        Water::new(MultiPolygon::new([Polygon::new(ring, [])]), &LinesBudget::default()).unwrap()
    };
    let cancel = CancelToken::new();
    let mut decks = Vec::new();
    for k in 0..6 {
        let y = 30.0 + 25.0 * f64::from(k);
        let road = route(vec![p(20.0, y), p(180.0, y)], RouteClass::Road, road());
        let Payload::Line(line) = road.payload else { panic!() };
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        let c = crossings_of(&map, &line, &look(LOOK), &river(2), &mut work).unwrap().unwrap().unwrap();
        decks.extend(c.bridges.into_iter().map(|b| b.deck));
    }
    assert_eq!(decks.len(), 6);
    let style = BridgeStyle {
        deck: Mu(5.0),
        parapet: Mu(0.5),
        reach: Mu(2.0),
        wing: Mu(2.0),
        min_span: Mu(1.0),
        max_span: Mu(300.0),
        min_sine: 0.34,
        island: Mu(8.0),
        shadow: [Mu(0.5), Mu(0.8)],
        planks: None,
    };
    let spent = |w: &Water| {
        let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
        for deck in &decks {
            assert!(!bridge_shadow(deck, w, &style, &Limits::default(), &mut work).unwrap().unwrap().is_empty());
        }
        work.spent()
    };
    let (plain, detailed) = (spent(&river(2)), spent(&river(1000)));
    assert!(detailed >= plain + 6 * 998, "each shadow is charged the river's points: {plain} then {detailed}");
    let mut work = Work::new(Budget::new(detailed / 12).unwrap(), &cancel, &NoProgress);
    let got: Result<Vec<_>, _> = decks.iter().map(|d| bridge_shadow(d, &river(1000), &style, &Limits::default(), &mut work)).collect();
    assert!(matches!(got, Err(DeriveError::OverBudget { .. })), "{:?}", got.map(|_| ()));
    cancel.cancel();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    assert!(matches!(bridge_shadow(&decks[0], &river(1000), &style, &Limits::default(), &mut work), Err(DeriveError::Cancelled)));
}

/// D272: a ford shows the river it crosses in that river's colours: of two along one bed, the upper one's.
#[test]
fn a_ford_is_in_the_colour_of_the_river_on_top() {
    let red = [200, 20, 20, 255];
    let mut bk = Bookkeeping::default();
    let map = new_map(&mut bk);
    let (mut map, _) = add(&map, CoreKind::WorldLand, square(&mut bk, 0, 0, 200 * super::lines::MU), &mut bk);
    let mut beds = Vec::new();
    for _ in 0..2 {
        let content = river(vec![p(10.0, 140.0), p(190.0, 140.0)], preset(0.0, 2.0), 2, LineSide::Last, [LineEnd::Free, LineEnd::Free]);
        let (m, id) = add(&map, CoreKind::WorldWater, content, &mut bk);
        map = m;
        beds.push(id);
    }
    let (map, id) = add(&map, CoreKind::WorldPlaces, route(vec![p(100.0, 100.0), p(100.0, 180.0)], RouteClass::Road, road()), &mut bk);
    // The most of the river's own colour that shows where the road fords it.
    let shows = |river| {
        let mut bk = bk.clone();
        let built = build(&recoloured(&map, river, "sea", red, &mut bk), &look(LOOK));
        assert!(groups_of(&built, id).iter().any(|(_, clip)| clip.is_some()), "the road fords the rivers");
        let at = (0..=30).flat_map(|i| (0..=20).map(move |k| at(98.5 + 0.1 * f64::from(i), 139.0 + 0.1 * f64::from(k))));
        at.map(|(x, y)| weights(&built, built.list.items(), x, y).get(&red).copied().unwrap_or(0.0)).fold(0.0, f64::max)
    };
    assert_eq!(shows(beds[0]), 0.0, "the river below shows through the one above");
    assert!(shows(beds[1]) > 0.9);
}

/// A look that draws its rivers' banks wide shows them along the river at a ford, never across it where the water is cut
/// to the road's gap.
#[test]
fn wide_banks_do_not_cross_the_river_at_a_ford() {
    let mut bk = Bookkeeping::default();
    let (map, _) = rivers(&mut bk);
    let (map, id) = add(&map, CoreKind::WorldPlaces, route(vec![p(100.0, 100.0), p(100.0, 180.0)], RouteClass::Road, road()), &mut bk);
    let ink = "fill = \"#9fb8b0\"\nink = \"#3d6470\"\n";
    let wide = LOOK.replace(ink, &format!("{ink}water_line = {{ distance = 0.4, width = 0.8 }}\n"));
    assert_ne!(wide, LOOK);
    let built = build(&map, &look(&wide));
    let gap = drawn(&built, id).gaps[0].bounds().unwrap();
    let ford = groups_of(&built, id).into_iter().find(|(_, clip)| clip.is_some()).unwrap().0;
    let paths = paths(ford);
    let Some((water, PathStyle::Stroke { width }, _)) = paths.last() else { panic!("no banks at the ford: {paths:?}") };
    // The road runs north to south, so the water is cut at its west and east.
    let cut = water.bounds().unwrap();
    let rounding = 2;
    assert!(cut.min().x + width.0 / 2 <= gap.min().x + rounding && cut.max().x - width.0 / 2 >= gap.max().x - rounding, "{cut:?} {gap:?} {width:?}");
}

/// Two rivers a thin trail crosses close together have one bridge, for its bridge is that of a wider road: two would lie over
/// each other. A road as wide as that has the two it had where they have room.
#[test]
fn a_thin_trails_bridges_never_lie_over_each_other() {
    let bridges = |wide: f64, apart: f64| {
        let mut bk = Bookkeeping::default();
        let map = new_map(&mut bk);
        let (map, _) = add(&map, CoreKind::WorldLand, square(&mut bk, 0, 0, 200 * super::lines::MU), &mut bk);
        let both = [LineEnd::Free, LineEnd::Free];
        let banks = |y: f64| river(vec![p(10.0, y), p(190.0, y)], preset(0.0, 12.0), 2, LineSide::Last, both);
        let (map, _) = add(&map, CoreKind::WorldWater, banks(80.0), &mut bk);
        let (map, _) = add(&map, CoreKind::WorldWater, banks(92.0 + apart), &mut bk);
        let style = RouteStyle { casing_mu: wide, fill_mu: wide, dash: None };
        let (map, id) = add(&map, CoreKind::WorldPlaces, route(vec![p(170.0, 40.0), p(170.0, 170.0)], RouteClass::Trail, style), &mut bk);
        let made = drawn(&build(&map, &look(LOOK)), id).bridges;
        for pair in made.windows(2) {
            let (a, b) = (pair[0].0.bounds().unwrap(), pair[1].0.bounds().unwrap());
            assert!(a.max().y < b.min().y, "{wide} wide, {apart} apart: {a:?} {b:?}");
        }
        made.len()
    };
    assert_eq!(bridges(0.1, 1.0), 1);
    assert_eq!(bridges(0.1, 7.0), 1);
    assert_eq!(bridges(0.1, 40.0), 2);
    assert_eq!(bridges(5.0, 9.0), 2);
}

/// A trail's bridge is as large as a usual road's nearly is, or it is not seen as one, whatever the trail's own width; a road wider
/// than that has the bridge its width gives, and which rivers are bridged hangs on the road's own width.
#[test]
fn a_thin_trails_bridge_is_no_smaller_than_one_a_reader_sees() {
    let bridged = |wide: f64| {
        let mut bk = Bookkeeping::default();
        let (map, _) = rivers(&mut bk);
        let style = RouteStyle { casing_mu: wide, fill_mu: wide, dash: None };
        let (map, id) = add(&map, CoreKind::WorldPlaces, route(vec![p(100.0, 20.0), p(100.0, 180.0)], RouteClass::Trail, style), &mut bk);
        let made = drawn(&build(&map, &look(LOOK)), id);
        let decks: Vec<i64> = made.bridges.iter().filter_map(|b| b.0.bounds()).map(|r| r.max().x - r.min().x).collect();
        (decks, made.gaps.len())
    };
    let (faint, thin, wide) = (bridged(0.5), bridged(1.8), bridged(5.5));
    let across = |d: &(Vec<i64>, usize)| d.0[0] as f64 / super::lines::MU as f64;
    assert_eq!(across(&faint), across(&thin), "{faint:?} {thin:?}");
    assert!(across(&thin) > across(&wide) / 2.0 && across(&thin) < across(&wide), "{thin:?} {wide:?}");
    assert!(faint.0.len() >= wide.0.len(), "a finer road bridges what a wide one does, at least: {faint:?} {wide:?}");
}

/// A road says how large its bridges are, all of them or those over one river, and that there are none: a larger one is the bridge where
/// it was, wider and farther onto the banks; with none, neither a bridge nor a ford is drawn, and the road and the rivers are as they
/// were. A tile draws a large one where only its end shows.
#[test]
fn a_roads_bridges_have_the_size_it_says_over_each_river() {
    let mut bk = Bookkeeping::default();
    let (map, wide) = rivers(&mut bk);
    let made = |bridges: Option<RoadBridges>, bk: &mut Bookkeeping| {
        let mut content = route(vec![p(100.0, 10.0), p(100.0, 190.0)], RouteClass::Road, road());
        let Payload::Line(line) = &mut content.payload else { unreachable!() };
        line.bridges = bridges;
        let (map, id) = add(&map, CoreKind::WorldPlaces, content, bk);
        (drawn(&build(&map, &look(LOOK)), id), map, id)
    };
    let all = |size| Some(RoadBridges { size: Some(size), over: Vec::new() });
    let over = |size| Some(RoadBridges { size: None, over: vec![RiverBridge { river: wide, size }] });
    let (usual, ..) = made(None, &mut bk);
    assert!(usual.bridges.len() == 1 && usual.gaps.len() == 1, "{usual:?}");
    let bounds = |d: &Drawn| d.bridges[0].0.bounds().unwrap();
    for bridges in [all(2.5), over(2.5)] {
        let (large, map, id) = made(bridges, &mut bk);
        let (a, b) = (bounds(&usual), bounds(&large));
        assert!(b.min().x < a.min().x && b.max().x > a.max().x && b.min().y < a.min().y && b.max().y > a.max().y, "{a:?} {b:?}");
        assert!((b.min().x + b.max().x - a.min().x - a.max().x).abs() <= 4 && large.gaps == usual.gaps, "where it was, the ford as it was");
        let end = GridRect::new(GridPoint::new(b.min().x, b.min().y), GridPoint::new(b.min().x + 200, b.min().y + 200));
        let tile = drawn(&build_in(&map, &look(LOOK), end, &Partition::none()), id);
        assert_eq!(tile.bridges, large.bridges, "a tile at its corner");
    }
    let (small, ..) = made(all(0.5), &mut bk);
    assert!(
        bounds(&small).max().y < bounds(&usual).max().y && bounds(&small).max().x - bounds(&small).min().x >= 4 * super::lines::MU,
        "no narrower than the road"
    );
    let (none, ..) = made(all(0.0), &mut bk);
    assert!(none.bridges.is_empty() && none.gaps.is_empty() && none.stones.is_empty(), "{none:?}");
    let (ford_only, ..) = made(over(0.0), &mut bk);
    assert!(ford_only.bridges.is_empty() && ford_only.gaps == usual.gaps);
}

/// A wide road's large bridge reaches far past its river: a tile at either end of it, where the river is nowhere near, draws the end, wings and
/// shadow as the whole map does, also in a build that keeps to a room and so makes only the rivers near it (Codex's review of run 8).
#[test]
fn a_tile_at_the_end_of_a_large_bridge_draws_it_as_the_whole_map_does() {
    use super::lines::MU;
    use fantasymapcraft_derive::{Budget, CancelToken, Fonts, InOrder, Lod, NoProgress, View, ViewId, Work, build_display_list};
    for (size, wide) in [(8.0, 20.0), (1.0, 160.0)] {
        let mut bk = Bookkeeping::default();
        let map = new_map(&mut bk);
        let (map, _) = add(&map, CoreKind::WorldLand, square(&mut bk, -900 * MU, -900 * MU, 1800 * MU), &mut bk);
        // As wide all along as the road is, so it is bridged.
        let even = fantasymapcraft_doc::RiverPreset { taper: -1.0, jaggedness: 0.0, ..preset(0.0, wide) };
        // Steps close together, as a river drawn has them: one that may curve far from its steps is made for tiles farther off.
        let across = river((-16..=16).map(|i| p(f64::from(i) * 50.0, 0.0)).collect(), even, 3, LineSide::Last, [LineEnd::Free, LineEnd::Free]);
        let (map, _) = add(&map, CoreKind::WorldWater, across, &mut bk);
        let mut content = route(vec![p(0.0, -800.0), p(0.0, 800.0)], RouteClass::Road, RouteStyle { casing_mu: wide, fill_mu: wide * 0.75, dash: None });
        let Payload::Line(line) = &mut content.payload else { unreachable!() };
        line.bridges = Some(RoadBridges { size: Some(size), over: Vec::new() });
        let (map, id) = add(&map, CoreKind::WorldPlaces, content, &mut bk);
        let whole = drawn(&build(&map, &look(LOOK)), id);
        let [(deck, parapets)] = &whole.bridges[..] else { panic!("one bridge: {whole:?}") };
        let all = deck.bounds().unwrap().union(parapets.bounds().unwrap());
        assert!(all.max().y > (wide as i64 / 2 + 64) * MU, "it reaches past the river's margin: {all:?}");
        for (x, y) in [(all.min().x, all.min().y), (all.max().x, all.max().y), (0, all.max().y), (0, all.min().y)] {
            let tile = GridRect::new(GridPoint::new(x - 4 * MU, y - 4 * MU), GridPoint::new(x + 4 * MU, y + 4 * MU));
            for room in [None, Some(1 << 32)] {
                let cancel = CancelToken::new();
                let work = Work::new(Budget::default(), &cancel, &NoProgress);
                let mut work = if let Some(room) = room { work.in_room(room) } else { work };
                let view = View { id: ViewId(1), map: &map, packs: &[], fonts: Fonts::none(), workers: &InOrder };
                let built = build_display_list(view, &look(LOOK), Lod::FULL, tile, &Partition::none(), &mut work).unwrap();
                assert_eq!(drawn(&built, id).bridges, whole.bridges, "size {size}, at {x}, {y}, room {room:?}");
            }
        }
    }
}

/// Looking for how far off a map's bridges reach is a look at each of its rivers and each of its roads, once a build, whatever they are of
/// each: twice as many of both is about twice the work, not four times. All of it is charged, the rivers a road names for its bridges too, so
/// a build with too little left stops there (Codex's second review of run 8).
#[test]
fn looking_for_far_bridges_costs_as_much_as_there_are_roads_and_rivers() {
    use fantasymapcraft_derive::{Budget, CancelToken, Fonts, InOrder, Lod, NoProgress, View, ViewId, Work, build_display_list};
    let map_of = |roads: usize, rivers: usize, named: usize| {
        let mut bk = Bookkeeping::default();
        let mut map = new_map(&mut bk);
        let mut ids = Vec::new();
        for k in 0..rivers {
            let y = 400.0 + k as f64 / 10.0;
            let r = river(vec![p(-600.0, y), p(-580.0, y)], preset(0.0, 2.0), 2, LineSide::Last, [LineEnd::Free, LineEnd::Free]);
            let (next, id) = add(&map, CoreKind::WorldWater, r, &mut bk);
            map = next;
            ids.push(id);
        }
        // One river and one road in the tile, so that it asks.
        map = add(&map, CoreKind::WorldWater, river(vec![p(-20.0, 0.0), p(20.0, 0.0)], preset(0.0, 8.0), 2, LineSide::Last, [LineEnd::Free; 2]), &mut bk).0;
        for k in 0..roads {
            let x = if k == 0 { 0.0 } else { 500.0 + k as f64 / 10.0 };
            let mut content = route(vec![p(x, -20.0), p(x, 20.0)], RouteClass::Road, road());
            let Payload::Line(line) = &mut content.payload else { unreachable!() };
            let over: Vec<_> = ids.iter().take(named).map(|&river| RiverBridge { river, size: 2.0 }).collect();
            line.bridges = (!over.is_empty()).then_some(RoadBridges { size: None, over });
            map = add(&map, CoreKind::WorldPlaces, content, &mut bk).0;
        }
        map
    };
    let made = |map: &Map, budget: Budget| {
        let cancel = CancelToken::new();
        let mut work = Work::new(budget, &cancel, &NoProgress).in_room(1 << 32);
        let view = View { id: ViewId(1), map, packs: &[], fonts: Fonts::none(), workers: &InOrder };
        let tile = GridRect::new(p(-8.0, -8.0), p(8.0, 8.0));
        build_display_list(view, &look(LOOK), Lod::FULL, tile, &Partition::none(), &mut work).map(|_| work.spent())
    };
    let spent = |roads, rivers, named| made(&map_of(roads, rivers, named), Budget::default()).unwrap();
    let (few, many) = (spent(400, 400, 0), spent(800, 800, 0));
    assert!(many < 5 * few / 2, "{few} steps for 400 of each, {many} for 800");
    // Every river and every named one is paid for.
    let (without, rivers, named) = (spent(400, 100, 0), spent(400, 500, 0), spent(400, 100, 100));
    assert!(rivers >= without + 2 * 400 && named >= without + 2 * 400 * 100, "{without}, {rivers} with 400 more rivers, {named} with 100 named by each");
    assert!(
        matches!(made(&map_of(400, 400, 0), Budget::new(few / 2).unwrap()), Err(fantasymapcraft_derive::DeriveError::OverBudget { .. })),
        "it stops where its work ends"
    );
}
