//! Edit, Crop to the map: what goes is said before it goes, and what is put outside the map is said to be kept.
use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable};
use fantasymapcraft_base::QUANTA_PER_MU;
use fantasymapcraft_doc::{Map, Payload};
use fantasymapcraft_ui_egui::Editor;
use serde_json::json;

use crate::{Machine, click, click_at, new_world, press, said, step_until, to_canvas, until_committed};

const TOLD: &str = "Outside the map: it is kept, but not exported.";

fn run(h: &mut Harness<'_, Editor>, tool: &str, params: serde_json::Value) {
    h.state_mut().run(tool, params);
    until_committed(h);
}

/// Half the page's width and height, in map units.
fn half(h: &Harness<'_, Editor>) -> [f64; 2] {
    let max = h.state().session().map().unwrap().meta().extent.max();
    [max.x, max.y].map(|v| v as f64 / QUANTA_PER_MU as f64)
}

fn undos(h: &Harness<'_, Editor>) -> usize {
    h.state().session().history().undo_steps().count()
}

/// How far out the land reaches, and how many symbols there are.
fn out_there(map: &Map) -> (i64, usize) {
    let land = |p: &Payload| if let Payload::Painted { painted, .. } = p { painted.outline.bounds() } else { None };
    let far = map.objects().iter().filter_map(|o| land(o.payload())).map(|b| b.max().x.max(-b.min().x)).max().unwrap_or(0);
    (far, map.objects().iter().filter(|o| matches!(o.payload(), Payload::Instance { .. })).count())
}

/// Asks, and waits until the numbers are there.
fn ask(h: &mut Harness<'_, Editor>) -> String {
    click(h, "Edit");
    click(h, "Crop to the map…");
    let words = |h: &Harness<'_, Editor>| h.get_by_role_and_label(Role::AlertDialog, "Crop to the map").accesskit_node().description().unwrap_or_default();
    assert!(step_until(h, |h| !words(h).starts_with("Looking")), "{}", words(h));
    words(h)
}

/// What is put outside is told of once, and is no warning; Crop says how much would go, Escape and Cancel leave the map as it was, and
/// taken it goes in one step that one undo brings back.
#[test]
fn what_would_go_is_said_first_and_escape_leaves_the_map_as_it_was() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let [w, t] = half(&h);
    run(&mut h, "symbol.place", json!({ "slot": "terrain.mountain", "x": 0, "y": 0 }));
    assert!(!said(&h).contains(TOLD), "{}", said(&h));
    run(&mut h, "symbol.place", json!({ "slot": "terrain.mountain", "x": 100, "y": 0 }));
    let id = h.state().session().map().unwrap().objects().iter().map(|o| o.id()).max().unwrap();
    run(&mut h, "object.move", json!({ "ids": [id.raw()], "dx": w * 2.0, "dy": 0 }));
    assert!(said(&h).contains(TOLD), "{}", said(&h));
    // Something else is said in between.
    press(&mut h, Modifiers::SHIFT, Key::A);
    assert!(!said(&h).contains(TOLD));
    run(&mut h, "symbol.place", json!({ "slot": "terrain.mountain", "x": -w * 2.0, "y": 0 }));
    assert!(!said(&h).contains(TOLD), "once is enough: {}", said(&h));
    let far = [w * 5.0, t * 5.0];
    run(&mut h, "land.fill_polygon", json!({ "rings": [[[-far[0], -far[1]], [far[0], -far[1]], [far[0], far[1]], [-far[0], far[1]]]] }));

    let hash = |h: &Harness<'_, Editor>| h.state().session().map().unwrap().semantic_hash();
    let (was, steps, before) = (hash(&h), undos(&h), out_there(h.state().session().map().unwrap()));
    let words = ask(&mut h);
    assert!(words.contains("2 things wholly outside the map go") && words.contains("1 that reaches far out is trimmed"), "{words}");
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert!(h.query_by_role_and_label(Role::AlertDialog, "Crop to the map").is_none());
    ask(&mut h);
    click(&mut h, "Cancel");
    assert!(hash(&h) == was && undos(&h) == steps, "nothing is done yet: {}", said(&h));

    // The map is changed while the question stands, as an agent may: it is looked at anew.
    ask(&mut h);
    run(&mut h, "symbol.place", json!({ "slot": "terrain.mountain", "x": 0, "y": t * 2.0 }));
    let words = |h: &Harness<'_, Editor>| h.get_by_role_and_label(Role::AlertDialog, "Crop to the map").accesskit_node().description().unwrap_or_default();
    assert!(step_until(&mut h, |h| words(h).contains("3 things wholly outside the map go")), "{}", words(&h));
    let (was, steps) = (hash(&h), undos(&h));
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    let after = out_there(h.state().session().map().unwrap());
    assert!(after.0 < before.0 / 2 && after.0 > (w * QUANTA_PER_MU as f64) as i64, "{before:?} {after:?}: beyond the edge, not at it");
    assert!(after.1 == 1 && undos(&h) == steps + 1, "{after:?} {}", said(&h));
    press(&mut h, Modifiers::COMMAND, Key::Z);
    until_committed(&mut h);
    assert!(hash(&h) == was, "{}", said(&h));
}

/// Where nothing lies outside the question says so and has nothing to choose; and it can be let go of before it has looked.
#[test]
fn a_map_with_nothing_outside_is_told_of() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    run(&mut h, "symbol.place", json!({ "slot": "terrain.mountain", "x": 0, "y": 0 }));
    let words = ask(&mut h);
    assert!(words.starts_with("Nothing lies outside") && h.query_by_role_and_label(Role::Button, "Crop").is_none(), "{words}");
    click(&mut h, "Close");
    // What reaches a little way out is told of, as it is seen there, and there is nothing to choose either.
    let w = half(&h)[0];
    run(&mut h, "land.fill_polygon", json!({ "rings": [[[0, 0], [w + 40.0, 0], [0, 200]]] }));
    let words = ask(&mut h);
    assert!(words == "Nothing to take away." && h.query_by_role_and_label(Role::Button, "Crop").is_none(), "{words}");
    assert!(
        h.query_by_label_contains("1 thing reaches a little way outside the map").is_some() && said(&h).contains("so that the edge looks the same"),
        "{}",
        said(&h)
    );
    click(&mut h, "Close");
    let steps = undos(&h);
    click(&mut h, "Edit");
    click(&mut h, "Crop to the map…");
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert!(step_until(&mut h, |h| h.state().work_beside().0 == 0), "it ends");
    assert!(h.query_by_role_and_label(Role::AlertDialog, "Crop to the map").is_none() && undos(&h) == steps);
}

/// What lies outside is found by search, which goes there, and is moved by the keys that move anything selected.
#[test]
fn what_lies_outside_is_found_and_moved() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let [w, _] = half(&h);
    run(&mut h, "label.add", json!({ "text": "Far Keep", "style": "names.default", "anchor": { "point": [w + 600.0, 0.0] } }));
    let at = |h: &Harness<'_, Editor>| {
        let map = h.state().session().map().unwrap();
        map.objects().iter().find_map(|o| if let Payload::Label(l) = o.payload() { Some(l.anchor.points()[0].x) } else { None }).unwrap()
    };
    let was = at(&h);
    press(&mut h, Modifiers::COMMAND, Key::K);
    h.event(egui::Event::Text("far keep".into()));
    h.run_steps(3);
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(5);
    assert!(h.state().selection().len() == 1 && h.get_by_label_contains("Map canvas").rect().contains(h.state().screen_of([w + 600.0, 0.0])));
    to_canvas(&mut h);
    press(&mut h, Modifiers::ALT, Key::ArrowLeft);
    h.run_steps(8);
    until_committed(&mut h);
    assert!(at(&h) < was, "{}", said(&h));
}

/// A map of `kind` whose page ends inside a tile, so that the canvas draws a strip beside it.
fn beside(h: &mut Harness<'_, Editor>, kind: &str) {
    h.state_mut().run("map.new", json!({ "kind": kind, "half_extent_mu": 900 }));
    h.run_steps(10);
}

fn drag(h: &mut Harness<'_, Editor>, from: egui::Pos2, to: egui::Pos2) {
    h.hover_at(from);
    h.step();
    h.drag_at(from);
    h.step();
    for k in 1..=4 {
        h.hover_at(from + (to - from) * (k as f32 / 4.0));
        h.step();
    }
    h.drop_at(to);
    h.run_steps(3);
}

/// What is drawn beside the page is clicked, boxed, dragged and rubbed out as anything else; what lies farther out, and is not drawn, is
/// not found there.
#[test]
fn what_is_seen_beside_the_page_is_taken_hold_of() {
    let m = Machine::new();
    let mut h = m.editor();
    beside(&mut h, "world");
    for x in [950.0, 1300.0] {
        run(&mut h, "symbol.place", json!({ "slot": "terrain.mountain", "x": x, "y": 0, "scale": 3 }));
    }
    crate::tab(&mut h, "Terrain");
    let ids: Vec<_> = h.state().session().map().unwrap().objects().iter().map(|o| o.id()).collect();
    let xs = |h: &Harness<'_, Editor>| {
        let map = h.state().session().map().unwrap();
        let x = |p: &Payload| if let Payload::Instance { xform, .. } = p { Some(xform.point().to_mu().0.0) } else { None };
        map.objects().iter().filter_map(|o| x(o.payload())).collect::<Vec<_>>()
    };
    let foot = |h: &Harness<'_, Editor>, x: f64| h.state().screen_of([x, -4.0]);
    h.run_steps(20);
    let (seen, unseen) = (foot(&h, 950.0), foot(&h, 1300.0));
    assert!(h.get_by_label_contains("Map canvas").rect().contains(unseen), "{unseen:?}");
    click_at(&mut h, seen);
    assert!(step_until(&mut h, |h| h.state().selection() == [ids[0]]), "{}", said(&h));
    press(&mut h, Modifiers::SHIFT, Key::A);
    click_at(&mut h, unseen);
    h.run_steps(5);
    assert!(h.state().selection().is_empty(), "{}", said(&h));
    // A box round both finds the one that is seen.
    drag(&mut h, seen + egui::vec2(-60.0, -80.0), unseen + egui::vec2(20.0, 60.0));
    assert!(step_until(&mut h, |h| h.state().selection() == [ids[0]]), "{}", said(&h));
    // Dragged onto the page.
    let on = foot(&h, 700.0);
    drag(&mut h, seen, on);
    until_committed(&mut h);
    assert!(xs(&h)[0] < 800.0, "{:?} {}", xs(&h), said(&h));
    press(&mut h, Modifiers::COMMAND, Key::Z);
    until_committed(&mut h);
    assert!(xs(&h)[0] > 900.0);
    click(&mut h, "Eraser, tool");
    h.run_steps(3);
    drag(&mut h, seen + egui::vec2(4.0, 0.0), seen + egui::vec2(8.0, 0.0));
    until_committed(&mut h);
    assert_eq!(xs(&h).len(), 1, "{}", said(&h));
}

/// A battle map's room beside the page is seen and found. On paper nothing is seen beside the sheet, so nothing is found there.
#[test]
fn a_room_beside_the_page_is_found_and_what_the_paper_hides_is_not() {
    let m = Machine::new();
    let mut h = m.editor();
    beside(&mut h, "battle");
    run(&mut h, "battle.room", json!({ "corners": [[928, -64], [992, -64], [992, 64], [928, 64]] }));
    crate::tab(&mut h, "Walls");
    h.run_steps(20);
    let at = h.state().screen_of([960.0, 0.0]);
    click_at(&mut h, at);
    assert!(step_until(&mut h, |h| !h.state().selected_rooms().0.is_empty()), "{}", said(&h));

    let m = Machine::new();
    let mut h = m.editor();
    beside(&mut h, "world");
    run(&mut h, "paper.set", json!({ "pack": "basics", "preset": "aged", "seed": 3 }));
    assert!(h.state().session().map().unwrap().paper().is_some_and(|p| p.preset.id.as_str() == "aged"), "{}", said(&h));
    run(&mut h, "symbol.place", json!({ "slot": "terrain.mountain", "x": 950, "y": 0, "scale": 3 }));
    crate::tab(&mut h, "Terrain");
    h.run_steps(20);
    let at = h.state().screen_of([950.0, -4.0]);
    click_at(&mut h, at);
    for _ in 0..40 {
        h.step();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(h.state().selection().is_empty(), "{}", said(&h));
}

/// The Eraser's circle goes past the last tile where it is large: what stands there is not seen going, and stays.
#[test]
fn the_eraser_leaves_what_stands_where_nothing_is_drawn() {
    let m = Machine::new();
    let mut h = m.editor();
    beside(&mut h, "world");
    // The tiles end at 1,024.
    for x in [960.0, 1030.0] {
        run(&mut h, "symbol.place", json!({ "slot": "terrain.mountain", "x": x, "y": 0 }));
    }
    crate::tab(&mut h, "Terrain");
    click(&mut h, "Eraser, tool");
    h.run_steps(20);
    let radius = h.state().brush_width().unwrap() / 2.0;
    assert!(radius > 140.0, "{radius}: the circle covers both");
    let at = h.state().screen_of([1000.0, 0.0]);
    drag(&mut h, at, at + egui::vec2(4.0, 0.0));
    until_committed(&mut h);
    let map = h.state().session().map().unwrap();
    let left: Vec<f64> =
        map.objects().iter().filter_map(|o| if let Payload::Instance { xform, .. } = o.payload() { Some(xform.point().to_mu().0.0) } else { None }).collect();
    assert_eq!(left, [1030.0], "{}", said(&h));
}
