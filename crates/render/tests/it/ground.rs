//! The ground of a Battle map outdoors (D338) drawn in tiles, each from a list of its own, is the page drawn whole: its soft edges, its
//! pools and cracks, and rock's shadow cross every seam.

use fantasymapcraft_base::{Limits, MapId, Seed};
use fantasymapcraft_derive::pack::{PackLimits, read_look};
use fantasymapcraft_derive::{
    Backend, Budget, CancelToken, Fonts, InOrder, Lod, NoProgress, Output, Partition, Pixels, Target, View, ViewId, Work, build_display_list,
};
use fantasymapcraft_doc::{Bookkeeping, CoreKind, Map, MapKind, MapMeta, ObjectContent, Payload, Surface, SurfaceKind as K};
use fantasymapcraft_geom::{BooleanBudget, GridPoint, GridRect, MultiPolygon};
use fantasymapcraft_render::CpuBackend;

const LOOK: &str = "id = \"dungeon\"\nname = \"Dungeon\"\nmode = \"battle\"\n[styles.\"battle.ground\"]\nfill = \"#a0a0a0\"\n";
/// Quanta a pixel, pixels a tile, and tiles a side.
const PX: i64 = 512;
const TILE: i64 = 96;
const TILES: i64 = 4;

/// An area's corners, in 64ths of the page.
type Corners = &'static [(i64, i64)];

fn picture(map: &Map, area: GridRect) -> Pixels {
    let cancel = CancelToken::new();
    let look = read_look(LOOK.as_bytes(), &PackLimits::default()).unwrap();
    let view = View { id: ViewId(1), map, packs: &[], fonts: Fonts::none(), workers: &InOrder };
    let built = build_display_list(view, &look, Lod::FULL, area, &Partition::none(), &mut Work::new(Budget::default(), &cancel, &NoProgress)).unwrap();
    let side = |a: i64, b: i64| u32::try_from((b - a) / PX).unwrap();
    let target = Target::raster(area, side(area.min().x, area.max().x), side(area.min().y, area.max().y)).unwrap();
    let Output::Pixels(p) = CpuBackend.render(&built.list, target, &cancel, &NoProgress).unwrap() else { panic!("pixels") };
    p
}

#[test]
fn soft_ground_drawn_in_tiles_is_the_page_drawn_whole() {
    let side = PX * TILE * TILES;
    let page = GridRect::new(GridPoint::new(0, 0), GridPoint::new(side, side));
    let id = MapId::from_bytes([5; 16]);
    let meta =
        MapMeta { id, kind: MapKind::Battle, title: String::new(), extent: page, seed: Seed(1), grid: None, min_feature_mu: 0.5, limits: Limits::default() };
    let mut bk = Bookkeeping::default();
    let mut map = Map::new(meta, &mut bk).unwrap();
    // Slanted areas over most of the page, each across seams, in 64ths of it.
    let areas: [(K, u32, Corners); 5] = [
        (K::Grass, 24 << 10, &[(3, 5), (60, 2), (62, 50), (30, 61), (5, 44)]),
        (K::Stone, 12 << 10, &[(6, 40), (30, 30), (44, 58), (12, 60)]),
        (K::Bog, 32 << 10, &[(10, 10), (40, 6), (48, 30), (30, 40), (12, 32)]),
        (K::DeepWater, 16 << 10, &[(40, 42), (58, 36), (60, 58), (46, 60)]),
        (K::Rock, 0, &[(44, 4), (62, 8), (58, 30), (50, 20)]),
    ];
    for (kind, softness, ring) in areas {
        let ring: Vec<GridPoint> = ring.iter().map(|&(x, y)| GridPoint::new(x * side / 64, y * side / 64)).collect();
        let area = MultiPolygon::from_loops(&[ring], &Limits::default(), &BooleanBudget::default()).unwrap();
        let content = ObjectContent::new("", Payload::Surface(Surface { softness, ..Surface::new(kind, area) }));
        map = map.with_new_object(CoreKind::BattleGround, None, content, &mut bk).unwrap().0;
    }
    let whole = picture(&map, page);
    let at = |p: &Pixels, x: i64, y: i64| -> [u8; 4] {
        let i = usize::try_from((y * i64::from(p.width()) + x) * 4).unwrap();
        p.rgba()[i..i + 4].try_into().unwrap()
    };
    let mut colours = std::collections::BTreeSet::new();
    for (tx, ty) in (0..TILES).flat_map(|y| (0..TILES).map(move |x| (x, y))) {
        let corner = GridPoint::new(tx * TILE * PX, ty * TILE * PX);
        let tile = picture(&map, GridRect::new(corner, GridPoint::new(corner.x + TILE * PX, corner.y + TILE * PX)));
        for (x, y) in (0..TILE).flat_map(|y| (0..TILE).map(move |x| (x, y))) {
            let (part, all) = (at(&tile, x, y), at(&whole, tx * TILE + x, ty * TILE + y));
            // The layers that share an edge add up their rounding (`raster::layers_that_share_an_edge_add_up_their_rounding`).
            assert!(part.iter().zip(all).all(|(a, b)| a.abs_diff(b) <= 3), "({tx}, {ty}) at ({x}, {y}): {part:?}, {all:?} in the whole");
            colours.insert(part);
        }
    }
    assert!(colours.len() > 100, "the page has fades and things on it: {} colours", colours.len());
}
