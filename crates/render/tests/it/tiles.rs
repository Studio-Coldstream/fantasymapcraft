//! A tile draws what the whole map draws there (#337): `derive` culls realms, the water line and
//! the coast treatment (R5 CO1b) to the area it is asked for before their geometry, and the
//! pixels of every tile stay those of the whole map's list drawn over the same tile.

use std::sync::Arc;

use fantasymapcraft_base::{Limits, MapId, Seed};
use fantasymapcraft_derive::{Budget, CancelToken, DisplayList, Lod, NoProgress, Partition, View, ViewId, Work, build_display_list};
use fantasymapcraft_doc::{
    Bookkeeping, CoreKind, DashPattern, Junction, Line, LineEnd, LineShape, Map, MapKind, MapMeta, ObjectContent, Payload, Realm, RefId, RouteClass,
    RouteCurve, RouteStyle, StepJunction,
};
use fantasymapcraft_geom::{BooleanBudget, GridPoint, GridRect, MultiPolygon};

use super::golden::lines::{land, poly};
use super::render_in;

/// A World look with a water line and three ripples round land, lakes and realms with their
/// border ink.
const LOOK: &[u8] = br##"
id = "tiles"
name = "Tiles"
mode = "world"

[styles."world.land"]
fill = "#d8c49a"
water_line = { distance = 1.5, width = 0.15 }
coast = { smoothing = 0.5, ripples = { count = 3, first = 3.0, spacing = 3.0, growth = 1.2, fade = 0.5, pen = { width = 0.3, swell = 0.4, wobble = 0.3, breaks = 0.0 } } }

[styles."world.water"]
fill = "#9fb8b0"
ink = "#3d6470"

[styles."world.realms"]
ink = "#5a4632"

[styles."world.places"]
fill = "#f4ecd8"
ink = "#4a3a2a"
"##;

/// A jagged ring of `n` points round (`cx`, `cy`) with radii `r` (map units), star-shaped, its
/// radius waving at three seeded scales and each point moved in or out by up to 0.2 map units.
fn jagged(n: usize, (cx, cy): (f64, f64), (rx, ry): (f64, f64), seed: u64) -> Vec<GridPoint> {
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
            let q = |v: f64| (v * 1024.0).round() as i64;
            GridPoint::new(q(cx + (rx * k + d) * cos), q(cy + (ry * k + d) * sin))
        })
        .collect()
}

fn realm(colour: &str, intent: MultiPolygon) -> ObjectContent {
    ObjectContent::new("Realm", Payload::Realm(Realm { colour: RefId::new(colour).unwrap(), parent: None, intent }))
}

/// A World map 2,048 map units square, with nothing on it.
fn empty(bk: &mut Bookkeeping) -> Map {
    let half = 1024 << 10;
    let meta = MapMeta {
        id: MapId::from_bytes([0x37; 16]),
        kind: MapKind::World,
        title: "Tiles".into(),
        extent: GridRect::new(GridPoint::new(-half, -half), GridPoint::new(half, half)),
        seed: Seed(7),
        grid: None,
        min_feature_mu: 0.5,
        limits: Limits::default(),
    };
    Map::new(meta, bk).unwrap()
}

/// A jagged coast with a lake, a square island whose east coast is a map unit short of a tile edge
/// (its water line lies in the next tile, which holds none of its coast), another five map units
/// short of one (only its ripples reach the next tile), two islands far apart
/// under one realm, and two realms across many tiles sharing a slanted border.
fn map() -> Map {
    let mut bk = Bookkeeping::default();
    let mut map = empty(&mut bk);
    let body = |loops: &[Vec<GridPoint>]| MultiPolygon::from_loops(loops, &Limits::default(), &BooleanBudget::default()).unwrap();
    let put = |map: &Map, core: CoreKind, content: ObjectContent, bk: &mut Bookkeeping| map.with_new_object(core, None, content, bk).unwrap().0;
    for b in [
        body(&[jagged(800, (0.0, 0.0), (300.0, 200.0), 1)]),
        poly(&[(-60.0, 540.0), (127.0, 540.0), (127.0, 620.0), (-60.0, 620.0)]),
        // Five map units short of a tile edge: its water line stops short of the next tile, its
        // outer ripples lie in it.
        poly(&[(-250.0, -560.0), (-133.0, -560.0), (-133.0, -460.0), (-250.0, -460.0)]),
        body(&[jagged(60, (-820.0, 700.0), (25.0, 25.0), 2), jagged(60, (820.0, 700.0), (25.0, 25.0), 3)]),
    ] {
        let content = land(&mut bk, b);
        map = put(&map, CoreKind::WorldLand, content, &mut bk);
    }
    let lake = land(&mut bk, poly(&[(-100.0, -50.0), (-60.0, -50.0), (-60.0, -10.0), (-100.0, -10.0)]));
    map = put(&map, CoreKind::WorldWater, lake, &mut bk);
    let cut = [(90.0, -280.0), (60.0, 0.0), (110.0, 260.0)];
    let west: Vec<(f64, f64)> = [(-340.0, 260.0), (-340.0, -280.0)].into_iter().chain(cut).collect();
    let east: Vec<(f64, f64)> = [(340.0, -280.0), (340.0, 260.0)].into_iter().chain(cut.into_iter().rev()).collect();
    let square = |x: f64| poly(&[(x - 40.0, 660.0), (x + 40.0, 660.0), (x + 40.0, 740.0), (x - 40.0, 740.0)]);
    let shores = MultiPolygon::new(square(-820.0).polygons().iter().chain(square(820.0).polygons()).cloned());
    for (colour, intent) in [("realm_1", poly(&west)), ("realm_2", poly(&east)), ("realm_3", shores)] {
        map = put(&map, CoreKind::WorldRealms, realm(colour, intent), &mut bk);
    }
    map
}

fn list(map: &Map, area: GridRect) -> DisplayList {
    let look = fantasymapcraft_derive::pack::read_look(LOOK, &fantasymapcraft_derive::pack::PackLimits::default()).unwrap();
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let packs: [Arc<fantasymapcraft_derive::pack::Pack>; 0] = [];
    let view = View { id: ViewId(1), map, packs: &packs, fonts: fantasymapcraft_derive::Fonts::none(), workers: &fantasymapcraft_derive::InOrder };
    build_display_list(view, &look, Lod::FULL, area, &Partition::none(), &mut work).unwrap().list
}

/// Roads that each cross tiles, or pass just beside one: straight, smooth (bowing out past their
/// steps) and dashed, two of them meeting a third across layers near a tile's corner, those in the
/// upper layer drawn at `opacity` percent.
fn roads(opacity: u8) -> Map {
    let mut bk = Bookkeeping::default();
    let map = empty(&mut bk);
    let (map, over) = map.with_new_node(CoreKind::WorldPlaces, None, "Over", false, &mut bk).unwrap();
    let map = map.with_node_opacity(over, opacity).unwrap();
    let p = |(x, y): (f64, f64)| GridPoint::new((x * 1024.0) as i64, (y * 1024.0) as i64);
    let road = RouteStyle { casing_mu: 6.0, fill_mu: 4.0, dash: None };
    let trail = RouteStyle { casing_mu: 0.0, fill_mu: 0.0, dash: Some(DashPattern { width_mu: 2.0, on_mu: 5.0, off_mu: 3.0 }) };
    let corner = (130.0, -125.5);
    let junction = ObjectContent::new("Junction", Payload::Junction(Junction { at: p(corner) }));
    let (mut map, j) = map.with_new_object(CoreKind::WorldPlaces, None, junction, &mut bk).unwrap();
    for (layer, style, smooth, joins, steps) in [
        (None, road, false, Some(1), vec![(-300.0, -140.0), corner, (420.0, -90.0)]),
        (Some(over), road, false, Some(1), vec![(330.0, -190.0), corner, (-60.0, -70.0)]),
        (Some(over), trail, false, Some(0), vec![corner, (-200.0, 240.0)]),
        // Its middle bows over y = 384, a tile's edge its steps stop short of.
        (None, road, true, None, vec![(-500.0, 200.0), (-450.0, 380.0), (-250.0, 380.0), (-200.0, 200.0)]),
        // Its casing alone reaches the tiles above y = 512.
        (None, road, false, None, vec![(-100.0, 514.0), (100.0, 514.0)]),
    ] {
        let curve = smooth.then_some(RouteCurve::Smooth);
        let line = Line {
            shape: LineShape::Route { class: if style.dash.is_some() { RouteClass::Trail } else { RouteClass::Road }, style, curve },
            steps: steps.into_iter().map(p).collect(),
            seed: Seed(3),
            ends: [LineEnd::Free, LineEnd::Free],
            junctions: joins.map(|step| StepJunction { step, node: j }).into_iter().collect(),
            houses: None,
            bridges: None,
        };
        map = map.with_new_object(CoreKind::WorldPlaces, layer, ObjectContent::new("Road", Payload::Line(line)), &mut bk).unwrap().0;
    }
    assert!(map.check_network().is_ok());
    map
}

/// Asserts each tile of 128 map units of `map`, drawn at one pixel a map unit from its own list, is
/// what the whole map's list draws there.
fn tiles_match(map: &Map) {
    let whole = list(map, map.meta().extent);
    let side = 128 << 10;
    for ty in -8..8 {
        for tx in -8..8 {
            let tile = GridRect::new(GridPoint::new(tx * side, ty * side), GridPoint::new((tx + 1) * side, (ty + 1) * side));
            let own = list(map, tile);
            let (a, b) = (render_in(&whole, tile, 128, 128), render_in(&own, tile, 128, 128));
            assert!(a.rgba() == b.rgba(), "the tile at ({tx}, {ty}) draws unlike the whole map there");
        }
    }
}

#[test]
fn a_tile_draws_what_the_whole_map_draws_there() {
    tiles_match(&map());
}

/// A tile builds only the roads and junctions near it.
#[test]
fn a_tile_draws_the_roads_and_junctions_the_whole_map_draws_there() {
    for opacity in [100, 60] {
        tiles_match(&roads(opacity));
    }
}
