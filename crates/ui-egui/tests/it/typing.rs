//! Undo in a field that shows what is chosen: it takes back what was typed there, never brings another object's text, and is the
//! map's while nothing is typed.

use fantasymapcraft_base::ObjectId;

use super::*;

fn name_of(h: &Harness<'_, Editor>, id: ObjectId) -> String {
    h.state().session().map().unwrap().object(id).unwrap().name().to_owned()
}

/// The sheet's field `name`: a number's as well, a button until it has the keyboard.
fn field_of<'a>(h: &'a Harness<'_, Editor>, name: &'a str) -> egui_kittest::Node<'a> {
    h.get_all_by(|n| n.label().as_deref() == Some(name) && n.value().is_some()).next().unwrap()
}

fn shown(h: &Harness<'_, Editor>, field: &str) -> String {
    field_of(h, field).accesskit_node().value().unwrap_or_default().to_owned()
}

/// Gives the sheet's `field` the keyboard, all of it selected, and types `text`.
fn type_in(h: &mut Harness<'_, Editor>, field: &str, text: &str) {
    field_of(h, field).focus();
    h.run_steps(2);
    press(h, CMD, Key::A);
    h.event(Event::Text(text.into()));
    h.run_steps(2);
}

/// Two mountains and two place names, chosen by a click each.
fn four(h: &mut Harness<'_, Editor>) -> [(ObjectId, [f64; 2]); 4] {
    new_world(h);
    let at = [[-300.0, -500.0], [300.0, -500.0], [-300.0, -200.0], [300.0, -200.0]];
    let a = place_at(h, at[0][0], at[0][1], "Ash Fell");
    let b = place_at(h, at[1][0], at[1][1], "Birk Fell");
    let mut name = |text: &str, p: [f64; 2]| {
        h.state_mut().run("label.add", serde_json::json!({ "text": text, "style": "names.default", "anchor": { "point": p } }));
        until_committed(h);
        h.state().session().map().unwrap().max_id().unwrap()
    };
    let (c, d) = (name("Popehaven", at[2]), name("Fairhithe", at[3]));
    until_index(h);
    [(a, at[0]), (b, at[1]), (c, at[2]), (d, at[3])]
}

/// Typed in one object's field and kept, then another object chosen: Ctrl Z in the same field undoes the map's last step, and
/// the field never shows the first object's text.
#[test]
fn undo_in_a_field_never_brings_another_objects_text() {
    let m = Machine::new();
    let mut h = m.editor();
    let [(a, pa), (b, pb), (c, pc), (d, pd)] = four(&mut h);
    click(&mut h, "Properties ›");
    for (field, typed, first, second) in [
        ("Name", "Oldhorn", (a, pa), (b, pb)),
        ("X (map units)", "-250", (a, pa), (b, pb)),
        ("Size", "2", (a, pa), (b, pb)),
        ("Text", "Newhaven", (c, pc), (d, pd)),
    ] {
        click_map(&mut h, second.1, Modifiers::NONE);
        assert_eq!(selected(&h), vec![second.0], "{field}");
        let theirs = shown(&h, field);
        click_map(&mut h, first.1, Modifiers::NONE);
        assert_eq!(selected(&h), vec![first.0], "{field}");
        let before = shown(&h, field);
        type_in(&mut h, field, typed);
        for _ in 0..if field.starts_with('X') { 2 } else { 1 } {
            press(&mut h, Modifiers::NONE, Key::Tab);
        }
        until_committed(&mut h);
        until_index(&mut h);
        let steps = h.state().session().history().undo_steps().count();
        let mine = object_of(&h, first.0);
        let other = object_of(&h, second.0);

        click_map(&mut h, second.1, Modifiers::NONE);
        assert_eq!(selected(&h), vec![second.0], "{field}");
        type_in(&mut h, field, "7");
        press(&mut h, CMD, Key::Z);
        // Where the keyboard is in the field its "%" stands beside it.
        let shows = |h: &Harness<'_, Editor>| shown(h, field).trim_end_matches(" %").to_owned();
        let theirs = theirs.trim_end_matches(" %");
        assert_eq!(shows(&h), theirs, "{field}: what was typed goes, for what the field showed");
        press(&mut h, CMD, Key::Z);
        until_committed(&mut h);
        h.run_steps(3);
        assert_eq!(shows(&h), theirs, "{field}: its own text, not “{typed}” or “{before}”");
        assert_eq!(h.state().session().history().undo_steps().count(), steps - 1, "{field}: with nothing typed there, Undo is the map's: {}", said(&h));
        assert_ne!(object_of(&h, first.0), mine, "{field}: the step undone is the last one");
        press(&mut h, Modifiers::NONE, Key::Tab);
        until_committed(&mut h);
        assert_eq!(object_of(&h, second.0), other, "{field}: leaving it changes nothing");
        assert_eq!(h.state().session().history().undo_steps().count(), steps - 1, "{field}");
        until_index(&mut h);
    }
}

fn object_of(h: &Harness<'_, Editor>, id: ObjectId) -> String {
    format!("{:?}", h.state().session().map().unwrap().object(id).unwrap())
}

/// What is typed is undone in the field first; then, and once Enter has kept it, Ctrl Z is the map's, the field showing what the
/// map has.
#[test]
fn undo_takes_back_what_was_typed_and_then_the_maps_last_step() {
    let m = Machine::new();
    let mut h = m.editor();
    let [(a, pa), (b, _), ..] = four(&mut h);
    click_map(&mut h, pa, Modifiers::NONE);
    press(&mut h, Modifiers::NONE, Key::F2);
    let steps = h.state().session().history().undo_steps().count();
    h.event(Event::Text("Oldhorn".into()));
    h.run_steps(2);
    press(&mut h, CMD, Key::Z);
    assert_eq!(shown(&h, "Name"), "Ash Fell", "what was typed goes first");
    assert_eq!(h.state().session().history().undo_steps().count(), steps, "and the map stays");
    press(&mut h, CMD | Modifiers::SHIFT, Key::Z);
    assert_eq!(shown(&h, "Name"), "Oldhorn", "Redo brings it again");
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    h.run_steps(2);
    assert_eq!(name_of(&h, a), "Oldhorn");
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    h.run_steps(2);
    assert_eq!((name_of(&h, a), shown(&h, "Name")), ("Ash Fell".to_owned(), "Ash Fell".to_owned()), "{}", said(&h));
    press(&mut h, CMD | Modifiers::SHIFT, Key::Z);
    until_committed(&mut h);
    h.run_steps(2);
    assert_eq!((name_of(&h, a), shown(&h, "Name")), ("Oldhorn".to_owned(), "Oldhorn".to_owned()), "{}", said(&h));
    assert_eq!(name_of(&h, b), "Birk Fell");
}

/// Opening Properties leaves the name alone: keys meant for the map are not typed into it, and F2 goes to it.
#[test]
fn properties_opens_without_taking_the_maps_keys() {
    let m = Machine::new();
    let mut h = m.editor();
    let [(a, pa), ..] = four(&mut h);
    click_map(&mut h, pa, Modifiers::NONE);
    click(&mut h, "Properties ›");
    assert!(focused_label(&h).is_some_and(|l| !l.starts_with("Name")), "the sheet has the keyboard, not its name: {:?}", focused_label(&h));
    let before = object_of(&h, a);
    press(&mut h, Modifiers::ALT, Key::ArrowRight);
    until_committed(&mut h);
    let moved = object_of(&h, a);
    assert_ne!(moved, before, "the selection is moved from there: {}", said(&h));
    press(&mut h, Modifiers::NONE, Key::F2);
    assert!(focused_label(&h).is_some_and(|l| l.starts_with("Name")), "{:?}", focused_label(&h));
    press(&mut h, Modifiers::ALT, Key::ArrowRight);
    until_committed(&mut h);
    assert_eq!(object_of(&h, a), moved, "a field keeps its keys");
}

/// Letters typed in the very frame a field takes the keyboard, as after Shift Tab, or a screen reader's focus in a slow frame: Undo
/// takes them back, not the map's last step.
#[test]
fn what_is_typed_in_the_frame_a_field_takes_the_keyboard_is_undone_there() {
    let m = Machine::new();
    let mut h = m.editor();
    let [(a, pa), ..] = four(&mut h);
    click(&mut h, "Properties ›");
    click_map(&mut h, pa, Modifiers::NONE);
    let steps = h.state().session().history().undo_steps().count();
    let before = object_of(&h, a);
    // Each with what the keyboard comes to it from.
    for (from, field) in [("Y (map units)", "X (map units)"), ("Layer: Terrain, move to another", "Name")] {
        use egui::accesskit::Role;
        h.query_all_by_label(from).find(|n| [Role::TextInput, Role::Button, Role::ComboBox].contains(&n.accesskit_node().role())).unwrap().focus();
        h.run_steps(2);
        let was = shown(&h, field);
        let key = |pressed| Event::Key { key: Key::Tab, physical_key: None, pressed, repeat: false, modifiers: Modifiers::SHIFT };
        // The harness makes a frame of each event it is given: these are the frames as they are meant.
        h.event(Event::ModifiersChanged(Modifiers::SHIFT));
        h.step();
        h.input_mut().events.extend([key(true), key(false)]);
        h.step();
        h.input_mut().events.extend([Event::ModifiersChanged(Modifiers::NONE), Event::Text("77".into())]);
        h.step();
        h.run_steps(2);
        assert!(shown(&h, field).contains("77"), "{field}: typed: {}", shown(&h, field));
        press(&mut h, CMD, Key::Z);
        until_committed(&mut h);
        assert_eq!(shown(&h, field), was, "{field}: {}", said(&h));
        assert_eq!((object_of(&h, a), h.state().session().history().undo_steps().count()), (before.clone(), steps), "{field}: the map stays");
    }
}

/// What is typed in a field is kept by a click on another object, and that click counts: once is enough.
#[test]
fn a_click_that_leaves_a_field_keeps_what_was_typed_and_selects() {
    for (field, typed) in [("X (map units)", "-250"), ("Y (map units)", "-450"), ("Name", "Oldhorn"), ("Size", "2")] {
        let m = Machine::new();
        let mut h = m.editor();
        let [(a, pa), (b, pb), ..] = four(&mut h);
        click(&mut h, "Properties ›");
        click_map(&mut h, pa, Modifiers::NONE);
        let before = object_of(&h, a);
        type_in(&mut h, field, typed);
        // Press and let go in one frame, as a slow one takes them.
        let pos = h.state().screen_of(pb);
        let button = |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        h.input_mut().events.extend([Event::PointerMoved(pos), button(true), button(false)]);
        h.run_steps(3);
        until_committed(&mut h);
        until_index(&mut h);
        h.run_steps(3);
        assert_ne!(object_of(&h, a), before, "{field}: kept: {}", said(&h));
        assert_eq!(selected(&h), vec![b], "{field}: {}", said(&h));
    }
}
