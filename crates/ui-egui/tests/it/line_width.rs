//! How wide roads and rivers are, by hand (D272): the number on the tool's bar, for those drawn next, and the one in
//! Properties for the one selected.
use egui::accesskit::Role;
use egui::{Event, Key, Modifiers, PointerButton};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use fantasymapcraft_doc::{LineShape, Payload};
use fantasymapcraft_tools::{river, route};
use fantasymapcraft_ui_egui::Editor;

use crate::{Machine, click, click_at, drag_with, new_world, press, tab, until_committed, until_index};

/// The width in map units of the only road, or river, and a river's taper.
fn drawn(h: &Harness<'_, Editor>) -> Vec<(f64, Option<f64>)> {
    let map = h.state().session().map().unwrap();
    let line = |p: &Payload| match p {
        Payload::Line(l) => Some(match &l.shape {
            LineShape::Route { style, .. } => (route::width_of(style), None),
            LineShape::River { preset, .. } => (preset.mouth_width_mu, Some(preset.taper)),
        }),
        _ => None,
    };
    map.objects().iter().filter_map(|o| line(o.payload())).collect()
}

fn draw(h: &mut Harness<'_, Editor>, points: [[f64; 2]; 2]) {
    for p in points {
        let at = h.state().screen_of(p);
        click_at(h, at);
    }
    press(h, Modifiers::NONE, Key::Enter);
    until_committed(h);
}

fn press_on_width(h: &mut Harness<'_, Editor>, key: Key) {
    // Properties' slider, which has its number beside it; else the bar's number.
    let name = if h.query_by_role_and_label(Role::SpinButton, "River width").is_some() { "River width" } else { "Width" };
    let role = if h.query_by_role_and_label(Role::Slider, name).is_some() { Role::Slider } else { Role::SpinButton };
    h.get_by_role_and_label(role, name).focus();
    h.run_steps(2);
    press(h, Modifiers::NONE, key);
    h.run_steps(2);
}

fn undos(h: &Harness<'_, Editor>) -> usize {
    h.state().session().history().undo_steps().count()
}

/// The tool draws at the width its bar holds, a river one width all along when asked; both are kept for the next one.
#[test]
fn a_road_and_a_river_are_drawn_as_wide_as_the_bar_says() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Places");
    click(&mut h, "Road, tool");
    draw(&mut h, [[-300.0, -100.0], [300.0, -100.0]]);
    for _ in 0..4 {
        press_on_width(&mut h, Key::ArrowDown);
    }
    assert!(h.state().said().unwrap_or_default().starts_with("Width "), "{:?}", h.state().said());
    draw(&mut h, [[-300.0, 0.0], [300.0, 0.0]]);
    let roads = drawn(&h);
    assert!(roads[1].0 < roads[0].0 && roads[1].0 > 0.5 * roads[0].0, "{roads:?}");

    tab(&mut h, "Water");
    click(&mut h, "River by points, tool");
    click(&mut h, "One width all along");
    press_on_width(&mut h, Key::ArrowUp);
    draw(&mut h, [[-300.0, 150.0], [300.0, 150.0]]);
    draw(&mut h, [[-300.0, 250.0], [300.0, 250.0]]);
    let usual = river::usual_width(h.state().session().map().unwrap());
    let rivers = drawn(&h).split_off(2);
    assert!(rivers.len() == 2 && rivers.iter().all(|r| r.0 > usual && r.1 == Some(-1.0)), "{rivers:?}, {usual} is usual");
}

/// In Properties a drag of the slider is one undo step, and a river's width all along is a box to tick.
#[test]
fn a_selected_road_and_river_change_width_in_one_step() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("route.draw", serde_json::json!({"class":"road","steps":[[-300, -100], [300, -100]]}));
    until_committed(&mut h);
    h.state_mut().run("river.draw", serde_json::json!({"steps":[[-300, 100], [300, 100]],"preset":{"amplitude":0,"mouth_width":40}}));
    until_committed(&mut h);
    let before = drawn(&h);
    press(&mut h, Modifiers::NONE, Key::V);
    until_index(&mut h);
    let at = h.state().screen_of([100.0, -100.0]);
    click_at(&mut h, at);
    click(&mut h, "Properties ›");
    let steps = undos(&h);
    let slider = h.get_by_role_and_label(Role::Slider, "Width").rect();
    drag_with(&mut h, PointerButton::Primary, slider.left_center() + egui::vec2(slider.width() * 0.3, 0.0), egui::vec2(slider.width() * 0.6, 0.0));
    until_committed(&mut h);
    let wider = drawn(&h);
    assert!(wider[0].0 > 2.0 * before[0].0, "{before:?} {wider:?} {:?}", h.state().said());
    assert_eq!((undos(&h), wider[1]), (steps + 1, before[1]), "one step, and the road alone");

    until_index(&mut h);
    let at = h.state().screen_of([-200.0, 100.0]);
    click_at(&mut h, at);
    assert!(!h.get_by_label("One width all along").accesskit_node().is_disabled());
    click(&mut h, "One width all along");
    until_committed(&mut h);
    assert_eq!(drawn(&h)[1], (before[1].0, Some(-1.0)));
    click(&mut h, "One width all along");
    until_committed(&mut h);
    assert!(drawn(&h)[1].1 > Some(0.0));
    press_on_width(&mut h, Key::ArrowLeft);
    until_committed(&mut h);
    assert!(drawn(&h)[1].0 < before[1].0);
}

/// A width being dragged is for the road it was begun on: Undo and Escape put it back and end the drag, and a road
/// selected meanwhile keeps its own.
#[test]
fn a_width_being_dragged_is_put_back_by_undo_and_escape_and_never_goes_to_another_road() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    for y in [-100, 100] {
        h.state_mut().run("route.draw", serde_json::json!({"class":"road","steps":[[-300, y], [300, y]]}));
        until_committed(&mut h);
    }
    press(&mut h, Modifiers::NONE, Key::V);
    until_index(&mut h);
    let at = h.state().screen_of([100.0, -100.0]);
    click_at(&mut h, at);
    click(&mut h, "Properties ›");
    let (before, steps) = (drawn(&h), undos(&h));
    let ids: Vec<_> = h.state().session().map().unwrap().objects().iter().filter(|o| matches!(o.payload(), Payload::Line(_))).map(|o| o.id()).collect();
    let begin = |h: &mut Harness<'_, Editor>| {
        let slider = h.get_by_role_and_label(Role::Slider, "Width").rect();
        let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        let (from, to) = (slider.left_center() + egui::vec2(slider.width() * 0.3, 0.0), slider.right_center() - egui::vec2(4.0, 0.0));
        for event in [Event::PointerMoved(from), button(from, true), Event::PointerMoved(slider.center()), Event::PointerMoved(to)] {
            h.event(event);
            h.step();
        }
        button(to - egui::vec2(8.0, 0.0), false)
    };
    let end = |h: &mut Harness<'_, Editor>, release: Event| {
        if let Event::PointerButton { pos, .. } = release {
            h.event(Event::PointerMoved(pos));
            h.step();
        }
        h.event(release);
        h.run_steps(2);
        until_committed(h);
    };
    let release = begin(&mut h);
    h.state_mut().undo();
    end(&mut h, release);
    assert_eq!((drawn(&h), undos(&h)), (before.clone(), steps), "Undo put the width back, and nothing else");

    let release = begin(&mut h);
    press(&mut h, Modifiers::NONE, Key::Escape);
    end(&mut h, release);
    assert_eq!((drawn(&h), undos(&h), h.state().selection()), (before.clone(), steps, vec![ids[0]]), "Escape too, the road still selected");

    let release = begin(&mut h);
    press(&mut h, Modifiers::COMMAND, Key::A);
    assert_eq!(h.state().selection(), ids);
    end(&mut h, release);
    let after = drawn(&h);
    assert!(after[1] == before[1] && after[0].0 > before[0].0, "{before:?} {after:?}");
}

/// A click once it is scrolled to, as below the fold of a small window.
fn click_in_view(h: &mut Harness<'_, Editor>, label: &str) {
    h.get_by_label(label).scroll_to_me();
    h.run_steps(2);
    click(h, label);
}

/// A river's banks and the bridges a road makes by itself are chosen in Properties, by keyboard too, each choice one undo step; a size
/// given by command, or not the same over every river, is said and no choice is marked.
#[test]
fn a_rivers_banks_and_a_roads_bridges_are_chosen_in_properties() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("route.draw", serde_json::json!({"class":"road","steps":[[-200, -200], [-200, 200]]}));
    until_committed(&mut h);
    h.state_mut().run("river.draw", serde_json::json!({"steps":[[-300, 100], [300, 100]],"preset":{"amplitude":0,"width":30,"taper":-1}}));
    until_committed(&mut h);
    let ids: Vec<_> = h.state().session().map().unwrap().objects().iter().filter(|o| matches!(o.payload(), Payload::Line(_))).map(|o| o.id()).collect();
    let line = |h: &Harness<'_, Editor>, i: usize| match h.state().session().map().unwrap().object(ids[i]).unwrap().payload() {
        Payload::Line(l) => l.clone(),
        _ => panic!("a line"),
    };
    let bank = |h: &Harness<'_, Editor>| if let LineShape::River { preset, .. } = line(h, 1).shape { preset.bank_mu } else { None };
    let marked = |h: &Harness<'_, Editor>, name: &str| h.get_by_label(name).accesskit_node().toggled() == Some(egui::accesskit::Toggled::True);
    press(&mut h, Modifiers::NONE, Key::V);
    until_index(&mut h);
    let at = h.state().screen_of([-200.0, -150.0]);
    click_at(&mut h, at);
    click(&mut h, "Properties ›");
    let steps = undos(&h);
    assert!(marked(&h, "Usual, bridges") && h.query_by_label("None, width of the banks").is_none());
    click_in_view(&mut h, "Larger, bridges");
    until_committed(&mut h);
    assert!(line(&h, 0).bridges.unwrap().size.unwrap() > 1.0 && marked(&h, "Larger, bridges") && undos(&h) == steps + 1);
    h.get_by_label("Larger, bridges").focus();
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::ArrowLeft);
    until_committed(&mut h);
    press(&mut h, Modifiers::NONE, Key::ArrowLeft);
    until_committed(&mut h);
    assert!(line(&h, 0).bridges.unwrap().size == Some(0.0) && h.state().said().is_some_and(|s| s.contains("None")), "{:?}", h.state().said());
    h.state_mut().run("route.edit", serde_json::json!({"id": ids[0].raw(), "bridges": [{"river": ids[1].raw(), "size": 1.5}]}));
    until_committed(&mut h);
    h.run_steps(2);
    assert!(marked(&h, "Not all alike, bridges") && !marked(&h, "None, bridges"));
    click_in_view(&mut h, "Usual, bridges");
    until_committed(&mut h);
    assert!(line(&h, 0).bridges.is_none(), "as made over every river");

    until_index(&mut h);
    let at = h.state().screen_of([200.0, 100.0]);
    click_at(&mut h, at);
    // A new river in this look has thin ones, as its own are a hairline.
    assert!(marked(&h, "Thin, width of the banks") && h.query_by_label("Usual, bridges").is_none());
    // The choice is where it was while the river's box is worked out again: nothing moves under the pointer.
    let place = |h: &Harness<'_, Editor>| h.get_by_label("Wide, width of the banks").rect();
    let before = place(&h);
    click(&mut h, "Wide, width of the banks");
    for _ in 0..12 {
        assert_eq!(place(&h), before);
        h.step();
    }
    until_committed(&mut h);
    let wide = bank(&h).unwrap();
    click_in_view(&mut h, "Thin, width of the banks");
    until_committed(&mut h);
    assert!(bank(&h).unwrap() < wide && bank(&h).unwrap() > 0.0 && marked(&h, "Thin, width of the banks"));
    click_in_view(&mut h, "None, width of the banks");
    until_committed(&mut h);
    assert_eq!(bank(&h), Some(0.0));
    // One of its own, given by command, is a choice too, and marked.
    h.state_mut().run("river.edit", serde_json::json!({"id": ids[1].raw(), "preset": {"bank": 3}}));
    until_committed(&mut h);
    h.run_steps(2);
    assert!(marked(&h, "Own (3 map units), width of the banks") && !marked(&h, "Wide, width of the banks"));
    click_in_view(&mut h, "As the look has them, width of the banks");
    until_committed(&mut h);
    assert!(bank(&h).is_none() && h.query_by_label("Own (3 map units), width of the banks").is_none());
}

/// "One width all along" is on the bar of the river brush too, and holds for both ways of drawing a river.
#[test]
fn a_river_by_hand_is_one_width_all_along_when_asked() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("land.fill_polygon", serde_json::json!({ "rings": [[[-600, -400], [600, -400], [600, 400], [-600, 400]]] }));
    until_committed(&mut h);
    tab(&mut h, "Water");
    click(&mut h, "Paint river, tool");
    let river = |h: &mut Harness<'_, Editor>, y: f64| crate::drag_map(h, &[[-300.0, y], [0.0, y], [300.0, y]], Modifiers::NONE);
    river(&mut h, -100.0);
    until_committed(&mut h);
    click(&mut h, "One width all along");
    river(&mut h, 100.0);
    until_committed(&mut h);
    let tapers: Vec<Option<f64>> = drawn(&h).into_iter().map(|r| r.1).collect();
    assert!(tapers.len() == 2 && tapers[0] > Some(0.0) && tapers[1] == Some(-1.0), "{tapers:?}: {:?}", h.state().said());
}

#[test]
fn f6_reaches_the_painted_rivers_settings() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Water");
    click(&mut h, "Paint river, tool");
    press(&mut h, Modifiers::SHIFT, Key::F6);
    assert!(crate::focused_label(&h).is_some_and(|name| name.contains("width")), "the river width takes keyboard focus: {:?}", crate::focused_label(&h));
}
