//! The settings panel's one layout (D310): one left edge and one right edge for all its controls at every width, sections that
//! stay folded, a mixed choice that marks nothing; and the brush's size on a slider that goes where the keys go.
use egui::accesskit::{Role, Toggled};
use egui::{Event, Key, Modifiers, Rect, Vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use fantasymapcraft_ui_egui::Editor;
use fantasymapcraft_ui_egui::canvas::brush::Brush;
use serde_json::json;

use crate::brush_size::take_brush;
use crate::{CMD, Machine, click, click_map, new_world, press, said, until_committed, until_index};

/// The room the harness leaves round the editor.
const AROUND: f32 = 8.0;

/// A map with a symbol, two rivers of different widths and banks, a road and two names.
fn scene(h: &mut Harness<'_, Editor>) {
    new_world(h);
    for (tool, params) in [
        ("symbol.place", json!({"slot":"terrain.mountain","x":0,"y":-400})),
        ("river.draw", json!({"steps":[[-500,-200],[500,-200]],"preset":{"amplitude":0,"mouth_width":20,"bank":1.5,"taper":-1}})),
        ("river.draw", json!({"steps":[[-500,0],[500,0]],"preset":{"amplitude":0,"mouth_width":60}})),
        ("route.draw", json!({"class":"road","curve":"straight","steps":[[-500,200],[500,200]]})),
        ("label.add", json!({"text":"Popehaven","style":"names.default","anchor":{"point":[0,400]}})),
        ("label.add", json!({"text":"Fairhithe","style":"names.water","anchor":{"point":[0,600]}})),
    ] {
        h.state_mut().run(tool, params);
        until_committed(h);
    }
    press(h, Modifiers::NONE, Key::V);
    until_index(h);
}

const SYMBOL: [f64; 2] = [0.0, -405.0];
const RIVERS: [[f64; 2]; 2] = [[100.0, -200.0], [100.0, 0.0]];
const ROAD: [f64; 2] = [100.0, 200.0];
const NAMES: [[f64; 2]; 2] = [[0.0, 400.0], [0.0, 600.0]];

fn choose(h: &mut Harness<'_, Editor>, at: &[[f64; 2]]) {
    for (i, p) in at.iter().enumerate() {
        click_map(h, *p, if i == 0 { Modifiers::NONE } else { Modifiers::SHIFT });
    }
    assert_eq!(h.state().selection().len(), at.len(), "{at:?} at {:?} on {:?}: {}", h.state().screen_of(at[0]), h.get_by_role(Role::Canvas).rect(), said(h));
}

/// A click where the map has nothing.
fn choose_none(h: &mut Harness<'_, Editor>) {
    click_map(h, [700.0, -700.0], Modifiers::NONE);
    assert!(h.state().selection().is_empty(), "{:?} on {:?}: {}", h.state().screen_of([700.0, -700.0]), h.get_by_role(Role::Canvas).rect(), said(h));
}

fn open(h: &mut Harness<'_, Editor>) {
    if h.query_by_role(Role::Splitter).is_none() {
        h.get_by_label_contains("Properties ›").click();
        h.run_steps(3);
    }
}

/// The open sheet.
fn sheet(h: &Harness<'_, Editor>) -> Rect {
    let edge = h.get_by_role(Role::Splitter);
    let wide = edge.accesskit_node().numeric_value().unwrap() as f32;
    Rect::from_min_size(edge.rect().min, Vec2::new(wide.min(h.ctx.content_rect().right() - AROUND - edge.rect().left()), edge.rect().height()))
}

/// The controls of `role` in the sheet, whole or scrolled out of sight.
fn controls(h: &Harness<'_, Editor>, role: Role) -> Vec<Rect> {
    let x = sheet(h).x_range();
    h.query_all_by_role(role)
        .filter(|n| n.accesskit_node().bounding_box().is_some())
        .map(|n| n.rect())
        .filter(|r| x.contains(r.center().x) && r.top() > sheet(h).top())
        .collect()
}

/// What is wrong with the edges of the sheet's controls, seen `at`.
fn uneven(h: &Harness<'_, Editor>, at: &str) -> Vec<String> {
    let inside = sheet(h).shrink2(Vec2::new(1.0, 0.0));
    let mut bad = Vec::new();
    for n in h.query_all_by(|n| n.role() != Role::TextRun && n.role() != Role::Splitter && n.bounding_box().is_some()) {
        let (r, a) = (n.rect(), n.accesskit_node());
        // The scroll bar stands in the margin, and what is selected on the map is not the sheet's.
        if inside.contains(r.center())
            && !matches!(a.role(), Role::ScrollBar | Role::GraphicsObject)
            && !a.label().is_some_and(|l| l.starts_with("Point "))
            && (r.left() < inside.left() || r.right() > inside.right())
        {
            bad.push(format!("{at}: {:?} {:?} at {:?} is outside {:?}", a.role(), a.label(), r.x_range(), inside.x_range()));
        }
    }
    // Sliders, choices and typed text begin at one edge, and end at one with the numbers.
    let mut left: Vec<f32> = controls(h, Role::Slider).iter().map(Rect::left).collect();
    // The switch between Properties and Layers is the panel's head, no row of it.
    let head = h.query_all_by_label_contains("Side panel").find(|n| n.accesskit_node().role() == Role::RadioGroup).unwrap().rect();
    let groups: Vec<Rect> = controls(h, Role::RadioGroup).into_iter().filter(|r| *r != head).collect();
    left.extend(groups.iter().map(Rect::left));
    let numbers = controls(h, Role::SpinButton);
    // A number beside a slider ends its line; a factor on its own begins one.
    let beside = |n: &Rect| controls(h, Role::Slider).iter().any(|s| s.y_range().contains(n.center().y));
    left.extend(numbers.iter().filter(|n| !beside(n)).map(Rect::left));
    let mut right: Vec<f32> = numbers.iter().filter(|n| beside(n)).map(Rect::right).collect();
    right.extend(groups.iter().map(Rect::right));
    right.push(h.query_all_by_label_contains("Close").find(|n| n.accesskit_node().role() == Role::Button).unwrap().rect().right());
    for (side, all) in [("left", left), ("right", right)] {
        let (least, most) = all.iter().fold((f32::MAX, f32::MIN), |(l, m), x| (l.min(*x), m.max(*x)));
        if all.len() > 1 && most - least > 1.5 {
            bad.push(format!("{at}: the controls' {side} edges lie from {least} to {most}: {all:?}"));
        }
    }
    bad
}

/// Every kind of panel in turn; `look` is told which one is shown.
fn each_panel(h: &mut Harness<'_, Editor>, mut look: impl FnMut(&mut Harness<'_, Editor>, &str)) {
    for (what, at) in [("symbol", vec![SYMBOL]), ("river", vec![RIVERS[0]]), ("road", vec![ROAD]), ("name", vec![NAMES[0]])] {
        choose(h, &at);
        open(h);
        look(h, what);
    }
    choose(h, &[SYMBOL, RIVERS[0], RIVERS[1], ROAD, NAMES[0], NAMES[1]]);
    look(h, "mixed");
    choose_none(h);
    for brush in [Brush::Forests, Brush::Land, Brush::Biome] {
        take_brush(h, brush);
        open(h);
        assert!(h.query_by_role_and_label(Role::Button, "Brush").is_some(), "{brush:?}: its settings are shown");
        look(h, &format!("{brush:?}"));
    }
    press(h, Modifiers::NONE, Key::V);
}

/// At the sheet's least width, wider, and in windows that leave it less; in English, and with every text marked and so longer.
#[test]
fn the_controls_of_every_panel_share_their_edges_at_every_width() {
    let mut bad = Vec::new();
    for (language, widths) in [("en", &[326.0][..]), ("pseudo", &[280.0, 326.0, 480.0])] {
        let mut m = Machine::new();
        m.size = Vec2::new(1600.0, 1000.0);
        let mut h = m.editor();
        // The tests' font has no glyph for the marks.
        h.ctx.set_missing_glyph_policy(egui::epaint::text::MissingGlyphPolicy::Tofu);
        scene(&mut h);
        each_panel(&mut h, |h, what| {
            h.state_mut().run("settings.set", json!({ "key": "general.language", "value": language }));
            for &wide in widths {
                if wide < 340.0 {
                    h.set_size(Vec2::new(wide + 2.0 * AROUND, 1000.0));
                    h.run_steps(3);
                } else {
                    h.set_size(Vec2::new(1600.0, 1000.0));
                    h.run_steps(2);
                    let edge = h.get_by_role(Role::Splitter);
                    edge.focus();
                    h.run_steps(1);
                    press(h, Modifiers::NONE, Key::Home);
                    for _ in 0..((wide - 340.0_f32) / 20.0) as usize {
                        press(h, Modifiers::NONE, Key::ArrowLeft);
                    }
                }
                h.run_steps(2);
                let shown = sheet(h).width();
                assert!((shown - wide).abs() < 2.0, "{what}: {shown} for {wide}");
                bad.extend(uneven(h, &format!("{what}, {language}, {wide}")));
            }
            h.set_size(Vec2::new(1600.0, 1000.0));
            h.state_mut().run("settings.set", json!({ "key": "general.language", "value": "en" }));
            h.run_steps(3);
        });
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Beside its control a label stands in a column of its own; where there is no room for two, above it, in the whole panel.
#[test]
fn labels_stand_above_their_controls_in_a_narrow_panel_all_at_once() {
    let mut m = Machine::new();
    m.size = Vec2::new(1600.0, 1000.0);
    let mut h = m.editor();
    scene(&mut h);
    choose(&mut h, &[RIVERS[0]]);
    open(&mut h);
    let above = |h: &Harness<'_, Editor>| {
        let label = |text: &str| {
            h.query_all_by_label(text).find(|n| n.accesskit_node().role() == Role::Label && n.accesskit_node().bounding_box().is_some()).unwrap().rect()
        };
        let width = h.query_all_by_role_and_label(Role::Slider, "Width").next().unwrap().rect();
        let banks = h.query_all_by_role_and_label(Role::RadioGroup, "Banks").next().unwrap().rect();
        [(label("Width"), width), (label("Banks"), banks)].map(|(label, control)| label.bottom() <= control.top() + 1.0)
    };
    assert_eq!(above(&h), [false, false]);
    h.set_size(Vec2::new(280.0 + 2.0 * AROUND, 1000.0));
    h.run_steps(4);
    assert_eq!(above(&h), [true, true]);
}

fn heading(h: &Harness<'_, Editor>, title: &str) -> Option<bool> {
    h.query_all_by_role_and_label(Role::Button, title).next().map(|n| n.accesskit_node().data().is_expanded().unwrap())
}

/// A section folded is folded for the next object too, says so, and still says for how many it is; the layer's is folded at first.
#[test]
fn a_folded_section_stays_folded_and_says_for_how_many_it_is() {
    let mut m = Machine::new();
    m.size = Vec2::new(1600.0, 1000.0);
    let mut h = m.editor();
    scene(&mut h);
    choose(&mut h, &[RIVERS[0]]);
    open(&mut h);
    assert_eq!(heading(&h, "Colours"), Some(true));
    assert_eq!(heading(&h, "Whole layer: Water"), Some(false));
    assert!(h.query_by_label("Water: pick a colour").is_some());
    h.get_by_role_and_label(Role::Button, "Colours").focus();
    h.run_steps(1);
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(h.query_by_label("Water: pick a colour").is_none());
    choose(&mut h, &[SYMBOL]);
    assert_eq!(heading(&h, "Colours"), Some(false), "for a symbol too");
    choose(&mut h, &[SYMBOL, RIVERS[0], NAMES[0]]);
    let folded = h.get_by_role_and_label(Role::Button, "Colours").accesskit_node().description().unwrap_or_default();
    assert!(folded.contains("2 of the 3"), "{folded}");
    click(&mut h, "Close");
    open(&mut h);
    assert_eq!(heading(&h, "Colours"), Some(false), "and once it is opened again");
    // The keyboard comes into the sheet also where the control it begins at is folded away.
    click(&mut h, "Close");
    choose_none(&mut h);
    take_brush(&mut h, Brush::Land);
    open(&mut h);
    assert_eq!(crate::focused_label(&h).as_deref(), Some("Brush size"));
    h.get_by_role_and_label(Role::Button, "Brush").focus();
    h.run_steps(1);
    press(&mut h, Modifiers::NONE, Key::Enter);
    click(&mut h, "Close");
    open(&mut h);
    assert_eq!(crate::focused_label(&h).as_deref(), Some("Close"));
}

/// What the panel is about stays at its top as the rest scrolls, in at most a quarter of its height.
#[test]
fn what_is_selected_stays_in_sight_as_the_settings_scroll() {
    for size in [Vec2::new(1600.0, 900.0), Vec2::new(900.0, 560.0)] {
        let mut m = Machine::new();
        m.size = size;
        let mut h = m.editor();
        scene(&mut h);
        choose(&mut h, &[SYMBOL, RIVERS[0], RIVERS[1], ROAD, NAMES[0], NAMES[1]]);
        open(&mut h);
        let at = h.get_by_label("6 objects").rect();
        let size_at = h.get_by_role_and_label(Role::Button, "Size of each").rect();
        let over = sheet(&h).center();
        h.event(Event::PointerMoved(over));
        h.step();
        for _ in 0..6 {
            h.event(Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                phase: egui::TouchPhase::Move,
                delta: Vec2::new(0.0, -4.0),
                modifiers: Modifiers::NONE,
                source: egui::MouseWheelSource::Unknown,
            });
            h.run_steps(4);
        }
        assert_eq!(h.get_by_label("6 objects").rect(), at, "{size:?}");
        assert!(h.get_by_role_and_label(Role::Button, "Size of each").rect().top() < size_at.top() - 20.0, "{size:?}: the rest scrolled");
        let shown = h.query_all_by_label_contains("Select all of these kinds").map(|n| n.rect()).find(|r| r.top() < size_at.top()).unwrap();
        assert!(at.top() >= sheet(&h).top() && (at.height() <= sheet(&h).height() / 4.0) && shown.height() > 0.0);
    }
}

/// Where the lines chosen differ no choice is marked, the slider and its field show no number, and a word says so, not a button.
#[test]
fn a_mixed_choice_marks_nothing() {
    let mut m = Machine::new();
    m.size = Vec2::new(1600.0, 1000.0);
    let mut h = m.editor();
    scene(&mut h);
    choose(&mut h, &[RIVERS[0], RIVERS[1], NAMES[0], NAMES[1]]);
    open(&mut h);
    for group in ["Width: mixed", "Banks: mixed", "Style: mixed"] {
        assert!(h.query_by_role_and_label(Role::Group, group).is_some(), "{group}");
    }
    assert_eq!(h.get_by_role_and_label(Role::CheckBox, "One width all along").accesskit_node().toggled(), Some(Toggled::Mixed), "one of the two");
    let of = |h: &Harness<'_, Editor>, noun: &str| {
        let end = format!(", {noun}");
        let all = h.query_all_by_role(Role::RadioButton).filter(|n| n.accesskit_node().label().is_some_and(|l| l.ends_with(&end)));
        all.map(|n| n.accesskit_node().toggled() == Some(Toggled::True)).collect::<Vec<_>>()
    };
    for noun in ["width of the banks", "style"] {
        let marked = of(&h, noun);
        assert!(marked.len() > 2 && !marked.contains(&true), "{noun}: {marked:?}");
    }
    for role in [Role::Slider, Role::SpinButton] {
        assert_eq!(h.get_by_role_and_label(role, "Width").accesskit_node().value().as_deref(), Some("Mixed"));
    }
    assert!(h.query_all_by_role(Role::Button).all(|n| !n.accesskit_node().label().is_some_and(|l| l.to_lowercase().starts_with("mixed"))));
    // Once chosen they are alike, and the words go.
    click(&mut h, "Wide, width of the banks");
    until_committed(&mut h);
    assert!(h.query_by_label("Banks: mixed").is_none() && of(&h, "width of the banks").contains(&true));
    // Any number typed is a choice, also the one the slider would begin at.
    let among = h.get_by_role_and_label(Role::Slider, "Width").accesskit_node().numeric_value().unwrap();
    h.get_by_role_and_label(Role::SpinButton, "Width").focus();
    h.run_steps(2);
    press(&mut h, CMD, Key::A);
    h.event(Event::Text(among.to_string()));
    h.run_steps(1);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert!(h.query_by_label("Width: mixed").is_none(), "{among}: {}", said(&h));
}

fn close_to(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-3 * a.abs().max(b.abs())
}

/// The slider ends where the keys stop, its arrow keys take the keys' steps all the way, and equal lengths of it are equal factors.
#[test]
fn the_brush_size_slider_and_the_keys_agree_over_the_whole_range() {
    let mut m = Machine::new();
    m.size = Vec2::new(1600.0, 900.0);
    let mut h = m.editor();
    new_world(&mut h);
    let width = |h: &Harness<'_, Editor>| h.state().brush_width().unwrap();
    for (brush, name) in [(Brush::Land, "Brush size"), (Brush::River, "River width"), (Brush::Mountains, "Brush size"), (Brush::Biome, "Brush size")] {
        take_brush(&mut h, brush);
        let (least, most) = h.state().brush_width_limits().unwrap();
        let mut walked = Vec::new();
        // Once by the slider's own keys, once by the brackets on the map.
        for by_slider in [true, false] {
            h.get_by_role_and_label(Role::Slider, name).focus();
            h.run_steps(1);
            press(&mut h, Modifiers::NONE, Key::Home);
            assert!(close_to(width(&h), least), "{brush:?}: {} for {least}", width(&h));
            if !by_slider {
                h.get_by_label_contains("Map canvas").focus();
                h.run_steps(1);
                press(&mut h, Modifiers::NONE, Key::OpenBracket);
                assert!(close_to(width(&h), least) && said(&h).contains("as small as it goes"), "{brush:?}: {}", said(&h));
            }
            let mut sizes = vec![width(&h)];
            loop {
                press(&mut h, Modifiers::NONE, if by_slider { Key::ArrowRight } else { Key::CloseBracket });
                if close_to(width(&h), sizes[sizes.len() - 1]) {
                    break;
                }
                sizes.push(width(&h));
            }
            assert!(close_to(width(&h), most) && said(&h).contains("as big as it goes"), "{brush:?}: {} for {most}; {}", width(&h), said(&h));
            walked.push(sizes);
        }
        assert_eq!(walked[0].len(), walked[1].len(), "{brush:?}: as many steps");
        assert!(walked[0].iter().zip(&walked[1]).all(|(a, b)| close_to(*a, *b)), "{brush:?}: {walked:?}");
        // A press at the slider's middle gives what is as many times the least as the most is times it.
        let rail = h.get_by_role_and_label(Role::Slider, name).rect();
        crate::click_at(&mut h, rail.center());
        let middle = (least * most).sqrt();
        assert!((0.8..1.25).contains(&(width(&h) / middle)), "{brush:?}: {} for {middle}", width(&h));
        let told = h.get_by_role_and_label(Role::Slider, name).accesskit_node().value().unwrap_or_default();
        assert!(told.ends_with(" map units"), "{told}");
    }
}

/// A size is typed: Enter gives it, Escape puts the old one back, one past the limit goes to the limit and is said.
#[test]
fn a_brush_size_is_typed_in_its_field() {
    let mut m = Machine::new();
    m.size = Vec2::new(1600.0, 900.0);
    let mut h = m.editor();
    new_world(&mut h);
    take_brush(&mut h, Brush::Land);
    let width = |h: &Harness<'_, Editor>| h.state().brush_width().unwrap();
    let most = h.state().brush_width_limits().unwrap().1;
    let had = width(&h);
    for (text, key, wanted, says) in [
        ("150", Key::Escape, had, ""),
        ("150", Key::Enter, 150.0, "Brush size: 150 map units"),
        ("99999999", Key::Enter, most, "as big as it goes"),
        ("wide", Key::Enter, most, "“wide” is not a number"),
        ("12 miles", Key::Enter, most, "“12 miles” is not a number"),
        ("2e2", Key::Enter, 200.0, "Brush size: 200 map units"),
        ("70 map units", Key::Enter, 70.0, "Brush size: 70 map units"),
    ] {
        h.get_by_role_and_label(Role::SpinButton, "Brush size").focus();
        h.run_steps(2);
        press(&mut h, CMD, Key::A);
        h.event(Event::Text(text.into()));
        h.run_steps(1);
        press(&mut h, Modifiers::NONE, key);
        h.run_steps(2);
        assert!(close_to(width(&h), wanted), "{text}: {} for {wanted}", width(&h));
        assert!(said(&h).contains(says), "{text}: {}", said(&h));
    }
}

/// A number shown rounded is not what it is: its field, left as it was, changes nothing, nor what is kept on the screen.
#[test]
fn a_number_left_untouched_stays_as_it_is() {
    let mut m = Machine::new();
    m.size = Vec2::new(1600.0, 900.0);
    let mut h = m.editor();
    new_world(&mut h);
    take_brush(&mut h, Brush::Land);
    let width = |h: &Harness<'_, Editor>| h.state().brush_width().unwrap();
    crate::type_brush_size(&mut h, 12.34);
    let had = width(&h);
    assert!(close_to(had, 12.34), "{had}");
    for key in [Key::Tab, Key::Enter, Key::Escape] {
        h.get_by_role_and_label(Role::SpinButton, "Brush size").focus();
        h.run_steps(2);
        press(&mut h, Modifiers::NONE, key);
        h.run_steps(2);
        assert_eq!(width(&h), had, "{key:?}");
    }
    // Typed, the number shown is what is meant; but not once Escape ends it.
    let type_shown = |h: &mut Harness<'_, Editor>, name: &str, text: &str, key| {
        h.get_by_role_and_label(Role::SpinButton, name).focus();
        h.run_steps(2);
        press(h, CMD, Key::A);
        h.event(Event::Text(text.into()));
        h.run_steps(1);
        press(h, Modifiers::NONE, key);
        h.run_steps(2);
    };
    type_shown(&mut h, "Brush size", "12", Key::Escape);
    assert_eq!(width(&h), had);
    type_shown(&mut h, "Brush size", "12", Key::Enter);
    assert!(close_to(width(&h), 12.0) && said(&h).contains("Brush size: 12 map units"), "{}: {}", width(&h), said(&h));
    // A road's width of its own, between two whole percents.
    h.state_mut().run("route.draw", json!({"class":"road","curve":"straight","steps":[[-500,200],[500,200]]}));
    until_committed(&mut h);
    let road = h.state().session().map().unwrap().max_id().unwrap();
    h.state_mut().run("route.restyle", json!({"ids":[road.raw()],"width":137.4}));
    until_committed(&mut h);
    press(&mut h, Modifiers::NONE, Key::V);
    until_index(&mut h);
    choose(&mut h, &[ROAD]);
    open(&mut h);
    let undos = |h: &Harness<'_, Editor>| h.state().session().history().undo_steps().count();
    let before = undos(&h);
    h.get_by_role_and_label(Role::SpinButton, "Width").focus();
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Tab);
    until_committed(&mut h);
    assert_eq!(undos(&h), before, "{}", said(&h));
    type_shown(&mut h, "Width", "137 %", Key::Enter);
    until_committed(&mut h);
    assert_eq!(undos(&h), before + 1, "{}", said(&h));
    // So a symbol's size, between two whole percents.
    h.state_mut().run("symbol.place", json!({"slot":"terrain.mountain","x":0,"y":-400}));
    until_committed(&mut h);
    let peak = h.state().session().map().unwrap().max_id().unwrap();
    h.state_mut().run("object.transform", json!({"ids":[peak.raw()],"scale_to":1.23456}));
    until_committed(&mut h);
    until_index(&mut h);
    choose(&mut h, &[SYMBOL]);
    let before = undos(&h);
    h.get_by_role_and_label(Role::SpinButton, "Size").focus();
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Tab);
    until_committed(&mut h);
    assert_eq!(undos(&h), before, "{}", said(&h));
    type_shown(&mut h, "Size", "123.46 %", Key::Escape);
    until_committed(&mut h);
    assert_eq!(undos(&h), before, "{}", said(&h));
    // Typed as near as makes no difference it is the size it has; the next hundredth is another.
    type_shown(&mut h, "Size", "123.46 %", Key::Enter);
    until_committed(&mut h);
    assert_eq!(undos(&h), before, "{}", said(&h));
    type_shown(&mut h, "Size", "124 %", Key::Enter);
    until_committed(&mut h);
    assert_eq!(undos(&h), before + 1, "{}", said(&h));
}

/// A wood, one of its trees chosen.
fn a_tree_of_a_wood(h: &mut Harness<'_, Editor>) {
    h.state_mut().run(
        "scatter.fill",
        json!({"polygon": [[[-300, -300], [300, -300], [300, 300], [-300, 300]]], "mix": [{"slot":"tree.conifer","weight":3},{"slot":"tree.broadleaf"}],
            "spacing": 4, "keep_on_land": false, "avoid": [], "bound": [], "seed": 2}),
    );
    until_committed(h);
    press(h, Modifiers::NONE, Key::V);
    until_index(h);
    let map = h.state().session().map().unwrap();
    let tree = map.objects().iter().find_map(|o| match o.payload() {
        fantasymapcraft_doc::Payload::Instance { xform, .. } => Some(xform.point().to_mu()),
        _ => None,
    });
    let (x, y) = tree.map(|(x, y)| (x.0, y.0)).unwrap();
    for up in 0..12 {
        if h.state().selection().is_empty() {
            click_map(h, [x, y - f64::from(up)], Modifiers::NONE);
        }
    }
    assert_eq!(h.state().selection().len(), 1);
}

/// F2 goes to a tree's name also where its own section was folded, which opens it.
#[test]
fn f2_opens_the_section_the_name_is_in() {
    let mut m = Machine::new();
    m.size = Vec2::new(1600.0, 1000.0);
    let mut h = m.editor();
    new_world(&mut h);
    a_tree_of_a_wood(&mut h);
    open(&mut h);
    // What the mix has of each is typed in the column of the other controls.
    let slider = h.get_by_role_and_label(Role::Slider, "Density").rect();
    let counts: Vec<f32> = h.query_all_by_label_contains("How often ").map(|n| n.rect().left()).collect();
    assert!(counts.len() == 2 && counts.iter().all(|x| (x - slider.left()).abs() < 1.5), "{counts:?} and {slider:?}");
    h.get_by_role_and_label(Role::Button, "This tree").focus();
    h.run_steps(1);
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(heading(&h, "This tree"), Some(false));
    press(&mut h, Modifiers::NONE, Key::F2);
    h.run_steps(2);
    assert_eq!(heading(&h, "This tree"), Some(true));
    assert_eq!(crate::focused_label(&h).as_deref(), Some("Name"), "{}", said(&h));
}

/// The bar has a brush's settings in the order the panel has them, its size first.
#[test]
fn a_brushs_bar_and_panel_have_one_order() {
    let mut m = Machine::new();
    m.size = Vec2::new(1600.0, 1000.0);
    let mut h = m.editor();
    new_world(&mut h);
    for (brush, names) in [
        (Brush::Land, &["Brush size", "Beach, shore", "Roughness"][..]),
        (Brush::Biome, &["Brush size", "Grassland, ground colour", "Soft edge", "Roughness"]),
        (Brush::Forests, &["Brush size", "Density", "Symbol size", "Keep on land"]),
    ] {
        take_brush(&mut h, brush);
        open(&mut h);
        let sheet = sheet(&h);
        let at = |name: &str, panel: bool| {
            let all = h.query_all_by_label(name).filter(|n| n.accesskit_node().role() != Role::Label && n.accesskit_node().bounding_box().is_some());
            let of = all.map(|n| n.rect()).find(|r| sheet.contains(r.center()) == panel).unwrap_or_else(|| panic!("{brush:?}: {name}"));
            if panel { of.top() } else { of.left() }
        };
        for panel in [false, true] {
            let places: Vec<f32> = names.iter().map(|name| at(name, panel)).collect();
            assert!(places.is_sorted(), "{brush:?}, in the panel {panel}: {places:?}");
        }
    }
}

/// The Label tool's style is chosen in the panel as on its bar, and the name being typed stays while it is.
#[test]
fn the_next_names_style_is_chosen_in_the_panel() {
    let mut m = Machine::new();
    m.size = Vec2::new(1600.0, 1000.0);
    let mut h = m.editor();
    new_world(&mut h);
    crate::tab(&mut h, "Names");
    click(&mut h, "Name, tool");
    open(&mut h);
    click_map(&mut h, [0.0, 0.0], Modifiers::NONE);
    h.event(Event::Text("Highwatch".into()));
    h.run_steps(2);
    let x = sheet(&h).x_range();
    let regions = |h: &Harness<'_, Editor>, inside: bool| {
        let all = h.query_all_by_role_and_label(Role::RadioButton, "Region, style").filter(|n| x.contains(n.rect().center().x) == inside);
        all.map(|n| (n.rect(), n.accesskit_node().toggled())).next().unwrap()
    };
    let at = regions(&h, true).0.center();
    crate::click_at(&mut h, at);
    h.run_steps(2);
    assert_eq!([true, false].map(|inside| regions(&h, inside).1), [Some(Toggled::True); 2], "{}", said(&h));
    assert_eq!(h.state().label_draft(), Some("Highwatch"), "still being typed: {}", said(&h));
}

/// Of a name what the map shows comes before what lists call it.
#[test]
fn a_names_text_comes_before_its_name() {
    let mut m = Machine::new();
    m.size = Vec2::new(1600.0, 1000.0);
    let mut h = m.editor();
    scene(&mut h);
    choose(&mut h, &[NAMES[0]]);
    open(&mut h);
    let top = |name: &str| h.get_by_role_and_label(Role::TextInput, name).rect().top();
    assert!(top("Text") < top("Name"));
}

/// A plain number in a field of percents is one of percents, which is seen before it is taken: the "%" stands beside it from the
/// first digit, and what is said has the size it became. "×2" is a factor, as it reads, and typing over a whole percent that
/// stands for a finer one is what changes it.
#[test]
fn a_plain_number_typed_as_a_size_shows_its_percent_and_is_said_back() {
    let m = Machine::new();
    let mut h = m.editor();
    scene(&mut h);
    choose(&mut h, &[SYMBOL]);
    open(&mut h);
    let units = |h: &Harness<'_, Editor>| {
        let field = h.get_by_role_and_label(Role::SpinButton, "Size").rect();
        let beside = |s: &&egui::epaint::ClippedShape| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == "%" && field.y_range().contains(t.pos.y) && (t.pos.x - field.right()).abs() < 12.0);
        h.output().shapes.iter().filter(beside).count()
    };
    let write = |h: &mut Harness<'_, Editor>, field: &str, text: &str| {
        h.get_by_role_and_label(if field == "Size" { Role::SpinButton } else { Role::TextInput }, field).focus();
        h.run_steps(2);
        press(h, CMD, Key::A);
        h.event(Event::Text(text.into()));
        h.run_steps(2);
    };
    assert_eq!(units(&h), 0, "at rest it is with the number");
    write(&mut h, "Size", "50");
    assert_eq!(units(&h), 1);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert!(said(&h).contains("50 %"), "{}", said(&h));
    // Written with its "%" there is one still.
    write(&mut h, "Size", "62.5 %");
    assert_eq!(units(&h), 1);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert!(said(&h).contains("62.5 %"), "{}", said(&h));
    write(&mut h, "Size", "×2");
    let told = |h: &Harness<'_, Editor>| h.get_by_role_and_label(Role::SpinButton, "Size").accesskit_node().description().unwrap_or_default();
    assert!(units(&h) == 0 && !told(&h).contains("percent"), "a factor has none: {}", told(&h));
    // It goes by what is in the field, however that came there.
    press(&mut h, Modifiers::NONE, Key::Backspace);
    assert_eq!(units(&h), 0, "× alone is a factor still");
    press(&mut h, CMD, Key::A);
    h.event(Event::Paste("50".into()));
    h.run_steps(2);
    assert!(units(&h) == 1 && told(&h).starts_with("In percent."), "{}", told(&h));
    press(&mut h, CMD, Key::A);
    h.event(Event::Text("×2".into()));
    h.run_steps(2);
    assert_eq!(units(&h), 0);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert!(said(&h).contains("200 %"), "{}", said(&h));

    crate::tab(&mut h, "Finish");
    h.state_mut().run("finish.title", json!({ "text": "The Vale" }));
    until_committed(&mut h);
    click(&mut h, "Title box, tool");
    h.run_steps(2);
    let value = |h: &Harness<'_, Editor>| h.get_by_role_and_label(Role::TextInput, "Size of the title box").accesskit_node().value().unwrap_or_default();
    write(&mut h, "Size of the title box", "15");
    assert_eq!(value(&h), "15 %");
    h.event(Event::Text("0".into()));
    h.run_steps(2);
    assert_eq!(value(&h), "150 %", "the cursor stays with the number");
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert!(said(&h).contains("Size: 150 %"), "{}", said(&h));
}
