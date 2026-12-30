//! `houses.landmarks` and its preview (R6 C9): a town gets the special buildings of its size, by its middle, with
//! a yard round the church that the houses keep off; with Market Town's drawings (D258) every kind of a village's,
//! a town's and a city's set is placed; kinds no pack draws are named, never placed; the preview's stamp keeps
//! exactly what it showed, in one undo step.

use super::*;
use fantasymapcraft_base::Explain;
use fantasymapcraft_doc::{Payload, Surface, SurfaceKind, SymbolChoice};
use fantasymapcraft_engine::ToolError;

use fantasymapcraft_doc::MapKind;
use fantasymapcraft_tools::packs::{CITY_MARKET_TOWN, host_look};

use crate::facing::{street, town};

fn run(s: &mut Session, tool: &str, p: Value) -> Outcome {
    call(&fantasymapcraft_tools::registry().unwrap(), s, tool, p.clone()).unwrap_or_else(|e| panic!("{tool} {p}: {}", e.message().english()))
}

/// A town of a few hundred houses: a grid of streets 120 map units apart, two main streets crossing at a square,
/// one quarter over all of it.
fn grid() -> Session {
    let mut s = town();
    for at in [-240, -120, 0, 120, 240] {
        let class = if at == 0 { "main_street" } else { "street" };
        street(&mut s, class, json!([[at, -250], [at, 0], [at, 250]]));
        street(&mut s, class, json!([[-250, at], [0, at], [250, at]]));
    }
    run(&mut s, "surface.draw", json!({"kind":"square","outline":[[-45,-35],[45,-35],[45,35],[-45,35]],"core":"city.ground"}));
    run(&mut s, "houses.quarter", json!({"outline":[[-260,-260],[260,-260],[260,260],[-260,260]],"seed":3,"density":0.9,"backs":0.5}));
    s
}

/// A city of over a thousand houses: [`grid`]'s plan over three times the reach each way, its blocks twice as long,
/// so a cathedral (some 60 m long) has a block's side to stand along.
fn city() -> Session {
    let mut s = town();
    for at in (-3..=3).map(|i| i * 240) {
        let class = if at == 0 { "main_street" } else { "street" };
        street(&mut s, class, json!([[at, -730], [at, 0], [at, 730]]));
        street(&mut s, class, json!([[-730, at], [0, at], [730, at]]));
    }
    run(&mut s, "surface.draw", json!({"kind":"square","outline":[[-45,-35],[45,-35],[45,35],[-45,35]],"core":"city.ground"}));
    run(&mut s, "houses.quarter", json!({"outline":[[-740,-740],[740,-740],[740,740],[-740,740]],"seed":3,"density":0.9,"backs":0.5}));
    s
}

/// A village: one street with a row of houses.
fn village() -> Session {
    let mut s = town();
    let id = street(&mut s, "street", json!([[-200, 0], [0, 4], [200, 0]]));
    run(&mut s, "houses.row", json!({"street":id,"seed":2}));
    s
}

/// The ordinary buildings of the map, with their names and places (map units): each is a symbol's instance outside
/// rows and quarters.
fn landmarks(s: &Session) -> Vec<(String, String, [f64; 2])> {
    s.map()
        .unwrap()
        .objects()
        .iter()
        .filter_map(|o| match o.payload() {
            Payload::Instance { choice: SymbolChoice::Slot { slot, .. }, xform, area: None, .. } => {
                let (x, y) = xform.point().to_mu();
                Some((o.name().to_owned(), slot.as_str().to_owned(), [x.0, y.0]))
            }
            _ => None,
        })
        .collect()
}

/// Where the houses of rows and quarters stand, map units.
fn houses(s: &Session) -> Vec<[f64; 2]> {
    s.map()
        .unwrap()
        .objects()
        .iter()
        .filter_map(|o| match o.payload() {
            Payload::Instance { xform, area: Some(_), placement, .. } if !placement.tombstone => {
                let (x, y) = xform.point().to_mu();
                Some([x.0, y.0])
            }
            _ => None,
        })
        .collect()
}

/// The open green surfaces named `name`.
fn yards(s: &Session, name: &str) -> Vec<fantasymapcraft_geom::MultiPolygon> {
    s.map()
        .unwrap()
        .objects()
        .iter()
        .filter(|o| o.name() == name)
        .filter_map(|o| match o.payload() {
            Payload::Surface(Surface { kind: SurfaceKind::Garden, area, .. }) => Some(area.clone()),
            _ => None,
        })
        .collect()
}

fn names(v: &Value) -> Vec<String> {
    v.as_array().unwrap().iter().map(|l| l["name"].as_str().unwrap().to_owned()).collect()
}

pub fn inside(area: &fantasymapcraft_geom::MultiPolygon, p: [f64; 2]) -> bool {
    let q = fantasymapcraft_base::QUANTA_PER_MU as f64;
    let p = [p[0] * q, p[1] * q];
    let mut odd = false;
    for ring in area.rings() {
        let pts = ring.points();
        for i in 0..pts.len() {
            let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
            let (ax, ay, bx, by) = (a.x as f64, a.y as f64, b.x as f64, b.y as f64);
            if (ay > p[1]) != (by > p[1]) && p[0] < ax + (p[1] - ay) * (bx - ax) / (by - ay) {
                odd = !odd;
            }
        }
    }
    odd
}

fn dist(a: [f64; 2]) -> f64 {
    (a[0] * a[0] + a[1] * a[1]).sqrt()
}

#[test]
fn a_town_gets_its_landmarks_by_the_square_previewed_then_kept_in_one_undo_step() {
    let mut s = grid();
    let before = hash(&s);
    let shown = run(&mut s, "houses.landmarks_preview", json!({}));
    assert_eq!(hash(&s), before, "a preview changes nothing");
    let v = &shown.value;
    assert_eq!(v["size"], "town", "{} houses", v["houses"]);
    let suggested = names(&v["landmarks"]);
    // Market Town draws every kind a town has, and the town has room for each.
    let mut set = suggested.clone();
    set.sort();
    assert_eq!(set, ["Church", "Market cross", "Market hall", "Round building"], "{v}");
    assert!(names(&v["missing"]).is_empty() && names(&v["unplaced"]).is_empty(), "{v}");
    assert!(shown.notices.is_empty(), "nothing to say when all is placed: {:?}", shown.notices);

    let kept = run(&mut s, "houses.landmarks", json!({"stamp":v["stamp"]}));
    assert_eq!(names(&kept.value["landmarks"]), suggested, "the stamp keeps what the preview showed");
    let placed = landmarks(&s);
    assert_eq!(placed.iter().map(|p| p.0.clone()).collect::<Vec<_>>(), suggested, "each an ordinary building with its name");
    // The hall, the cross and the church by the middle: nearer the square than most of the town's houses. The round
    // building out along the widest street, farther out than the hall, but among the houses.
    let standing = houses(&s);
    let at = |name: &str| placed.iter().find(|p| p.0 == name).unwrap().2;
    for name in ["Market hall", "Market cross", "Church"] {
        let farther = standing.iter().filter(|h| dist(**h) > dist(at(name))).count();
        assert!(farther * 4 > standing.len() * 3, "{name} at {:?} is not by the middle", at(name));
    }
    let round = at("Round building");
    assert!(dist(round) > dist(at("Market hall")), "the round building out along the street: {round:?}");
    assert!(standing.iter().any(|h| dist(*h) > dist(round)), "the round building within the town: {round:?}");
    // The church has its yard, and the houses keep off it.
    let yard = yards(&s, "Churchyard");
    assert_eq!(yard.len(), 1, "one churchyard");
    let church = placed.iter().find(|p| p.0 == "Church").unwrap().2;
    assert!(inside(&yard[0], church), "the church stands in its yard");
    let within: Vec<_> = standing.iter().filter(|h| inside(&yard[0], **h)).collect();
    assert!(within.is_empty(), "houses in the churchyard: {within:?}");

    call(&fantasymapcraft_tools::registry().unwrap(), &mut s, "history.undo", json!({})).unwrap();
    assert_eq!(hash(&s), before, "one undo takes the landmarks and their yards away and brings the houses back");
}

#[test]
fn a_village_gets_a_church_and_a_mill_or_an_inn_and_what_stands_is_not_suggested_again() {
    let mut s = village();
    let v = run(&mut s, "houses.landmarks_preview", json!({"seed":1})).value;
    assert_eq!(v["size"], "village", "{} houses", v["houses"]);
    // Market Town draws them all, and each is placed: the church and, by the seed, the mill or the inn.
    assert!(names(&v["missing"]).is_empty() && names(&v["unplaced"]).is_empty(), "{v}");
    let all = names(&v["landmarks"]);
    assert_eq!(all.len(), 2, "{all:?}");
    assert!(all.contains(&"Church".to_owned()) && (all.contains(&"Mill".to_owned()) || all.contains(&"Inn".to_owned())), "{all:?}");
    // The other seed gives the other of the mill and the inn.
    let other = run(&mut s, "houses.landmarks_preview", json!({"seed":2})).value;
    assert!(names(&other["missing"]).is_empty() && names(&other["unplaced"]).is_empty(), "{other}");
    let other = names(&other["landmarks"]);
    assert!(other.contains(&"Mill".to_owned()) || other.contains(&"Inn".to_owned()), "{other:?}");
    assert_ne!(all.contains(&"Mill".to_owned()), other.contains(&"Mill".to_owned()), "{all:?} {other:?}");

    run(&mut s, "houses.landmarks", json!({"seed":1}));
    let again = run(&mut s, "houses.landmarks_preview", json!({"seed":1})).value;
    assert!(names(&again["landmarks"]).is_empty(), "what stands is not suggested again: {again}");
    let mut standing = names(&again["standing"]);
    standing.sort();
    let mut placed = all.clone();
    placed.sort();
    assert_eq!(standing, placed, "{again}");
}

#[test]
fn a_keep_after_the_town_changed_is_refused_with_base_changed() {
    let mut s = grid();
    let shown = run(&mut s, "houses.landmarks_preview", json!({})).value;
    street(&mut s, "alley", json!([[-60, -250], [-60, 250]]));
    let before = hash(&s);
    let r = fantasymapcraft_tools::registry().unwrap();
    assert_eq!(call(&r, &mut s, "houses.landmarks", json!({"stamp":shown["stamp"]})).unwrap_err().error, ToolError::BaseChanged);
    assert_eq!(hash(&s), before, "nothing is placed over the change");
}

#[test]
fn a_town_without_streets_gets_nothing_and_is_told_why() {
    let mut s = town();
    let before = hash(&s);
    let out = run(&mut s, "houses.landmarks", json!({}));
    assert!(out.value["landmarks"].as_array().unwrap().is_empty() && !out.notices.is_empty(), "{:?}", out.notices);
    assert_eq!(hash(&s), before);
}

/// Houses make way for landmarks, so a town just past a threshold has fewer once its set stands: the size is never
/// taken smaller than the standing landmarks show, and no smaller town's kinds are offered.
#[test]
fn a_town_whose_houses_made_way_is_not_offered_a_smaller_towns_set() {
    let mut s = grid();
    run(&mut s, "houses.landmarks", json!({}));
    let mut ids: Vec<u64> = s
        .map()
        .unwrap()
        .objects()
        .iter()
        .filter(|o| matches!(o.payload(), Payload::Instance { area: Some(_), placement, .. } if !placement.tombstone))
        .map(|o| o.id().raw())
        .collect();
    // Down to a village's count: every house but a few deleted.
    ids.truncate(ids.len().saturating_sub(40));
    run(&mut s, "object.delete", json!({"ids":ids}));
    let v = run(&mut s, "houses.landmarks_preview", json!({})).value;
    assert!(v["houses"].as_u64().unwrap() < 100, "{}", v["houses"]);
    assert_eq!(v["size"], "town", "the hall that stands shows a town");
    let offered: Vec<String> = names(&v["landmarks"]).into_iter().chain(names(&v["missing"])).collect();
    assert!(!offered.iter().any(|n| n == "Mill" || n == "Inn"), "a village's kinds: {offered:?}");
}

/// A pinned symbol of a landmark's kind stands for it as one placed by slot does.
#[test]
fn a_pinned_church_stands_for_the_church() {
    let mut s = village();
    run(&mut s, "symbol.place", json!({"item":"church.2","x":0,"y":-60}));
    let v = run(&mut s, "houses.landmarks_preview", json!({"seed":1})).value;
    assert_eq!(names(&v["standing"]), vec!["Church".to_owned()], "{v}");
    assert!(!names(&v["landmarks"]).contains(&"Church".to_owned()));
}

/// A lock taken since the preview keeps what it locks where it is, so the Keep is refused.
#[test]
fn a_keep_after_a_layer_was_locked_is_refused_with_base_changed() {
    let mut s = grid();
    let shown = run(&mut s, "houses.landmarks_preview", json!({})).value;
    run(&mut s, "layer.set_locked", json!({"core":"city.streets","on":true}));
    let before = hash(&s);
    let r = fantasymapcraft_tools::registry().unwrap();
    assert_eq!(call(&r, &mut s, "houses.landmarks", json!({"stamp":shown["stamp"]})).unwrap_err().error, ToolError::BaseChanged);
    assert_eq!(hash(&s), before);
}

/// A city gets its guildhall by the middle, its cathedral in its close, its parish churches and its abbey, all placed
/// from Market Town's drawings; the abbey stands farther out than the guildhall.
#[test]
fn a_city_gets_every_kind_of_its_set_placed() {
    let mut s = city();
    let v = run(&mut s, "houses.landmarks_preview", json!({})).value;
    assert_eq!(v["size"], "city", "{} houses", v["houses"]);
    assert!(names(&v["missing"]).is_empty() && names(&v["unplaced"]).is_empty(), "{v}");
    let suggested = names(&v["landmarks"]);
    for kind in ["Guildhall", "Cathedral", "Abbey"] {
        assert_eq!(suggested.iter().filter(|n| *n == kind).count(), 1, "{kind}: {suggested:?}");
    }
    let parishes = suggested.iter().filter(|n| *n == "Parish church").count();
    assert!((2..=4).contains(&parishes), "{suggested:?}");
    run(&mut s, "houses.landmarks", json!({"stamp":v["stamp"]}));
    let placed = landmarks(&s);
    assert_eq!(placed.len(), suggested.len(), "{placed:?}");
    let at = |name: &str| placed.iter().find(|p| p.0 == name).unwrap().2;
    let close = yards(&s, "Cathedral close");
    assert_eq!(close.len(), 1, "one close");
    assert!(inside(&close[0], at("Cathedral")), "the cathedral stands in its close");
    assert!(dist(at("Abbey")) > dist(at("Guildhall")), "the abbey apart, the guildhall by the middle: {placed:?}");
}

/// Without a pack that draws them, the kinds are named missing and said in a notice, and nothing is placed as
/// something else (rule 15): a pack of Market Town's houses and its church alone, in its stead.
#[test]
fn kinds_no_loaded_pack_draws_are_named_and_not_placed() {
    macro_rules! symbol {
        ($name:literal) => {
            (concat!("symbols/", $name, ".toml"), include_bytes!(concat!("../../../../packs/city-market-town/symbols/", $name, ".toml")).as_slice())
        };
    }
    let manifest = "format = 1\nid = \"houses-only\"\nversion = 1\nname = \"Houses only\"\nlicence = \"CC0-1.0\"\nmodes = [\"city\"]\n";
    let files: [(&str, &[u8]); 5] =
        [("pack.toml", manifest.as_bytes()), symbol!("church.1"), symbol!("house-large.1"), symbol!("house-medium.1"), symbol!("house-small.1")];
    let houses_only = fantasymapcraft_pack::Pack::load(&files, &fantasymapcraft_pack::PackLimits::default()).unwrap();
    let mut packs: Vec<_> = fantasymapcraft_tools::packs::host_packs().unwrap().into_iter().filter(|p| p.manifest().id.as_str() != CITY_MARKET_TOWN).collect();
    packs.push(std::sync::Arc::new(houses_only));
    let mut s = Session::new().with_look(host_look(MapKind::City).unwrap()).with_packs(packs);
    run(&mut s, "map.new", json!({"kind":"city","seed":4}));
    let id = street(&mut s, "street", json!([[-200, 0], [0, 4], [200, 0]]));
    run(&mut s, "houses.row", json!({"street":id,"seed":2}));
    let before = hash(&s);
    let out = run(&mut s, "houses.landmarks", json!({"seed":1}));
    assert_eq!(names(&out.value["landmarks"]), ["Church"], "the church is drawn: {}", out.value);
    assert_eq!(names(&out.value["missing"]), ["Mill"], "{}", out.value);
    assert!(out.notices.iter().any(|n| n.english().contains("Mill")), "{:?}", out.notices);
    let placed: Vec<String> = landmarks(&s).into_iter().map(|p| p.0).collect();
    assert_eq!(placed, ["Church"], "no mill placed as something else");
    assert_ne!(hash(&s), before);
}
