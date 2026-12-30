//! A town's squares, gardens, fields, water and quays in the list (R6 C2): edges below every fill
//! where streets and rivers open into them, colours from the look's palette, and furrows.

use std::sync::Arc;

use fantasymapcraft_base::{Limits, MapId, ObjectId, Seed};
use fantasymapcraft_derive::{Budget, Built, CancelToken, InOrder, Item, NoProgress, Notice, Paint, PathStyle, View, ViewId, Work, build_display_list};
use fantasymapcraft_doc::{
    Bookkeeping, CoreKind, GroundCover, LayerTarget, LineEnd, LineSide, Map, MapKind, MapMeta, ObjectContent, Payload, Surface, SurfaceKind,
};
use fantasymapcraft_geom::{BoolOp, BooleanBudget, GridRect, MultiPolygon, boolean};

use super::biomes::square;
use super::lines::{p, paths, preset, river};
use super::realms::poly;
use super::{add, extent, look};

pub const LOOK: &str = r##"
id = "town"
name = "Town"
mode = "city"

[styles."city.paper"]
fill = "#e0d8c0"

[styles."city.ground"]
fill = "#e0d8c0"
ink = "#202020"

[styles."city.water"]
fill = "#7090b0"
ink = "#202020"

[styles."city.streets"]
fill = "#f8f0e0"
ink = "#303030"
"##;

pub fn town(bk: &mut Bookkeeping) -> Map {
    let meta = MapMeta {
        id: MapId::from_bytes([7; 16]),
        kind: MapKind::City,
        title: "Untitled".into(),
        extent: extent(),
        seed: Seed(42),
        grid: None,
        min_feature_mu: 0.5,
        limits: Limits::default(),
    };
    Map::new(meta, bk).unwrap()
}

pub fn surface(kind: SurfaceKind, area: MultiPolygon) -> ObjectContent {
    ObjectContent::new("", Payload::Surface(Surface::new(kind, area)))
}

pub fn built(map: &Map, region: GridRect) -> Built {
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let view = View { id: ViewId(1), map, packs: &[], fonts: fantasymapcraft_derive::Fonts::none(), workers: &InOrder };
    build_display_list(view, &look(LOOK), fantasymapcraft_derive::Lod::FULL, region, &fantasymapcraft_derive::Partition::none(), &mut work).unwrap()
}

/// Every path drawn for an object, in drawing order.
pub fn drawn(built: &Built) -> Vec<(ObjectId, Arc<MultiPolygon>, PathStyle, Paint)> {
    fn walk(items: &[Item], out: &mut Vec<(ObjectId, Arc<MultiPolygon>, PathStyle, Paint)>) {
        for item in items {
            if let Item::Group { object, items, .. } = item {
                if let Some(id) = object {
                    out.extend(paths(item).into_iter().map(|(g, s, p)| (*id, Arc::clone(g), s, p)));
                }
                walk(items, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(built.list.items(), &mut out);
    out
}

/// A river running into a harbour, whichever was drawn first: no edge of either is drawn over the
/// other's water, and both are the water's colour. A garden over the harbour keeps its edge.
#[test]
fn a_river_opens_into_a_harbour_and_a_garden_keeps_its_edge() {
    for river_first in [false, true] {
        let mut bk = Bookkeeping::default();
        let mut map = town(&mut bk);
        let harbour = surface(SurfaceKind::Water, square(0.0, 0.0, 100.0));
        let stream = river(vec![p(-100.0, 50.0), p(50.0, 50.0)], preset(0.0, 10.0), 1, LineSide::Last, [LineEnd::Free; 2]);
        for content in if river_first { [stream, harbour] } else { [harbour, stream] } {
            map = add(&map, CoreKind::CityWater, content, &mut bk).0;
        }
        let order = drawn(&built(&map, extent()));
        let last_edge = order.iter().rposition(|(_, _, s, _)| matches!(s, PathStyle::Stroke { .. })).unwrap();
        let first_fill = order.iter().position(|(_, _, s, _)| *s == PathStyle::Fill).unwrap();
        assert!(last_edge < first_fill, "{order:?}");
        let fills: Vec<_> = order.iter().filter(|(_, _, s, _)| *s == PathStyle::Fill).map(|(_, _, _, p)| p).collect();
        assert!(fills.len() == 2 && fills[0] == fills[1]);
        let edges: Vec<_> = order.iter().filter(|(_, _, s, _)| *s != PathStyle::Fill).map(|(_, _, s, _)| s).collect();
        assert!(edges.len() == 2 && edges[0] == edges[1], "the river's banks are as wide as the harbour's edge: {edges:?}");

        let (map, garden) = add(&map, CoreKind::CityWater, surface(SurfaceKind::Garden, square(80.0, 80.0, 40.0)), &mut bk);
        let (id, _, style, _) = drawn(&built(&map, extent())).pop().unwrap();
        assert!(id == garden && matches!(style, PathStyle::Stroke { .. }), "its edge is drawn last");
    }
}

#[test]
fn a_square_is_paved_as_the_streets_are_and_a_look_without_greens_says_so() {
    let mut bk = Bookkeeping::default();
    let (map, plaza) = add(&town(&mut bk), CoreKind::CityStreets, surface(SurfaceKind::Square, square(0.0, 0.0, 50.0)), &mut bk);
    let (map, garden) = add(&map, CoreKind::CityGround, surface(SurfaceKind::Garden, square(100.0, 0.0, 50.0)), &mut bk);
    let out = built(&map, extent());
    let paint = |id| drawn(&out).into_iter().find_map(|(o, _, s, p)| (o == id && s == PathStyle::Fill).then_some(p)).unwrap();
    assert!(matches!(paint(plaza), Paint::Solid(c) if c.0 == [0xf8, 0xf0, 0xe0, 0xff]), "the streets' fill");
    assert!(matches!(paint(garden), Paint::Solid(c) if c.0[1] > c.0[0] && c.0[1] > c.0[2]), "a green");
    assert!(out.notices.iter().any(|n| matches!(n, Notice::SurfaceColour { role } if role == "green")), "{:?}", out.notices);
}

/// Grass covers the whole page under all that is drawn on it, in every tile, and only where the map has it.
#[test]
fn grass_lies_under_everything_on_the_ground() {
    let mut bk = Bookkeeping::default();
    let bare = town(&mut bk);
    let (bare, garden) = add(&bare, CoreKind::CityGround, surface(SurfaceKind::Garden, square(0.0, 0.0, 20.0)), &mut bk);
    let settings = fantasymapcraft_doc::MapSettings { ground: Some(GroundCover::Grass), ..bare.settings().clone() };
    let grassy = bare.with_settings(settings).unwrap();
    let ground = |map: &Map, region: GridRect| -> Vec<Item> {
        let built = built(map, region);
        let found = built.list.items().iter().find_map(|i| match i {
            Item::Group { layer: CoreKind::CityGround, items, .. } => Some(items.clone()),
            _ => None,
        });
        found.unwrap_or_default()
    };
    for region in [extent(), poly(&[(-5.0, -5.0), (5.0, -5.0), (5.0, 5.0), (-5.0, 5.0)]).bounds().unwrap()] {
        let (with, without) = (ground(&grassy, region), ground(&bare, region));
        let Some(Item::Path { geom, style: PathStyle::Fill, .. }) = with.first() else { panic!("{with:?}") };
        assert_eq!(geom.bounds(), Some(extent()), "the whole page, whatever the tile");
        assert_eq!(with[1..], without[..], "and the rest lies on it unchanged");
    }
    let hidden = grassy.with_visible(LayerTarget::Core(CoreKind::CityGround), false).unwrap();
    assert!(ground(&hidden, extent()).is_empty(), "it goes with the whole Ground layer");
    assert!(drawn(&built(&grassy, extent())).iter().any(|(id, ..)| *id == garden));
}

/// Furrows lie inside the field, off its holes, run along its longest edge and cover it to the
/// end; a tile draws the part of the same furrows that is in it.
#[test]
fn a_fields_furrows_stay_in_it_and_every_tile_draws_the_same() {
    let mut bk = Bookkeeping::default();
    let outer = poly(&[(0.0, 0.0), (200.0, 60.0), (170.0, 140.0), (90.0, 70.0), (-20.0, 110.0)]);
    let hole = poly(&[(60.0, 30.0), (90.0, 30.0), (90.0, 55.0), (60.0, 55.0)]);
    let cut = |a: &MultiPolygon, b: &MultiPolygon, op| boolean(a, b, op, &Limits::default(), &BooleanBudget::default()).unwrap();
    let field = cut(&outer, &hole, BoolOp::Difference);
    let (map, id) = add(&town(&mut bk), CoreKind::CityGround, surface(SurfaceKind::Field, field.clone()), &mut bk);
    let furrows = |region| {
        let mut fills: Vec<_> =
            drawn(&built(&map, region)).into_iter().filter(|(o, _, s, _)| *o == id && *s == PathStyle::Fill).map(|(_, g, _, _)| g).collect();
        assert_eq!(fills.len(), 2, "the field, then its furrows");
        fills.pop().unwrap()
    };
    let whole = furrows(extent());
    let area = |m: &MultiPolygon| m.rings().map(|r| r.twice_area().abs() as f64).sum::<f64>();
    let outside = cut(&whole, &field, BoolOp::Difference);
    // A furrow's end is square, the edge it meets may be slanted.
    assert!(area(&outside) < area(&whole) / 50.0, "{} of {}", area(&outside), area(&whole));
    let (b, f) = (whole.bounds().unwrap(), field.bounds().unwrap());
    assert!((b.max().y - f.max().y).abs() < 8 * 1024 && (b.min().y - f.min().y).abs() < 8 * 1024, "{b:?} {f:?}");

    let tile = GridRect::new(p(40.0, 20.0), p(104.0, 84.0));
    let here = furrows(tile);
    assert!(!here.is_empty() && here.polygons().len() < whole.polygons().len());
    assert!(here.polygons().iter().all(|f| whole.polygons().contains(f)), "the same furrows");
}

/// A field whose outline is many short edges, as a smooth one is, is ploughed the way it lies, not
/// along whichever short edge is a little longer than the others.
#[test]
fn a_smooth_fields_furrows_run_the_way_it_lies() {
    let mut bk = Bookkeeping::default();
    // A long strip down the map, its sides in steps of 5 that bow out a little; its ends in one of 12.
    let bow = |i: i32| f64::from(i * (40 - i)) / 400.0;
    let right = (0..=40).map(|i| (12.0 + bow(i), f64::from(5 * i)));
    let left = (0..=40).rev().map(|i| (-bow(i), f64::from(5 * i)));
    let field = poly(&right.chain(left).collect::<Vec<_>>());
    let (map, id) = add(&town(&mut bk), CoreKind::CityGround, surface(SurfaceKind::Field, field), &mut bk);
    let furrows = drawn(&built(&map, extent())).into_iter().rfind(|(o, _, s, _)| *o == id && *s == PathStyle::Fill).unwrap().1;
    let b = furrows.polygons().iter().map(|p| p.outer().bounds()).max_by_key(|b| b.max().y - b.min().y).unwrap();
    assert!(b.max().y - b.min().y > 10 * (b.max().x - b.min().x), "{b:?}");
}
