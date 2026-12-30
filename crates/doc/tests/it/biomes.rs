//! R5 BI1's payload: where a biome may go, the values refused on every route, and that each of its
//! fields is content.

use fantasymapcraft_base::Limits;
use fantasymapcraft_doc::biome::MAX_SOFTNESS;
use fantasymapcraft_doc::{Biome, Bookkeeping, LoadedMap, ObjectContent, Payload};
use fantasymapcraft_geom::{GridPoint, MultiPolygon, Polygon, Ring};
use serde_json::json;

use crate::{ref_id, world};

fn square(at: i64, side: i64) -> MultiPolygon {
    let limits = Limits::default().with_max_extent_mu(1_040_000).unwrap();
    let ring = Ring::new([(at, 0), (at + side, 0), (at + side, side), (at, side)].map(|(x, y)| GridPoint::new(x, y)), &limits).unwrap();
    MultiPolygon::new([Polygon::new(ring, [])])
}

fn grass() -> Biome {
    Biome { colour: ref_id("biome_grass"), softness: 4096, area: square(0, 8192) }
}

fn content(b: Biome) -> ObjectContent {
    ObjectContent::new("Grassland", Payload::Biome(b))
}

#[test]
fn a_biome_goes_only_into_the_land_layer_and_bad_values_are_refused_on_every_route() {
    let mut bk = Bookkeeping::default();
    let map = world(&mut bk);
    let mut homes = Vec::new();
    for &core in map.kind().core_kinds() {
        let open = map.with_locked(fantasymapcraft_doc::LayerTarget::Core(core), false).unwrap();
        if open.with_new_object(core, None, content(grass()), &mut bk).is_ok() {
            homes.push(core);
        }
    }
    assert_eq!(homes, [fantasymapcraft_doc::CoreKind::WorldLand]);

    let (map, id) = map.with_new_object(homes[0], None, content(grass()), &mut bk).unwrap();
    let far = Limits::default().max_extent_quanta();
    for (what, bad) in [
        ("no area", Biome { area: MultiPolygon::default(), ..grass() }),
        ("too soft", Biome { softness: MAX_SOFTNESS + 1, ..grass() }),
        ("past the limits", Biome { area: square(far, 1024), ..grass() }),
    ] {
        assert!(map.with_object(id, content(bad.clone()), &mut bk).is_err(), "{what}");
        let mut v = serde_json::to_value(&map).unwrap();
        let at = v["objects"].as_array().unwrap().iter().position(|o| o["id"] == json!(id.raw())).unwrap();
        let text = v["objects"][at].to_string();
        let payload = |b: &Biome| serde_json::to_value(Payload::Biome(b.clone())).unwrap().to_string();
        assert!(text.contains(&payload(&grass())), "the payload as stored");
        v["objects"][at] = serde_json::from_str(&text.replace(&payload(&grass()), &payload(&bad))).unwrap();
        assert!(serde_json::from_value::<LoadedMap>(v).is_err(), "{what}, read");
    }
}

#[test]
fn every_field_of_a_biome_changes_the_hash() {
    let mut bk = Bookkeeping::default();
    let (map, id) = world(&mut bk).with_new_object(fantasymapcraft_doc::CoreKind::WorldLand, None, content(grass()), &mut bk).unwrap();
    let mut seen = vec![map.semantic_hash()];
    for b in [Biome { colour: ref_id("biome_marsh"), ..grass() }, Biome { softness: 0, ..grass() }, Biome { area: square(0, 4096), ..grass() }] {
        let hash = map.with_object(id, content(b), &mut bk).unwrap().semantic_hash();
        assert!(!seen.contains(&hash));
        seen.push(hash);
    }
}
