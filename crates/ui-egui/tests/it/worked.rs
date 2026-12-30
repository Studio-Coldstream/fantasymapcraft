//! The layer one works in: chosen in Layers, what a tab's tools make goes there and is rubbed out there, on every kind of map.

use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use fantasymapcraft_doc::{CoreKind, LayerId, NodeKind};
use fantasymapcraft_ui_egui::Editor;
use serde_json::json;

use crate::battle::battle;
use crate::{Machine, click, click_at, drag_map, press, said, tab, until_committed, until_index};

/// The layers of `core`, the first one first, and how many things each has.
fn layers(h: &Harness<'_, Editor>, core: CoreKind) -> Vec<(LayerId, usize)> {
    let map = h.state().session().map().unwrap();
    let core = map.layer(core).unwrap();
    let mut all: Vec<_> = core.nodes.iter().filter(|n| matches!(n.kind, NodeKind::Layer { .. })).map(|n| (n.id, n.objects().len())).collect();
    all.sort_by_key(|(id, _)| *id != core.insert_into);
    all
}

fn counts(h: &Harness<'_, Editor>, core: CoreKind) -> Vec<usize> {
    layers(h, core).iter().map(|l| l.1).collect()
}

fn row(h: &Harness<'_, Editor>, of: &str) -> String {
    let rows = h.get_all_by_role(Role::TreeItem).filter_map(|n| n.accesskit_node().label());
    rows.into_iter().find(|l| l.starts_with(of)).unwrap_or_else(|| panic!("no row {of}"))
}

pub(crate) fn click_row(h: &mut Harness<'_, Editor>, of: &str) {
    let name = row(h, of);
    let at = h.get_by_role_and_label(Role::TreeItem, &name).rect().center();
    click_at(h, at);
    h.run_steps(3);
}

/// Adds a layer called `name` to the tab whose row in Layers is `of`, by hand.
pub(crate) fn add(h: &mut Harness<'_, Editor>, of: &str, name: &str) {
    if h.query_by_role(Role::Tree).is_none() {
        click(h, "Layers ›");
        h.run_steps(3);
    }
    click_row(h, &format!("{of}, main layer"));
    click(h, &format!("+ Layer in {of}"));
    until_committed(h);
    h.run_steps(2);
    h.event(egui::Event::Text(name.to_owned()));
    press(h, Modifiers::NONE, Key::Enter);
    until_committed(h);
}

/// A new layer is the one worked in: symbols, sprays, areas, strokes and roads go there and both ways of erasing keep to it, until another is
/// chosen in Layers, by a click or by Enter. Its row says so, and the bar names it.
#[test]
fn what_is_made_goes_into_the_layer_chosen_in_layers() {
    let m = Machine::new();
    let mut h = battle(&m, "Ground");
    click(&mut h, "Layers ›");
    h.run_steps(3);
    click_row(&mut h, "Ground, main layer");
    let alone = row(&h, "Ground, layer, ");
    assert!(!alone.contains("working here"), "one alone: nothing new is shown: {alone}");
    add(&mut h, "Ground", "Paths");
    assert!(row(&h, "Paths, layer, ").contains("working here") && !row(&h, "First layer, layer, ").contains("working here"));
    let across = |h: &mut Harness<'_, Editor>| {
        drag_map(h, &[[-300.0, 0.0], [300.0, 0.0]], Modifiers::NONE);
        until_committed(h);
    };
    click(&mut h, "Ground brush, tool");
    crate::type_brush_size(&mut h, 6.0);
    assert!(h.query_by_label("Into: Paths").is_some());
    across(&mut h);
    assert_eq!(counts(&h, CoreKind::BattleGround), [0, 1], "{}", said(&h));

    click_row(&mut h, "First layer, layer, ");
    assert!(said(&h).contains("Working in “First layer” on Ground"), "{}", said(&h));
    across(&mut h);
    assert_eq!(counts(&h, CoreKind::BattleGround), [1, 1], "{}", said(&h));
    click(&mut h, "Erase ground");
    across(&mut h);
    assert_eq!(counts(&h, CoreKind::BattleGround), [0, 1], "{}", said(&h));

    // By the keyboard: up from the lit one, and Enter.
    click_row(&mut h, "First layer, layer, ");
    for _ in 0..4 {
        press(&mut h, Modifiers::NONE, Key::ArrowUp);
        if crate::focused_label(&h).is_some_and(|l| l.starts_with("Paths, layer, ")) {
            break;
        }
    }
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(row(&h, "Paths, layer, ").contains("working here"), "{}", said(&h));
    press(&mut h, Modifiers::NONE, Key::X);
    crate::type_brush_size(&mut h, 6.0);
    across(&mut h);
    assert_eq!(counts(&h, CoreKind::BattleGround), [0, 0], "{}", said(&h));
    // An area too, and one within a room goes on its floor all the same.
    let area = |h: &mut Harness<'_, Editor>, at: [f64; 2]| {
        click(h, "Area, tool");
        drag_map(h, &[at, [at[0] + 64.0, at[1] + 64.0]], Modifiers::NONE);
        until_committed(h);
    };
    area(&mut h, [-256.0, -256.0]);
    assert_eq!(counts(&h, CoreKind::BattleGround), [0, 1], "{}", said(&h));
    h.state_mut().run("battle.room", json!({ "corners": [[0, 0], [256, 0], [256, 256], [0, 256]] }));
    until_committed(&mut h);
    area(&mut h, [64.0, 64.0]);
    assert_eq!(counts(&h, CoreKind::BattleFloors), [1], "{}", said(&h));
}

/// The World's tabs: land, ground colours, sprayed symbols, a road and a river each go into the layer of a person's own on their tab.
#[test]
fn a_worlds_tools_work_in_the_layer_of_their_tab() {
    let m = Machine::new();
    let mut h = m.editor();
    crate::biome::land_and_brush(&mut h);
    for tab in ["Land", "Water", "Terrain", "Places", "Names"] {
        add(&mut h, tab, "Mine");
    }
    tab(&mut h, "Land");
    click(&mut h, "Land brush, tool");
    drag_map(&mut h, &[[-900.0, -900.0], [-700.0, -900.0]], Modifiers::NONE);
    until_committed(&mut h);
    assert_eq!(counts(&h, CoreKind::WorldLand), [1, 1], "new land, not more of the first layer's: {}", said(&h));
    drag_map(&mut h, &[[-900.0, -850.0], [-700.0, -850.0]], Modifiers::NONE);
    until_committed(&mut h);
    assert_eq!(counts(&h, CoreKind::WorldLand), [1, 1], "more of its own: {}", said(&h));
    // Ground colours there, and their Erase, leave the other layer's.
    click(&mut h, "Ground colour brush, tool");
    let across = |h: &mut Harness<'_, Editor>| {
        drag_map(h, &[[-100.0, 0.0], [100.0, 0.0]], Modifiers::NONE);
        until_committed(h);
    };
    across(&mut h);
    assert_eq!(counts(&h, CoreKind::WorldLand), [1, 2], "{}", said(&h));
    let first = layers(&h, CoreKind::WorldLand)[0].0;
    let samples = json!([{ "t_ms": 0, "x": -100, "y": 0 }, { "t_ms": 9, "x": 100, "y": 0 }]);
    h.state_mut().run("biome.paint", json!({ "device": "synthetic", "samples": samples, "radius": 40, "colour": "biome_desert", "layer": first }));
    until_committed(&mut h);
    let before = counts(&h, CoreKind::WorldLand);
    click(&mut h, "Erase ground colour");
    across(&mut h);
    assert!(counts(&h, CoreKind::WorldLand)[0] == before[0] && counts(&h, CoreKind::WorldLand)[1] < before[1], "{before:?}: {}", said(&h));

    // The Eraser takes land from this layer alone, and says so; the other's lies as it did.
    let land = |h: &Harness<'_, Editor>| {
        let map = h.state().session().map().unwrap().clone();
        layers(h, CoreKind::WorldLand)
            .iter()
            .map(|(id, _)| {
                map.layer(CoreKind::WorldLand)
                    .unwrap()
                    .node(*id)
                    .unwrap()
                    .objects()
                    .iter()
                    .map(|o| map.object(*o).unwrap().content().clone())
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>()
    };
    press(&mut h, Modifiers::NONE, Key::B);
    press(&mut h, Modifiers::NONE, Key::X);
    assert!(said(&h).contains("from “Mine”, other layers stay") && h.query_by_label("In: Mine").is_some(), "{}", said(&h));
    let before = land(&h);
    drag_map(&mut h, &[[-900.0, -900.0], [0.0, 0.0]], Modifiers::NONE);
    until_committed(&mut h);
    let after = land(&h);
    assert!(after[0] == before[0] && after[1] != before[1], "{}", said(&h));
    tab(&mut h, "Terrain");
    click(&mut h, "Mountains brush, tool");
    drag_map(&mut h, &[[-100.0, 0.0], [100.0, 0.0]], Modifiers::NONE);
    until_committed(&mut h);
    let terrain = counts(&h, CoreKind::WorldTerrain);
    assert!(terrain[0] == 0 && terrain[1] > 0, "{terrain:?}: {}", said(&h));
    press(&mut h, Modifiers::NONE, Key::X);
    crate::type_brush_size(&mut h, 2000.0);
    drag_map(&mut h, &[[-100.0, 0.0], [100.0, 0.0]], Modifiers::NONE);
    until_committed(&mut h);
    assert!(counts(&h, CoreKind::WorldTerrain)[1] < terrain[1], "{}", said(&h));

    tab(&mut h, "Places");
    click(&mut h, "Road, tool");
    for p in [[-200.0, 100.0], [200.0, 100.0]] {
        crate::click_map(&mut h, p, Modifiers::NONE);
    }
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert_eq!(counts(&h, CoreKind::WorldPlaces), [0, 1], "{}", said(&h));
    tab(&mut h, "Water");
    click(&mut h, "River by points, tool");
    for p in [[-200.0, -100.0], [200.0, -100.0]] {
        crate::click_map(&mut h, p, Modifiers::NONE);
    }
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert_eq!(counts(&h, CoreKind::WorldWater), [0, 1], "{}", said(&h));
}

/// Deleted, or its adding undone, the tab's first layer is worked in again, and that is said; locked or hidden it is said as it is chosen and
/// as a tool is used, and nothing goes elsewhere instead.
#[test]
fn a_layer_that_is_gone_locked_or_hidden_is_said() {
    let m = Machine::new();
    let mut h = battle(&m, "Ground");
    add(&mut h, "Ground", "Paths");
    h.state_mut().undo();
    until_committed(&mut h);
    h.state_mut().undo();
    until_committed(&mut h);
    h.run_steps(3);
    assert!(said(&h).contains("is gone: what you make on Ground goes into “Ground” again"), "{}", said(&h));

    add(&mut h, "Ground", "Paths");
    click_row(&mut h, "Paths, layer, ");
    press(&mut h, Modifiers::NONE, Key::Delete);
    until_committed(&mut h);
    h.run_steps(3);
    assert!(said(&h).contains("Deleted “Paths”") && said(&h).contains("goes into “Ground” again"), "{}", said(&h));

    add(&mut h, "Ground", "Paths");
    let across = |h: &mut Harness<'_, Editor>| {
        drag_map(h, &[[-300.0, 0.0], [300.0, 0.0]], Modifiers::NONE);
        until_committed(h);
    };
    for (command, on, off, word) in [("layer.set_locked", true, false, "locked"), ("layer.set_visible", false, true, "hidden")] {
        let own = layers(&h, CoreKind::BattleGround)[1].0;
        h.state_mut().run(command, json!({ "layer": own, "on": on }));
        until_committed(&mut h);
        click_row(&mut h, "Paths, layer, ");
        assert!(said(&h).contains(&format!("It is {word}")), "{}", said(&h));
        click(&mut h, "Ground brush, tool");
        across(&mut h);
        assert!(said(&h).contains(word) && said(&h).contains("Paths"), "{}", said(&h));
        assert_eq!(counts(&h, CoreKind::BattleGround), [0, 0]);
        h.state_mut().run(command, json!({ "layer": own, "on": off }));
        until_committed(&mut h);
    }
    across(&mut h);
    assert_eq!(counts(&h, CoreKind::BattleGround), [0, 1], "{}", said(&h));
}

/// What the Room, Door or window and Table tools make next is chosen in Properties too, as on their bar.
#[test]
fn a_battle_maps_tools_are_set_in_properties() {
    let m = Machine::new();
    let mut h = battle(&m, "Floors");
    let choose = |h: &mut Harness<'_, Editor>, name: &str| {
        // The one in the panel, right of the bar's.
        let at = h.get_all_by_role_and_label(Role::RadioButton, name).map(|n| n.rect().center()).max_by(|a, b| a.y.total_cmp(&b.y)).unwrap();
        click_at(h, at);
        h.run_steps(3);
        let on = h.get_all_by_role_and_label(Role::RadioButton, name).filter(|n| n.accesskit_node().toggled() == Some(egui::accesskit::Toggled::True));
        assert_eq!(on.count(), 2, "{name}, on the bar and in Properties");
    };
    click(&mut h, "Room, tool");
    click(&mut h, "Properties ›");
    h.run_steps(3);
    for name in ["Corners, shape", "Planks, floor", "Timber, walls of"] {
        choose(&mut h, name);
    }
    tab(&mut h, "Walls");
    click(&mut h, "Door or window, tool");
    choose(&mut h, "Window, opening");
    tab(&mut h, "Props");
    click(&mut h, "Table, tool");
    choose(&mut h, "Six, chairs");
    choose(&mut h, "Up and down, table stands");
}

/// A stroke along the middle of the map.
fn stroke(h: &mut Harness<'_, Editor>) {
    drag_map(h, &[[-300.0, 0.0], [300.0, 0.0]], Modifiers::NONE);
    until_committed(h);
}

fn hash(h: &Harness<'_, Editor>) -> impl PartialEq + std::fmt::Debug + use<> {
    h.state().session().map().unwrap().semantic_hash()
}

/// The first layer is one like the others: land painted with it chosen is not added to another's, nor when it is locked or hidden.
#[test]
fn land_goes_into_the_first_layer_when_that_is_chosen() {
    let m = Machine::new();
    let mut h = m.editor();
    crate::new_world(&mut h);
    add(&mut h, "Land", "Mine");
    tab(&mut h, "Land");
    click(&mut h, "Land brush, tool");
    stroke(&mut h);
    assert_eq!(counts(&h, CoreKind::WorldLand), [0, 1], "{}", said(&h));
    click_row(&mut h, "First layer, layer, ");
    let first = layers(&h, CoreKind::WorldLand)[0].0;
    for (command, on) in [("layer.set_locked", true), ("layer.set_visible", false)] {
        h.state_mut().run(command, json!({ "layer": first, "on": on }));
        until_committed(&mut h);
        let before = hash(&h);
        stroke(&mut h);
        assert_eq!(hash(&h), before, "{}", said(&h));
        assert!(said(&h).contains("“First layer” is"), "{}", said(&h));
        h.state_mut().run(command, json!({ "layer": first, "on": !on }));
        until_committed(&mut h);
    }
    stroke(&mut h);
    assert_eq!(counts(&h, CoreKind::WorldLand), [1, 1], "{}", said(&h));
}

/// The areas of `kind`, each with the core layer it lies in and in how many pieces it is.
fn areas(h: &Harness<'_, Editor>, kind: fantasymapcraft_doc::SurfaceKind) -> Vec<(CoreKind, usize)> {
    let map = h.state().session().map().unwrap();
    let all = map.layers().iter().flat_map(|c| c.nodes.iter().flat_map(|n| n.objects()).map(move |id| (c.kind, *id)));
    all.filter_map(|(core, id)| match map.object(id)?.payload() {
        fantasymapcraft_doc::Payload::Surface(s) if s.kind == kind => Some((core, s.area.polygons().len())),
        _ => None,
    })
    .collect()
}

/// Water painted with the first of several layers chosen goes there, though it meets water that lies on Ground, as older maps have it; and an
/// area drawn into a layer of one's own takes away the cliff it is drawn over, as painting there does, and leaves the water.
#[test]
fn water_and_areas_keep_to_the_layer_chosen_and_cut_as_ever() {
    use fantasymapcraft_doc::SurfaceKind::{Grass, Rock, Water};
    let m = Machine::new();
    let mut h = battle(&m, "Water");
    let older = json!([[-300, -40], [300, -40], [300, 40], [-300, 40]]);
    h.state_mut().run("surface.draw", json!({ "kind": "water", "outline": older, "core": "battle.ground" }));
    until_committed(&mut h);
    add(&mut h, "Water", "Brook");
    click_row(&mut h, "First layer, layer, ");
    click(&mut h, "Water brush, tool");
    stroke(&mut h);
    assert_eq!(counts(&h, CoreKind::BattleWater), [1, 0], "{:?}: {}", areas(&h, Water), said(&h));

    let ledge = json!([[-300, 120], [300, 120], [300, 200], [-300, 200]]);
    h.state_mut().run("surface.draw", json!({ "kind": "rock", "outline": ledge }));
    until_committed(&mut h);
    add(&mut h, "Ground", "Fields");
    click(&mut h, "Area, tool");
    click(&mut h, "Grass, kind of area");
    drag_map(&mut h, &[[-64.0, -256.0], [64.0, 256.0]], Modifiers::NONE);
    until_committed(&mut h);
    assert_eq!(areas(&h, Grass), [(CoreKind::BattleGround, 1)], "{}", said(&h));
    assert_eq!(areas(&h, Rock), [(CoreKind::BattleTerrain, 2)], "cut in two: {}", said(&h));
    assert!(areas(&h, Water).contains(&(CoreKind::BattleWater, 1)), "{:?}: {}", areas(&h, Water), said(&h));
}

/// With a hidden layer to work in, by itself or by its group, nothing is begun: no draft of a name, no ghost, no point; and a name typed before
/// is kept.
#[test]
fn nothing_is_begun_in_a_hidden_layer() {
    let m = Machine::new();
    let mut h = m.editor();
    crate::biome::land_and_brush(&mut h);
    let made = |h: &mut Harness<'_, Editor>, params: serde_json::Value| {
        h.state_mut().run("layer.add", params);
        until_committed(h);
        let map = h.state().session().map().unwrap();
        map.layers().iter().flat_map(|c| &c.nodes).map(|n| n.id).max().unwrap()
    };
    let mut groups = Vec::new();
    for core in ["Names", "Terrain", "Places"] {
        let id = format!("world.{}", core.to_lowercase());
        let group = made(&mut h, json!({ "core": id, "name": format!("{core} group"), "group": true }));
        made(&mut h, json!({ "core": id, "name": format!("Own {core}"), "parent": group }));
        groups.push(group);
    }
    click(&mut h, "Layers ›");
    h.run_steps(2);
    // Its group closed, the row of the one before is not in the way.
    let choose = |h: &mut Harness<'_, Editor>, core: &str| {
        for (of, next) in [(format!("{core}, main layer"), format!("{core} group, group")), (format!("{core} group, group"), format!("Own {core}, layer, "))] {
            click_row(h, &of);
            if h.query_all_by_role(Role::TreeItem).all(|n| !n.accesskit_node().label().is_some_and(|l| l.starts_with(&next))) {
                press(h, Modifiers::NONE, Key::ArrowRight);
            }
        }
        click_row(h, &format!("Own {core}, layer, "));
        assert!(said(h).contains(&format!("Working in “Own {core}”")), "{}", said(h));
    };
    let hide = |h: &mut Harness<'_, Editor>, group: LayerId, on: bool| {
        h.state_mut().run("layer.set_visible", json!({ "layer": group, "on": on }));
        until_committed(h);
    };
    choose(&mut h, "Names");
    click(&mut h, "Name, tool");
    crate::click_map(&mut h, [0.0, 0.0], Modifiers::NONE);
    h.event(egui::Event::Text("Harrow".to_owned()));
    h.run_steps(2);
    hide(&mut h, groups[0], false);
    let before = hash(&h);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert!(hash(&h) == before && said(&h).contains("“Own Names” is hidden"), "{}", said(&h));
    assert_eq!(h.state().label_draft(), Some("Harrow"), "what was typed is kept");
    press(&mut h, Modifiers::NONE, Key::Escape);
    crate::click_map(&mut h, [100.0, 0.0], Modifiers::NONE);
    assert!(said(&h).contains("“Own Names” is hidden") && h.state().label_draft().is_none(), "no draft: {}", said(&h));
    press(&mut h, Modifiers::NONE, Key::Escape);
    press(&mut h, Modifiers::NONE, Key::V);

    choose(&mut h, "Places");
    hide(&mut h, groups[2], false);
    click(&mut h, "Road, tool");
    crate::click_map(&mut h, [0.0, 0.0], Modifiers::NONE);
    assert!(said(&h).contains("“Own Places” is hidden") && !said(&h).contains("placed"), "{}", said(&h));
    press(&mut h, Modifiers::NONE, Key::Escape);

    choose(&mut h, "Terrain");
    hide(&mut h, groups[1], false);
    let before = hash(&h);
    crate::city::arm(&mut h, "Mountain");
    crate::hover_map(&mut h, [0.0, 0.0]);
    h.run_steps(3);
    assert!(h.state().canvas_ghost_at().is_none(), "no ghost");
    crate::click_map(&mut h, [0.0, 0.0], Modifiers::NONE);
    until_committed(&mut h);
    assert!(hash(&h) == before && said(&h).contains("“Own Terrain” is hidden"), "{}", said(&h));
}

/// What was copied goes into the layer worked in where the map was closed and opened again since.
#[test]
fn a_paste_after_the_map_was_opened_again_goes_into_the_layer_worked_in() {
    let m = Machine::new();
    let mut h = m.editor();
    crate::new_world(&mut h);
    let p = [-200.0, -400.0];
    crate::place_at(&mut h, p[0], p[1], "Ash Fell");
    h.state_mut().run("layer.add", json!({ "core": "world.terrain", "name": "Mine" }));
    until_committed(&mut h);
    crate::until_index(&mut h);
    crate::click_map(&mut h, p, Modifiers::NONE);
    press(&mut h, crate::CMD, Key::C);
    let map = h.state().session().map().unwrap().clone();
    crate::open_map(&m, &mut h, map, "again.fmap");
    click(&mut h, "Layers ›");
    click_row(&mut h, "Terrain, main layer");
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    click_row(&mut h, "Mine, layer, ");
    press(&mut h, crate::CMD, Key::V);
    until_committed(&mut h);
    assert_eq!(counts(&h, CoreKind::WorldTerrain), [1, 1], "{}", said(&h));
}

/// In the least window all layers of the tab are in sight as one is chosen, and the brush says beside the pointer where it paints.
#[test]
fn the_tabs_layers_are_in_sight_and_the_pointer_names_the_one_worked_in() {
    let mut m = Machine::new();
    m.size = egui::Vec2::new(900.0, 700.0);
    let mut h = battle(&m, "Ground");
    add(&mut h, "Ground", "Paths");
    add(&mut h, "Ground", "Old field");
    click_row(&mut h, "Paths, layer, ");
    h.run_steps(20);
    let in_sight = |h: &Harness<'_, Editor>| {
        let foot = h.get_by_label("+ Layer in Ground").rect().top();
        for of in ["Ground, main layer", "Old field, layer, ", "Paths, layer, ", "First layer, layer, "] {
            let name = row(h, of);
            assert!(h.get_by_role_and_label(Role::TreeItem, &name).rect().bottom() <= foot, "{of} lies below {foot}");
        }
    };
    in_sight(&h);
    click(&mut h, "Ground brush, tool");
    stroke(&mut h);
    h.run_steps(20);
    assert!(row(&h, "Grass").contains("Grass"), "what was painted has a row there now");
    in_sight(&h);
    let canvas = h.get_by_role(Role::Canvas).accesskit_node().label().unwrap_or_default();
    assert!(canvas.contains("Ground brush · grass · into Paths · 3 cells"), "{canvas}");
}

/// Land generated anew takes the place of what was generated in the layer worked in; what was generated in another stays, and the panel says
/// that it is added.
#[test]
fn generated_land_replaces_only_what_is_in_the_layer_worked_in() {
    let m = Machine::new();
    let mut h = m.editor();
    crate::new_world(&mut h);
    h.state_mut().run("world.generate", json!({ "seed": 5, "detail": 2 }));
    until_committed(&mut h);
    add(&mut h, "Land", "Mine");
    let stored = |h: &Harness<'_, Editor>| {
        let map = h.state().session().map().unwrap();
        let first = layers(h, CoreKind::WorldLand)[0].0;
        let node = map.layer(CoreKind::WorldLand).unwrap().node(first).unwrap();
        node.objects().iter().map(|id| map.object(*id).unwrap().content().clone()).collect::<Vec<_>>()
    };
    let before = stored(&h);
    for (told, more) in [("is added to “Mine”", 1), ("generated last in “Mine”", 0)] {
        let had = counts(&h, CoreKind::WorldLand)[1];
        click(&mut h, "Generate, tool");
        crate::generate::proposed(&mut h);
        assert!(h.query_all_by_label_contains(told).next().is_some(), "the panel says: {told}");
        crate::to_canvas(&mut h);
        press(&mut h, Modifiers::NONE, Key::Enter);
        until_committed(&mut h);
        assert_eq!(counts(&h, CoreKind::WorldLand)[1], had + more, "{}", said(&h));
        assert!(stored(&h) == before, "the other layer's stays: {}", said(&h));
    }
}

/// An outline whose layer was hidden since is not kept by the bar's Keep either, and stays to be kept once it is shown.
#[test]
fn an_outline_is_not_kept_in_a_hidden_layer_by_its_button() {
    let m = Machine::new();
    let mut h = m.editor();
    crate::new_world(&mut h);
    add(&mut h, "Land", "Mine");
    tab(&mut h, "Land");
    click(&mut h, "Outline to land, tool");
    for p in [[-200.0, -150.0], [150.0, -150.0], [0.0, 150.0]] {
        crate::click_map(&mut h, p, Modifiers::NONE);
    }
    crate::generate::proposed(&mut h);
    let own = layers(&h, CoreKind::WorldLand)[1].0;
    for on in [false, true] {
        h.state_mut().run("layer.set_visible", json!({ "layer": own, "on": on }));
        until_committed(&mut h);
        crate::generate::proposed(&mut h);
        click(&mut h, "Keep");
        until_committed(&mut h);
        assert_eq!(counts(&h, CoreKind::WorldLand), [0, usize::from(on)], "{}", said(&h));
        assert_eq!(h.state().steps_points().is_empty(), on);
        assert!(on || said(&h).contains("“Mine” is hidden"), "{}", said(&h));
    }
}

/// Where the only bush of the map is: its tab, and which of the tab's layers.
fn bush(h: &Harness<'_, Editor>) -> (CoreKind, usize) {
    let map = h.state().session().map().unwrap();
    let is = |o: &fantasymapcraft_base::ObjectId| format!("{:?}", map.object(*o).unwrap().payload()).contains("bush");
    let of = |core: CoreKind| layers(h, core).iter().position(|(id, _)| map.layer(core).unwrap().node(*id).unwrap().objects().iter().any(is));
    map.layers().iter().find_map(|c| of(c.kind).map(|i| (c.kind, i))).unwrap_or_else(|| panic!("no bush: {}", said(h)))
}

/// Whatever a symbol is, it goes into the layer of one's own that is worked in; in the tab's first layer each goes to its own tab as ever. A tab
/// whose layers do not keep them all says so as the layer is added.
#[test]
fn a_bush_goes_into_the_layer_of_props_worked_in() {
    let m = Machine::new();
    let mut h = battle(&m, "Props");
    let put = |h: &mut Harness<'_, Editor>| {
        click(h, "Symbols, tool");
        if h.get_by_label("Search").accesskit_node().value().unwrap_or_default().is_empty() {
            click(h, "Search");
            h.event(egui::Event::Text("bush".into()));
            h.run_steps(2);
        }
        let tile = h.get_all_by_role(Role::ListBoxOption).find(|n| n.accesskit_node().label().unwrap_or_default().starts_with("Bush")).unwrap();
        tile.click();
        h.run_steps(2);
        crate::click_map(h, [96.0, 96.0], Modifiers::NONE);
        until_committed(h);
        press(h, Modifiers::NONE, Key::Escape);
    };
    put(&mut h);
    assert_eq!(bush(&h), (CoreKind::BattleTrees, 0), "{}", said(&h));
    h.state_mut().undo();
    until_committed(&mut h);
    add(&mut h, "Props", "Ambushers");
    put(&mut h);
    assert_eq!(bush(&h), (CoreKind::BattleProps, 1), "{}", said(&h));
    click(&mut h, "Layers ›");
    h.run_steps(3);
    for (tab, elsewhere) in [("Props", false), ("Trees", false), ("Ground", true), ("Walls", true)] {
        click_row(&mut h, &format!("{tab}, main layer"));
        click(&mut h, &format!("+ Layer in {tab}"));
        until_committed(&mut h);
        h.run_steps(2);
        assert!(said(&h).contains("what you make goes there now"), "{}", said(&h));
        assert_eq!(said(&h).contains("ymbols go to the tabs of their kinds"), elsewhere, "{tab}: {}", said(&h));
        press(&mut h, Modifiers::NONE, Key::Enter);
        until_committed(&mut h);
    }
}

/// What is selected goes to another layer from Properties, from its menu and by its row in Layers, each in one undo step, and stays selected;
/// a row that cannot go where it is dragged says why.
#[test]
fn what_is_selected_moves_to_another_layer_in_three_ways() {
    let m = Machine::new();
    let mut h = battle(&m, "Props");
    add(&mut h, "Props", "Ambushers");
    for (x, slot) in [(96.0, "tree.bush"), (288.0, "prop.crate")] {
        h.state_mut().run("symbol.place", json!({ "slot": slot, "x": x, "y": 96.0, "core": if x < 100.0 { "battle.trees" } else { "battle.props" } }));
        until_committed(&mut h);
    }
    assert_eq!((bush(&h), counts(&h, CoreKind::BattleProps)), ((CoreKind::BattleTrees, 0), vec![1, 0]), "{}", said(&h));
    let steps = |h: &Harness<'_, Editor>| h.state().session().history().undo_steps().count();
    let (before, hash) = (steps(&h), h.state().session().map().unwrap().semantic_hash());
    let back = |h: &mut Harness<'_, Editor>| {
        assert_eq!((bush(h), counts(h, CoreKind::BattleProps)), ((CoreKind::BattleProps, 1), vec![0, 2]), "{}", said(h));
        assert!(said(h).contains("Moved") && said(h).contains("Ambushers"), "{}", said(h));
        assert_eq!(steps(h), before + 1);
        assert_eq!(h.state().selection().len(), 2, "still selected");
        h.state_mut().undo();
        until_committed(h);
        assert_eq!(h.state().session().map().unwrap().semantic_hash(), hash);
    };
    until_index(&mut h);
    crate::click_map(&mut h, [288.0, 96.0], Modifiers::NONE);
    crate::click_map(&mut h, [96.0, 96.0], Modifiers::SHIFT);
    h.run_steps(3);
    click(&mut h, "Properties ›");
    h.run_steps(3);
    h.get_by_role_and_label(Role::ComboBox, "Layer: Several layers, move to another").click();
    h.run_steps(3);
    let offered: Vec<_> = h
        .get_all_by(|n| n.label().is_some_and(|l| l.contains(" › ") || l.starts_with("New layer")))
        .map(|n| (n.accesskit_node().role(), n.accesskit_node().label().unwrap()))
        .collect();
    assert!(offered.last().is_some_and(|(_, l): &(Role, String)| l == "New layer in Props"), "{offered:?}");
    click(&mut h, "Props › Ambushers");
    until_committed(&mut h);
    back(&mut h);

    right_click(&mut h, [96.0, 96.0]);
    click(&mut h, "Move to layer…");
    h.run_steps(2);
    assert!(said(&h).contains("Move 2 things to"), "how many: {}", said(&h));
    click(&mut h, "Props › Ambushers");
    until_committed(&mut h);
    back(&mut h);

    // A dragged row takes all that is selected with it, if it is.
    click(&mut h, "Layers ›");
    h.run_steps(3);
    let held = h.state().selection();
    let open =
        |h: &Harness<'_, Editor>| h.query_all_by_role(Role::TreeItem).any(|n| n.accesskit_node().label().is_some_and(|l| l.starts_with("Trees, layer, ")));
    if !open(&h) {
        click_row(&mut h, "Trees, main layer");
        press(&mut h, Modifiers::NONE, Key::ArrowRight);
    }
    click_row(&mut h, "Trees, layer, ");
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    assert_eq!(h.state().selection(), held);
    // While it is dragged it is said what letting go does.
    let drag = |h: &mut Harness<'_, Editor>, from: &str, onto: &str, told: &str| {
        crate::layers::drag_row(h, from, onto, true, |h| assert!(h.query_by_label_contains(told).is_some(), "{told}"));
        assert!(h.query_by_label_contains(told).is_none_or(|n| n.accesskit_node().live() != egui::accesskit::Live::Off), "{told}: not after it");
    };
    drag(&mut h, "Bush, ", "Ambushers, layer, ", "Move 2 things to Props › Ambushers");
    back(&mut h);
    h.state_mut().run("battle.room", json!({ "corners": [[-512, -512], [-256, -512], [-256, -256], [-512, -256]] }));
    until_committed(&mut h);
    let (before, hash) = (steps(&h), h.state().session().map().unwrap().semantic_hash());
    for (from, onto, why) in [("Bush, ", "Ground, main layer, ", "2 things cannot go to Ground"), ("Ambushers, layer, ", "Trees, main layer, ", "stays")] {
        drag(&mut h, from, onto, why);
        assert!(said(&h).contains(why), "{}", said(&h));
        assert_eq!((steps(&h), h.state().session().map().unwrap().semantic_hash()), (before, hash));
    }
    until_index(&mut h);
    crate::click_map(&mut h, [-384.0, -384.0], Modifiers::NONE);
    right_click(&mut h, [-384.0, -384.0]);
    click(&mut h, "Move to layer…");
    assert!(said(&h).contains("they stay"), "{}", said(&h));
    assert_eq!((steps(&h), h.state().session().map().unwrap().semantic_hash()), (before, hash));
}

/// A right-click, once what lies there is known: until then the menu waits.
fn right_click(h: &mut Harness<'_, Editor>, at: [f64; 2]) {
    until_index(h);
    let pos = h.state().screen_of(at);
    h.event(egui::Event::PointerMoved(pos));
    h.step();
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton { pos, button: egui::PointerButton::Secondary, pressed, modifiers: Modifiers::NONE });
        h.step();
    }
    h.run_steps(2);
}

/// What was looked for in Symbols hides nothing on the next tab.
#[test]
fn a_search_ends_with_its_tab() {
    let m = Machine::new();
    let mut h = battle(&m, "Trees");
    click(&mut h, "Symbols, tool");
    let tiles = |h: &Harness<'_, Editor>| h.query_all_by_role(Role::ListBoxOption).count();
    let all = tiles(&h);
    click(&mut h, "Search");
    h.event(egui::Event::Text("bush".into()));
    h.run_steps(2);
    assert!(tiles(&h) < all);
    tab(&mut h, "Props");
    click(&mut h, "Symbols, tool");
    assert!(tiles(&h) >= all && h.get_by_label("Search").accesskit_node().value().unwrap_or_default().is_empty());
}

/// The second chord of Redo, as other programs have it.
#[test]
fn ctrl_y_redoes_what_was_undone() {
    let m = Machine::new();
    let mut h = battle(&m, "Ground");
    stroke_of_ground(&mut h);
    let hash = h.state().session().map().unwrap().semantic_hash();
    press(&mut h, crate::CMD, Key::Z);
    until_committed(&mut h);
    assert!(h.state().session().map().unwrap().semantic_hash() != hash);
    press(&mut h, crate::CMD, Key::Y);
    until_committed(&mut h);
    assert!(h.state().session().map().unwrap().semantic_hash() == hash, "{}", said(&h));
}

fn stroke_of_ground(h: &mut Harness<'_, Editor>) {
    click(h, "Ground brush, tool");
    drag_map(h, &[[-300.0, 0.0], [300.0, 0.0]], Modifiers::NONE);
    until_committed(h);
}

/// More things than one command takes go to another layer as they lie over one another, whatever their ids, and one undo takes
/// all of it back. One locked since is no longer selected: it stays, and the rest go.
#[test]
fn a_great_many_things_move_as_they_are_stacked() {
    let n = fantasymapcraft_tools::object::MAX_IDS as u64 + 6;
    let m = Machine::new();
    let mut h = battle(&m, "Props");
    // The first half in a layer that then goes over the other's, so the oldest things are on top.
    let added = |h: &mut Harness<'_, Editor>, name: &str| {
        h.state_mut().run("layer.add", json!({ "core": "battle.props", "name": name }));
        until_committed(h);
        layers(h, CoreKind::BattleProps).last().unwrap().0
    };
    let old = added(&mut h, "Old");
    let first = layers(&h, CoreKind::BattleProps)[0].0;
    for i in 0..n {
        let layer = if i < n / 2 { old } else { first };
        h.state_mut()
            .run("symbol.place", json!({ "slot": "prop.crate", "x": i % 40 * 32, "y": i / 40 * 32, "core": "battle.props", "layer": layer, "snap": "off" }));
        if i % 64 == 0 {
            until_committed(&mut h);
        }
    }
    until_committed(&mut h);
    let own = added(&mut h, "Ambushers");
    let stack = |h: &Harness<'_, Editor>| -> Vec<_> {
        let map = h.state().session().map().unwrap();
        map.layer(CoreKind::BattleProps).unwrap().nodes.iter().flat_map(|n| n.objects().to_vec()).collect()
    };
    let before = stack(&h);
    assert!(before.len() as u64 == n && !before.is_sorted(), "{} of {n}", before.len());
    press(&mut h, crate::CMD, Key::A);
    h.run_steps(3);
    assert_eq!(h.state().selection().len() as u64, n, "{}", said(&h));
    let hash = h.state().session().map().unwrap().semantic_hash();
    let to = |h: &mut Harness<'_, Editor>| {
        if h.query_by_role_and_label(Role::ComboBox, "Layer: Several layers, move to another").is_none() {
            click(h, "Properties ›");
            h.run_steps(3);
        }
        h.get_by_role_and_label(Role::ComboBox, "Layer: Several layers, move to another").click();
        h.run_steps(3);
        click(h, "Props › Ambushers");
        until_committed(h);
    };
    to(&mut h);
    assert_eq!(stack(&h), before, "{}", said(&h));
    assert_eq!(layers(&h, CoreKind::BattleProps).iter().find(|l| l.0 == own).unwrap().1 as u64, n);
    h.state_mut().undo();
    until_committed(&mut h);
    assert_eq!(h.state().session().map().unwrap().semantic_hash(), hash, "one undo takes all of it back");

    h.state_mut().run("object.set_locked", json!({ "ids": [before.last().unwrap()], "locked": true }));
    until_committed(&mut h);
    to(&mut h);
    let (locked, rest) = before.split_last().unwrap();
    let all = stack(&h);
    let (stays, went) = all.split_at(all.len() - rest.len());
    assert_eq!((stays, went), (&[*locked][..], rest), "{}", said(&h));
}

/// Three bushes in Trees, with a layer of one's own under Props, and Select in hand.
fn three_bushes(h: &mut Harness<'_, Editor>) {
    add(h, "Props", "Ambushers");
    for x in [96.0, 288.0, 480.0] {
        h.state_mut().run("symbol.place", json!({ "slot": "tree.bush", "x": x, "y": 96.0, "core": "battle.trees" }));
        until_committed(h);
    }
    until_index(h);
    for (i, x) in [96.0, 288.0, 480.0].into_iter().enumerate() {
        crate::click_map(h, [x, 96.0], if i == 0 { Modifiers::NONE } else { Modifiers::SHIFT });
    }
    h.run_steps(3);
    assert_eq!(h.state().selection().len(), 3, "{}", said(h));
}

/// How many went is said, not the same name again and again; and where they are is called the same by the choice, by the line under the title of
/// Properties and by the tag on the map.
#[test]
fn a_move_says_how_many_and_the_place_has_one_name() {
    let m = Machine::new();
    let mut h = battle(&m, "Trees");
    three_bushes(&mut h);
    click(&mut h, "Properties ›");
    h.run_steps(3);
    let place = |h: &Harness<'_, Editor>, choice: &str, line: &str, tag: &str| {
        assert!(h.query_by_role_and_label(Role::ComboBox, &format!("Layer: {choice}, move to another")).is_some(), "{choice}");
        assert!(h.query_by_label_contains(&format!("3 bushes · {line}")).is_some(), "{line}");
        assert_eq!(crate::by_hand::tags(h), [format!("3 objects · {tag}")]);
    };
    place(&h, "Trees", "Trees layer", "Trees");
    right_click(&mut h, [288.0, 96.0]);
    click(&mut h, "Move to layer…");
    h.run_steps(2);
    assert!(said(&h).contains("Move 3 bushes from Trees to"), "{}", said(&h));
    click(&mut h, "Props › Ambushers");
    until_committed(&mut h);
    until_index(&mut h);
    h.run_steps(3);
    assert_eq!(said(&h), "Moved 3 bushes to Props › Ambushers.");
    place(&h, "Props › Ambushers", "Props › Ambushers", "Props › Ambushers");
    press(&mut h, Modifiers::NONE, Key::Delete);
    until_committed(&mut h);
    assert!(said(&h).contains("Deleted 3 bushes"), "{}", said(&h));
}

/// Where the tabs are, in windows of many widths.
fn tabs_stand(h: &mut Harness<'_, Editor>, high: f32, widths: &[f32]) -> Vec<Vec<egui::Rect>> {
    let mut all = Vec::new();
    for wide in widths {
        h.set_size(egui::Vec2::new(*wide, high));
        h.run_steps(3);
        all.push(h.get_all_by_role(Role::Tab).map(|n| n.rect()).collect());
    }
    all
}

/// The tabs stand where they stood whatever is made, moved, selected, hidden and locked: in a window of any width, on a World and a Battle map, on a
/// screen of a fractional scale, with large text and in another language. What is hidden or locked is in the tab's name in whole words.
#[test]
fn the_tabs_stand_still_whatever_is_on_them() {
    let widths: Vec<f32> = (900..=1920).step_by(60).map(|w| w as f32).collect();
    let narrow = [640.0, 720.0, 900.0];
    for (scale, language, widths) in [(1.0, "en", &widths[..]), (1.25, "en", &widths[..]), (2.0, "en", &narrow[..]), (1.0, "pseudo", &widths[..])] {
        for (kind, layers, slot) in [
            ("Battle", ["battle.water", "battle.terrain", "battle.props"], "prop.crate"),
            ("World", ["world.water", "world.realms", "world.terrain"], "terrain.mountain"),
        ] {
            let mut m = Machine::new();
            (m.size, m.pixels_per_point) = (egui::Vec2::new(widths[0], 700.0), scale);
            let mut h = m.editor();
            let kind = if kind == "Battle" { fantasymapcraft_doc::MapKind::Battle } else { fantasymapcraft_doc::MapKind::World };
            let recipe = h.state().start_recipe(kind);
            h.state_mut().start_map(recipe);
            crate::set_up(&mut h);
            until_committed(&mut h);
            h.ctx.set_missing_glyph_policy(egui::epaint::text::MissingGlyphPolicy::Tofu);
            h.state_mut().run("settings.set", json!({ "key": "general.language", "value": language }));
            let high = 700.0;
            let before = tabs_stand(&mut h, high, widths);
            assert!(before.iter().flatten().all(|r| r.width() > 0.0) && before[0].len() > 5);
            let same = |h: &mut Harness<'_, Editor>, what: &str| assert_eq!(tabs_stand(h, high, widths), before, "{kind:?} {language} {scale}: {what}");
            h.state_mut().run("symbol.place", json!({ "slot": slot, "x": 0, "y": 0, "core": layers[2] }));
            until_committed(&mut h);
            press(&mut h, Modifiers::ALT, if kind == fantasymapcraft_doc::MapKind::Battle { Key::Num6 } else { Key::Num4 });
            press(&mut h, crate::CMD, Key::A);
            same(&mut h, "one thing");
            // Wide windows and narrow ones, the tabs in more than one form.
            let forms: std::collections::BTreeSet<u32> = before.iter().map(|tabs| tabs[0].width() as u32).collect();
            assert!(forms.len() > 1 || widths.len() < 10, "{kind:?} {language} {scale}: {forms:?}");
            // Moved to another tab and taken back.
            let all = h.state().selection();
            assert!(!all.is_empty(), "{}", said(&h));
            let other = if kind == fantasymapcraft_doc::MapKind::Battle { "battle.trees" } else { "world.places" };
            h.state_mut().run("object.to_layer", json!({ "ids": all, "core": other }));
            until_committed(&mut h);
            same(&mut h, "moved");
            h.state_mut().undo();
            until_committed(&mut h);
            same(&mut h, "taken back");
            for (command, core, on) in [("layer.set_visible", layers[0], false), ("layer.set_locked", layers[1], true), ("layer.set_locked", layers[0], true)] {
                h.state_mut().run(command, json!({ "core": core, "on": on }));
                until_committed(&mut h);
            }
            same(&mut h, "hidden and locked");
            if language == "en" {
                let words = |part: &str| h.get_all_by_role(Role::Tab).filter(|n| n.accesskit_node().label().is_some_and(|l| l.contains(part))).count();
                assert!(words("hidden") == 1 && words("locked") >= 2);
            }
        }
    }
}

/// So they do as one tab comes to hold more than it can count to, and is let go of.
#[test]
fn the_tabs_stand_still_past_a_thousand_things() {
    let m = Machine::new();
    let mut h = battle(&m, "Props");
    let widths = [900.0, 1280.0, 1600.0];
    let before = tabs_stand(&mut h, 800.0, &widths);
    let thing = |i: u32| json!({ "slot": "prop.crate", "x": i % 40 * 32, "y": i / 40 * 32, "core": "battle.props", "snap": "off" });
    for i in 0..1005 {
        h.state_mut().run("symbol.place", thing(i));
        if i % 64 == 0 {
            until_committed(&mut h);
        }
    }
    until_committed(&mut h);
    press(&mut h, crate::CMD, Key::A);
    assert_eq!(tabs_stand(&mut h, 800.0, &widths), before, "{}", said(&h));
    assert!(h.get_all_by_role(Role::Tab).any(|n| n.accesskit_node().label().is_some_and(|l| l.contains("1,005 objects"))));
}

/// What is said to have moved is what the command moved: not what was there already; and deep water with its water, though one alone was chosen.
/// The label beside the pointer says the same before.
#[test]
fn what_moved_is_counted_not_what_was_chosen() {
    let m = Machine::new();
    let mut h = battle(&m, "Trees");
    three_bushes(&mut h);
    let one = h.state().selection()[0];
    let own = layers(&h, CoreKind::BattleProps)[1].0;
    h.state_mut().run("object.to_layer", json!({ "ids": [one], "layer": own }));
    until_committed(&mut h);
    open_row(&mut h, "Trees");
    crate::layers::drag_row(&mut h, "Bush, ", "Ambushers, layer, ", true, |h| assert!(h.query_by_label("Move 2 bushes to Props › Ambushers").is_some()));
    assert_eq!(said(&h), "Moved 2 bushes to Props › Ambushers.");

    let mut h = battle(&m, "Water");
    let stroke = json!([{ "t_ms": 0.0, "x": 0, "y": 0 }, { "t_ms": 100.0, "x": 200, "y": 0 }]);
    h.state_mut().run("surface.paint", json!({ "kind": "deep_water", "radius": 96, "device": "synthetic", "default_scale": 1.0, "samples": stroke }));
    until_committed(&mut h);
    add(&mut h, "Water", "Lakes");
    until_index(&mut h);
    crate::click_map(&mut h, [100.0, 0.0], Modifiers::NONE);
    assert_eq!(h.state().selection().len(), 1, "{}", said(&h));
    right_click(&mut h, [100.0, 0.0]);
    click(&mut h, "Move to layer…");
    h.run_steps(2);
    assert!(said(&h).contains("Move 2 "), "{}", said(&h));
    click(&mut h, "Water › Lakes");
    until_committed(&mut h);
    assert!(said(&h).contains("Moved 2 ") && counts(&h, CoreKind::BattleWater) == [0, 2], "{}", said(&h));
}

/// Opens the first layer of the tab `of` in Layers, so its things have rows.
fn open_row(h: &mut Harness<'_, Editor>, of: &str) {
    let layer = format!("{of}, layer, ");
    if !h.query_all_by_role(Role::TreeItem).any(|n| n.accesskit_node().label().is_some_and(|l| l.starts_with(&layer))) {
        click_row(h, &format!("{of}, main layer"));
        press(h, Modifiers::NONE, Key::ArrowRight);
    }
    click_row(h, &layer);
    press(h, Modifiers::NONE, Key::ArrowRight);
    h.run_steps(2);
}

/// Escape puts a dragged row back, a thing's and a layer's: its label is gone and nothing happens where it is let go. The next drag is as ever.
#[test]
fn escape_puts_a_dragged_row_back() {
    let m = Machine::new();
    let mut h = battle(&m, "Trees");
    three_bushes(&mut h);
    open_row(&mut h, "Trees");
    let state = |h: &Harness<'_, Editor>| (h.state().session().map().unwrap().semantic_hash(), h.state().selection());
    let before = state(&h);
    for (from, onto, told) in [("Bush, ", "Ambushers, layer, ", "Move 3 bushes"), ("Ambushers, layer, ", "First layer, layer, ", "Move “Ambushers”")] {
        let [from, onto] = [from, onto].map(|of| {
            let row = h.get_all_by_role(Role::TreeItem).find(|n| n.accesskit_node().label().is_some_and(|l| l.starts_with(of)));
            row.unwrap().rect().center()
        });
        let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        h.event(egui::Event::PointerMoved(from));
        h.step();
        h.event(button(from, true));
        h.step();
        for k in 1..=6 {
            h.event(egui::Event::PointerMoved(from + (onto - from) * (k as f32 / 6.0)));
            h.step();
        }
        assert!(h.query_by_label_contains(told).is_some(), "{told}");
        press(&mut h, Modifiers::NONE, Key::Escape);
        assert!(h.query_by_label_contains(told).is_none(), "{told}");
        // Still held, and moved on.
        h.event(egui::Event::PointerMoved(onto + egui::vec2(6.0, 2.0)));
        h.step();
        assert!(h.query_by_label_contains(told).is_none(), "{told}");
        h.event(button(onto, false));
        h.run_steps(3);
        until_committed(&mut h);
        assert_eq!(state(&h), before, "{told}: {}", said(&h));
    }
    crate::layers::drag_row(&mut h, "Bush, ", "Ambushers, layer, ", true, |_| {});
    assert_eq!(said(&h), "Moved 3 bushes to Props › Ambushers.");
}

/// Escape and the release in one frame put it back as well, a thing's row and a layer's.
#[test]
fn escape_and_the_release_in_one_frame_put_a_row_back() {
    let m = Machine::new();
    let mut h = battle(&m, "Trees");
    three_bushes(&mut h);
    open_row(&mut h, "Trees");
    let state = |h: &Harness<'_, Editor>| (h.state().session().map().unwrap().semantic_hash(), h.state().selection());
    let before = state(&h);
    for (from, onto, told) in [("Bush, ", "Ambushers, layer, ", "Move 3 bushes"), ("Ambushers, layer, ", "First layer, layer, ", "Move “Ambushers”")] {
        let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        let [from, onto] = [from, onto].map(|of| {
            let row = h.get_all_by_role(Role::TreeItem).find(|n| n.accesskit_node().label().is_some_and(|l| l.starts_with(of)));
            row.unwrap().rect().center()
        });
        h.event(egui::Event::PointerMoved(from));
        h.step();
        h.event(button(from, true));
        h.step();
        for k in 1..=6 {
            h.event(egui::Event::PointerMoved(from + (onto - from) * (k as f32 / 6.0)));
            h.step();
        }
        assert!(h.query_by_label_contains(told).is_some(), "{told}");
        // The harness makes a frame of each event it is given: these are of one.
        let escape = egui::Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
        h.input_mut().events.extend([escape, button(onto, false)]);
        h.step();
        h.run_steps(3);
        until_committed(&mut h);
        assert_eq!(state(&h), before, "{told}: {}", said(&h));
        assert!(said(&h).contains("nothing moved") && h.query_by_label_contains(told).is_none(), "{}", said(&h));
    }
}

/// Nothing is promised that the command would refuse: a lock on the thing, on its layer or on the deep water that goes along is said by the label
/// while it is dragged and instead of the menu of layers, and what is let go there stays.
#[test]
fn what_is_locked_is_said_before_it_is_let_go() {
    let m = Machine::new();
    let mut h = battle(&m, "Trees");
    three_bushes(&mut h);
    let bushes = h.state().selection();
    let hash = |h: &Harness<'_, Editor>| h.state().session().map().unwrap().semantic_hash();
    open_row(&mut h, "Trees");
    let refused = |h: &mut Harness<'_, Editor>, from: &str, onto: &str, why: &str| {
        let before = hash(h);
        crate::layers::drag_row(h, from, onto, true, |h| {
            assert!(h.query_by_label_contains(why).is_some(), "{why}");
            assert!(h.query_by_label_contains("Move ").is_none_or(|n| !n.accesskit_node().label().unwrap_or_default().starts_with("Move ")), "{why}");
        });
        assert!(said(h).contains(why), "{why}: {}", said(h));
        assert_eq!(hash(h), before);
    };
    h.state_mut().run("object.set_locked", json!({ "ids": bushes, "locked": true }));
    until_committed(&mut h);
    refused(&mut h, "Bush, ", "Ambushers, layer, ", "“Bush, symbol” is locked");
    h.state_mut().run("object.set_locked", json!({ "ids": bushes, "locked": false }));
    h.state_mut().run("layer.set_locked", json!({ "core": "battle.trees", "on": true }));
    until_committed(&mut h);
    refused(&mut h, "Bush, ", "Ambushers, layer, ", "Props › Ambushers: Trees is locked");

    let mut h = battle(&m, "Water");
    let stroke = json!([{ "t_ms": 0.0, "x": 0, "y": 0 }, { "t_ms": 100.0, "x": 200, "y": 0 }]);
    h.state_mut().run("surface.paint", json!({ "kind": "deep_water", "radius": 96, "device": "synthetic", "default_scale": 1.0, "samples": stroke }));
    until_committed(&mut h);
    add(&mut h, "Water", "Lakes");
    let waters = h.state().session().map().unwrap().layer(CoreKind::BattleWater).unwrap().nodes.iter().flat_map(|n| n.objects().to_vec()).collect::<Vec<_>>();
    let deep = |id: &fantasymapcraft_base::ObjectId| format!("{:?}", h.state().session().map().unwrap().object(*id).unwrap().payload()).contains("DeepWater");
    let (deep, shallow): (Vec<_>, Vec<_>) = waters.into_iter().partition(deep);
    assert_eq!((deep.len(), shallow.len()), (1, 1));
    h.state_mut().run("object.rename", json!({ "id": shallow[0], "name": "Mere" }));
    h.state_mut().run("object.set_locked", json!({ "ids": deep, "locked": true }));
    until_committed(&mut h);
    open_row(&mut h, "First layer");
    refused(&mut h, "Mere", "Lakes, layer, ", "goes along, and it is locked");
    until_index(&mut h);
    crate::click_map(&mut h, [100.0, 88.0], Modifiers::NONE);
    assert_eq!(h.state().selection(), shallow, "{}", said(&h));
    right_click(&mut h, [100.0, 88.0]);
    click(&mut h, "Move to layer…");
    h.run_steps(2);
    assert!(said(&h).contains("goes along, and it is locked"), "{}", said(&h));
    assert!(h.query_by_role_and_label(Role::MenuItem, "Water › Lakes").is_none(), "no layers are offered");
}

/// Two long names that begin alike are told apart where they are painted short, and are whole in what is read, offered and said.
#[test]
fn long_names_that_begin_alike_are_told_apart() {
    let m = Machine::new();
    let mut h = battle(&m, "Trees");
    three_bushes(&mut h);
    let names = ["The ambushers beside the northern road, at dawn", "The ambushers beside the northern road, at dusk"];
    for name in names {
        add(&mut h, "Props", name);
    }
    click(&mut h, "Properties ›");
    h.run_steps(3);
    h.get_by_role_and_label(Role::ComboBox, "Layer: Trees, move to another").click();
    h.run_steps(3);
    let painted: Vec<String> =
        h.output().shapes.iter().filter_map(|s| if let egui::Shape::Text(t) = &s.shape { Some(t.galley.text().to_owned()) } else { None }).collect();
    for end in ["at dawn", "at dusk"] {
        let short: Vec<_> = painted.iter().filter(|t| t.ends_with(end) && t.starts_with("Props › The") && t.contains('…')).collect();
        assert_eq!(short.len(), 1, "{end}: {painted:?}");
    }
    let whole = names.map(|name| format!("Props › {name}"));
    assert!(whole.iter().all(|name| h.query_by_label(name).is_some()));
    click(&mut h, &whole[1]);
    until_committed(&mut h);
    until_index(&mut h);
    h.run_steps(3);
    assert_eq!(said(&h), format!("Moved 3 bushes to {}.", whole[1]));
    assert!(h.query_by_role_and_label(Role::ComboBox, &format!("Layer: {}, move to another", whole[1])).is_some());
    assert!(h.query_by_label(&format!("3 bushes · {}", whole[1])).is_some());
    assert!(crate::by_hand::tags(&h).iter().any(|t| t.contains('…') && t.ends_with("at dusk")), "{:?}", crate::by_hand::tags(&h));
}

/// The words on dragging in Layers are seen whole, whatever the window's size and however long the list; and only on the tab one is on does a
/// layer say that one works there.
#[test]
fn how_to_drag_is_seen_and_one_works_in_one_place() {
    let m = Machine::new();
    let mut h = battle(&m, "Trees");
    three_bushes(&mut h);
    for size in [[1280.0, 800.0], [900.0, 700.0]] {
        h.set_size(egui::Vec2::from(size));
        h.run_steps(4);
        let words = h.get_by_label("Drag things onto a layer to move them.").rect();
        let first = h.get_all_by_role(Role::TreeItem).next().unwrap().rect();
        assert!(words.left() > 0.0 && words.right() < size[0] && words.top() > 0.0 && words.bottom() <= first.top() + 1.0, "{size:?}: {words:?}");
    }
    let ambushers = row(&h, "Ambushers, layer, ");
    assert!(ambushers.contains("used for Props") && !ambushers.contains("working here"), "{ambushers}");
    click_row(&mut h, "Ambushers, layer, ");
    assert!(row(&h, "Ambushers, layer, ").contains("working here"));
}

/// A pool's roughness has a slider, as the Water brush's has.
#[test]
fn a_pools_roughness_has_a_slider() {
    let m = Machine::new();
    let mut h = battle(&m, "Water");
    for tool in ["Water brush, tool", "Pool, tool"] {
        click(&mut h, tool);
        h.run_steps(3);
        let slider = h.query_all_by_label_contains("Roughness").any(|n| n.accesskit_node().role() == Role::Slider);
        assert!(slider, "{tool}");
    }
}
