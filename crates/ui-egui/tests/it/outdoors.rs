//! The outdoors on a Battle map (D338, D339): tabs in World's build-up, there before the map has the layer they are for.

use egui::accesskit::{Role, Toggled};
use egui::{Key, Modifiers, Vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use fantasymapcraft_doc::{CoreKind, Payload, SurfaceKind};
use fantasymapcraft_ui_egui::Editor;
use fantasymapcraft_ui_egui::canvas::brush::Brush;
use serde_json::json;

use crate::battle::battle;
use crate::{click, click_map, drag_map, press, said, tab, until_committed};

fn tab_of(h: &Harness<'_, Editor>, layer: &str) -> String {
    h.get_by_label_contains(&format!("{layer}, layer ")).accesskit_node().label().unwrap_or_default()
}

fn has(h: &Harness<'_, Editor>, core: CoreKind) -> bool {
    h.state().session().map().unwrap().layer(core).is_some()
}

/// A tab whose layer the map does not have yet is there and says it is empty, in Layers too; what is made there first brings the layer,
/// in the same undo step. All tabs are in reach in the least window. The bar has its Opacity from the start, so nothing moves.
#[test]
fn a_tab_is_there_before_its_layer_and_the_first_thing_made_brings_it() {
    let m = crate::Machine::new();
    let mut h = battle(&m, "Trees");
    h.set_size(Vec2::new(900.0, 700.0));
    h.run_steps(4);
    // Up to the switches beside them.
    let end = h.get_by_role_and_label(Role::CheckBox, "Grid").rect().left();
    let tabs: Vec<_> = h.get_all_by_role(Role::Tab).map(|n| (n.accesskit_node().label().unwrap_or_default(), n.rect())).collect();
    assert!(tabs.iter().all(|(name, at)| at.left() > 0.0 && at.right() < end || !name.contains(", layer ")), "{end}: {tabs:?}");
    assert!(!has(&h, CoreKind::BattleTrees) && tab_of(&h, "Trees").ends_with(", empty"), "{}", tab_of(&h, "Trees"));
    assert!(h.query_all_by_label_contains("Opacity of").next().is_some());
    press(&mut h, crate::CMD, Key::A);
    assert!(said(&h).contains("nothing in “Trees”"), "{}", said(&h));

    click(&mut h, "Layers ›");
    h.run_steps(3);
    let row = |h: &Harness<'_, Editor>| {
        h.get_all_by_role(Role::TreeItem).filter_map(|n| n.accesskit_node().label()).find(|l| l.starts_with("Trees, main layer")).unwrap_or_default()
    };
    assert_eq!(row(&h), "Trees, main layer, 0 objects, visible, unlocked");
    let steps = |h: &Harness<'_, Editor>| h.state().session().history().undo_steps().count();
    let before = steps(&h);
    let hash = h.state().session().map().unwrap().semantic_hash();
    h.state_mut().run("symbol.place", json!({ "slot": "prop.barrel", "x": 0, "y": 0, "core": "battle.trees" }));
    until_committed(&mut h);
    assert!(has(&h, CoreKind::BattleTrees) && steps(&h) == before + 1, "{}", said(&h));
    assert!(tab_of(&h, "Trees").ends_with(", 1 object"), "{}", tab_of(&h, "Trees"));
    h.state_mut().undo();
    until_committed(&mut h);
    assert_eq!(h.state().session().map().unwrap().semantic_hash(), hash);

    // Hidden before there is anything, it is kept hidden.
    click(&mut h, "Visible, Trees");
    until_committed(&mut h);
    assert!(has(&h, CoreKind::BattleTrees) && row(&h).contains("hidden"), "{}: {}", row(&h), said(&h));
    tab(&mut h, "Terrain");
    assert_eq!(h.get_by_role_and_label(Role::CheckBox, "Snap to grid").accesskit_node().toggled(), Some(Toggled::True));
    press(&mut h, Modifiers::NONE, Key::Escape);
}

/// The kinds of ground on the map and how wide each softly ends, in drawing order.
fn grounds(h: &Harness<'_, Editor>) -> Vec<(SurfaceKind, u32)> {
    let map = h.state().session().map().unwrap();
    map.objects().iter().filter_map(|o| if let Payload::Surface(s) = o.payload() { Some((s.kind, s.softness)) } else { None }).collect()
}

fn steps(h: &Harness<'_, Editor>) -> usize {
    h.state().session().history().undo_steps().count()
}

/// The Ground brush paints what is chosen on its bar with a soft edge, a stroke an undo step, its size said in cells; its Erase and the
/// Eraser take it away again.
#[test]
fn the_ground_brush_paints_a_clearing_and_a_bog_and_the_eraser_takes_them_away() {
    let m = crate::Machine::new();
    let mut h = battle(&m, "Ground");
    click(&mut h, "Ground brush, tool");
    assert_eq!(h.state().brush(), Some(Brush::Ground));
    let wide = |h: &Harness<'_, Editor>| h.get_by_role_and_label(Role::SpinButton, "Brush size").accesskit_node().value().unwrap_or_default();
    assert_eq!(wide(&h), "3 cells", "{}", said(&h));
    let before = steps(&h);
    drag_map(&mut h, &[[-300.0, -100.0], [0.0, 0.0], [300.0, 100.0]], Modifiers::NONE);
    until_committed(&mut h);
    assert!(matches!(grounds(&h)[..], [(SurfaceKind::Grass, soft)] if soft > 0) && steps(&h) == before + 1, "{:?}: {}", grounds(&h), said(&h));
    assert!(said(&h).contains("Painted grass"), "{}", said(&h));

    click(&mut h, "Bog, ground");
    drag_map(&mut h, &[[-100.0, 200.0], [100.0, 200.0]], Modifiers::NONE);
    until_committed(&mut h);
    assert_eq!(grounds(&h).iter().map(|g| g.0).collect::<Vec<_>>(), [SurfaceKind::Grass, SurfaceKind::Bog], "{}", said(&h));

    // X takes the Eraser, which begins with what the brush paints, and there is nothing else to choose.
    press(&mut h, Modifiers::NONE, Key::X);
    assert!(h.state().brush() == Some(Brush::Eraser) && said(&h).contains("Ground"), "{}", said(&h));
    crate::type_brush_size(&mut h, 8.0);
    drag_map(&mut h, &[[-250.0, 300.0], [250.0, 300.0]], Modifiers::NONE);
    until_committed(&mut h);
    assert_eq!(grounds(&h).iter().map(|g| g.0).collect::<Vec<_>>(), [SurfaceKind::Grass], "{}", said(&h));
    press(&mut h, Modifiers::NONE, Key::X);
    assert_eq!(h.state().brush(), Some(Brush::Ground), "and back");
    click(&mut h, "Erase ground");
    click_map(&mut h, [0.0, 0.0], Modifiers::NONE);
    until_committed(&mut h);
    assert!(said(&h).contains("Took ground away"), "{}", said(&h));
    // Pressed again it paints what it did before.
    click(&mut h, "Erase ground");
    assert_eq!(h.state().wash_brush(Brush::Ground).what_name(), "Bog", "{}", said(&h));
}

/// Water is shallow or deep, deep with water round it, and rock is a mass with a hard edge, each painted on its own tab as the ground is and
/// taken away there without what lies under it. A pool is sketched.
#[test]
fn water_and_rock_are_painted_as_the_ground_is() {
    let m = crate::Machine::new();
    let mut h = battle(&m, "Ground");
    click(&mut h, "Ground brush, tool");
    crate::type_brush_size(&mut h, 8.0);
    drag_map(&mut h, &[[-300.0, 0.0], [300.0, 0.0]], Modifiers::NONE);
    until_committed(&mut h);
    assert!(!has(&h, CoreKind::BattleWater));
    tab(&mut h, "Water");
    click(&mut h, "Water brush, tool");
    drag_map(&mut h, &[[-300.0, 0.0], [300.0, 0.0]], Modifiers::NONE);
    until_committed(&mut h);
    click(&mut h, "Deep, water");
    drag_map(&mut h, &[[-100.0, 0.0], [100.0, 0.0]], Modifiers::NONE);
    until_committed(&mut h);
    tab(&mut h, "Terrain");
    click(&mut h, "Cliff brush, tool");
    drag_map(&mut h, &[[-300.0, -300.0], [300.0, -300.0]], Modifiers::NONE);
    until_committed(&mut h);
    let kinds: Vec<_> = grounds(&h).iter().map(|g| g.0).collect();
    assert_eq!(kinds, [SurfaceKind::Grass, SurfaceKind::Water, SurfaceKind::DeepWater, SurfaceKind::Rock], "{}", said(&h));
    let soft = |kind| matches!(kind, SurfaceKind::Grass | SurfaceKind::DeepWater);
    assert!(grounds(&h).iter().all(|(kind, s)| (*s > 0) == soft(*kind)), "{:?}", grounds(&h));

    tab(&mut h, "Water");
    press(&mut h, Modifiers::NONE, Key::X);
    assert!(said(&h).contains("(Water)"), "{}", said(&h));
    crate::type_brush_size(&mut h, 8.0);
    drag_map(&mut h, &[[-400.0, 0.0], [400.0, 0.0]], Modifiers::NONE);
    until_committed(&mut h);
    let kinds: Vec<_> = grounds(&h).iter().map(|g| g.0).collect();
    assert_eq!(kinds, [SurfaceKind::Grass, SurfaceKind::Rock], "the ground under the stream stays: {}", said(&h));

    // Water of a map made before there was a layer for it lies on Ground: the Eraser here says where it goes.
    let old = json!({ "kind": "water", "outline": [[-300, 300], [300, 300], [300, 400], [-300, 400]], "core": "battle.ground" });
    h.state_mut().run("surface.draw", old);
    until_committed(&mut h);
    assert_eq!(grounds(&h).iter().filter(|g| g.0 == SurfaceKind::Water).count(), 1, "{}", said(&h));
    drag_map(&mut h, &[[-300.0, 350.0], [300.0, 350.0]], Modifiers::NONE);
    until_committed(&mut h);
    assert!(said(&h).contains("the Eraser on Ground takes it away"), "{}", said(&h));

    // Painted into it, it joins it there, and that is said: the tab says "empty" still.
    press(&mut h, Modifiers::NONE, Key::X);
    click(&mut h, "Water brush, tool");
    drag_map(&mut h, &[[-250.0, 350.0], [250.0, 350.0]], Modifiers::NONE);
    drag_map(&mut h, &[[-350.0, 350.0], [350.0, 350.0]], Modifiers::NONE);
    until_committed(&mut h);
    assert!(said(&h).contains("joined water that lies on Ground") && tab_of(&h, "Water").ends_with(", empty"), "{}: {}", tab_of(&h, "Water"), said(&h));

    click(&mut h, "Pool, tool");
    drag_map(&mut h, &[[-100.0, 0.0], [0.0, -80.0], [100.0, 0.0], [0.0, 80.0], [-95.0, 5.0]], Modifiers::NONE);
    until_committed(&mut h);
    assert!(grounds(&h).iter().any(|g| g.0 == SurfaceKind::Water) && tab_of(&h, "Water").ends_with(", 1 object"), "{}", said(&h));
}

/// The stream runs on over a path painted across it, which is said, once; the Ground brush begins on grass with earth, that shows. Rocks are
/// sprayed on Terrain with nothing to choose first, off the water.
#[test]
fn a_path_over_a_stream_says_so_and_rocks_are_sprayed_beside_it() {
    let m = crate::Machine::new();
    let mut h = battle(&m, "Water");
    click(&mut h, "Water brush, tool");
    drag_map(&mut h, &[[0.0, -400.0], [0.0, 400.0]], Modifiers::NONE);
    until_committed(&mut h);
    let stream = areas_of(&h, SurfaceKind::Water);
    tab(&mut h, "Ground");
    click(&mut h, "Ground brush, tool");
    click(&mut h, "Earth, ground");
    for (from, covers) in [(-300.0, true), (200.0, false)] {
        drag_map(&mut h, &[[from, 0.0], [300.0, 0.0]], Modifiers::NONE);
        until_committed(&mut h);
        assert_eq!(said(&h).contains("runs on over the path: a ford"), covers, "{}", said(&h));
    }
    assert_eq!(areas_of(&h, SurfaceKind::Water), stream);

    tab(&mut h, "Terrain");
    click(&mut h, "Rocks brush, tool");
    drag_map(&mut h, &[[-600.0, 300.0], [600.0, 300.0]], Modifiers::NONE);
    until_committed(&mut h);
    let rocks = stand(&h, CoreKind::BattleTerrain);
    assert!(rocks.len() > 2 && said(&h).contains("rocks"), "{rocks:?}: {}", said(&h));
    // Past the end of the stream they stand anywhere.
    assert!(rocks.iter().all(|[x, y]| x.abs() > 48.0 || *y > 440.0), "{rocks:?}");
}

/// A pool drawn round its outline is what the Water brush makes: chosen by its depth, what is deep in it in water with a bank, one with the
/// stream it meets, its edge as rough as the brush's is set.
#[test]
fn a_pool_is_the_water_brushes_own() {
    let m = crate::Machine::new();
    let mut h = battle(&m, "Water");
    click(&mut h, "Water brush, tool");
    drag_map(&mut h, &[[0.0, -400.0], [0.0, 400.0]], Modifiers::NONE);
    until_committed(&mut h);
    click(&mut h, "Pool, tool");
    click(&mut h, "Deep, water");
    let rough = h.get_by_role_and_label(Role::SpinButton, "Roughness").accesskit_node().value().unwrap_or_default();
    assert!(rough.starts_with("40"), "{rough}");
    drag_map(&mut h, &[[-150.0, 0.0], [0.0, -150.0], [150.0, 0.0], [0.0, 150.0], [-145.0, 5.0]], Modifiers::NONE);
    until_committed(&mut h);
    assert!(said(&h).contains("Drew a deep pool."), "{}", said(&h));
    let made = grounds(&h);
    assert!(matches!(made[..], [(SurfaceKind::Water, 0), (SurfaceKind::DeepWater, soft)] if soft > 0), "{made:?}");
}

/// The words people look for find the brush, whatever it is called.
#[test]
fn search_finds_the_outdoors_by_the_words_people_use() {
    let m = crate::Machine::new();
    let mut h = battle(&m, "Props");
    press(&mut h, crate::CMD, Key::K);
    for (word, brush) in [
        ("grass", "Ground brush"),
        ("path", "Ground brush"),
        ("road", "Ground brush"),
        ("ford", "Water brush"),
        ("swamp", "Ground brush"),
        ("cliff", "Cliff brush"),
        ("rock", "Cliff brush"),
        ("boulder", "Rocks brush"),
        ("stream", "Water brush"),
        ("tree", "Forests brush"),
    ] {
        press(&mut h, crate::CMD, Key::A);
        h.event(egui::Event::Text(word.into()));
        h.run_steps(3);
        let found: Vec<String> = h.get_all_by_role(Role::ListBoxOption).filter_map(|n| n.accesskit_node().label()).collect();
        assert!(found.iter().any(|l| l.starts_with(brush)), "{word}: {found:?}");
    }
    // Nothing is drawn yet for these.
    for word in ["tent", "log"] {
        press(&mut h, crate::CMD, Key::A);
        h.event(egui::Event::Text(word.into()));
        h.run_steps(3);
        assert_eq!(h.query_all_by_role(Role::ListBoxOption).filter_map(|n| n.accesskit_node().label()).collect::<Vec<_>>(), [""; 0], "{word}");
    }
    press(&mut h, Modifiers::NONE, Key::Escape);
    h.run_steps(2);
    // Tools of other tabs are found from any, and taken there; planks laid on Floors make a bridge.
    let around = [[300.0, 200.0], [500.0, 200.0], [500.0, 400.0], [300.0, 400.0], [300.0, 210.0]];
    for (word, tool, drag) in [("hut", "Room", None), ("pool", "Pool", Some(&around[..])), ("bridge", "Bridge", Some(&[[-100.0, -40.0], [100.0, 40.0]]))] {
        tab(&mut h, "Trees");
        press(&mut h, crate::CMD, Key::K);
        h.event(egui::Event::Text(word.into()));
        h.run_steps(3);
        let found = h.get_all_by_role(Role::ListBoxOption).find(|n| n.accesskit_node().label().is_some_and(|l| l.starts_with(tool)));
        found.unwrap_or_else(|| panic!("{word}")).click();
        h.run_steps(4);
        if let Some(drag) = drag {
            drag_map(&mut h, drag, Modifiers::NONE);
            until_committed(&mut h);
        }
    }
    assert_eq!(grounds(&h), [(SurfaceKind::Water, 0), (SurfaceKind::Planks, 0)], "{}", said(&h));
    assert!(tab_of(&h, "Water").ends_with(", 1 object") && tab_of(&h, "Floors").ends_with(", 1 object"), "{}", tab_of(&h, "Floors"));
}

/// The areas of `kind`, in drawing order.
fn areas_of(h: &Harness<'_, Editor>, kind: SurfaceKind) -> Vec<fantasymapcraft_doc::Surface> {
    let map = h.state().session().map().unwrap();
    map.objects().iter().filter_map(|o| if let Payload::Surface(s) = o.payload() { Some(s.clone()) } else { None }).filter(|s| s.kind == kind).collect()
}

/// A river painted up into a cliff runs through it, which stays whole beneath, and one that is there runs through a cliff painted over it.
/// Saved over a file that earlier versions open, that is asked first, in words that say what the map uses now.
#[test]
fn a_river_runs_through_a_cliff_and_takes_nothing_from_it() {
    let m = crate::Machine::new();
    let mut h = battle(&m, "Terrain");
    // A map of before there was height on rocks, or no earlier version would open it as it is.
    let map = h.state().session().map().unwrap();
    let map = map.with_settings(fantasymapcraft_doc::MapSettings { raised_rocks: false, ..map.settings().clone() }).unwrap();
    crate::open_map(&m, &mut h, map, "before.fmap");
    tab(&mut h, "Terrain");
    click(&mut h, "Cliff brush, tool");
    drag_map(&mut h, &[[-400.0, -300.0], [400.0, -300.0]], Modifiers::NONE);
    until_committed(&mut h);
    let cliff = areas_of(&h, SurfaceKind::Rock);
    crate::saving::save_as_in_maps(&m, &mut h, "vale.fmap");
    tab(&mut h, "Water");
    click(&mut h, "Water brush, tool");
    drag_map(&mut h, &[[0.0, -300.0], [0.0, 300.0]], Modifiers::NONE);
    until_committed(&mut h);
    let crossed = areas_of(&h, SurfaceKind::Rock);
    assert!(crossed[0].area == cliff[0].area && crossed[0].water_through && !cliff[0].water_through);
    press(&mut h, crate::CMD, Key::S);
    let asked = crate::step_until(&mut h, |h| h.query_by_label_contains("uses water through cliffs, which older versions").is_some());
    // The first release of the final version knows it, so then nobody is asked.
    assert_eq!(asked, fantasymapcraft_format::bundle::DRAFT, "{}", said(&h));
    if asked {
        press(&mut h, Modifiers::NONE, Key::Escape);
        h.run_steps(2);
    }
    tab(&mut h, "Terrain");
    click(&mut h, "Cliff brush, tool");
    drag_map(&mut h, &[[-300.0, 200.0], [300.0, 200.0]], Modifiers::NONE);
    until_committed(&mut h);
    assert!(said(&h).contains("The water runs on through the cliff"), "{}", said(&h));
}

/// Reeds are called that, and go to Terrain by the Scatter brush as by a click, also from the Trees tab, which is said.
#[test]
fn reeds_scattered_from_trees_go_where_a_click_puts_them() {
    let m = crate::Machine::new();
    let mut h = battle(&m, "Trees");
    click(&mut h, "Scatter brush, tool");
    h.run_steps(3);
    h.get_all_by_role(Role::ListBoxOption).find(|n| n.accesskit_node().label().is_some_and(|l| l.starts_with("Reeds"))).expect("by their name").click();
    h.run_steps(3);
    drag_map(&mut h, &[[-500.0, 200.0], [500.0, 200.0]], Modifiers::NONE);
    until_committed(&mut h);
    assert!(stand(&h, CoreKind::BattleTrees).is_empty() && stand(&h, CoreKind::BattleTerrain).len() > 2, "{}", said(&h));
    assert!(said(&h).contains("They are on Terrain"), "{}", said(&h));
}

/// How many symbols stand in layer `core`, and where.
fn stand(h: &Harness<'_, Editor>, core: CoreKind) -> Vec<[f64; 2]> {
    let map = h.state().session().map().unwrap();
    let ids = map.layer(core).into_iter().flat_map(|c| c.nodes.iter().flat_map(|n| n.objects().iter()));
    let at = |id: &fantasymapcraft_base::ObjectId| match map.object(*id)?.payload() {
        Payload::Instance { xform, placement, .. } if !placement.tombstone => Some([xform.x as f64 / 1024.0, xform.y as f64 / 1024.0]),
        _ => None,
    };
    ids.filter_map(at).collect()
}

/// Trees are sprayed on Trees as on a World map's Terrain, into a layer that comes with the first of them, clear of rooms and water unless
/// told otherwise; the Eraser there takes them. Fill with symbols fills the tab it was taken on, and rocks go to Terrain.
#[test]
fn a_wood_is_sprayed_and_filled_on_its_own_tab_clear_of_the_hut() {
    let m = crate::Machine::new();
    let mut h = battle(&m, "Floors");
    h.state_mut().run("battle.room", json!({ "corners": [[-128, -128], [128, -128], [128, 128], [-128, 128]] }));
    until_committed(&mut h);
    let stream = json!([{ "t_ms": 0.0, "x": -600, "y": -180 }, { "t_ms": 400.0, "x": 600, "y": -180 }]);
    h.state_mut().run("surface.paint", json!({ "kind": "water", "radius": 30, "device": "synthetic", "default_scale": 1.0, "samples": stream }));
    until_committed(&mut h);
    tab(&mut h, "Trees");
    click(&mut h, "Forests brush, tool");
    assert!(h.query_by_label("Keep clear of rooms and water").is_some() && h.query_by_label("Kind:").is_none(), "{}", said(&h));
    assert!(!has(&h, CoreKind::BattleTrees));
    // Over the hut and the stream, and over open ground, where there is room for trees whatever the seed.
    drag_map(&mut h, &[[-500.0, 0.0], [0.0, 0.0], [500.0, 0.0], [600.0, 400.0], [-600.0, 400.0]], Modifiers::NONE);
    until_committed(&mut h);
    let trees = stand(&h, CoreKind::BattleTrees);
    assert!(trees.len() > 2 && has(&h, CoreKind::BattleTrees), "{trees:?}: {}", said(&h));
    assert!(trees.iter().all(|[x, y]| x.abs() > 128.0 || y.abs() > 128.0), "clear of the hut: {trees:?}");
    assert!(trees.iter().all(|[_, y]| (*y + 180.0).abs() > 30.0), "clear of the stream: {trees:?}");

    press(&mut h, Modifiers::NONE, Key::X);
    crate::type_brush_size(&mut h, 20.0);
    drag_map(&mut h, &[[-600.0, 0.0], [600.0, 0.0], [600.0, 400.0], [-600.0, 400.0]], Modifiers::NONE);
    until_committed(&mut h);
    assert!(stand(&h, CoreKind::BattleTrees).is_empty(), "{}", said(&h));

    click(&mut h, "Fill with symbols, tool");
    h.run_steps(3);
    let tree = h.get_all_by_role(Role::ListBoxOption).find(|n| n.accesskit_node().label().is_some_and(|l| l.starts_with("Broadleaf"))).unwrap();
    tree.click();
    h.run_steps(3);
    drag_map(&mut h, &[[-600.0, 200.0], [600.0, 200.0], [600.0, 550.0], [-600.0, 550.0], [-600.0, 200.0]], Modifiers::NONE);
    until_committed(&mut h);
    assert!(stand(&h, CoreKind::BattleTrees).len() > 2 && stand(&h, CoreKind::BattleProps).is_empty(), "{}", said(&h));
}

/// A tab left by a click of the mouse is not marked any more: the keyboard goes with the tab entered, whatever tool was in hand, and as a
/// panel that was opened on one tab is closed on another, to that other.
#[test]
fn the_tab_left_by_a_click_keeps_no_mark() {
    let m = crate::Machine::new();
    let mut h = battle(&m, "Ground");
    let by_mouse = |h: &mut Harness<'_, Editor>, named: &str| {
        let at = h.get_by_label_contains(named).rect().center();
        crate::click_at(h, at);
        h.run_steps(4);
    };
    let on = |h: &Harness<'_, Editor>, layer: &str| {
        let now = crate::focused_label(h).unwrap_or_default();
        assert!(now.starts_with(&format!("{layer}, layer ")), "{layer}: {now}");
    };
    for layer in ["Terrain", "Floors", "Trees"] {
        by_mouse(&mut h, &format!("{layer}, layer "));
        on(&h, layer);
    }
    // Opened on Trees.
    by_mouse(&mut h, "Properties ›");
    for (layer, tool) in [("Terrain", "Cliff brush, tool"), ("Floors", "Room, tool"), ("Walls", "Wall, tool")] {
        by_mouse(&mut h, &format!("{layer}, layer "));
        on(&h, layer);
        by_mouse(&mut h, tool);
        press(&mut h, Modifiers::NONE, Key::Escape);
        press(&mut h, Modifiers::NONE, Key::V);
    }
    by_mouse(&mut h, "Terrain, layer ");
    by_mouse(&mut h, "Properties ›");
    assert!(h.query_by_label("Width of the side panel").is_none(), "closed");
    on(&h, "Terrain");
}

/// A brush put away while it erases still does as it is taken again: that is said, and F6 goes to its Erase.
#[test]
fn a_brush_taken_again_with_erase_on_says_so() {
    let m = crate::Machine::new();
    let mut h = battle(&m, "Ground");
    for (layer, brush, erase) in
        [("Ground", "Ground brush", "Erase ground"), ("Water", "Water brush", "Erase water"), ("Terrain", "Cliff brush", "Erase cliff")]
    {
        tab(&mut h, layer);
        click(&mut h, &format!("{brush}, tool"));
        click(&mut h, erase);
        press(&mut h, Modifiers::NONE, Key::V);
        click(&mut h, &format!("{brush}, tool"));
        assert!(said(&h).contains(&format!("{erase} is on")) && !said(&h).contains("to paint rock"), "{}", said(&h));
        crate::to_canvas(&mut h);
        press(&mut h, Modifiers::NONE, Key::F6);
        h.run_steps(2);
        let reached = (0..5).any(|_| {
            let there = crate::focused_label(&h).as_deref() == Some(erase);
            if !there {
                press(&mut h, Modifiers::NONE, Key::F6);
            }
            there
        });
        assert!(reached, "{erase}: {:?}", crate::focused_label(&h));
    }
}

/// With several layers on a tab, the brush's own Erase and the Eraser take from the one the bar names alone.
#[test]
fn erasing_keeps_to_the_layer_the_bar_names() {
    let m = crate::Machine::new();
    let mut h = battle(&m, "Ground");
    let nodes = |h: &Harness<'_, Editor>| {
        let nodes = &h.state().session().map().unwrap().layer(CoreKind::BattleGround).unwrap().nodes;
        nodes.iter().map(|n| (n.id, n.objects().len())).collect::<Vec<_>>()
    };
    h.state_mut().run("layer.add", json!({ "core": "battle.ground", "name": "Paths" }));
    until_committed(&mut h);
    let own = nodes(&h)[1].0;
    click(&mut h, "Ground brush, tool");
    crate::type_brush_size(&mut h, 8.0);
    let across = |h: &mut Harness<'_, Editor>| {
        drag_map(h, &[[-300.0, 0.0], [300.0, 0.0]], Modifiers::NONE);
        until_committed(h);
        nodes(h).iter().map(|n| n.1).collect::<Vec<_>>()
    };
    across(&mut h);
    let samples = json!([{ "t_ms": 0, "x": -200, "y": 0 }, { "t_ms": 9, "x": 200, "y": 0 }]);
    h.state_mut().run("surface.paint", json!({ "device": "synthetic", "samples": samples, "radius": 32, "kind": "dirt", "layer": own }));
    until_committed(&mut h);
    assert_eq!(nodes(&h).iter().map(|n| n.1).collect::<Vec<_>>(), [1, 1], "{}", said(&h));

    click(&mut h, "Erase ground");
    assert_eq!(across(&mut h), [0, 1], "{}", said(&h));
    h.state_mut().undo();
    until_committed(&mut h);
    press(&mut h, Modifiers::NONE, Key::X);
    crate::type_brush_size(&mut h, 8.0);
    assert_eq!(across(&mut h), [0, 1], "{}", said(&h));
}

#[test]
fn first_hour_battle_guide_describes_the_water_left_after_painting_a_path() {
    let guide = include_str!("../../../../docs/guide.md");
    let battle_guide = guide.split("## A Battle map").nth(1).unwrap();
    let expects_water_to_stay = battle_guide.contains("water runs on over the path");
    let m = crate::Machine::new();
    let mut h = battle(&m, "Water");
    click(&mut h, "Water brush, tool");
    drag_map(&mut h, &[[0.0, -400.0], [0.0, 400.0]], Modifiers::NONE);
    until_committed(&mut h);
    let stream = areas_of(&h, SurfaceKind::Water);
    tab(&mut h, "Ground");
    click(&mut h, "Ground brush, tool");
    click(&mut h, "Earth, ground");
    drag_map(&mut h, &[[-300.0, 0.0], [300.0, 0.0]], Modifiers::NONE);
    until_committed(&mut h);
    assert!(!stream.is_empty());
    assert_eq!(areas_of(&h, SurfaceKind::Water) == stream, expects_water_to_stay, "the guide must describe what painting a crossing actually leaves");
}
