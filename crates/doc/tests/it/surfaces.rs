//! R6 C2's payload: where a surface may go, the values refused on every route, and that each of
//! its fields is content.

use fantasymapcraft_base::Limits;
use fantasymapcraft_doc::{Bookkeeping, CoreKind, LayerTarget, LoadedMap, Map, MapKind, ObjectContent, Payload, Surface, SurfaceKind};
use fantasymapcraft_geom::{GridPoint, MultiPolygon, Polygon, Ring};
use serde_json::json;

use crate::meta;

fn square(at: i64, side: i64) -> MultiPolygon {
    let limits = Limits::default().with_max_extent_mu(1_040_000).unwrap();
    let ring = Ring::new([(at, 0), (at + side, 0), (at + side, side), (at, side)].map(|(x, y)| GridPoint::new(x, y)), &limits).unwrap();
    MultiPolygon::new([Polygon::new(ring, [])])
}

fn field() -> Surface {
    Surface::new(SurfaceKind::Field, square(0, 8192))
}

fn content(s: Surface) -> ObjectContent {
    ObjectContent::new("Field", Payload::Surface(s))
}

#[test]
fn a_surface_lies_on_a_towns_ground_water_or_streets_and_bad_values_are_refused_on_every_route() {
    let mut homes = Vec::new();
    for kind in [MapKind::World, MapKind::City, MapKind::Battle] {
        let mut bk = Bookkeeping::default();
        let map = crate::full_map(kind, &mut bk);
        for &core in kind.core_kinds() {
            let open = map.with_locked(LayerTarget::Core(core), false).unwrap();
            if open.with_new_object(core, None, content(field()), &mut bk).is_ok() {
                homes.push(core);
            }
        }
    }
    assert_eq!(homes, [CoreKind::CityGround, CoreKind::CityWater, CoreKind::CityStreets]);

    let mut bk = Bookkeeping::default();
    let (map, id) = Map::new(meta(MapKind::City), &mut bk).unwrap().with_new_object(CoreKind::CityGround, None, content(field()), &mut bk).unwrap();
    let far = Limits::default().max_extent_quanta();
    for (what, bad) in [("no area", Surface { area: MultiPolygon::default(), ..field() }), ("past the limits", Surface { area: square(far, 1024), ..field() })]
    {
        assert!(map.with_object(id, content(bad.clone()), &mut bk).is_err(), "{what}");
        let mut v = serde_json::to_value(&map).unwrap();
        let at = v["objects"].as_array().unwrap().iter().position(|o| o["id"] == json!(id.raw())).unwrap();
        let text = v["objects"][at].to_string();
        let payload = |s: &Surface| serde_json::to_value(Payload::Surface(s.clone())).unwrap().to_string();
        assert!(text.contains(&payload(&field())), "the payload as stored");
        v["objects"][at] = serde_json::from_str(&text.replace(&payload(&field()), &payload(&bad))).unwrap();
        assert!(serde_json::from_value::<LoadedMap>(v).is_err(), "{what}, read");
    }
}

/// A Battle map's kinds of ground lie in its Ground and Floors (R7 B1), a cave and what lies outdoors never on Floors, water in Water and rock
/// in Terrain too (D338); a town's in none of its layers, nor one only a Battle map has in a town's; water lies on both. Read from a file too.
#[test]
fn a_kind_of_ground_lies_only_on_the_maps_that_have_it() {
    let holds = |map: MapKind, kind: SurfaceKind| -> Vec<CoreKind> {
        let mut bk = Bookkeeping::default();
        let map = crate::full_map(map, &mut bk);
        let open = |core: &CoreKind| map.with_locked(LayerTarget::Core(*core), false).unwrap();
        map.kind().core_kinds().iter().copied().filter(|c| open(c).with_new_object(*c, None, content(Surface { kind, ..field() }), &mut bk).is_ok()).collect()
    };
    use SurfaceKind as S;
    for kind in [S::Flagstone, S::Planks, S::Dirt, S::Grass, S::Water, S::Pit, S::Cave, S::Bog, S::Stone, S::Rock, S::DeepWater] {
        let outdoors = matches!(kind, S::Cave | S::Bog | S::Stone | S::Rock | S::DeepWater);
        let on_floors = (!outdoors).then_some(CoreKind::BattleFloors);
        let own = match kind {
            S::Water | S::DeepWater => Some(CoreKind::BattleWater),
            S::Rock => Some(CoreKind::BattleTerrain),
            _ => None,
        };
        assert_eq!(holds(MapKind::Battle, kind), [CoreKind::BattleGround].into_iter().chain(own).chain(on_floors).collect::<Vec<_>>(), "{kind:?}");
        assert_eq!(holds(MapKind::City, kind).is_empty(), kind != S::Water, "{kind:?}");
        assert!(holds(MapKind::World, kind).is_empty(), "{kind:?}");
    }
    let mut bk = Bookkeeping::default();
    let pit = content(Surface { kind: S::Pit, ..field() });
    let (map, _) = Map::new(meta(MapKind::Battle), &mut bk).unwrap().with_new_object(CoreKind::BattleGround, None, pit, &mut bk).unwrap();
    let text = serde_json::to_string(&map).unwrap();
    assert!(serde_json::from_str::<LoadedMap>(&text).is_ok());
    let swapped = text.replace("\"pit\"", "\"garden\"");
    assert_ne!(swapped, text);
    assert!(serde_json::from_str::<LoadedMap>(&swapped).is_err(), "a garden in a Battle map's Ground, read");
}

#[test]
fn every_kind_and_shape_of_a_surface_changes_the_hash() {
    let mut bk = Bookkeeping::default();
    let (map, id) = Map::new(meta(MapKind::City), &mut bk).unwrap().with_new_object(CoreKind::CityGround, None, content(field()), &mut bk).unwrap();
    let mut seen = vec![map.semantic_hash()];
    let kinds = [SurfaceKind::Square, SurfaceKind::Garden, SurfaceKind::Water, SurfaceKind::Quay].map(|kind| Surface { kind, ..field() });
    for s in kinds.into_iter().chain([Surface { area: square(0, 4096), ..field() }]) {
        let hash = map.with_object(id, content(s), &mut bk).unwrap().semantic_hash();
        assert!(!seen.contains(&hash));
        seen.push(hash);
    }
    use SurfaceKind as S;
    let ground = |kind| content(Surface { kind, ..field() });
    let (map, id) = Map::new(meta(MapKind::Battle), &mut bk).unwrap().with_new_object(CoreKind::BattleGround, None, ground(S::Water), &mut bk).unwrap();
    for kind in [S::Water, S::Flagstone, S::Planks, S::Dirt, S::Grass, S::Pit, S::Cave, S::Bog, S::Stone, S::Rock, S::DeepWater] {
        let hash = map.with_object(id, ground(kind), &mut bk).unwrap().semantic_hash();
        assert!(!seen.contains(&hash), "{kind:?}");
        seen.push(hash);
        let soft = map.with_object(id, content(Surface { kind, softness: 512, ..field() }), &mut bk);
        assert_eq!(soft.is_ok(), kind.may_fade(), "{kind:?}");
        if let Ok(soft) = soft {
            assert!(!seen.contains(&soft.semantic_hash()), "{kind:?}, soft");
            seen.push(soft.semantic_hash());
        }
    }
}

/// D338: an edge that does not fade is written as it was before any could, and one that fades too far, or of a kind that has none, is refused.
#[test]
fn only_an_edge_that_fades_is_written_and_only_as_far_as_it_may() {
    let stored = |kind, softness| serde_json::to_value(Surface { kind, softness, ..field() }).unwrap();
    assert!(stored(SurfaceKind::Bog, 0).get("softness").is_none());
    let read = |v: serde_json::Value| serde_json::from_str::<Surface>(&v.to_string());
    let soft = read(stored(SurfaceKind::Bog, 4096)).unwrap();
    assert_eq!(soft.softness, 4096);
    assert!(read(stored(SurfaceKind::Bog, fantasymapcraft_doc::surface::MAX_SURFACE_SOFTNESS + 1)).is_err());
    assert!(read(stored(SurfaceKind::Rock, 1)).is_err() && read(stored(SurfaceKind::Water, 1)).is_err());
}

/// Rock that water runs through says so, and is another map for it; rock as it was before is written as it was. No other kind may say it.
#[test]
fn only_rock_says_that_water_runs_through_it() {
    let of = |kind, water_through| Surface { kind, water_through, ..field() };
    assert!(serde_json::to_value(of(SurfaceKind::Rock, false)).unwrap().get("water_through").is_none());
    let read = |s: &Surface| serde_json::from_str::<Surface>(&serde_json::to_string(s).unwrap());
    assert!(read(&of(SurfaceKind::Rock, true)).unwrap().water_through);
    assert!(read(&of(SurfaceKind::Stone, true)).is_err() && read(&of(SurfaceKind::Water, true)).is_err());
    let mut bk = Bookkeeping::default();
    let mut hash =
        |s| Map::new(meta(MapKind::Battle), &mut bk).unwrap().with_new_object(CoreKind::BattleGround, None, content(s), &mut bk).unwrap().0.semantic_hash();
    assert_ne!(hash(of(SurfaceKind::Rock, true)), hash(of(SurfaceKind::Rock, false)));
}
