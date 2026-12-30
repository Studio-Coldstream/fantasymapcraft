//! What of a symbol a colour given to the whole of it paints (#1017): its body, in every look.
use fantasymapcraft_derive::{Budget, Paint, SymbolRole, Work};
use fantasymapcraft_doc::{MapKind, SymbolChoice};
use fantasymapcraft_pack::{Colour, PartKind, Role};
use fantasymapcraft_tools::packs::{WORLD_PARCHMENT, WORLD_PENCIL, host_look, host_packs};

use super::*;

const BROWN: Colour = Colour([0xb5, 0x65, 0x1d, 255]);

/// A World map as a host opens it, all land, drawn in the look `look` of `pack`.
fn world(pack: &str, look: &str) -> Session {
    let mut s = Session::new().with_look(host_look(MapKind::World).unwrap()).with_packs(host_packs().unwrap());
    run(&mut s, "map.new", json!({"kind":"world","seed":5}));
    run(&mut s, "land.fill_polygon", json!({"rings":[[[-300,-300],[300,-300],[300,300],[-300,300]]]}));
    run(&mut s, "look.apply", json!({"pack":pack,"look":look}));
    s
}

fn run(s: &mut Session, tool: &str, params: Value) -> Value {
    call(&fantasymapcraft_tools::registry().unwrap(), s, tool, params).unwrap_or_else(|e| panic!("{tool}: {e:?}")).value
}

fn place(s: &mut Session, slot: &str, x: i32, colour: Option<&str>) -> u64 {
    run(s, "symbol.place", json!({"slot":slot,"x":x,"y":0,"seed":3,"colour":colour}))["ids"]["object"].as_u64().unwrap()
}

/// The roles `id` has a colour of its own for.
fn own(s: &Session, id: u64) -> Vec<Role> {
    crate::symbol::roles(s, id).into_iter().filter(|r| r.own.is_some()).map(|r| r.role).collect()
}

/// Each symbol of the packs hosts load has one body: a part filled in the look's own way where any is, never the lines over it,
/// a door or an eye; and what stands in a town or a room is painted, not its shadow or the water beside it. An animal's is its
/// hide in every look, whatever it carries.
#[test]
fn every_symbol_has_one_body_and_it_is_not_a_detail() {
    use std::collections::{BTreeMap, BTreeSet};
    let packs = host_packs().unwrap();
    let s = Session::new().with_packs(packs.clone());
    let mut beasts: BTreeMap<String, BTreeSet<Role>> = BTreeMap::new();
    for pack in &packs {
        for symbol in pack.symbols() {
            let kind = [MapKind::World, MapKind::City, MapKind::Battle].into_iter().find(|k| host_look(*k).unwrap().mode == symbol.mode()).unwrap();
            let choice = SymbolChoice::Pinned {
                pack: fantasymapcraft_tools::symbol::pack_ref(pack).unwrap(),
                symbol: fantasymapcraft_doc::RefId::new(symbol.id().as_str()).unwrap(),
            };
            let cancel = CancelToken::new();
            let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
            let roles: Vec<SymbolRole> =
                fantasymapcraft_derive::symbol_roles(s.packs(), &host_look(kind).unwrap(), None, &choice, &Default::default(), &mut work).unwrap().unwrap();
            let (slot, at) = (symbol.slot().as_str(), format!("{} {}", pack.manifest().id.as_str(), symbol.id().as_str()));
            let main: Vec<&SymbolRole> = roles.iter().filter(|r| r.main).collect();
            assert_eq!(main.len(), 1, "{at}: {roles:?}");
            let main = main[0];
            if kind == MapKind::World {
                assert!(main.drawn == PartKind::Fill || roles.iter().all(|r| r.drawn != PartKind::Fill), "{at}: {main:?} of {roles:?}");
            } else {
                assert!(![Role::Shadow, Role::Shade, Role::Water, Role::Joint].contains(&main.role), "{at}: {main:?}");
            }
            if ["ornament.land.", "ornament.sea.", "ornament.creature."].iter().any(|of| slot.starts_with(of)) {
                beasts.entry(slot.to_owned()).or_default().insert(main.role);
            }
        }
    }
    assert!(beasts.len() > 5 && beasts.values().all(|roles| roles.len() == 1), "{beasts:?}");
}

/// In Pencil a colour fills what it fills in Parchment, the animal and the building and not their eyes and doors, and nothing but
/// it; a tree without leaves is coloured trunk and all.
#[test]
fn a_colour_given_in_pencil_fills_the_body_and_leaves_the_strokes() {
    for look in ["graphite", "ink"] {
        let mut s = world(WORLD_PENCIL, look);
        for slot in ["ornament.land.elk", "ornament.creature.dragon", "landmark.castle", "settlement.village.loose", "settlement.city"] {
            let (plain, brown) = (place(&mut s, slot, -60, None), place(&mut s, slot, 60, Some("#b5651d")));
            assert_eq!(own(&s, brown), [Role::Paper], "{look}, {slot}");
            let drawn = crate::symbol::drawn(&s, s.look().unwrap());
            for role in crate::symbol::roles(&s, plain).into_iter().map(|r| r.role) {
                let (was, now) = (drawn[&plain].2.paint(role), drawn[&brown].2.paint(role));
                let to = if role == Role::Paper { Some(Paint::Solid(BROWN)) } else { was };
                assert_eq!(now, to, "{look}, {slot}: {role:?}");
            }
        }
        let bare = place(&mut s, "tree.bare", 0, Some("#b5651d"));
        assert_eq!(own(&s, bare), [Role::Ink, Role::Settlement], "{look}");
    }
}

/// A map keeps the colours its symbols were given by role, so those given while a colour went to Pencil's dark strokes are drawn
/// there still: the strokes in that colour and the body in the look's, in the map saved and opened again too, and a fill derived
/// again gives its symbols no other.
#[test]
fn colours_a_map_has_are_drawn_where_they_were_given() {
    let mut s = world(WORLD_PENCIL, "graphite");
    let mut ids = Vec::new();
    for (i, slot) in ["ornament.land.elk", "landmark.castle", "settlement.village.loose", "tree.bare"].into_iter().enumerate() {
        let (plain, old) = (place(&mut s, slot, -200 + 60 * i as i32, None), place(&mut s, slot, 40 + 60 * i as i32, None));
        run(&mut s, "object.restyle", json!({"ids":[old],"role":"settlement","colour":"#b5651d"}));
        ids.push((plain, old));
    }
    let mix = json!([{"slot":"terrain.boulder","colours":{"settlement":"#b5651d"}}]);
    let fill = run(&mut s, "scatter.fill", json!({"polygon":[[[-200,-250],[200,-250],[200,-100],[-200,-100]]],"mix":mix,"seed":3}))["fill"].clone();
    let old = |s: &Session| {
        let drawn = crate::symbol::drawn(s, s.look().unwrap());
        for (plain, old) in &ids {
            for r in crate::symbol::roles(s, *old) {
                let to = if r.role == Role::Settlement { Some(Paint::Solid(BROWN)) } else { drawn[plain].2.paint(r.role) };
                assert_eq!(drawn[old].2.paint(r.role), to, "{:?}", r.role);
            }
        }
        let boulders: Vec<u64> = drawn.keys().copied().filter(|id| !ids.iter().any(|(a, b)| a == id || b == id)).collect();
        assert!(!boulders.is_empty() && boulders.iter().all(|id| own(s, *id) == [Role::Settlement]), "{}", boulders.len());
        drawn
    };
    let was = old(&s);
    let (bytes, hash) = (crate::look::saved(&mut s), s.map().unwrap().semantic_hash());
    let mut again = Session::from_bundle(&bytes, Some(host_look(MapKind::World).unwrap()), &fantasymapcraft_format::BundleLimits::default())
        .unwrap()
        .with_packs(host_packs().unwrap());
    assert!(old(&again) == was && again.map().unwrap().semantic_hash() == hash);
    run(&mut again, "scatter.rederive", json!({ "fill": fill }));
    assert!(old(&again) == was);
}

/// A colour for one symbol of a mix goes to the body of what the map's look draws it with, and to nothing that is a body in
/// another look the map can take drawings from: Parchment's houses keep their walls, Pencil's their doors.
#[test]
fn a_mixs_colour_goes_to_the_body_the_look_draws() {
    for (pack, look, slot, body) in [
        (WORLD_PARCHMENT, "parchment", "settlement.village.loose", Role::Settlement),
        (WORLD_PENCIL, "graphite", "settlement.village.loose", Role::Paper),
        // Drawings Pencil has filed under a name of its own.
        (WORLD_PENCIL, "graphite", "settlement.village", Role::Paper),
    ] {
        let mut s = world(pack, look);
        let mut spray = crate::scatter::stroke([-250.0, -200.0], [250.0, 200.0], 5);
        (spray["mix"], spray["half_width"]) = (json!([{"slot":slot,"colour":"#b5651d"}]), json!(60));
        let made = run(&mut s, "scatter.spray", spray)["instances"].clone();
        let made: Vec<u64> = made.as_array().unwrap().iter().map(|id| id.as_u64().unwrap()).collect();
        assert!(
            !made.is_empty() && made.iter().all(|id| own(&s, *id) == [body]),
            "{pack}, {slot}: {:?}",
            made.iter().map(|id| own(&s, *id)).collect::<Vec<_>>()
        );
    }
}
