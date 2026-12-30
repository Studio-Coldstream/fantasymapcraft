//! Measure (N-W-12, N-B-10): by keyboard, by a drag, on a Battle map's cells, and a realm's area.

use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use fantasymapcraft_ui_egui::Editor;

use crate::{CMD, Machine, canvas_focused, click, click_map, drag_map, new_world, press, set_up, tab, to_canvas, until_committed, until_index};

const MEASURE: &str = "Measure, says how far or how large";

fn said(h: &Harness<'_, Editor>) -> String {
    h.state().said().unwrap_or_default().to_owned()
}

/// The number before `unit` in what was said.
fn number(said: &str, unit: &str) -> f64 {
    let (before, _) = said.split_once(&format!(" {unit}")).unwrap_or_else(|| panic!("no {unit} in {said:?}"));
    before.rsplit(' ').next().unwrap().parse().unwrap()
}

fn put(h: &mut Harness<'_, Editor>, key: Key, steps: usize) {
    for _ in 0..steps {
        press(h, Modifiers::NONE, key);
    }
    press(h, Modifiers::NONE, Key::Space);
}

/// By keyboard alone each point says the length so far, in the map's unit, and it shows on the
/// context bar; Enter says all of it and the next point starts anew; round an area it says how large
/// it is. A drag measures the way it goes. The map and its history stay as they were.
#[test]
fn a_way_and_an_area_are_measured_by_keyboard_and_by_a_drag() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("map.set_distance", serde_json::json!({"unit": "miles", "across": 600}));
    until_committed(&mut h);
    let state = |h: &Harness<'_, Editor>| (h.state().session().map().unwrap().semantic_hash(), h.state().session().history().undo_steps().count());
    let before = state(&h);
    let per = h.state().session().map().unwrap().settings().distance.as_deref().unwrap().per_mu;
    let between = |h: &Harness<'_, Editor>| {
        let p = h.state().steps_points();
        p.windows(2).map(|w| [w[1][0] - w[0][0], w[1][1] - w[0][1]]).map(|[x, y]| (x * x + y * y).sqrt()).sum::<f64>() * per
    };
    click(&mut h, MEASURE);
    assert!(canvas_focused(&h));
    put(&mut h, Key::ArrowRight, 0);
    put(&mut h, Key::ArrowRight, 8);
    let first = number(&said(&h), "miles");
    assert!(first > 0.0 && (first - between(&h)).abs() <= first * 0.05, "{} for {}", said(&h), between(&h));
    put(&mut h, Key::ArrowDown, 8);
    let both = number(&said(&h), "miles");
    assert!(both > first && (both - between(&h)).abs() <= both * 0.05);
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(2);
    let all = said(&h);
    assert!(number(&all, "miles") == both && h.query_all_by_label(&all).count() >= 2, "said, and on the bar: {all}");
    assert_eq!(h.state().steps_points().len(), 3, "it still shows");
    put(&mut h, Key::ArrowUp, 1);
    assert_eq!(h.state().steps_points().len(), 1, "a new one");
    // One moved after Enter is gone on with, and says what it measures now.
    put(&mut h, Key::ArrowUp, 4);
    press(&mut h, Modifiers::NONE, Key::Enter);
    let short = number(&said(&h), "miles");
    let end = h.state().steps_points()[1];
    drag_map(&mut h, &[end, [end[0], end[1] - 60.0], [end[0], end[1] - 120.0]], Modifiers::NONE);
    h.run_steps(2);
    let longer = number(&said(&h), "miles");
    assert!(longer > short && (longer - between(&h)).abs() <= longer * 0.05, "{} for {}", said(&h), between(&h));
    put(&mut h, Key::ArrowLeft, 2);
    assert_eq!(h.state().steps_points().len(), 3, "it goes on");
    press(&mut h, Modifiers::NONE, Key::Enter);
    put(&mut h, Key::ArrowDown, 2);
    // Round an area.
    click(&mut h, "Round an area");
    to_canvas(&mut h);
    put(&mut h, Key::ArrowRight, 6);
    put(&mut h, Key::ArrowDown, 6);
    let p = h.state().steps_points().to_vec();
    let half = ((p[1][0] - p[0][0]) * (p[2][1] - p[1][1])).abs() / 2.0 * per * per;
    let area = number(&said(&h), "square miles");
    assert!((area - half).abs() <= half * 0.05, "{} for {half}", said(&h));
    click(&mut h, "Round an area");
    to_canvas(&mut h);
    // A drag is a way of its own, said when it ends.
    press(&mut h, Modifiers::NONE, Key::Enter);
    drag_map(&mut h, &[[-100.0, 0.0], [0.0, 0.0], [100.0, 0.0]], Modifiers::NONE);
    h.run_steps(2);
    let way = number(&said(&h), "miles");
    assert!((way - 200.0 * per).abs() <= way * 0.05, "{}", said(&h));
    assert!(h.state().steps_points().len() >= 2);
    assert_eq!(state(&h), before);
}

/// On a Battle map the points stand on its half cells, and it says cells and feet.
#[test]
fn a_battle_map_is_measured_in_its_cells() {
    let m = Machine::new();
    let mut h = m.editor();
    press(&mut h, CMD, Key::N);
    click(&mut h, "Battle");
    click(&mut h, "Start");
    set_up(&mut h);
    click(&mut h, MEASURE);
    put(&mut h, Key::ArrowRight, 0);
    put(&mut h, Key::ArrowRight, 6);
    assert!((number(&said(&h), "cells"), number(&said(&h), "feet")) == (3.0, 15.0), "{}", said(&h));
    // A drag's points stand there too.
    press(&mut h, Modifiers::NONE, Key::Enter);
    let cell = h.state().session().map().unwrap().cell_side() as f64 / 1024.0;
    drag_map(&mut h, &[[0.1 * cell, 4.1 * cell], [1.0 * cell, 4.1 * cell], [2.1 * cell, 4.1 * cell]], Modifiers::NONE);
    h.run_steps(2);
    assert!((number(&said(&h), "cells"), number(&said(&h), "feet")) == (2.0, 10.0), "{}", said(&h));
}

/// Properties measures a realm when asked, and drops what it said once the map changed.
#[test]
fn a_realm_says_its_area_in_properties() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let square = |d: f64| serde_json::json!([[[-d, -d], [d, -d], [d, d], [-d, d]]]);
    h.state_mut().run("land.fill_polygon", serde_json::json!({"rings": square(200.0)}));
    h.state_mut().run("realm.draw", serde_json::json!({"name": "Sarn", "colour": "realm_1", "rings": square(100.0)}));
    until_committed(&mut h);
    tab(&mut h, "Realms");
    // The click is made at once: F2 is for what is selected then.
    until_index(&mut h);
    click_map(&mut h, [0.0, 0.0], Modifiers::NONE);
    press(&mut h, Modifiers::NONE, Key::F2);
    h.run_steps(3);
    click(&mut h, "Measure its area");
    h.run_steps(2);
    let area = said(&h);
    assert_eq!(number(&area, "square map units"), 40_000.0, "{area}");
    let shown = |h: &Harness<'_, Editor>| h.query_all_by_label(&area).count();
    let with = shown(&h);
    h.state_mut().run("land.fill_polygon", serde_json::json!({"rings": square(300.0)}));
    until_committed(&mut h);
    h.run_steps(2);
    assert!(shown(&h) < with, "the map is another now");
    // Another map with a realm of the same id, at the same edit, says nothing until it is asked.
    let first = h.state().session().map().unwrap().meta().id;
    press(&mut h, CMD, Key::N);
    click(&mut h, "Empty sea");
    click(&mut h, "Start");
    set_up(&mut h);
    click(&mut h, "Don't save");
    set_up(&mut h);
    assert_ne!(h.state().session().map().unwrap().meta().id, first);
    h.state_mut().run("land.fill_polygon", serde_json::json!({"rings": square(200.0)}));
    h.state_mut().run("realm.draw", serde_json::json!({"name": "Sarn", "colour": "realm_1", "rings": square(50.0)}));
    until_committed(&mut h);
    tab(&mut h, "Realms");
    // The click is made at once: F2 is for what is selected then.
    until_index(&mut h);
    click_map(&mut h, [0.0, 0.0], Modifiers::NONE);
    press(&mut h, Modifiers::NONE, Key::F2);
    h.run_steps(3);
    assert!(h.query_by_label("Measure its area").is_some());
    assert_eq!(h.query_all_by_label_contains("Area on land").count(), 0);
}
