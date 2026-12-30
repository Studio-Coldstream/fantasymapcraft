//! The Outline to land tool (R5 V8e, E2.2, E7.4): a shape on the map shows the land it makes, kept as it
//! was shown in one undo step, or discarded with nothing changed.
use super::generate::{proposed, undos};
use super::*;
use egui::accesskit::Role;

const TOOL: &str = "Outline to land, tool";

fn click_map(h: &mut Harness<'_, Editor>, p: [f64; 2]) {
    let pos = h.state().screen_of(p);
    click_at(h, pos);
}

/// Drags along `path` (map units) with the primary button.
fn drag_along(h: &mut Harness<'_, Editor>, path: &[[f64; 2]]) {
    let at: Vec<Pos2> = path.iter().map(|p| h.state().screen_of(*p)).collect();
    h.event(Event::PointerMoved(at[0]));
    h.step();
    h.event(Event::PointerButton { pos: at[0], button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    for p in &at[1..] {
        h.event(Event::PointerMoved(*p));
        h.step();
    }
    h.event(Event::PointerButton { pos: at[at.len() - 1], button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.run_steps(2);
}

fn bounds(h: &Harness<'_, Editor>) -> fantasymapcraft_geom::GridRect {
    land_outline(h.state().session().map().unwrap()).bounds().unwrap()
}

#[test]
fn an_outline_shows_its_coast_follows_a_moved_point_and_is_kept_as_shown() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let steps = undos(&mut h);
    click(&mut h, TOOL);
    for p in [[-200.0, -150.0], [150.0, -150.0]] {
        click_map(&mut h, p);
    }
    h.run_steps(3);
    assert!(!h.state().candidate_drawn(), "two points make no land");
    click_map(&mut h, [150.0, 150.0]);
    let three = proposed(&mut h);
    click_map(&mut h, [-200.0, 150.0]);
    let four = proposed(&mut h);
    assert_ne!(three, four);

    // A point dragged takes its coast along, and no point is added.
    drag_along(&mut h, &[[150.0, 150.0], [250.0, 200.0], [350.0, 250.0]]);
    let moved = proposed(&mut h);
    assert_ne!(moved, four);
    assert_eq!(h.state().steps_points().len(), 4);

    // Each setting makes another coast of the same shape, the shore by its arrows.
    h.get_by_role_and_label(Role::RadioButton, "Mixed, shore").focus();
    h.step();
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    let rocky = proposed(&mut h);
    click(&mut h, "Try another");
    let other = proposed(&mut h);
    assert!(rocky != moved && other != rocky);
    assert_eq!(undos(&mut h), steps, "nothing is kept yet");

    to_canvas(&mut h);
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(undos(&mut h), steps + 1);
    assert_eq!(h.state().stored_land(), other, "what was shown is what was kept");
    let kept = bounds(&h);
    let mu = fantasymapcraft_base::QUANTA_PER_MU;
    assert!(kept.max().x > 250 * mu && kept.min().x < -150 * mu, "the land lies along the shape: {kept:?}");
    assert!(h.state().steps_points().is_empty() && said(&h).contains("Land kept"), "{}", said(&h));
    h.run_steps(2);
    assert!(!h.state().candidate_drawn());

    // The tool is still in hand: the next shape is land of its own.
    for p in [[-300.0, -400.0], [-100.0, -400.0], [-200.0, -300.0]] {
        click_map(&mut h, p);
    }
    assert_eq!(proposed(&mut h).len(), 2);
}

#[test]
fn an_outlines_points_are_moved_removed_and_kept_by_keyboard() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let steps = undos(&mut h);
    click(&mut h, TOOL);
    for p in [[-200.0, -150.0], [150.0, -150.0], [150.0, 150.0], [-200.0, 150.0]] {
        click_map(&mut h, p);
    }
    let four = proposed(&mut h);
    let placed = h.state().steps_points().to_vec();
    to_canvas(&mut h);
    // The navigator is on the way.
    for _ in 0..3 {
        press(&mut h, Modifiers::NONE, Key::Tab);
    }
    assert_eq!(focused_label(&h).unwrap(), "Point 2 of 4");
    press(&mut h, Modifiers::SHIFT, Key::ArrowRight);
    let moved = h.state().steps_points().to_vec();
    assert!(moved[1][0] > placed[1][0] && moved[1][1] == placed[1][1]);
    assert_eq!((moved[0], &moved[2..]), (placed[0], &placed[2..]));
    assert_ne!(proposed(&mut h), four);
    press(&mut h, Modifiers::NONE, Key::Backspace);
    assert_eq!(h.state().steps_points(), [placed[0], placed[2], placed[3]]);
    assert_eq!(focused_label(&h).unwrap(), "Point 2 of 3");
    let shown = proposed(&mut h);
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!((undos(&mut h), h.state().stored_land()), (steps + 1, shown));
}

#[test]
fn a_drawn_outline_is_shown_not_kept_and_goes_with_escape_or_another_tool() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let (steps, land) = (undos(&mut h), h.state().stored_land());
    let round = [[200.0, 0.0], [140.0, 110.0], [0.0, 150.0], [-140.0, 110.0], [-200.0, 0.0], [-140.0, -110.0], [0.0, -150.0], [140.0, -110.0], [198.0, -4.0]];
    click(&mut h, TOOL);
    drag_along(&mut h, &round);
    let drawn = h.state().steps_points().to_vec();
    assert!(drawn.len() >= 6);
    proposed(&mut h);

    // Escape in the middle of a drag drops the drag alone; a second drops the shape.
    let at = h.state().screen_of(drawn[0]);
    h.event(Event::PointerMoved(at));
    h.event(Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    h.event(Event::PointerMoved(at + Vec2::new(40.0, 40.0)));
    h.run_steps(2);
    assert_ne!(h.state().steps_points(), drawn);
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert_eq!(h.state().steps_points(), drawn);
    h.event(Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.run_steps(2);

    // A pan in the middle of a point's drag puts the point back.
    h.event(Event::PointerMoved(at));
    h.event(Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    h.event(Event::PointerMoved(at + Vec2::new(40.0, 40.0)));
    h.run_steps(2);
    h.event(Event::Key { key: Key::Space, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE });
    h.event(Event::PointerMoved(at + Vec2::new(80.0, 40.0)));
    h.run_steps(2);
    assert_eq!(h.state().steps_points(), drawn);
    h.event(Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.event(Event::Key { key: Key::Space, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE });
    h.run_steps(2);
    assert_eq!(h.state().steps_points(), drawn);
    press(&mut h, Modifiers::NONE, Key::Escape);
    h.run_steps(2);
    assert!(h.state().steps_points().is_empty() && !h.state().candidate_drawn());
    assert!(h.query_by_role_and_label(Role::RadioButton, "Mixed, shore").is_some(), "the tool is still in hand");

    drag_along(&mut h, &round);
    proposed(&mut h);
    press(&mut h, Modifiers::NONE, Key::B);
    assert!(said(&h).contains("not kept"), "{}", said(&h));
    h.run_steps(2);
    assert!(!h.state().candidate_drawn());
    assert_eq!((undos(&mut h), h.state().stored_land()), (steps, land));
}

/// D272: the same tool makes a lake, shown and kept as land is, an object of its own in the Water layer that takes colours.
#[test]
fn an_outline_makes_a_lake_that_can_be_coloured() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().offer_lake_tool();
    let (steps, land) = (undos(&mut h), h.state().stored_land());
    click(&mut h, TOOL);
    h.get_by_role_and_label(Role::RadioButton, "Lake, what is made").click();
    h.run_steps(2);
    for p in [[-100.0, -80.0], [100.0, -80.0], [100.0, 80.0], [-100.0, 80.0]] {
        click_map(&mut h, p);
    }
    assert_eq!(proposed(&mut h), land, "no land is made");
    // Its bank is smooth until another is chosen, by the arrows.
    h.get_by_role_and_label(Role::RadioButton, "Smooth, bank").focus();
    h.step();
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    // As it is chosen, or already as it is proposed.
    assert!(said(&h).to_lowercase().contains("ragged"), "{}", said(&h));
    proposed(&mut h);
    to_canvas(&mut h);
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!((undos(&mut h), h.state().stored_land()), (steps + 1, land));
    assert!(said(&h).contains("Lake kept") && said(&h).contains("ragged bank"), "{}", said(&h));
    let map = h.state().session().map().unwrap();
    let water = map.layer(fantasymapcraft_doc::CoreKind::WorldWater).unwrap();
    let ids: Vec<_> = water.nodes.iter().flat_map(|n| n.objects()).copied().collect();
    let [lake] = ids[..] else { panic!("one lake: {ids:?}") };
    h.run_steps(2);
    tab(&mut h, "Water");
    to_canvas(&mut h);
    press(&mut h, Modifiers::COMMAND, Key::A);
    assert_eq!(h.state().selection(), [lake]);
    click(&mut h, "Properties ›");
    assert!(h.query_by_role_and_label(Role::Group, "This lake").is_some() && h.query_by_role_and_label(Role::TextInput, "Water").is_some());
}

/// A lake's wander starts as its size asks and stays as chosen; the bar is headed as the tool is, and what to do next is said.
#[test]
fn a_lakes_bank_wanders_as_its_size_asks_until_a_wander_is_chosen() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().offer_lake_tool();
    click(&mut h, TOOL);
    // One chosen for land is land's.
    h.get_by_role_and_label(Role::SpinButton, "Wander, typed").focus();
    h.step();
    h.event(Event::Text("90".to_owned()));
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.get_by_role_and_label(Role::RadioButton, "Lake, what is made").click();
    h.run_steps(3);
    assert!(said(&h).contains("Make: Lake.") && said(&h).contains("Draw a shape"), "{}", said(&h));
    assert!(h.query_all_by_label("Outline to land").any(|n| n.accesskit_node().role() == Role::Label), "the bar is headed as the tool is");
    let wander = |h: &Harness<'_, Editor>| h.get_by_role_and_label(Role::Slider, "Wander").accesskit_node().value().unwrap().parse::<f64>().unwrap();
    let shape = |h: &mut Harness<'_, Editor>, r: f64| {
        for p in [[-r, -r], [r, -r], [r, r], [-r, r]] {
            click_map(h, p);
        }
        proposed(h);
    };
    shape(&mut h, 60.0);
    let small = wander(&h);
    assert!(small < 90.0);
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert!(said(&h).contains("Draw a shape"), "{}", said(&h));
    shape(&mut h, 240.0);
    let large = wander(&h);
    assert!(large > 2.0 * small, "{small} for a small one, {large} for a large one");
    let typed = h.get_by_role_and_label(Role::SpinButton, "Wander, typed");
    typed.focus();
    h.step();
    h.event(Event::Text("7".to_owned()));
    press(&mut h, Modifiers::NONE, Key::Enter);
    proposed(&mut h);
    to_canvas(&mut h);
    press(&mut h, Modifiers::NONE, Key::Escape);
    shape(&mut h, 60.0);
    assert_eq!(wander(&h), 7.0, "the one chosen");
}

/// What is made is chosen first and its shores follow: a lake has banks and no shore, and land again has the shore it had.
#[test]
fn what_an_outline_makes_is_chosen_before_its_shore() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().offer_lake_tool();
    h.state_mut().run("land.fill_polygon", serde_json::json!({"rings":[[[-300,-300],[300,-300],[300,300],[-300,300]]]}));
    until_committed(&mut h);
    h.run_steps(3);
    assert_eq!(object_nodes(&h), ["Land"], "a piece of land is not told twice what it is");
    click(&mut h, TOOL);
    let has = |h: &Harness<'_, Editor>, what: &str| h.query_all_by_label_contains(what).count();
    let on = |h: &Harness<'_, Editor>, name: &str| {
        h.get_by_role_and_label(Role::RadioButton, name).accesskit_node().toggled() == Some(egui::accesskit::Toggled::True)
    };
    assert!(on(&h, "Land, what is made") && has(&h, ", shore") == 3 && has(&h, ", bank") == 0);
    h.get_by_role_and_label(Role::RadioButton, "Rocky, shore").click();
    h.run_steps(2);
    h.get_by_role_and_label(Role::RadioButton, "Lake, what is made").click();
    h.run_steps(2);
    assert!(has(&h, ", shore") == 0 && has(&h, ", bank") == 3);
    h.get_by_role_and_label(Role::RadioButton, "Land, what is made").click();
    h.run_steps(2);
    assert!(on(&h, "Rocky, shore"));
}

/// Enter pressed while a lake or land is still being made is answered once: that it will be kept, then that it is. Between them
/// nothing says that Enter would keep it, as if it had not been pressed.
#[test]
fn enter_pressed_early_is_not_asked_for_again() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().offer_lake_tool();
    click(&mut h, TOOL);
    for what in ["Lake", "Land"] {
        h.get_by_role_and_label(Role::RadioButton, &format!("{what}, what is made")).click();
        h.run_steps(2);
        h.state_mut().hold_proposals(true);
        drag_along(&mut h, &[[-80.0, -80.0], [80.0, -80.0], [80.0, 80.0], [-80.0, 80.0], [-80.0, -70.0]]);
        press(&mut h, Modifiers::NONE, Key::Enter);
        assert!(said(&h).contains("as soon as the map shows it"), "{}", said(&h));
        h.state_mut().hold_proposals(false);
        let mut between = Vec::new();
        assert!(step_until(&mut h, |h| {
            between.push(said(h));
            said(h).contains(&format!("{what} kept"))
        }));
        assert!(!between.iter().any(|s| s.contains("Enter keeps")), "{between:?}");
        until_committed(&mut h);
    }
}

/// Keep pressed on the bar, by the mouse or by the keyboard, leaves the keys with the map: Escape then puts the tool away.
#[test]
fn escape_puts_the_tool_away_after_its_keep_button() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    for by_key in [false, true] {
        click(&mut h, TOOL);
        drag_along(&mut h, &[[-80.0, -80.0], [80.0, -80.0], [80.0, 80.0], [-80.0, 80.0], [-80.0, -70.0]]);
        proposed(&mut h);
        if by_key {
            h.get_by_role_and_label(Role::Button, "Keep").focus();
            h.run_steps(2);
            press(&mut h, Modifiers::NONE, Key::Enter);
        } else {
            click(&mut h, "Keep");
        }
        until_committed(&mut h);
        assert!(said(&h).contains("Land kept"), "{}", said(&h));
        press(&mut h, Modifiers::NONE, Key::Escape);
        h.run_steps(2);
        let select = h.get_by_role_and_label(Role::Button, "Select, selects objects on the map");
        assert_eq!(select.accesskit_node().toggled(), Some(egui::accesskit::Toggled::True), "by key {by_key}: {}", said(&h));
    }
}

/// Enter pressed while a lake is still being made keeps it as soon as the map shows it; and a shape drawn before that is a new
/// one, the first kept as it is.
#[test]
fn enter_waits_for_a_lake_and_the_next_shape_is_another() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().offer_lake_tool();
    click(&mut h, TOOL);
    h.get_by_role_and_label(Role::RadioButton, "Lake, what is made").click();
    h.run_steps(2);
    let lakes = |h: &Harness<'_, Editor>| {
        let map = h.state().session().map().unwrap();
        map.layer(fantasymapcraft_doc::CoreKind::WorldWater).unwrap().nodes.iter().map(|n| n.objects().len()).sum::<usize>()
    };
    let shape = |x: f64| [[x - 80.0, -80.0], [x + 80.0, -80.0], [x + 80.0, 80.0], [x - 80.0, 80.0], [x - 80.0, -70.0]];
    drag_along(&mut h, &shape(-250.0));
    press(&mut h, Modifiers::NONE, Key::Enter);
    // Shown by then on a slow machine, it is kept at once.
    assert!(lakes(&h) == 1 || ["as soon as the map shows it", "Lake kept"].iter().any(|words| said(&h).contains(words)), "{}", said(&h));
    let kept = step_until(&mut h, |h| lakes(h) == 1);
    assert!(kept, "it is kept without another Enter: {}", said(&h));
    until_committed(&mut h);
    let steps = undos(&mut h);

    // Enter, and at once another shape: two lakes, a step each.
    drag_along(&mut h, &shape(0.0));
    press(&mut h, Modifiers::NONE, Key::Enter);
    drag_along(&mut h, &shape(250.0));
    assert!(step_until(&mut h, |h| lakes(h) == 2), "the first: {}", said(&h));
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(step_until(&mut h, |h| lakes(h) == 3), "and the second: {}", said(&h));
    until_committed(&mut h);
    assert_eq!(undos(&mut h), steps + 2);
}
