//! A town's bridges in the list (R6 C8): where a street crosses water it is a bridge, worked out
//! from the street and the water as they are, the same in every tile; where it runs along the water
//! the list says why it has none.

use fantasymapcraft_derive::{NoBridgeWhy, Notice, Paint, PathStyle};
use fantasymapcraft_doc::{Bookkeeping, CoreKind, RouteClass, RouteStyle, SurfaceKind};
use fantasymapcraft_geom::{GridPoint, GridRect, MultiPolygon};

use super::add;
use super::lines::{MU, groups_of, inside, p, paths, route};
use super::realms::poly;
use super::surfaces::{built, surface, town};

/// A street 7 m wide on a new City map.
fn street() -> RouteStyle {
    RouteStyle { casing_mu: 14.3, fill_mu: 12.9, dash: None }
}

/// Water 40 map units wide, north to south, from `x`.
fn canal(x: f64) -> MultiPolygon {
    poly(&[(x, -300.0), (x + 40.0, -300.0), (x + 40.0, 300.0), (x, 300.0)])
}

/// The bridge of `id` in a list: its deck and its parapets (the group of two fills after the
/// street's own), and its shadow (a fill of a group of one, in the ink at a lower opacity), if drawn.
fn bridge(built: &fantasymapcraft_derive::Built, id: fantasymapcraft_base::ObjectId) -> Option<(MultiPolygon, MultiPolygon, Option<MultiPolygon>)> {
    let groups = groups_of(built, id);
    let deck = groups.iter().map(|(g, _)| paths(g)).find(|ps| ps.len() == 2 && ps.iter().all(|(_, s, _)| *s == PathStyle::Fill))?;
    let ink = deck[1].2;
    let shadow = groups.iter().map(|(g, _)| paths(g)).find_map(|ps| match &ps[..] {
        [(geom, PathStyle::Fill, Paint::Solid(c))] if matches!(ink, Paint::Solid(i) if c.0[..3] == i.0[..3] && c.0[3] < i.0[3]) => {
            Some(MultiPolygon::clone(geom))
        }
        _ => None,
    });
    Some((MultiPolygon::clone(deck[0].0), MultiPolygon::clone(deck[1].0), shadow))
}

fn at(x: f64, y: f64) -> (f64, f64) {
    (x * MU as f64, y * MU as f64)
}

/// A street across a canal is a bridge over it: its deck spans the water and reaches the banks, its
/// parapets stand either side of the street and not on it, its shadow lies on the water. Moving the
/// water moves the bridge; a street that runs along the water gets none, and the list says why.
#[test]
fn a_street_across_water_is_a_bridge_that_moves_with_it_and_one_along_it_is_told() {
    let mut bk = Bookkeeping::default();
    let (map, _) = add(&town(&mut bk), CoreKind::CityWater, surface(SurfaceKind::Water, canal(-20.0)), &mut bk);
    let (map, across) = add(&map, CoreKind::CityStreets, route(vec![p(-150.0, 0.0), p(150.0, 0.0)], RouteClass::Street, street()), &mut bk);
    let out = built(&map, super::extent());
    let (deck, parapets, shadow) = bridge(&out, across).unwrap_or_else(|| panic!("no bridge: {:?}", groups_of(&out, across).len()));
    for x in [-24.0, 0.0, 24.0] {
        let (qx, qy) = at(x, 0.0);
        assert!(inside(&deck, qx, qy), "the deck misses x = {x}");
    }
    let (qx, qy) = at(60.0, 0.0);
    assert!(!inside(&deck, qx, qy), "the deck runs on along the street");
    let side = 14.3 / 2.0 + 0.6;
    for y in [-side, side] {
        let (qx, qy) = at(0.0, y);
        assert!(inside(&parapets, qx, qy), "no parapet at y = {y}");
    }
    let (qx, qy) = at(0.0, 0.0);
    assert!(!inside(&parapets, qx, qy), "a parapet across the street");
    let shadow = shadow.expect("a shadow");
    let b = shadow.bounds().unwrap();
    assert!(b.min().x >= p(-20.0, 0.0).x && b.max().x <= p(20.0, 0.0).x, "the shadow leaves the water: {b:?}");
    assert!(!out.notices.iter().any(|n| matches!(n, Notice::NoBridge { .. })), "{:?}", out.notices);

    // The water moved east: the bridge with it.
    let mut bk2 = Bookkeeping::default();
    let (moved, _) = add(&town(&mut bk2), CoreKind::CityWater, surface(SurfaceKind::Water, canal(60.0)), &mut bk2);
    let (moved, id) = add(&moved, CoreKind::CityStreets, route(vec![p(-150.0, 0.0), p(150.0, 0.0)], RouteClass::Street, street()), &mut bk2);
    let (deck, _, _) = bridge(&built(&moved, super::extent()), id).expect("a bridge");
    let (qx, qy) = at(80.0, 0.0);
    let (ox, oy) = at(0.0, 0.0);
    assert!(inside(&deck, qx, qy) && !inside(&deck, ox, oy), "the bridge stayed where the water was");

    // Along the water: in at a shallow angle, out again.
    let (map, along) = add(&map, CoreKind::CityStreets, route(vec![p(-40.0, -250.0), p(0.0, -100.0), p(-40.0, 50.0)], RouteClass::Street, street()), &mut bk);
    let out = built(&map, super::extent());
    assert!(bridge(&out, along).is_none(), "a bridge along the water");
    assert!(out.notices.iter().any(|n| matches!(n, Notice::NoBridge { count: 1, why: NoBridgeWhy::Along, .. })), "{:?}", out.notices);
}

/// The list says why a street has no bridge where it ends in the water or crosses more than a bridge
/// spans; a hidden Water layer draws no bridges and says nothing; an islet between two arms of water
/// is bridged over in one bridge; a river narrower than the street is still bridged.
#[test]
fn the_list_says_why_a_street_has_no_bridge_and_bridges_an_islet_and_a_narrow_river() {
    let reasons = |map: &fantasymapcraft_doc::Map| -> Vec<NoBridgeWhy> {
        built(map, super::extent()).notices.into_iter().filter_map(|n| if let Notice::NoBridge { why, .. } = n { Some(why) } else { None }).collect()
    };
    let mut bk = Bookkeeping::default();
    let (map, _) = add(&town(&mut bk), CoreKind::CityWater, surface(SurfaceKind::Water, canal(-20.0)), &mut bk);
    let (ends, id) = add(&map, CoreKind::CityStreets, route(vec![p(-150.0, 0.0), p(0.0, 0.0)], RouteClass::Street, street()), &mut bk);
    assert!(bridge(&built(&ends, super::extent()), id).is_none());
    assert_eq!(reasons(&ends), [NoBridgeWhy::Ends]);

    // 480 map units of water (about 234 m), more than a bridge spans.
    let mut bk = Bookkeeping::default();
    let (lake, _) = add(
        &town(&mut bk),
        CoreKind::CityWater,
        surface(SurfaceKind::Water, poly(&[(-240.0, -300.0), (240.0, -300.0), (240.0, 300.0), (-240.0, 300.0)])),
        &mut bk,
    );
    let (lake, id) = add(&lake, CoreKind::CityStreets, route(vec![p(-280.0, 0.0), p(280.0, 0.0)], RouteClass::Street, street()), &mut bk);
    assert!(bridge(&built(&lake, super::extent()), id).is_none());
    assert_eq!(reasons(&lake), [NoBridgeWhy::TooLong]);

    // Hidden water: no bridge over it, and no word of one.
    let hidden = ends.with_visible(fantasymapcraft_doc::LayerTarget::Core(CoreKind::CityWater), false).unwrap();
    let (hidden, id) = add(&hidden, CoreKind::CityStreets, route(vec![p(-150.0, 20.0), p(150.0, 20.0)], RouteClass::Street, street()), &mut bk);
    let out = built(&hidden, super::extent());
    assert!(bridge(&out, id).is_none() && !out.notices.iter().any(|n| matches!(n, Notice::NoBridge { .. })), "{:?}", out.notices);

    // Two arms of water with an islet 4 map units (2 m) wide between them: one bridge over both.
    let mut bk = Bookkeeping::default();
    let (arms, _) = add(&town(&mut bk), CoreKind::CityWater, surface(SurfaceKind::Water, canal(-42.0)), &mut bk);
    let (arms, _) = add(&arms, CoreKind::CityWater, surface(SurfaceKind::Water, canal(2.0)), &mut bk);
    let (arms, id) = add(&arms, CoreKind::CityStreets, route(vec![p(-150.0, 0.0), p(150.0, 0.0)], RouteClass::Street, street()), &mut bk);
    let out = built(&arms, super::extent());
    let decks: Vec<_> = groups_of(&out, id).iter().map(|(g, _)| paths(g)).filter(|ps| ps.len() == 2).collect();
    assert_eq!(decks.len(), 1, "one bridge over the islet");
    let (deck, _, _) = bridge(&out, id).expect("a bridge");
    for x in [-40.0, 0.0, 40.0] {
        let (qx, qy) = at(x, 0.0);
        assert!(inside(&deck, qx, qy), "the deck misses x = {x}");
    }

    // A ditch 4 map units wide under a street 14 wide: bridged all the same.
    let mut bk = Bookkeeping::default();
    let (ditch, _) =
        add(&town(&mut bk), CoreKind::CityWater, surface(SurfaceKind::Water, poly(&[(-2.0, -300.0), (2.0, -300.0), (2.0, 300.0), (-2.0, 300.0)])), &mut bk);
    let (ditch, id) = add(&ditch, CoreKind::CityStreets, route(vec![p(-150.0, 0.0), p(150.0, 0.0)], RouteClass::Street, street()), &mut bk);
    assert!(bridge(&built(&ditch, super::extent()), id).is_some(), "no bridge over a narrow ditch");
}

/// Of a town's water only what is shown is bridged: a canal on a hidden user layer, or at 0 %, leaves the street as it is without one; a hidden
/// quay leaves the water it was built in. Houses keep off the bridge all the same, so that hiding a layer moves nothing (#1014).
#[test]
fn a_street_runs_on_over_water_that_is_not_shown() {
    use fantasymapcraft_derive::{Budget, CancelToken, NoProgress, Work};
    use fantasymapcraft_doc::LayerTarget;
    let mut bk = Bookkeeping::default();
    let (map, canals) = town(&mut bk).with_new_node(CoreKind::CityWater, None, "Canals", false, &mut bk).unwrap();
    let (map, quays) = map.with_new_node(CoreKind::CityWater, None, "Quays", false, &mut bk).unwrap();
    let (without, id) = add(&map, CoreKind::CityStreets, route(vec![p(-150.0, 0.0), p(150.0, 0.0)], RouteClass::Street, street()), &mut bk);
    let (map, _) = without.with_new_object(CoreKind::CityWater, Some(canals), surface(SurfaceKind::Water, canal(-20.0)), &mut bk).unwrap();
    let street = |map: &fantasymapcraft_doc::Map| -> Vec<fantasymapcraft_derive::Item> {
        groups_of(&built(map, super::extent()), id).into_iter().map(|(g, _)| g.clone()).collect()
    };
    let kept_off = |map: &fantasymapcraft_doc::Map| {
        let cancel = CancelToken::new();
        fantasymapcraft_derive::build::town_bridges(map, &mut Work::new(Budget::default(), &cancel, &NoProgress)).unwrap()
    };
    assert!(bridge(&built(&map, super::extent()), id).is_some());
    for hidden in [map.with_visible(LayerTarget::Node(canals), false).unwrap(), map.with_node_opacity(canals, 0).unwrap()] {
        assert_eq!(street(&hidden), street(&without), "the street is drawn as it is without the canal");
        assert_eq!(kept_off(&hidden), kept_off(&map));
        assert_eq!(street(&hidden.with_visible(LayerTarget::Node(canals), true).unwrap().with_node_opacity(canals, 100).unwrap()), street(&map));
    }
    // A quay across the canal under the street: built ground, so no bridge, until it is hidden.
    let pier = poly(&[(-25.0, -20.0), (25.0, -20.0), (25.0, 20.0), (-25.0, 20.0)]);
    let (map, _) = map.with_new_object(CoreKind::CityWater, Some(quays), surface(SurfaceKind::Quay, pier), &mut bk).unwrap();
    assert!(bridge(&built(&map, super::extent()), id).is_none());
    assert!(bridge(&built(&map.with_visible(LayerTarget::Node(quays), false).unwrap(), super::extent()), id).is_some());
}

/// Two tiles that each hold part of a bridge draw the same bridge: the water it is worked out from
/// is the town's, not the tile's.
#[test]
fn every_tile_draws_the_same_bridge() {
    let mut bk = Bookkeeping::default();
    let (map, _) = add(&town(&mut bk), CoreKind::CityWater, surface(SurfaceKind::Water, canal(-20.0)), &mut bk);
    let (map, _) = add(&map, CoreKind::CityWater, surface(SurfaceKind::Water, canal(400.0)), &mut bk);
    let (map, id) = add(&map, CoreKind::CityStreets, route(vec![p(-150.0, 0.0), p(150.0, 0.0)], RouteClass::Street, street()), &mut bk);
    let west = GridRect::new(GridPoint::new(-1 << 20, -1 << 20), GridPoint::new(p(-5.0, 0.0).x, 1 << 20));
    let east = GridRect::new(GridPoint::new(p(5.0, 0.0).x, -1 << 20), GridPoint::new(1 << 20, 1 << 20));
    let (a, b) = (bridge(&built(&map, west), id).expect("west"), bridge(&built(&map, east), id).expect("east"));
    assert_eq!((a.0, a.1), (b.0, b.1));
}

/// A tile that holds only a bridge's wing or shadow, beyond the street's own band and its deck,
/// draws them as the whole map does: thin strips south of the deck, each compared with the whole.
#[test]
fn a_tile_holding_only_a_wing_or_a_shadow_draws_them_as_the_whole_map_does() {
    let mut bk = Bookkeeping::default();
    let (map, _) = add(&town(&mut bk), CoreKind::CityWater, surface(SurfaceKind::Water, canal(-20.0)), &mut bk);
    let (map, id) = add(&map, CoreKind::CityStreets, route(vec![p(-150.0, 0.0), p(150.0, 0.0)], RouteClass::Street, street()), &mut bk);
    let (deck, parapets, shadow) = bridge(&built(&map, super::extent()), id).expect("a bridge");
    let shadow = shadow.expect("a shadow");
    let meets = |area: &MultiPolygon, region: &GridRect| area.polygons().iter().any(|q| q.outer().bounds().intersects(region));
    let below = deck.bounds().unwrap().max().y;
    // Thin strips, so one holds no more than a wing's tip.
    let step = p(0.0, 1.0 / 16.0).y;
    let mut beyond = 0;
    for k in 0..160 {
        let region = GridRect::new(GridPoint::new(-1 << 20, below + 1 + k * step), GridPoint::new(1 << 20, below + (k + 1) * step));
        let (wing, fall) = (meets(&parapets, &region), meets(&shadow, &region));
        if !wing && !fall {
            continue;
        }
        beyond += 1;
        let tile = bridge(&built(&map, region), id).unwrap_or_else(|| panic!("strip {k} holds a wing ({wing}) or the shadow ({fall}) and draws no bridge"));
        assert_eq!((&tile.0, &tile.1), (&deck, &parapets), "strip {k}: the bridge as the whole map draws it");
        if fall {
            assert_eq!(tile.2.as_ref(), Some(&shadow), "strip {k}: the shadow as the whole map draws it");
        }
    }
    assert!(beyond > 0, "no strip beyond the deck holds a wing or the shadow");
}

/// The town's water is charged as it is read, before the work: an already-cancelled call stops,
/// and a budget smaller than the many overlapping waters it unites is refused, though their union
/// is one small square.
#[test]
fn the_towns_water_is_charged_before_it_is_worked_out_and_stops_when_cancelled() {
    use fantasymapcraft_derive::{Budget, CancelToken, DeriveError, NoProgress, Work};
    let mut bk = Bookkeeping::default();
    let mut map = town(&mut bk);
    for _ in 0..64 {
        map = add(&map, CoreKind::CityWater, surface(SurfaceKind::Water, canal(-20.0)), &mut bk).0;
    }
    let cancel = CancelToken::new();
    let water = fantasymapcraft_derive::build::town_water(&map, &mut Work::new(Budget::default(), &cancel, &NoProgress)).expect("the water");
    assert!(!water.is_empty());
    let union = water.area().rings().map(|r| r.points().len()).sum::<usize>() as u64;
    let small = Budget::new(union * 8).unwrap();
    let r = fantasymapcraft_derive::build::town_water(&map, &mut Work::new(small, &cancel, &NoProgress));
    assert!(matches!(r, Err(DeriveError::OverBudget { .. })), "64 waters charged as one square: {:?}", r.map(|_| ()));
    cancel.cancel();
    let r = fantasymapcraft_derive::build::town_water(&map, &mut Work::new(Budget::default(), &cancel, &NoProgress));
    assert!(matches!(r, Err(DeriveError::Cancelled)), "{:?}", r.map(|_| ()));
}
