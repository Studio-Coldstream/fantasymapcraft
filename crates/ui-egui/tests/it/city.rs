//! A City map's tools (R6 C0): every layer offers the ones that suit it, and what is placed or drawn
//! goes to its own layer.

use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use fantasymapcraft_doc::{CoreKind, LabelAnchor, Line, LineShape, MapKind, Payload, Surface, SurfaceKind};
use fantasymapcraft_ui_egui::Editor;

use crate::{Machine, click, click_at, double_click_map, drag_map, focused_label, press, set_up, tab, tab_to, until_committed};

fn count(h: &Harness<'_, Editor>, core: CoreKind) -> usize {
    h.state().session().map().unwrap().layer(core).unwrap().nodes.iter().map(|n| n.objects().len()).sum()
}

/// Arms `symbol` in the Symbols sheet.
pub(crate) fn arm(h: &mut Harness<'_, Editor>, symbol: &str) {
    click(h, "Symbols, tool");
    let tile = h
        .get_all_by_role(egui::accesskit::Role::ListBoxOption)
        .find(|n| n.accesskit_node().label().unwrap_or_default().starts_with(symbol))
        .unwrap_or_else(|| panic!("{symbol} is in the sheet"));
    tile.click();
    h.run_steps(2);
}

/// The Houses tool lines the street it is clicked on, one side of it or a part dragged over, shows
/// where before the click, and takes houses away again; off the streets it says so.
#[test]
fn the_houses_tool_lines_a_street_by_click_drag_and_keyboard() {
    let m = Machine::new();
    let mut h = m.editor();
    let mut recipe = h.state().start_recipe(MapKind::City);
    // Every draw of houses comes from the map's seed (#864): a fresh one each run made the
    // packed and the close rows' counts overlap now and then, so the comparison below lost a
    // coin toss about once in thirty runs. One seed makes it the same comparison every run.
    recipe.map_seed = 4417;
    h.state_mut().start_map(recipe);
    set_up(&mut h);
    let y = |h: &Harness<'_, Editor>| -> Vec<(f64, f64)> {
        let map = h.state().session().map().unwrap();
        let house = |p: &Payload| match p {
            Payload::Instance { xform, area: Some(_), placement, .. } if !placement.tombstone => Some(xform.point().to_mu()),
            _ => None,
        };
        map.objects().iter().filter_map(|o| house(o.payload())).map(|(x, y)| (x.0, y.0)).collect()
    };
    click(&mut h, "Street, tool");
    for at in [[-300.0, 0.0], [0.0, 0.0]] {
        let at = h.state().screen_of(at);
        click_at(&mut h, at);
    }
    double_click_map(&mut h, [300.0, 0.0]);
    until_committed(&mut h);
    tab(&mut h, "Buildings");
    click(&mut h, "Houses, tool");

    click(&mut h, "This side, sides of the street");
    let above = h.state().screen_of([100.0, -12.0]);
    h.event(egui::Event::PointerMoved(above));
    h.run_steps(3);
    let shown = h.state().house_edges();
    assert!(matches!(&shown[..], [edge] if edge.iter().all(|p| p[1] < 0.0) && edge.first() != edge.last()), "{shown:?}");
    click_at(&mut h, above);
    until_committed(&mut h);
    let north = y(&h);
    assert!(north.len() > 10 && north.iter().all(|p| p.1 < 0.0), "{:?}: {north:?}", h.state().said());
    click_at(&mut h, above);
    h.run_steps(2);
    assert!(h.state().said().unwrap_or_default().contains("already"), "{:?}", h.state().said());

    // Dragged over the east half, on both sides.
    click(&mut h, "Both sides, sides of the street");
    drag_map(&mut h, &[[10.0, 4.0], [150.0, 4.0], [290.0, 4.0]], Modifiers::NONE);
    until_committed(&mut h);
    let both = y(&h);
    let south: Vec<_> = both.iter().filter(|p| p.1 > 0.0).collect();
    assert!(south.len() > 4 && south.iter().all(|p| (0.0..300.0).contains(&p.0)), "{:?}: {south:?}", h.state().said());

    // Taken from a part, the others stay as they were; built there again, all stand as before.
    let drag = [[100.0, 4.0], [150.0, 4.0], [200.0, 4.0]];
    click(&mut h, "Take away, houses");
    drag_map(&mut h, &drag, Modifiers::NONE);
    until_committed(&mut h);
    let left = y(&h);
    assert!(left.len() < both.len() && !left.iter().any(|p| (110.0..190.0).contains(&p.0)), "{left:?}");
    assert!(both.iter().filter(|p| !(90.0..210.0).contains(&p.0)).all(|p| left.contains(p)));
    click(&mut h, "Build, houses");
    drag_map(&mut h, &drag, Modifiers::NONE);
    until_committed(&mut h);
    assert!(y(&h).len() == both.len() && both.iter().all(|p| y(&h).contains(p)), "{:?}", h.state().said());

    click(&mut h, "Take away, houses");
    double_click_map(&mut h, [100.0, -12.0]);
    until_committed(&mut h);
    assert!(y(&h).is_empty() && h.state().said().unwrap_or_default().contains("Took"), "a double-click is one click: {:?}", h.state().said());

    // A setting of the houses goes back to building; a click far from the street says so, and
    // Space builds at the cursor, which is on the street in the middle of the map.
    click(&mut h, "Packed, spacing of the houses");
    let away = h.state().screen_of([0.0, 300.0]);
    click_at(&mut h, away);
    h.run_steps(2);
    assert!(h.state().said().unwrap_or_default().contains("No street there"), "{:?}", h.state().said());
    press(&mut h, Modifiers::NONE, Key::Space);
    until_committed(&mut h);
    let packed = y(&h);
    assert!(packed.iter().filter(|p| p.1 < 0.0).count() > north.len(), "{:?}: {}", h.state().said(), packed.len());
    assert!(packed.iter().any(|p| p.1 > 0.0));
}

/// The Houses bar suggests the town's landmarks, every one drawn by Market Town (D258); Place them, reached by the
/// keyboard as they are offered, places them as named buildings in one undo step and gives the keyboard back to
/// Suggest landmarks; an offer the map changed under is dropped.
#[test]
fn the_houses_bar_suggests_a_towns_landmarks_and_places_them_from_the_keyboard() {
    let m = Machine::new();
    let mut h = m.editor();
    let recipe = h.state().start_recipe(MapKind::City);
    h.state_mut().start_map(recipe);
    set_up(&mut h);
    for at in [-240.0, -120.0, 0.0, 120.0, 240.0] {
        let class = if at == 0.0 { "main_street" } else { "street" };
        h.state_mut().run("route.draw", serde_json::json!({"class":class,"curve":"straight","steps":[[at,-250.0],[at,250.0]]}));
        h.state_mut().run("route.draw", serde_json::json!({"class":class,"curve":"straight","steps":[[-250.0,at],[250.0,at]]}));
    }
    h.state_mut().run("houses.quarter", serde_json::json!({"outline":[[-260,-260],[260,-260],[260,260],[-260,260]],"seed":3}));
    until_committed(&mut h);
    let named = |h: &Harness<'_, Editor>| -> Vec<String> {
        let map = h.state().session().map().unwrap();
        map.objects().iter().filter(|o| matches!(o.payload(), Payload::Instance { area: None, .. })).map(|o| o.content().name.clone()).collect()
    };
    let before = named(&h);
    tab(&mut h, "Buildings");
    click(&mut h, "Houses, tool");
    click(&mut h, "Suggest landmarks");
    let said = h.state().said().unwrap_or_default();
    for name in ["Market hall", "Market cross", "Church", "Round building"] {
        assert!(said.contains(name), "the offer names {name}: {said}");
    }
    assert!(!said.contains(" draws "), "every kind has its drawing: {said}");
    assert_eq!(named(&h), before, "a suggestion changes nothing");
    assert_eq!(focused_label(&h).as_deref(), Some("Place them"), "the keyboard is on Place them");
    // An offer the map changed under is dropped, and said so; suggested again, it is offered again.
    h.state_mut().run("route.draw", serde_json::json!({"class":"alley","curve":"straight","steps":[[-60.0,-250.0],[-60.0,250.0]]}));
    until_committed(&mut h);
    assert!(h.query_by_label("Place them").is_none(), "the offer stays after the map changed");
    assert!(h.state().said().unwrap_or_default().contains("dropped"), "{:?}", h.state().said());
    click(&mut h, "Suggest landmarks");
    assert_eq!(focused_label(&h).as_deref(), Some("Place them"));
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    let placed: Vec<String> = named(&h).into_iter().filter(|n| !before.contains(n)).collect();
    assert!(placed.contains(&"Church".to_owned()), "{placed:?}: {:?}", h.state().said());
    assert!(h.state().said().unwrap_or_default().contains("Placed"), "{:?}", h.state().said());
    assert_eq!(focused_label(&h).as_deref(), Some("Suggest landmarks"), "the keyboard is back on Suggest landmarks");
}

/// The Symbols sheet of a City map files the town's special buildings under Landmarks, each by its own name (D258),
/// and the arrows move egui's focus to one, which Enter arms.
#[test]
fn the_symbols_sheet_offers_every_landmark_and_the_keyboard_arms_one() {
    let m = Machine::new();
    let mut h = m.editor();
    let recipe = h.state().start_recipe(MapKind::City);
    h.state_mut().start_map(recipe);
    set_up(&mut h);
    tab(&mut h, "Buildings");
    click(&mut h, "Symbols, tool");
    let tiles: Vec<String> = h.get_all_by_role(egui::accesskit::Role::ListBoxOption).filter_map(|n| n.accesskit_node().label()).collect();
    for name in ["Abbey,", "Cathedral,", "Guildhall,", "Inn,", "Market cross,", "Mill,", "Round building,", "Church,", "Market hall,"] {
        let tile = tiles.iter().find(|l| l.starts_with(name)).unwrap_or_else(|| panic!("{name} in {tiles:?}"));
        assert!(tile.contains("Landmarks"), "{tile} is under Landmarks");
    }
    // Tab reaches the grid (one tile of it takes the keyboard), the arrows move across it.
    for _ in 0..80 {
        if focused_label(&h).is_some_and(|l| tiles.contains(&l)) {
            break;
        }
        press(&mut h, Modifiers::NONE, Key::Tab);
    }
    assert!(focused_label(&h).is_some_and(|l| tiles.contains(&l)), "Tab reached the grid: {:?}", focused_label(&h));
    for _ in 0..tiles.len() {
        if focused_label(&h).is_some_and(|l| l.starts_with("Cathedral,")) {
            break;
        }
        press(&mut h, Modifiers::NONE, Key::ArrowRight);
    }
    assert!(focused_label(&h).is_some_and(|l| l.starts_with("Cathedral,")), "the arrows reached the cathedral: {:?}", focused_label(&h));
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(h.state().armed_symbol(), Some("town.cathedral"), "Enter armed it");
}

/// The Wall tool draws a wall round the town by clicks, or an open one, ended by Enter or a double-click; its towers
/// and gates come with it, a gate where the street crosses, and the choice is a checkbox reached from the keyboard.
#[test]
fn the_wall_tool_draws_a_wall_round_the_town_by_clicks_and_keyboard() {
    let m = Machine::new();
    let mut h = m.editor();
    let recipe = h.state().start_recipe(MapKind::City);
    h.state_mut().start_map(recipe);
    set_up(&mut h);
    click(&mut h, "Street, tool");
    let start = h.state().screen_of([-400.0, 0.0]);
    click_at(&mut h, start);
    double_click_map(&mut h, [400.0, 0.0]);
    until_committed(&mut h);
    tab(&mut h, "Walls");
    click(&mut h, "Wall, tool");
    let round = h.get_by_label("Round the town");
    assert!(round.accesskit_node().toggled().is_some_and(|t| t == egui::accesskit::Toggled::True), "round the town to begin with");
    for at in [[-200.0, -150.0], [200.0, -150.0], [200.0, 150.0], [-200.0, 150.0]] {
        let at = h.state().screen_of(at);
        click_at(&mut h, at);
    }
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    let walls = |h: &Harness<'_, Editor>| -> Vec<fantasymapcraft_doc::TownWall> {
        let map = h.state().session().map().unwrap();
        map.objects().iter().filter_map(|o| if let Payload::Wall(w) = o.payload() { Some(w.clone()) } else { None }).collect()
    };
    assert!(matches!(&walls(&h)[..], [w] if w.closed && w.steps.len() == 4 && !w.body.is_empty()), "{:?}", h.state().said());
    assert!(h.state().said().unwrap_or_default().contains("round the town"), "{:?}", h.state().said());
    // Towers and gates, two gates for the street that runs through.
    let parts = count(&h, CoreKind::CityWalls) - 1;
    assert!(parts > 6, "{parts}");

    // Open, the checkbox from the keyboard; then two clicks and a double-click.
    tab_to(&mut h, "Round the town");
    press(&mut h, Modifiers::NONE, Key::Space);
    h.run_steps(2);
    assert!(h.state().said().unwrap_or_default().contains("open"), "{:?}", h.state().said());
    for at in [[-300.0, 250.0], [300.0, 250.0]] {
        let at = h.state().screen_of(at);
        click_at(&mut h, at);
    }
    double_click_map(&mut h, [300.0, 300.0]);
    until_committed(&mut h);
    assert!(matches!(&walls(&h)[..], [_, w] if !w.closed && w.steps.len() == 3), "{:?}", h.state().said());
}

/// The Water tab's Pier tool builds a pier from a click on the shore to one out in the water, finished
/// by Enter, in the width its bar sets from the keyboard.
#[test]
fn the_pier_tool_builds_a_pier_from_the_shore_with_the_width_set_from_the_keyboard() {
    let m = Machine::new();
    let mut h = m.editor();
    let recipe = h.state().start_recipe(MapKind::City);
    h.state_mut().start_map(recipe);
    set_up(&mut h);
    h.state_mut().run("surface.draw", serde_json::json!({"kind":"water","outline":[[0.0,-200.0],[300.0,-200.0],[300.0,200.0],[0.0,200.0]]}));
    until_committed(&mut h);
    tab(&mut h, "Water");
    click(&mut h, "Pier, tool");
    tab_to(&mut h, "Pier width");
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    h.run_steps(2);
    assert!(h.state().said().unwrap_or_default().contains("Pier width 4.5"), "{:?}", h.state().said());
    for at in [[-15.0, 0.0], [120.0, 0.0]] {
        let at = h.state().screen_of(at);
        click_at(&mut h, at);
    }
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    let piers: Vec<Surface> = {
        let map = h.state().session().map().unwrap();
        map.objects().iter().filter(|o| o.name() == "Pier").filter_map(|o| if let Payload::Surface(s) = o.payload() { Some(s.clone()) } else { None }).collect()
    };
    assert!(matches!(&piers[..], [p] if p.kind == SurfaceKind::Quay), "{:?}", h.state().said());
    assert!(h.state().said().unwrap_or_default().contains("Built a pier"), "{:?}", h.state().said());
}

/// A new town stands on grass; the Paper sheet bares the paper and one undo brings the grass back.
#[test]
fn the_paper_sheet_takes_the_grass_off_a_town() {
    let m = Machine::new();
    let mut h = m.editor();
    let recipe = h.state().start_recipe(MapKind::City);
    h.state_mut().start_map(recipe);
    set_up(&mut h);
    let grass = |h: &Harness<'_, Editor>| h.state().session().map().unwrap().settings().ground.is_some();
    assert!(grass(&h));
    tab(&mut h, "Paper");
    h.get_by_label_contains("Set paper, tool").click();
    h.run_steps(2);
    tab_to(&mut h, "Grass on the open ground");
    press(&mut h, Modifiers::NONE, Key::Space);
    until_committed(&mut h);
    assert!(!grass(&h));
    h.state_mut().undo();
    until_committed(&mut h);
    assert!(grass(&h));
}

/// A City map opens on Streets with the street tool at hand; an alley drawn to a main street joins
/// it and is narrower, and a house and a tree placed from the same tab go to Buildings and Ground, not under the next street.
#[test]
fn a_town_is_drawn_with_the_tabs_tools_each_into_its_own_layer() {
    let m = Machine::new();
    let mut h = m.editor();
    let recipe = h.state().start_recipe(MapKind::City);
    h.state_mut().start_map(recipe);
    set_up(&mut h);
    for (layer, tools) in [
        ("Ground", vec!["scatter.fill", "surface.draw", "symbol.place"]),
        ("Water", vec!["river.draw", "surface.draw", "surface.pier", "symbol.place"]),
        ("Walls", vec!["walls.draw", "symbol.place"]),
        // A quarter has no tool of its own yet: All commands runs `houses.quarter`.
        ("Buildings", vec!["houses.row", "symbol.place"]),
        ("Finish", vec!["finish.scale_bar", "finish.title", "symbol.place"]),
    ] {
        tab(&mut h, layer);
        assert_eq!(h.state().tray_tools(), tools, "{layer}");
    }

    let mut h = m.editor();
    let recipe = h.state().start_recipe(MapKind::City);
    h.state_mut().start_map(recipe);
    set_up(&mut h);
    click(&mut h, "Street, tool");
    for (class, from, to) in [("Main street, kind", [-300.0, 0.0], [300.0, 0.0]), ("Alley, kind", [0.0, 300.0], [0.0, 2.0])] {
        click(&mut h, class);
        let from = h.state().screen_of(from);
        click_at(&mut h, from);
        double_click_map(&mut h, to);
        until_committed(&mut h);
    }
    let map = h.state().session().map().unwrap();
    let widths: Vec<f64> = map
        .objects()
        .iter()
        .filter_map(|o| match o.payload() {
            Payload::Line(Line { shape: LineShape::Route { style, .. }, .. }) => Some(style.casing_mu),
            _ => None,
        })
        .collect();
    assert!(matches!(widths[..], [main, alley] if main > 2.0 * alley), "{widths:?}");
    assert!(map.objects().iter().any(|o| matches!(o.payload(), Payload::Junction(_))), "the alley joins the main street");
    let streets = count(&h, CoreKind::CityStreets);
    press(&mut h, Modifiers::NONE, Key::Escape);

    for (symbol, at, core) in [("Small house", [0.0, 60.0], CoreKind::CityBuildings), ("Tree", [0.0, -200.0], CoreKind::CityGround)] {
        arm(&mut h, symbol);
        let at = h.state().screen_of(at);
        click_at(&mut h, at);
        until_committed(&mut h);
        assert_eq!(count(&h, core), 1, "{symbol}: {:?}", h.state().said());
        press(&mut h, Modifiers::NONE, Key::Escape);
    }
    assert_eq!(count(&h, CoreKind::CityStreets), streets, "only streets on Streets");
}

/// Near a street the preview turns and moves to the street's edge, and a click puts the house
/// exactly there; with "Face the nearest street" off it stands upright under the pointer.
#[test]
fn a_house_is_placed_facing_the_street_where_its_preview_stood() {
    let m = Machine::new();
    let mut h = m.editor();
    let recipe = h.state().start_recipe(MapKind::City);
    h.state_mut().start_map(recipe);
    set_up(&mut h);
    click(&mut h, "Street, tool");
    let start = h.state().screen_of([-300.0, 0.0]);
    click_at(&mut h, start);
    double_click_map(&mut h, [300.0, 0.0]);
    until_committed(&mut h);
    press(&mut h, Modifiers::NONE, Key::Escape);

    arm(&mut h, "Small house");
    let mut placed = Vec::new();
    for x in [0.0, 100.0] {
        // Below the street, so a house that faces it is upside down.
        let pointer = h.state().screen_of([x, 12.0]);
        h.event(egui::Event::PointerMoved(pointer));
        h.run_steps(3);
        let ghost = h.state().canvas_ghost_at().expect("a preview under the pointer");
        click_at(&mut h, pointer);
        until_committed(&mut h);
        let map = h.state().session().map().unwrap();
        let xform = map.objects().iter().filter_map(|o| if let Payload::Instance { xform, .. } = o.payload() { Some(*xform) } else { None }).last().unwrap();
        let (px, py) = xform.point().to_mu();
        assert!((px.0 - ghost[0]).abs() < 0.01 && (py.0 - ghost[1]).abs() < 0.01, "placed where the preview stood: {ghost:?}, {px:?} {py:?}");
        placed.push((xform.rotation, py.0, h.state().said().unwrap_or_default().to_owned()));
        if x == 0.0 {
            click(&mut h, "Face the nearest street");
        }
    }
    let [(turned, beside, said), (upright, given, plain)] = &placed[..] else { panic!("{placed:?}") };
    assert!(*turned != 0 && *beside > 12.0 && said.contains("facing Street"), "{placed:?}");
    assert!(*upright == 0 && (given - 12.0).abs() < 3.0 && !plain.contains("facing"), "{placed:?}");
}

/// The Area tool starts with what suits the tab, and an area goes to its own layer, whatever tab it
/// is drawn on: water placed by points, with a smooth edge, then a garden dragged on the same tab.
#[test]
fn an_area_starts_with_what_suits_the_tab_and_goes_to_its_own_layer() {
    let m = Machine::new();
    let mut h = m.editor();
    let recipe = h.state().start_recipe(MapKind::City);
    h.state_mut().start_map(recipe);
    set_up(&mut h);
    let areas = |h: &Harness<'_, Editor>| -> Vec<Surface> {
        let map = h.state().session().map().unwrap();
        map.objects().iter().filter_map(|o| if let Payload::Surface(s) = o.payload() { Some(s.clone()) } else { None }).collect()
    };
    for (layer, kind) in [("Streets", "Square"), ("Ground", "Garden"), ("Water", "Water")] {
        tab(&mut h, layer);
        click(&mut h, "Area, tool");
        press(&mut h, Modifiers::SHIFT, Key::F6);
        assert_eq!(focused_label(&h), Some(format!("{kind}, kind of area")), "{layer}");
    }

    click(&mut h, "Smooth, edge");
    for at in [[-200.0, -100.0], [-60.0, -100.0], [-60.0, 100.0]] {
        let at = h.state().screen_of(at);
        click_at(&mut h, at);
    }
    double_click_map(&mut h, [-200.0, 100.0]);
    until_committed(&mut h);
    let water = areas(&h);
    assert!(matches!(&water[..], [Surface { kind: SurfaceKind::Water, area, .. }] if area.rings().next().unwrap().points().len() > 8), "{water:?}");
    assert_eq!(count(&h, CoreKind::CityWater), 1);

    click(&mut h, "Garden, kind of area");
    drag_map(&mut h, &[[60.0, -100.0], [200.0, -100.0], [200.0, 100.0], [60.0, 100.0], [60.0, -96.0]], Modifiers::NONE);
    until_committed(&mut h);
    assert!(areas(&h).iter().any(|s| s.kind == SurfaceKind::Garden), "{:?}", h.state().said());
    assert_eq!((count(&h, CoreKind::CityGround), count(&h, CoreKind::CityWater)), (1, 1));

    // Taken again on the same tab, the tool still draws what was chosen there.
    press(&mut h, Modifiers::NONE, Key::Escape);
    click(&mut h, "Area, tool");
    press(&mut h, Modifiers::SHIFT, Key::F6);
    assert_eq!(focused_label(&h).as_deref(), Some("Garden, kind of area"));
}

/// A name put on a street by a click runs along it, small; beside the street, or with "Follow
/// streets" off, it stands level at the point, and so it does when the street goes while it is typed.
#[test]
fn a_name_put_on_a_street_runs_along_it() {
    let m = Machine::new();
    let mut h = m.editor();
    let recipe = h.state().start_recipe(MapKind::City);
    h.state_mut().start_map(recipe);
    set_up(&mut h);
    h.state_mut().run("route.draw", serde_json::json!({"class":"main_street","steps":[[-400.0, -200.0], [400.0, 200.0]]}));
    until_committed(&mut h);
    tab(&mut h, "Names");
    click(&mut h, "Name, tool");
    for (name, at, off) in [("Goose Lane", [20.0, 12.0], false), ("Mill", [20.0, 150.0], false), ("Vey", [20.0, 12.0], true), ("Ash", [20.0, 12.0], true)] {
        if off {
            click(&mut h, "Follow streets");
        }
        // The bar's second row moves the canvas once.
        h.run_steps(2);
        let at = h.state().screen_of(at);
        click_at(&mut h, at);
        h.event(egui::Event::Text(name.to_owned()));
        h.run_steps(2);
        if name == "Ash" {
            let map = h.state().session().map().unwrap();
            let street = map.objects().iter().find(|o| matches!(o.payload(), Payload::Line(_))).unwrap().id().raw();
            h.state_mut().run("object.delete", serde_json::json!({"ids": [street]}));
            until_committed(&mut h);
        }
        press(&mut h, Modifiers::NONE, Key::Enter);
        until_committed(&mut h);
    }
    let map = h.state().session().map().unwrap();
    let names: Vec<_> = map.objects().iter().filter_map(|o| if let Payload::Label(l) = o.payload() { Some(l.clone()) } else { None }).collect();
    let [lane, mill, vey, ash] = &names[..] else { panic!("{names:?} {:?}", h.state().said()) };
    let LabelAnchor::Curve(points) = &lane.anchor else { panic!("{lane:?}") };
    assert!(points.iter().all(|p| (p.x - 2 * p.y).abs() < 8), "on the street's line: {points:?}");
    assert!(lane.style.as_str() == "names.small" && mill.style.as_str() != "names.small", "{lane:?} {mill:?}");
    for level in [mill, vey, ash] {
        assert!(matches!(level.anchor, LabelAnchor::Point(_)), "{level:?}");
    }
}

/// The bar shows the street's style as soon as the pointer is over the street, and the other one off it; the size set for the next name
/// is that of the street's name as well, the last one set of the two.
#[test]
fn over_a_street_the_style_changes_and_the_size_set_stays() {
    let m = Machine::new();
    let mut h = m.editor();
    let recipe = h.state().start_recipe(MapKind::City);
    h.state_mut().start_map(recipe);
    set_up(&mut h);
    h.state_mut().run("route.draw", serde_json::json!({"class":"main_street","steps":[[-200.0, 0.0], [200.0, 0.0]]}));
    until_committed(&mut h);
    tab(&mut h, "Names");
    click(&mut h, "Name, tool");
    h.run_steps(2);
    let over = |h: &mut Harness<'_, Editor>, at: [f64; 2]| {
        let p = h.state().screen_of(at);
        h.hover_at(p);
        h.run_steps(3);
        let on = |name: &str| h.query_all_by_label(name).any(|n| n.accesskit_node().toggled() == Some(egui::accesskit::Toggled::True));
        on("Small place, style")
    };
    assert!(!over(&mut h, [0.0, 100.0]), "beside it");
    assert!(over(&mut h, [0.0, 0.0]), "over it, before any click");
    assert!(!over(&mut h, [0.0, 100.0]));
    let name = |h: &mut Harness<'_, Editor>, text: &str, at: [f64; 2]| {
        over(h, at);
        let p = h.state().screen_of(at);
        click_at(h, p);
        h.event(egui::Event::Text(text.to_owned()));
        h.run_steps(2);
        press(h, Modifiers::NONE, Key::Enter);
        until_committed(h);
        let map = h.state().session().map().unwrap();
        let labels = map.objects().iter().filter_map(|o| if let Payload::Label(l) = o.payload() { Some(l.clone()) } else { None });
        let l = labels.last().unwrap();
        assert_eq!(l.text, text);
        (l.style.as_str().to_owned(), l.overrides.size_scale)
    };
    let set = |h: &mut Harness<'_, Editor>, percent: &str| {
        let size = h.get_by(|n| n.role() == egui::accesskit::Role::SpinButton && n.label().as_deref() == Some("Size")).rect().center();
        click_at(h, size);
        press(h, Modifiers::COMMAND, Key::A);
        h.event(egui::Event::Text(percent.to_owned()));
        press(h, Modifiers::NONE, Key::Enter);
        h.run_steps(2);
    };
    set(&mut h, "150");
    let (street, size) = name(&mut h, "Goose Lane", [0.0, 0.0]);
    assert_eq!((street.as_str(), size), ("names.small", Some(1.5)));
    let (beside, size) = name(&mut h, "Mill", [0.0, 100.0]);
    assert!(beside != street && size == Some(1.5));
    set(&mut h, "80");
    assert_eq!(name(&mut h, "Vey Street", [60.0, 0.0]).1, Some(0.8));
}

/// R6 C8: on a town the Finish tab's sheet adds a key of places from the keyboard and lists what it
/// numbers, in one undo step; a selected name's Properties point it at the nearest place by a
/// checkbox reached by Tab, and take the line away again.
#[test]
fn a_towns_key_of_places_and_a_names_pointer_line_are_set_from_the_keyboard() {
    let m = Machine::new();
    let mut h = m.editor();
    let recipe = h.state().start_recipe(MapKind::City);
    h.state_mut().start_map(recipe);
    set_up(&mut h);
    h.state_mut().run("symbol.place", serde_json::json!({"slot":"town.church","x":60.0,"y":-60.0}));
    h.state_mut().run("surface.draw", serde_json::json!({"kind":"square","outline":[[-30,40],[30,40],[30,100],[-30,100]]}));
    h.state_mut().run("label.add", serde_json::json!({"text":"St Anne","style":"names.default","anchor":{"point":[-80.0,-80.0]}}));
    until_committed(&mut h);
    let map = |h: &Harness<'_, Editor>| h.state().session().map().unwrap().clone();
    let church = map(&h).objects().iter().find(|o| matches!(o.payload(), Payload::Instance { area: None, .. })).map(|o| o.id()).expect("a church");
    let steps = |h: &Harness<'_, Editor>| h.state().session().history().undo_steps().count();

    tab(&mut h, "Finish");
    click(&mut h, "Scale bar, frame and key, tool");
    let before = steps(&h);
    tab_to(&mut h, "Add a key of places");
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert!(fantasymapcraft_tools::finish::place_key(&map(&h)).is_some(), "{:?}", h.state().said());
    assert_eq!(steps(&h), before + 1);
    assert_eq!(h.state().said(), Some("Key added: 2 places numbered."));
    assert!(h.query_by_label("1. Church").is_some(), "the sheet lists the church first, as it is read");
    // The key is an object like any other: clicked on its panel and dragged.
    let key_at = |h: &Harness<'_, Editor>| fantasymapcraft_tools::finish::place_key(&map(h)).unwrap().1.at;
    let corner = key_at(&h);
    let (x, y) = (corner.x as f64 / 1024.0 + 6.0, corner.y as f64 / 1024.0 + 6.0);
    crate::until_index(&mut h);
    press(&mut h, Modifiers::NONE, Key::V);
    let at = h.state().screen_of([x, y]);
    click_at(&mut h, at);
    assert_eq!(h.state().selection().len(), 1, "the key is selected by a click on its panel: {:?}", h.state().said());
    drag_map(&mut h, &[[x, y], [x + 20.0, y], [x + 40.0, y]], Modifiers::NONE);
    until_committed(&mut h);
    assert!(key_at(&h).x > corner.x, "a drag moves the key: {:?}", h.state().said());

    tab(&mut h, "Names");
    crate::until_index(&mut h);
    let at = h.state().screen_of([-80.0, -80.0]);
    click_at(&mut h, at);
    click(&mut h, "Properties ›");
    tab_to(&mut h, "Point to the nearest place");
    let leader = |h: &Harness<'_, Editor>| {
        map(h).objects().iter().find_map(|o| match o.payload() {
            Payload::Label(l) => Some(l.leader),
            _ => None,
        })
    };
    press(&mut h, Modifiers::NONE, Key::Space);
    until_committed(&mut h);
    assert_eq!(leader(&h), Some(Some(church)), "{:?}", h.state().said());
    assert_eq!(h.state().said(), Some("Pointer line to Church."));
    assert_eq!(focused_label(&h).as_deref(), Some("Point to the nearest place"), "the keyboard stays on the checkbox");
    press(&mut h, Modifiers::NONE, Key::Space);
    until_committed(&mut h);
    assert_eq!(leader(&h), Some(None));
}
