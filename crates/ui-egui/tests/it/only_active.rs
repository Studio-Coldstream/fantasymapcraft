//! "Only the active layer" holds for clicks, drags and shapes alike, and a drag with Shift draws a shape wherever it starts.

use super::*;

fn at(h: &Harness<'_, Editor>, id: fantasymapcraft_base::ObjectId) -> [i64; 2] {
    match h.state().session().map().unwrap().object(id).unwrap().payload() {
        fantasymapcraft_doc::Payload::Instance { xform, .. } => [xform.x, xform.y],
        _ => panic!("not a symbol"),
    }
}

const PEAK: [f64; 2] = [-200.0, -400.0];
const TOWN: [f64; 2] = [200.0, -400.0];
const FIELD: [f64; 2] = [0.0, -650.0];

/// Land with a mountain and a town, Places entered.
fn scene(h: &mut Harness<'_, Editor>) -> [fantasymapcraft_base::ObjectId; 2] {
    new_world(h);
    h.state_mut().run("land.fill_polygon", serde_json::json!({"rings": [[[-900, -800], [900, -800], [900, 300], [-900, 300]]]}));
    until_committed(h);
    let peak = place_at(h, PEAK[0], PEAK[1], "Ash Fell");
    h.state_mut().run("symbol.place", serde_json::json!({"slot":"settlement.town","x":TOWN[0],"y":TOWN[1],"core":"world.places"}));
    until_committed(h);
    let town = h.state().session().map().unwrap().max_id().unwrap();
    until_index(h);
    tab(h, "Places");
    [peak, town]
}

#[test]
fn with_only_the_active_layer_ticked_clicks_and_drags_leave_the_others_alone() {
    let m = Machine::new();
    let mut h = m.editor();
    let [peak, town] = scene(&mut h);
    click(&mut h, "Only the active layer (Alt)");
    let stood = at(&h, peak);

    hover_map(&mut h, PEAK);
    assert_eq!(h.state().canvas_hover(), None, "hover names what a click selects");
    click_map(&mut h, PEAK, Modifiers::NONE);
    assert!(selected(&h).is_empty(), "{}", said(&h));
    assert_eq!(said(&h), "Ash Fell, symbol is in Terrain. Switch to Terrain, or untick “Only the active layer”.");
    drag_map(&mut h, &[PEAK, [-100.0, -300.0]], Modifiers::NONE);
    until_committed(&mut h);
    assert_eq!(at(&h, peak), stood, "a drag from it takes no hold of it: {}", said(&h));

    // A box over both, begun on the mountain.
    drag_map(&mut h, &[[-330.0, -560.0], PEAK, [400.0, -250.0]], Modifiers::NONE);
    until_selected(&mut h, &[town]);
    click_map(&mut h, TOWN, Modifiers::NONE);
    assert_eq!(selected(&h), vec![town], "its own are found as ever");

    // In Terrain the ground is another layer's: a click does not enter Land, and a drag does not move it.
    tab(&mut h, "Terrain");
    let steps = h.state().session().history().undo_steps().count();
    click_map(&mut h, FIELD, Modifiers::NONE);
    assert!(selected(&h).is_empty(), "{}", said(&h));
    drag_map(&mut h, &[FIELD, [60.0, -600.0]], Modifiers::NONE);
    until_committed(&mut h);
    assert_eq!(h.state().session().history().undo_steps().count(), steps, "{}", said(&h));
    click_map(&mut h, PEAK, Modifiers::NONE);
    assert_eq!(selected(&h), vec![peak], "and still in Terrain: {}", said(&h));

    // Unticked, every layer is found again; Alt does for one click what the tick does.
    click(&mut h, "Only the active layer (Alt)");
    click_map(&mut h, TOWN, Modifiers::ALT);
    assert_eq!(selected(&h), vec![peak], "and keeps the choice: {}", said(&h));
    click_map(&mut h, TOWN, Modifiers::NONE);
    assert_eq!(selected(&h), vec![town]);
}

#[test]
fn a_drag_with_shift_draws_a_box_from_an_object_and_adds() {
    let m = Machine::new();
    let mut h = m.editor();
    let [peak, town] = scene(&mut h);
    let stood = [at(&h, peak), at(&h, town)];
    click_map(&mut h, PEAK, Modifiers::NONE);
    assert_eq!(selected(&h), vec![peak]);
    let steps = h.state().session().history().undo_steps().count();
    // From the mountain that is chosen, round the town.
    drag_map(&mut h, &[PEAK, [100.0, -600.0], [450.0, -640.0]], Modifiers::SHIFT);
    h.run_steps(3);
    until_committed(&mut h);
    assert_eq!(h.state().session().history().undo_steps().count(), steps, "nothing is moved: {}", said(&h));
    drag_map(&mut h, &[[60.0, -560.0], TOWN, [400.0, -250.0]], Modifiers::SHIFT);
    until_selected(&mut h, &[peak, town]);
    // From one of the two, round the other: Shift adds, and takes nothing away.
    drag_map(&mut h, &[TOWN, [230.0, -380.0], [-400.0, -200.0]], Modifiers::SHIFT);
    until_selected(&mut h, &[peak, town]);
    assert_eq!([at(&h, peak), at(&h, town)], stood);
    assert_eq!(h.state().session().history().undo_steps().count(), steps);
}

/// With it ticked nothing of another layer stays selected, so a drag, the keys and Delete go to what is seen selected and to nothing
/// else; what is let go is said. A stray click on another layer's object keeps the choice, and says what to do.
#[test]
fn nothing_of_another_layer_stays_selected_with_only_the_active_layer_ticked() {
    let m = Machine::new();
    let mut h = m.editor();
    let [peak, town] = scene(&mut h);
    let stood = [at(&h, peak), at(&h, town)];
    let both = |h: &mut Harness<'_, Editor>| {
        click_map(h, PEAK, Modifiers::NONE);
        click_map(h, TOWN, Modifiers::SHIFT);
        until_selected(h, &[peak, town]);
    };
    both(&mut h);
    tab(&mut h, "Terrain");
    until_selected(&mut h, &[peak, town]);
    click(&mut h, "Only the active layer (Alt)");
    until_selected(&mut h, &[peak]);
    assert!(said(&h).starts_with("1 object in other layers is not selected any more"), "{}", said(&h));

    click_map(&mut h, TOWN, Modifiers::NONE);
    assert_eq!(selected(&h), vec![peak], "a stray click keeps it");
    assert!(said(&h).contains("Switch to Places"), "{}", said(&h));
    drag_map(&mut h, &[PEAK, [-150.0, -350.0]], Modifiers::NONE);
    until_committed(&mut h);
    until_index(&mut h);
    assert!(at(&h, peak) != stood[0] && at(&h, town) == stood[1], "the drag moves the active layer's alone");
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    until_index(&mut h);

    // Another layer entered: what is of this one is let go.
    tab(&mut h, "Places");
    until_selected(&mut h, &[]);
    click(&mut h, "Only the active layer (Alt)");

    // With Alt a drag does it once: what is let go was never shown moving with the rest.
    both(&mut h);
    tab(&mut h, "Places");
    let pos = [TOWN, [260.0, -350.0]].map(|p| h.state().screen_of(p));
    h.event(Event::ModifiersChanged(Modifiers::ALT));
    let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::ALT };
    for e in [Event::PointerMoved(pos[0]), button(pos[0], true), Event::PointerMoved(pos[1])] {
        h.event(e);
        h.step();
    }
    assert_eq!(h.state().canvas_moving(), Some(vec![town]), "the preview: {}", said(&h));
    h.event(button(pos[1], false));
    h.step();
    h.event(Event::ModifiersChanged(Modifiers::NONE));
    until_committed(&mut h);
    assert!(at(&h, peak) == stood[0] && at(&h, town) != stood[1], "and what is kept: {}", said(&h));
    assert_eq!(selected(&h), vec![town]);
}

/// What is said of a selection's handles goes with the selection.
#[test]
fn the_notice_about_handles_goes_with_the_selection() {
    let m = Machine::new();
    let mut h = m.editor();
    let [..] = scene(&mut h);
    h.state_mut().run("finish.frame", serde_json::json!({}));
    until_committed(&mut h);
    until_index(&mut h);
    crate::tab(&mut h, "Finish");
    until_index(&mut h);
    press(&mut h, crate::CMD, egui::Key::A);
    crate::to_canvas(&mut h);
    h.run_steps(3);
    assert_eq!(selected(&h).len(), 1, "{}", said(&h));
    let noted = |h: &Harness<'_, Editor>| h.state().transform_note().is_some_and(|n| n.starts_with("No turn or resize handles"));
    assert!(noted(&h), "{:?}", h.state().transform_note());
    press(&mut h, Modifiers::NONE, Key::Escape);
    h.run_steps(2);
    assert!(selected(&h).is_empty() && !noted(&h), "{:?}", h.state().transform_note());
}

fn until_selected(h: &mut Harness<'_, Editor>, want: &[fantasymapcraft_base::ObjectId]) {
    let want: BTreeSet<_> = want.iter().copied().collect();
    let done = step_until(h, |h| selected(h).into_iter().collect::<BTreeSet<_>>() == want);
    assert!(done, "{:?}, not {want:?}: {}", selected(h), said(h));
}

/// Why what is selected has no handles is told by the names of things, not the numbers commands know them by.
#[test]
fn why_there_are_no_handles_names_things() {
    let m = crate::Machine::new();
    let mut h = m.editor();
    crate::new_world(&mut h);
    let river = |h: &mut Harness<'_, Editor>, name: &str, steps: serde_json::Value| {
        h.state_mut().run("river.draw", serde_json::json!({ "steps": steps, "name": name, "seed": 1, "preset": { "amplitude": 0, "mouth_width": 20 } }));
        crate::until_committed(h);
    };
    river(&mut h, "Rand", serde_json::json!([[-300, 0], [300, 0]]));
    river(&mut h, "Mill Brook", serde_json::json!([[0, -200], [0, 0]]));
    crate::tab(&mut h, "Water");
    press(&mut h, Modifiers::NONE, Key::V);
    crate::until_index(&mut h);
    let at = h.state().screen_of([200.0, 0.0]);
    crate::click_at(&mut h, at);
    h.run_steps(3);
    let note = h.state().transform_note().unwrap_or_default().to_owned();
    assert!(note.contains("Rand") && note.contains("Mill Brook") && !note.contains(char::is_numeric), "{note}");
}
