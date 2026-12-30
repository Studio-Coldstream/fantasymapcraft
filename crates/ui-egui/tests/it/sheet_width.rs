//! The right sheet's width (#652): dragged at its edge or changed by the arrow keys there, kept
//! between a least width, at which no sheet's controls or words are cut, and half the window.
use egui::accesskit::Role;
use egui::{Key, Modifiers, Rect, Vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use fantasymapcraft_ui_egui::Editor;
use serde_json::json;

use crate::{CMD, Machine, canvas_rect, click, click_map, drag_with, focused_label, new_world, press, tab, until_committed, until_index};

const EDGE: &str = "Width of the side panel";

/// The open sheet: from its edge, as wide as the edge says it is.
fn sheet(h: &Harness<'_, Editor>) -> Rect {
    let edge = h.get_by_role_and_label(Role::Splitter, EDGE);
    let wide = edge.accesskit_node().numeric_value().unwrap() as f32;
    Rect::from_min_size(edge.rect().min, Vec2::new(wide, edge.rect().height()))
}

fn drag_edge(h: &mut Harness<'_, Editor>, by: f32) {
    let from = h.get_by_role_and_label(Role::Splitter, EDGE).rect().center();
    drag_with(h, egui::PointerButton::Primary, from, Vec2::new(by, 0.0));
}

#[test]
fn the_sheet_is_made_wider_by_its_edge_and_by_arrow_keys_and_stays_inside_its_limits() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    click(&mut h, "Properties ›");
    let (least, map) = (sheet(&h).width(), canvas_rect(&h).right());
    drag_edge(&mut h, -80.0);
    let dragged = sheet(&h).width();
    assert!(dragged > least, "dragged wider: {least} to {dragged}");
    assert!(canvas_rect(&h).right() < map, "the map gives way to it");
    // Another sheet keeps it.
    press(&mut h, CMD, Key::H);
    assert!(h.query_by_label("Properties").is_none());
    assert_eq!(sheet(&h).width(), dragged);

    h.get_by_role_and_label(Role::Splitter, EDGE).focus();
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::ArrowLeft);
    let wider = sheet(&h).width();
    assert!(wider > dragged);
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    assert!(sheet(&h).width() < wider);
    assert_eq!(focused_label(&h).as_deref(), Some(EDGE), "the arrows are the edge's");
    // Past either limit it stays at it: the canvas keeps half the window.
    drag_edge(&mut h, -2000.0);
    let most = sheet(&h).width();
    assert!(most > wider && canvas_rect(&h).width() >= most - 1.0, "the map keeps half: {most} beside {}", canvas_rect(&h).width());
    drag_edge(&mut h, 2000.0);
    assert_eq!(sheet(&h).width(), least);
}

/// What of the open sheet reaches past its right side, or begins left of it.
fn cut(h: &Harness<'_, Editor>) -> Vec<String> {
    let inside = sheet(h);
    h.query_all_by(|n| n.role() != Role::TextRun && n.bounding_box().is_some() && n.label().or(n.value()).is_some())
        .filter(|n| inside.contains(n.rect().center()) || inside.contains(n.rect().left_center()))
        .filter(|n| n.accesskit_node().role() != Role::Splitter && (n.rect().right() > inside.right() || n.rect().left() < inside.left()))
        .map(|n| {
            let a = n.accesskit_node();
            format!("{:?} {:?}: {:?} in {:?}", a.role(), a.label().or(a.value()), n.rect().x_range(), inside.x_range())
        })
        .collect()
}

#[test]
fn at_its_least_width_no_sheet_cuts_its_controls() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let long = "The Cold Peak over the Pass of the Nine Forgotten Watchtowers of the North";
    for (tool, params) in [
        ("symbol.place", json!({"slot":"terrain.mountain","x":0,"y":0})),
        ("symbol.place", json!({"slot":"terrain.mountain","x":300,"y":0})),
        ("label.add", json!({"text":"The Reach of the Old Northern Kings","style":"names.default","anchor":{"point":[0,200]}})),
        ("route.draw", json!({"class":"road","steps":[[-300,-200],[300,-200]]})),
        ("river.draw", json!({"steps":[[-300,300],[0,300],[300,300]],"seed":3})),
    ] {
        h.state_mut().run(tool, params);
        until_committed(&mut h);
        if tool == "symbol.place" {
            let id = h.state().session().map().unwrap().max_id().unwrap();
            h.state_mut().run("object.rename", json!({"id":id.raw(),"name":long}));
            until_committed(&mut h);
        }
    }
    press(&mut h, Modifiers::NONE, Key::V);
    until_index(&mut h);
    let mut bad = Vec::new();
    let mut look = |h: &mut Harness<'_, Editor>, what: &str, shown: &str| {
        h.run_steps(4);
        assert!(h.query_all_by_label_contains(shown).next().is_some(), "{what}: {shown} is shown");
        bad.extend(cut(h).into_iter().map(|c| format!("{what}: {c}")));
    };
    click(&mut h, "Properties ›");
    look(&mut h, "nothing selected", "To change something already on the map");
    for (at, kind) in [([0.0, 200.0], "name"), ([0.0, -200.0], "road"), ([0.0, 300.0], "river"), ([0.0, 0.0], "symbol")] {
        click_map(&mut h, at, Modifiers::NONE);
        look(&mut h, kind, &format!("{kind} · "));
    }
    let swatch = h.get_all_by_role(Role::Button).find_map(|n| n.accesskit_node().label().filter(|l| l.ends_with(": pick a colour"))).unwrap();
    click(&mut h, &swatch);
    look(&mut h, "the colour picker", "Green");
    press(&mut h, Modifiers::NONE, Key::Escape);
    click_map(&mut h, [300.0, 0.0], Modifiers::SHIFT);
    look(&mut h, "several of one long name", long);
    press(&mut h, CMD, Key::E);
    look(&mut h, "Export", "Export to a file");
    click(&mut h, "A4");
    look(&mut h, "Export to print", "Dots per inch");
    click(&mut h, "Crop, area");
    look(&mut h, "Export of a part", "Width (map units)");
    click(&mut h, "Layers ›");
    look(&mut h, "Layers", "Switch layer when I select something");
    tab(&mut h, "Terrain");
    click(&mut h, "Symbols, tool");
    look(&mut h, "Symbols", "In this map");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
