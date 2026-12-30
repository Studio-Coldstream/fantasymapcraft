//! The Forests and the Scatter brush on a City map's Ground.

use std::sync::Arc;

use egui::accesskit::{Role, Toggled};
use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use fantasymapcraft_doc::{CoreKind, MapKind, ObjectContent, Payload, SymbolChoice};
use fantasymapcraft_pack::{Pack, PackLimits};
use fantasymapcraft_ui_egui::Editor;
use fantasymapcraft_ui_egui::canvas::brush::Brush;
use serde_json::json;

use crate::{Machine, click, click_map, drag_map, press, said, set_up, tab, until_committed};

const STREET: f64 = 300.0;

/// A town of one straight street along y = 0, lined with houses.
fn town(m: &Machine) -> Harness<'_, Editor> {
    let mut h = m.editor();
    let mut recipe = h.state().start_recipe(MapKind::City);
    // One seed, so the houses and the trees are the same every run.
    recipe.map_seed = 4417;
    h.state_mut().start_map(recipe);
    set_up(&mut h);
    h.state_mut().run("route.draw", json!({ "class": "main_street", "curve": "straight", "steps": [[-STREET, 0.0], [STREET, 0.0]] }));
    until_committed(&mut h);
    let street = h.state().session().map().unwrap().max_id().unwrap().raw();
    h.state_mut().run("houses.row", json!({ "street": street }));
    until_committed(&mut h);
    tab(&mut h, "Ground");
    h
}

/// What stands in `core`, as it is stored.
fn stand(h: &Harness<'_, Editor>, core: CoreKind) -> Vec<ObjectContent> {
    let map = h.state().session().map().unwrap();
    map.layer(core).unwrap().nodes.iter().flat_map(|n| n.objects()).map(|id| map.object(*id).unwrap().content().clone()).collect()
}

/// Where the symbols among `them` stand, in map units.
fn places(them: &[ObjectContent]) -> Vec<[f64; 2]> {
    let at = |c: &ObjectContent| if let Payload::Instance { xform, .. } = &c.payload { Some(xform.point().to_mu()) } else { None };
    them.iter().filter_map(at).map(|(x, y)| [x.0, y.0]).collect()
}

/// How many of `them` stand on one of `homes`: nearer to it than any two that stand clear of each other are.
fn on(homes: &[[f64; 2]], them: &[[f64; 2]]) -> usize {
    them.iter().filter(|t| homes.iter().any(|p| (p[0] - t[0]).abs() < 4.0 && (p[1] - t[1]).abs() < 4.0)).count()
}

/// What the symbols among `them` are, by the slot of each, or its drawing where it is pinned to one pack's.
fn kinds(them: &[ObjectContent]) -> Vec<&str> {
    let mut out = Vec::new();
    for c in them {
        match &c.payload {
            Payload::Instance { choice: SymbolChoice::Slot { slot, .. }, .. } => out.push(slot.as_str()),
            Payload::Instance { choice: SymbolChoice::Pinned { symbol, .. }, .. } => out.push(symbol.as_str()),
            _ => {}
        }
    }
    out
}

/// How far the street's middle line is from its edge.
fn half_street(h: &Harness<'_, Editor>) -> f64 {
    let of = |c: &ObjectContent| match &c.payload {
        Payload::Line(l) => match &l.shape {
            fantasymapcraft_doc::LineShape::Route { style, .. } => Some(style.casing_mu / 2.0),
            _ => None,
        },
        _ => None,
    };
    stand(h, CoreKind::CityStreets).iter().find_map(of).unwrap()
}

/// A stroke of trees over a street and its houses leaves every house as it was and puts no tree on the street or on a house; with the tick
/// off trees land there too, and still no house moves. Each stroke is one undo step.
#[test]
fn trees_sprayed_over_a_street_leave_its_houses_and_keep_off_it() {
    let m = Machine::new();
    let mut h = town(&m);
    let houses = stand(&h, CoreKind::CityBuildings);
    let half = half_street(&h);
    assert!(houses.len() > 10 && half > 0.0, "{}", said(&h));
    click(&mut h, "Forests brush, tool");
    assert!(h.query_by_label("Kind:").is_none(), "a town has trees of one kind");
    let ticked = |h: &Harness<'_, Editor>| h.get_by_role_and_label(Role::CheckBox, "Keep clear of streets and houses").accesskit_node().toggled();
    assert_eq!(ticked(&h), Some(Toggled::True));
    crate::type_brush_size(&mut h, 200.0);
    let on_street = |trees: &[[f64; 2]]| trees.iter().filter(|[x, y]| x.abs() < STREET && y.abs() < half).count();
    let homes = places(&houses);
    for keeps in [true, false] {
        let steps = h.state().session().history().undo_steps().count();
        for x in [-150.0, 0.0, 150.0] {
            drag_map(&mut h, &[[x - 100.0, -20.0], [x, 20.0], [x + 100.0, -20.0]], Modifiers::NONE);
            until_committed(&mut h);
        }
        assert_eq!(h.state().session().history().undo_steps().count(), steps + 3, "{}", said(&h));
        let trees = places(&stand(&h, CoreKind::CityGround));
        assert!(trees.len() > 5 && said(&h).contains("tree"), "{}: {}", trees.len(), said(&h));
        assert_eq!(on_street(&trees) + on(&homes, &trees) == 0, keeps, "{trees:?}");
        assert_eq!(stand(&h, CoreKind::CityBuildings), houses, "ticked {keeps}: every house is as it was: {}", said(&h));
        for _ in 0..3 {
            press(&mut h, crate::CMD, Key::Z);
            until_committed(&mut h);
        }
        assert!(stand(&h, CoreKind::CityGround).is_empty(), "{}", said(&h));
        click(&mut h, "Keep clear of streets and houses");
        assert_eq!(ticked(&h), Some(Toggled::from(!keeps)));
        assert!(said(&h).starts_with("Keep clear of streets and houses: "), "{}", said(&h));
    }
}

/// A click on the street alone, with a brush no wider than it, places nothing and says what to do about it.
#[test]
fn a_click_on_a_street_places_no_tree_and_says_why() {
    let m = Machine::new();
    let mut h = town(&m);
    click(&mut h, "Forests brush, tool");
    crate::type_brush_size(&mut h, 4.0);
    click_map(&mut h, [0.0, 0.0], Modifiers::NONE);
    until_committed(&mut h);
    assert!(stand(&h, CoreKind::CityGround).is_empty() && said(&h).contains("Keep clear of streets and houses"), "{}", said(&h));
}

/// A town's Ground offers the two brushes, and no kind of tree that no pack draws for a town, in the tray, the picker or the search; the
/// tabs of the other kinds of map have the brushes they had.
#[test]
fn a_towns_ground_has_the_forests_and_the_scatter_brush() {
    let m = Machine::new();
    let mut h = town(&m);
    assert_eq!(h.state().tray_brushes(), [Brush::Forests, Brush::Scatter, Brush::Eraser]);
    for layer in ["Streets", "Buildings"] {
        tab(&mut h, layer);
        assert_eq!(h.state().tray_brushes(), [Brush::Eraser], "{layer}");
    }
    // From another tab, by the words people look for them with.
    for (words, brush) in [("tree", Some("Forests brush")), ("asset brush", Some("Scatter brush")), ("pines brush", None)] {
        press(&mut h, crate::CMD, Key::K);
        h.event(egui::Event::Text(words.into()));
        h.run_steps(3);
        let found: Vec<String> = h.query_all_by_role(Role::ListBoxOption).filter_map(|n| n.accesskit_node().label()).collect();
        match brush {
            Some(brush) => assert!(found.iter().any(|l| l.starts_with(brush)), "{words}: {found:?}"),
            None => assert!(found.is_empty(), "{words}: {found:?}"),
        }
        press(&mut h, Modifiers::NONE, Key::Escape);
        h.run_steps(2);
    }

    let mut h = m.editor();
    crate::new_world(&mut h);
    tab(&mut h, "Terrain");
    assert_eq!(h.state().tray_brushes(), [Brush::Mountains, Brush::Hills, Brush::Forests, Brush::Scatter, Brush::Eraser]);
    let h = crate::battle::battle(&m, "Trees");
    assert_eq!(h.state().tray_brushes(), [Brush::Forests, Brush::Scatter, Brush::Eraser]);
}

/// Houses set by hand in a Ground layer of a person's own are kept off as those along the streets are, and trees still go among the trees that
/// stand there: the second stroke over the same place adds to the first. With the tick off trees land on them too, and they stay.
#[test]
fn houses_in_ground_are_kept_off_and_trees_go_among_trees() {
    let m = Machine::new();
    let mut h = town(&m);
    crate::worked::add(&mut h, "Ground", "Farm");
    let homes: Vec<[f64; 2]> = (0..45).map(|i| [f64::from(i % 15) * 10.0 - 70.0, 60.0 + f64::from(i / 15) * 10.0]).collect();
    for [x, y] in &homes {
        h.state_mut().run("symbol.place", json!({ "slot": "town.house.large", "core": "city.ground", "x": x, "y": y, "seed": 1 }));
        until_committed(&mut h);
    }
    let before = stand(&h, CoreKind::CityGround);
    assert!(kinds(&before).len() == homes.len() && kinds(&before).iter().all(|k| *k == "town.house.large"), "{}", said(&h));
    click(&mut h, "Forests brush, tool");
    crate::type_brush_size(&mut h, 80.0);
    let mut last = homes.len();
    for keeps in [true, true, false] {
        if !keeps {
            click(&mut h, "Keep clear of streets and houses");
        }
        drag_map(&mut h, &[[-80.0, 65.0], [0.0, 75.0], [80.0, 65.0]], Modifiers::NONE);
        until_committed(&mut h);
        let now = stand(&h, CoreKind::CityGround);
        assert!(now.len() > last && now[..homes.len()] == before[..], "{} after {last}: {}", now.len(), said(&h));
        assert_eq!(on(&homes, &places(&now[homes.len()..])) == 0, keeps, "{}", said(&h));
        last = now.len();
    }
}

/// A brush whose tab is hidden places nothing on any kind of map and says why, where the tab has one layer as where it has several; shown
/// again, the same stroke places.
#[test]
fn a_brush_places_nothing_in_a_layer_that_is_hidden() {
    let m = Machine::new();
    let mut world = m.editor();
    crate::new_world(&mut world);
    world.state_mut().run("land.fill_polygon", json!({ "rings": [[[-900, -900], [900, -900], [900, 900], [-900, 900]]] }));
    until_committed(&mut world);
    tab(&mut world, "Terrain");
    for (mut h, core) in [(world, CoreKind::WorldTerrain), (town(&m), CoreKind::CityGround), (crate::battle::battle(&m, "Trees"), CoreKind::BattleTrees)] {
        let stroke = |h: &mut Harness<'_, Editor>| {
            drag_map(h, &[[-150.0, 60.0], [150.0, 60.0]], Modifiers::NONE);
            until_committed(h);
        };
        click(&mut h, "Forests brush, tool");
        for shown in [false, true] {
            h.state_mut().run("layer.set_visible", json!({ "core": core.id(), "on": shown }));
            until_committed(&mut h);
            stroke(&mut h);
            assert_eq!(!stand(&h, core).is_empty(), shown, "{core:?}: {}", said(&h));
            assert_eq!(said(&h).contains("layer is hidden"), !shown, "{core:?}: {}", said(&h));
        }
    }
}

/// By the keyboard alone a stroke is made in a town too, and keeps clear of what stands there.
#[test]
fn a_stroke_in_a_town_is_made_by_the_keyboard() {
    let m = Machine::new();
    let mut h = town(&m);
    let houses = stand(&h, CoreKind::CityBuildings);
    crate::tab_to(&mut h, "Forests brush, tool");
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(h.state().brush(), Some(Brush::Forests), "{}", said(&h));
    let small = h.state().brush_width().unwrap();
    for _ in 0..8 {
        press(&mut h, Modifiers::NONE, Key::CloseBracket);
    }
    assert!(h.state().brush_width().unwrap() > small);
    press(&mut h, Modifiers::NONE, Key::Space);
    for _ in 0..8 {
        press(&mut h, Modifiers::NONE, Key::ArrowRight);
    }
    press(&mut h, Modifiers::NONE, Key::Space);
    until_committed(&mut h);
    let trees = places(&stand(&h, CoreKind::CityGround));
    let half = half_street(&h);
    assert!(!trees.is_empty() && trees.iter().all(|[x, y]| x.abs() > STREET || y.abs() > half), "{trees:?}: {}", said(&h));
    assert_eq!((on(&places(&houses), &trees), stand(&h, CoreKind::CityBuildings)), (0, houses), "{}", said(&h));
}

/// Over a town wall with its towers, and over a river, no tree is placed, and the wall is as it was.
#[test]
fn trees_keep_off_a_town_wall_and_a_river() {
    let m = Machine::new();
    let mut h = town(&m);
    h.state_mut().run("walls.draw", json!({ "steps": [[-250.0, 120.0], [250.0, 120.0]], "width": 8.0 }));
    until_committed(&mut h);
    let straight = json!({ "amplitude": 0, "mouth_width": 20 });
    h.state_mut().run("river.draw", json!({ "steps": [[-250.0, 200.0], [250.0, 200.0]], "seed": 1, "preset": straight }));
    until_committed(&mut h);
    let walls = stand(&h, CoreKind::CityWalls);
    let towers = places(&walls);
    assert!(towers.len() > 2 && !stand(&h, CoreKind::CityWater).is_empty(), "{}", said(&h));
    click(&mut h, "Forests brush, tool");
    crate::type_brush_size(&mut h, 200.0);
    for keeps in [true, false] {
        drag_map(&mut h, &[[-200.0, 160.0], [0.0, 165.0], [200.0, 160.0]], Modifiers::NONE);
        until_committed(&mut h);
        let trees = places(&stand(&h, CoreKind::CityGround));
        let along = |y: f64, half: f64| trees.iter().filter(|t| t[0].abs() < 240.0 && (t[1] - y).abs() < half).count();
        assert!(trees.len() > 20, "{}", said(&h));
        assert_eq!([along(120.0, 4.0), along(200.0, 8.0), on(&towers, &trees)] == [0; 3], keeps, "{trees:?}");
        assert_eq!(stand(&h, CoreKind::CityWalls), walls);
        press(&mut h, crate::CMD, Key::Z);
        until_committed(&mut h);
        click(&mut h, "Keep clear of streets and houses");
    }
}

/// A house in Ground that its package lets fill areas is kept off by all its ground, as any other, by a stroke of trees and by one with that very
/// house in its mix, however close together the stroke's own stand: it is not stood among as one of them.
#[test]
fn a_house_in_ground_that_may_fill_areas_is_kept_off_too() {
    let m = Machine::new();
    let mut h = town(&m);
    let mut packs = h.state().session().packs().to_vec();
    packs.push(hedges_and_houses());
    h.state_mut().set_packs(packs).unwrap();
    crate::worked::add(&mut h, "Ground", "Farm");
    let own = json!({ "item": "house-small.1", "pack": "own.town" });
    let homes: Vec<[f64; 2]> = (0..4).map(|i| [f64::from(i) * 130.0 - 195.0, 200.0]).collect();
    for [x, y] in &homes {
        let mut house = own.clone();
        house.as_object_mut().unwrap().extend(json!({ "core": "city.ground", "x": x, "y": y, "scale": 5 }).as_object().unwrap().clone());
        h.state_mut().run("symbol.place", house);
        until_committed(&mut h);
    }
    let before = stand(&h, CoreKind::CityGround);
    assert_eq!(kinds(&before), ["house-small.1"; 4], "{}", said(&h));
    let half = half_house(&h, &before[0]);
    let within = |them: &[[f64; 2]]| them.iter().filter(|t| homes.iter().any(|p| (p[0] - t[0]).abs() < half[0] && (p[1] - t[1]).abs() < half[1])).count();
    for mix in [json!([{ "slot": "town.tree" }]), json!([{ "slot": "town.tree" }, own])] {
        for keeps in [true, false] {
            let samples = json!([{ "t_ms": 0, "x": -220, "y": 200 }, { "t_ms": 100, "x": 220, "y": 200 }]);
            let stroke = json!({ "samples": samples, "device": "mouse", "mix": mix, "half_width": 80, "spacing": 0.3, "core": "city.ground", "seed": 3, "places": keeps });
            h.state_mut().run("scatter.spray", stroke);
            until_committed(&mut h);
            let now = stand(&h, CoreKind::CityGround);
            assert!(now.len() > homes.len() && now[..homes.len()] == before[..], "{mix} {}", said(&h));
            assert_eq!(within(&places(&now[homes.len()..])) == 0, keeps, "{mix}: {} placed, {}", now.len() - homes.len(), said(&h));
            press(&mut h, crate::CMD, Key::Z);
            until_committed(&mut h);
        }
    }
}

/// How far the ground of the package's house `placed` reaches from its middle, each way.
fn half_house(h: &Harness<'_, Editor>, placed: &ObjectContent) -> [f64; 2] {
    let Payload::Instance { xform, .. } = &placed.payload else { panic!("a symbol") };
    let map = h.state().session().map().unwrap();
    let packs = h.state().session().packs();
    let house = packs.iter().flat_map(|p| p.symbols()).find(|s| s.id().to_string() == "house-small.1" && !s.footprint().outer().points().is_empty()).unwrap();
    let ground = house.footprint().outer().bounds();
    let k = house.info().default_size as f64 / house.size().x as f64 * map.settings().symbol_product() * f64::from(xform.scale)
        / f64::from(fantasymapcraft_doc::object::SCALE_ONE);
    [ground.max().x - ground.min().x, ground.max().y - ground.min().y].map(|w| w as f64 * k / 2.0 / fantasymapcraft_base::QUANTA_PER_MU as f64)
}

/// A pack made by others that lends hedges and houses to the Scatter brush of a town; ours lends its trees alone.
fn hedges_and_houses() -> Arc<Pack> {
    let manifest = r#"format = 3
id = "own.town"
version = 1
name = "Own town"
authors = ["Anna"]
made = "code"
licence = "CC0-1.0"
modes = ["city"]
area_slots = ["town.hedge", "town.house.small"]
symbol_palettes = { city = "own" }
"#;
    let roles = [("shade", "#3a2f2a"), ("ink", "#2e2a26"), ("roof_tile", "#b4583e"), ("green", "#a1ae78")];
    let colours: String = roles.iter().map(|(role, colour)| format!("{role} = \"{colour}\"\n")).collect();
    let print: String = roles.iter().map(|(role, _)| format!("[print.{role}]\ngrey = 100\n")).collect();
    let palette = format!("id = \"own\"\nname = \"Own\"\nmode = \"city\"\n[roles]\n{colours}{print}");
    // Without lines, which only a pack of ours has.
    let filled = |symbol: &str| symbol.split("\n[[parts]]").filter(|part| !part.contains("\nline = ")).collect::<Vec<_>>().join("\n[[parts]]");
    let hedge = filled(include_str!("../../../../packs/city-market-town/symbols/hedge.1.toml"));
    let house = filled(include_str!("../../../../packs/city-market-town/symbols/house-small.1.toml"));
    let files: [(&str, &[u8]); 4] = [
        ("pack.toml", manifest.as_bytes()),
        ("palettes/own.toml", palette.as_bytes()),
        ("symbols/hedge.1.toml", hedge.as_bytes()),
        ("symbols/house-small.1.toml", house.as_bytes()),
    ];
    Arc::new(Pack::load(&files, &PackLimits::default()).unwrap())
}

/// Trees, hedges and houses scattered together over a street go into Ground, clear of the houses along it, which all stay,
/// with the tick or without. The hedges and the houses are of a package, whose drawings the brush places as it does ours.
#[test]
fn a_scattered_mix_with_houses_goes_into_ground_and_moves_no_house() {
    let m = Machine::new();
    let mut h = town(&m);
    let houses = stand(&h, CoreKind::CityBuildings);
    let mut packs = h.state().session().packs().to_vec();
    packs.push(hedges_and_houses());
    h.state_mut().set_packs(packs).unwrap();
    h.run_steps(3);
    click(&mut h, "Scatter brush, tool");
    for symbol in ["Tree,", "Hedge,", "Small house,"] {
        crate::fill::click_symbol(&mut h, symbol);
    }
    assert_eq!(h.state().fill_slots().len(), 3, "{:?}: {}", h.state().fill_slots(), said(&h));
    crate::type_brush_size(&mut h, 200.0);
    for tick in [true, false] {
        drag_map(&mut h, &[[-200.0, -20.0], [0.0, 20.0], [200.0, -20.0]], Modifiers::NONE);
        until_committed(&mut h);
        let placed = stand(&h, CoreKind::CityGround);
        assert!(["town.tree", "hedge.1", "house-small.1"].iter().all(|k| kinds(&placed).contains(k)), "{:?}: {}", kinds(&placed), said(&h));
        assert!(!tick || on(&places(&houses), &places(&placed)) == 0, "{placed:?}");
        assert_eq!(stand(&h, CoreKind::CityBuildings), houses, "{tick}: {}", said(&h));
        press(&mut h, crate::CMD, Key::Z);
        until_committed(&mut h);
        click(&mut h, "Keep clear of streets and houses");
    }
}
