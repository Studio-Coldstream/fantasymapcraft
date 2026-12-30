//! Properties' Colours section (R5 SC5): a selected placed symbol's colour roles, recoloured and
//! reset by keyboard through `object.restyle`, each one undo step, the state said in words.
use egui::accesskit::Role;
use egui::{Event, Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use fantasymapcraft_doc::Payload;
use fantasymapcraft_ui_egui::Editor;

use crate::{CMD, Machine, click, click_map, focused_label, new_world, place_at, press, tab, tab_to, until_committed, until_index};

/// The first colour role the selected symbol's look paints, as Properties names the part it paints.
fn first_role(h: &Harness<'_, Editor>, id: fantasymapcraft_base::ObjectId) -> (fantasymapcraft_derive::pack::Role, String) {
    use fantasymapcraft_derive::{Budget, CancelToken, NoProgress, Work};
    let s = h.state().session();
    let o = s.map().unwrap().object(id).unwrap();
    let Payload::Instance { choice, .. } = o.payload() else { panic!("not a symbol") };
    let cancel = CancelToken::new();
    let roles = fantasymapcraft_derive::symbol_roles(
        s.packs(),
        s.look().unwrap(),
        s.map(),
        choice,
        &o.content().style,
        &mut Work::new(Budget::default(), &cancel, &NoProgress),
    )
    .unwrap()
    .unwrap();
    let role = roles.iter().find(|r| r.look.is_some()).unwrap().role;
    (role, role_label(role))
}

fn description(h: &Harness<'_, Editor>, name: &str) -> String {
    h.get_by_role_and_label(Role::TextInput, name).accesskit_node().description().unwrap_or_default().to_owned()
}

#[test]
fn a_symbols_colour_row_recolours_it_says_own_colour_and_resets_to_the_look() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let id = place_at(&mut h, 0.0, 0.0, "Red Peak");
    press(&mut h, Modifiers::NONE, Key::V);
    until_index(&mut h);
    tab(&mut h, "Terrain");
    click_map(&mut h, [0.0, 0.0], Modifiers::NONE);
    assert_eq!(h.state().selection(), vec![id]);
    click(&mut h, "Properties ›");
    let (role, name) = first_role(&h, id);
    assert!(h.query_by_role_and_label(Role::Group, "Colours").is_some(), "a placed symbol has a Colours section");
    assert!(description(&h, &name).starts_with("From the look"), "{}", description(&h, &name));
    assert!(h.query_by_label(&format!("Reset to the look: {name}")).is_none(), "nothing to reset yet");
    assert!(h.query_all_by_label("from the look").count() > 0, "and that is said beside the colour");

    // Typed by keyboard: the hex field, Enter.
    let undos = h.state().session().history().undo_steps().count();
    h.get_by_role_and_label(Role::TextInput, &name).focus();
    h.run_steps(2);
    press(&mut h, CMD, Key::A);
    h.event(Event::Text("#c8141e".into()));
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert_eq!(own(&h, id, role), Some([0xc8, 0x14, 0x1e, 255]));
    // Its shaded side went with it.
    assert!(own(&h, id, fantasymapcraft_derive::pack::Role::Shade).is_some_and(|[r, g, ..]| r < 0xc8 && r > g), "the same hue, darker");
    assert_eq!(h.state().session().history().undo_steps().count(), undos + 1, "one undo step");
    assert!(h.state().said().unwrap_or_default().contains("Red Peak now has a colour of its own"), "{:?}", h.state().said());
    assert!(description(&h, &name).starts_with("Own colour"), "the state is said in words: {}", description(&h, &name));
    assert!(h.query_by_label(&format!("Reset to the look: {name}")).is_some(), "and there is a way back beside the colour");
    assert_eq!(h.get_by_role_and_label(Role::TextInput, &name).accesskit_node().value().as_deref(), Some("#c8141e"));
    assert_eq!(focused_label(&h).as_deref(), Some(name.as_str()), "Enter keeps the keyboard on the colour");

    // Reset by keyboard: Tab on to the row's Reset to look, Space.
    tab_to(&mut h, &format!("Reset to the look: {name}"));
    press(&mut h, Modifiers::NONE, Key::Space);
    until_committed(&mut h);
    assert!(h.state().session().map().unwrap().object(id).unwrap().content().style.is_empty(), "the look's colour is back");
    assert!(h.state().said().unwrap_or_default().contains("back to the look's colour"));
    assert!(description(&h, &name).starts_with("From the look"));
    assert_eq!(focused_label(&h).as_deref(), Some(name.as_str()), "the keyboard goes back to the row's colour, not lost with the button");
}

/// The colours the changed symbol is drawn in over the map, as drawn on the canvas (#651).
fn drawn_in(h: &Harness<'_, Editor>, role: fantasymapcraft_derive::pack::Role) -> Option<fantasymapcraft_derive::pack::Colour> {
    h.state().draft_drawing()?.list.items().iter().find_map(|item| match item {
        fantasymapcraft_derive::Item::Instance { paints, .. } => match paints.paint(role) {
            Some(fantasymapcraft_derive::Paint::Solid(c)) => Some(c),
            _ => None,
        },
        _ => None,
    })
}

fn undos(h: &Harness<'_, Editor>) -> usize {
    h.state().session().history().undo_steps().count()
}

fn hash(h: &Harness<'_, Editor>) -> fantasymapcraft_doc::SemanticHash {
    h.state().session().map().unwrap().semantic_hash()
}

/// The own colour of `role` the committed map gives the symbol.
fn own(h: &Harness<'_, Editor>, id: fantasymapcraft_base::ObjectId, role: fantasymapcraft_derive::pack::Role) -> Option<[u8; 4]> {
    let map = h.state().session().map().unwrap();
    map.object(id).unwrap().content().style.colours.iter().find(|c| c.role.as_str() == role.as_str()).map(|c| c.rgba)
}

/// Opens the role's picker by keyboard and moves its red three steps.
fn pick(h: &mut Harness<'_, Editor>, name: &str) {
    h.get_by_label(&format!("{name}: pick a colour")).focus();
    h.run_steps(2);
    press(h, Modifiers::NONE, Key::Space);
    h.run_steps(2);
    assert_eq!(focused_label(h).as_deref(), Some("Red"), "the picker's first slider takes the keyboard");
    for _ in 0..3 {
        press(h, Modifiers::NONE, Key::ArrowRight);
    }
    h.run_steps(2);
}

/// #651: the symbol shows the picked colour on the map while the map holds the old one. Escape and
/// Undo put the old colour back; Enter, Done and another symbol selected keep the new one, each in
/// one undo step, for the symbol the picker was opened on.
#[test]
fn a_picked_colour_shows_on_the_map_at_once_is_kept_on_closing_and_put_back_by_escape() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let a = place_at(&mut h, 0.0, 0.0, "Red Peak");
    let b = place_at(&mut h, 300.0, 0.0, "Grey Peak");
    press(&mut h, Modifiers::NONE, Key::V);
    until_index(&mut h);
    tab(&mut h, "Terrain");
    click_map(&mut h, [0.0, 0.0], Modifiers::NONE);
    click(&mut h, "Properties ›");
    let (role, name) = first_role(&h, a);
    let (before, steps) = (hash(&h), undos(&h));
    let closed = |h: &Harness<'_, Editor>| h.query_by_role_and_label(Role::Slider, "Red").is_none();

    for back in [Key::Escape, Key::Z] {
        pick(&mut h, &name);
        let first = drawn_in(&h, role).expect("the map shows the symbol in the picked colour");
        press(&mut h, Modifiers::NONE, Key::ArrowRight);
        h.run_steps(2);
        assert_ne!(drawn_in(&h, role), Some(first), "and follows the slider");
        assert_eq!((hash(&h), undos(&h)), (before, steps), "nothing in the map changed yet");
        press(&mut h, if back == Key::Z { CMD } else { Modifiers::NONE }, back);
        until_committed(&mut h);
        h.run_steps(3);
        assert!(closed(&h), "{back:?} closes the picker");
        assert_eq!((hash(&h), undos(&h)), (before, steps), "{back:?} puts the old colour back");
        assert_ne!(drawn_in(&h, role), Some(first));
        assert_eq!(h.state().selection(), vec![a], "the selection stays");
    }

    // Each way of closing it keeps one colour, in one step.
    let mut kept = None;
    for (n, way) in ["Enter", "Done", "another symbol"].into_iter().enumerate() {
        h.state_mut().hold_index_builds(way != "Enter");
        pick(&mut h, &name);
        let picked = drawn_in(&h, role).unwrap();
        match way {
            "Enter" => press(&mut h, Modifiers::NONE, Key::Enter),
            "Done" => {
                tab_to(&mut h, "Done");
                press(&mut h, Modifiers::NONE, Key::Space);
            }
            // The hit index is still being built after the colour before (held below, as a slow
            // computer would), and the click is an edit of its own.
            _ => click_map(&mut h, [300.0, 0.0], Modifiers::NONE),
        }
        until_committed(&mut h);
        assert!(closed(&h), "{way}");
        assert_eq!(own(&h, a, role), Some(picked.0), "{way} keeps the colour shown");
        assert_ne!(own(&h, a, role), kept, "{way}");
        kept = own(&h, a, role);
        assert_eq!(own(&h, b, role), None, "{way}: the other symbol is as it was");
        assert_eq!(undos(&h), steps + n + 1, "{way}: one undo step");
        if way != "another symbol" {
            assert_eq!(focused_label(&h).as_deref(), Some(name.as_str()), "{way}: the keyboard goes back to the role's colour field");
        }
    }
    assert_eq!(h.state().selection(), vec![a], "nothing is selected before the index is ready");
    h.state_mut().hold_index_builds(false);
    until_index(&mut h);
    assert_eq!(h.state().selection(), vec![b], "the click that closed it selects");
    // Nothing of the picker is left to send: the first symbol selected again changes nothing more.
    click_map(&mut h, [0.0, 0.0], Modifiers::NONE);
    assert_eq!(h.state().selection(), vec![a]);
    h.run_steps(3);
    until_committed(&mut h);
    assert_eq!((own(&h, a, role), own(&h, b, role), undos(&h)), (kept, None, steps + 3), "no second edit comes late");
    assert!(closed(&h));
}

/// By mouse: a slider dragged and its number clicked and typed leave the picker open, Enter then
/// keeps the colour; a press elsewhere in the sheet keeps it too.
#[test]
fn the_picker_stays_open_while_its_numbers_are_typed_and_closes_by_enter_or_a_press_outside() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let id = place_at(&mut h, 0.0, 0.0, "Red Peak");
    press(&mut h, Modifiers::NONE, Key::V);
    until_index(&mut h);
    click_map(&mut h, [0.0, 0.0], Modifiers::NONE);
    click(&mut h, "Properties ›");
    let (role, name) = first_role(&h, id);
    let steps = undos(&h);
    let number = |h: &Harness<'_, Editor>| {
        let slider = h.get_by_role_and_label(Role::Slider, "Red").rect();
        let on_row = |r: &egui::Rect| (r.center().y - slider.center().y).abs() < 4.0 && r.left() > slider.left();
        h.get_all_by_role(Role::SpinButton).map(|n| n.rect()).find(on_row).expect("the slider's number").center()
    };
    let press_at = |h: &mut Harness<'_, Editor>, pos| {
        h.event(Event::PointerMoved(pos));
        h.step();
        for pressed in [true, false] {
            h.event(Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
            h.run_steps(2);
        }
    };

    h.get_by_label(&format!("{name}: pick a colour")).click();
    h.run_steps(3);
    let at = number(&h);
    press_at(&mut h, at);
    assert!(h.query_by_role_and_label(Role::Slider, "Red").is_some(), "typing a number is inside the picker");
    press(&mut h, CMD, Key::A);
    h.event(Event::Text("201".into()));
    h.run_steps(2);
    assert_eq!(drawn_in(&h, role).map(|c| c.0[0]), Some(201), "the map shows the number typed");
    assert_eq!(undos(&h), steps);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert_eq!((own(&h, id, role).map(|c| c[0]), undos(&h)), (Some(201), steps + 1));

    h.get_by_label(&format!("{name}: pick a colour")).click();
    h.run_steps(3);
    let slider = h.get_by_role_and_label(Role::Slider, "Red").rect();
    press_at(&mut h, slider.left_center() + egui::vec2(slider.width() * 0.1, 0.0));
    assert_eq!(undos(&h), steps + 1);
    let outside = h.get_by_role_and_label(Role::Button, "Colours").rect().center();
    press_at(&mut h, outside);
    until_committed(&mut h);
    assert!(h.query_by_role_and_label(Role::Slider, "Red").is_none());
    assert!(own(&h, id, role).is_some_and(|c| c[0] < 201) && undos(&h) == steps + 2);
}

/// Types `text` into the role's colour field, which keeps the keyboard.
fn type_colour(h: &mut Harness<'_, Editor>, name: &str, text: &str) {
    h.get_by_role_and_label(Role::TextInput, name).focus();
    h.run_steps(2);
    press(h, CMD, Key::A);
    h.event(Event::Text(text.into()));
    h.run_steps(2);
}

fn field_text(h: &Harness<'_, Editor>, name: &str) -> Option<String> {
    h.get_by_role_and_label(Role::TextInput, name).accesskit_node().value()
}

/// A world with one symbol, selected, in Properties: with its first role, and that role's name.
fn one_symbol(h: &mut Harness<'_, Editor>) -> (fantasymapcraft_base::ObjectId, fantasymapcraft_derive::pack::Role, String) {
    new_world(h);
    let id = place_at(h, 0.0, 0.0, "Red Peak");
    press(h, Modifiers::NONE, Key::V);
    until_index(h);
    click_map(h, [0.0, 0.0], Modifiers::NONE);
    click(h, "Properties ›");
    let (role, name) = first_role(h, id);
    (id, role, name)
}

/// A colour typed and not left yet shows on the map, so it is a change like a picked one: Undo takes
/// it back rather than the edit before it, and a save keeps it first.
#[test]
fn a_colour_still_being_typed_is_taken_back_by_undo_and_kept_by_ctrl_s() {
    let m = Machine::new();
    let mut h = m.editor();
    let (id, role, name) = one_symbol(&mut h);
    let (before, steps, text) = (hash(&h), undos(&h), field_text(&h, &name));

    for by_key in [true, false] {
        type_colour(&mut h, &name, "#c8141e");
        assert_eq!(drawn_in(&h, role).map(|c| c.0), Some([0xc8, 0x14, 0x1e, 255]), "the map shows it");
        // Ctrl Z is the field's own; the Undo button may be pressed with the field still focused
        // (by a screen reader).
        if by_key {
            press(&mut h, CMD, Key::Z);
        } else {
            h.state_mut().undo();
        }
        h.run_steps(3);
        until_committed(&mut h);
        assert_eq!((hash(&h), undos(&h)), (before, steps), "the edit before it stays (by key: {by_key})");
        assert_eq!(field_text(&h, &name), text, "the field has the old colour again");
        press(&mut h, Modifiers::NONE, Key::Tab);
        until_committed(&mut h);
        assert_eq!((hash(&h), undos(&h)), (before, steps), "and leaving it sends nothing");
    }

    m.answers.push("maps/colour.fmap");
    h.state_mut().save(false);
    crate::written(&mut h);
    type_colour(&mut h, &name, "#c8141e");
    press(&mut h, CMD, Key::S);
    crate::written(&mut h);
    until_committed(&mut h);
    assert_eq!((own(&h, id, role), undos(&h)), (Some([0xc8, 0x14, 0x1e, 255]), steps + 1));
    assert_eq!(h.state().save_text().0, "Saved");
    press(&mut h, Modifiers::NONE, Key::Tab);
    until_committed(&mut h);
    assert_eq!(undos(&h), steps + 1, "leaving the field sends it no second time");
    h.state_mut().close();
    h.run_steps(2);
    h.state_mut().open_path("maps/colour.fmap");
    h.run_steps(3);
    assert_eq!(own(&h, id, role), Some([0xc8, 0x14, 0x1e, 255]), "the file holds it");
}

/// A symbol recoloured, locked or deleted by something else while a colour is picked or typed for
/// it: the colour is dropped, which is said, and never sent.
#[test]
fn a_colour_is_dropped_and_said_when_its_symbol_is_changed_meanwhile() {
    for typed in [true, false] {
        for (tool, params) in [
            ("object.restyle", serde_json::json!({"colour": "#102030"})),
            ("object.set_locked", serde_json::json!({"locked": true})),
            ("object.delete", serde_json::json!({})),
        ] {
            let m = Machine::new();
            let mut h = m.editor();
            let (id, role, name) = one_symbol(&mut h);
            if typed {
                type_colour(&mut h, &name, "#c8141e");
            } else {
                pick(&mut h, &name);
            }
            let mut params = params;
            params["ids"] = serde_json::json!([id.raw()]);
            if tool == "object.restyle" {
                params["role"] = serde_json::json!(role.as_str());
            }
            let steps = undos(&h);
            h.state_mut().run(tool, params);
            h.step();
            assert!(h.state().said().unwrap_or_default().starts_with("The colour was put back"), "{tool}: {:?}", h.state().said());
            until_committed(&mut h);
            assert_eq!(undos(&h), steps + 1, "{tool}, typed {typed}");
            let after = hash(&h);
            press(&mut h, Modifiers::NONE, Key::Tab);
            h.run_steps(3);
            until_committed(&mut h);
            assert_eq!((hash(&h), undos(&h)), (after, steps + 1), "{tool}, typed {typed}: the colour is not sent later");
            assert!(h.query_by_role_and_label(Role::Slider, "Red").is_none());
        }
    }
}

/// A colour typed and not left yet, then the role's swatch: the typed colour is kept, and the picker
/// opens on it, so closing the picker untouched changes nothing more.
#[test]
fn the_picker_opened_from_a_field_being_typed_in_opens_on_the_typed_colour() {
    for by_mouse in [true, false] {
        let m = Machine::new();
        let mut h = m.editor();
        let (id, role, name) = one_symbol(&mut h);
        let steps = undos(&h);
        type_colour(&mut h, &name, "#c8141e");
        let typed = [0xc8, 0x14, 0x1e, 255];
        let swatch = format!("{name}: pick a colour");
        let swatch = h.get_by_label(&swatch);
        if by_mouse {
            let pos = swatch.rect().center();
            h.event(Event::PointerMoved(pos));
            h.step();
            for pressed in [true, false] {
                h.event(Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
                h.step();
            }
        } else {
            swatch.click_accesskit();
        }
        h.run_steps(3);
        until_committed(&mut h);
        assert_eq!((own(&h, id, role), undos(&h)), (Some(typed), steps + 1), "by mouse: {by_mouse}");
        let red = h.get_by_role_and_label(Role::Slider, "Red").accesskit_node().numeric_value();
        assert_eq!(red, Some(f64::from(typed[0])), "by mouse: {by_mouse}");
        assert_eq!(drawn_in(&h, role).map(|c| c.0), Some(typed), "by mouse: {by_mouse}");
        press(&mut h, Modifiers::NONE, Key::Enter);
        until_committed(&mut h);
        assert_eq!((own(&h, id, role), undos(&h)), (Some(typed), steps + 1), "by mouse: {by_mouse}");
    }
}

/// The colour roles symbol `id` paints.
fn roles_of(h: &Harness<'_, Editor>, id: fantasymapcraft_base::ObjectId) -> Vec<fantasymapcraft_derive::pack::Role> {
    use fantasymapcraft_derive::{Budget, CancelToken, NoProgress, Work};
    let s = h.state().session();
    let o = s.map().unwrap().object(id).unwrap();
    let Payload::Instance { choice, .. } = o.payload() else { panic!("not a symbol") };
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let roles = fantasymapcraft_derive::symbol_roles(s.packs(), s.look().unwrap(), s.map(), choice, &o.content().style, &mut work).unwrap().unwrap();
    roles.iter().map(|r| r.role).collect()
}

/// What the part of a mountain or a town that `role` paints is called.
fn role_label(role: fantasymapcraft_derive::pack::Role) -> String {
    use fantasymapcraft_derive::pack::Role;
    let name = match role {
        Role::Ground => "Rock",
        Role::Paper => "Walls",
        Role::Settlement => "Roofs",
        other => panic!("no word here for {other:?}"),
    };
    name.to_owned()
}

/// Symbols of two layers are recoloured together too: the picker opens and stays, whichever of them was made first.
#[test]
fn symbols_of_two_layers_are_recoloured_together() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let mut place = |core: &str, x: f64| {
        h.state_mut().run("symbol.place", serde_json::json!({"slot":"settlement.town","core":core,"x":x,"y":0}));
        until_committed(&mut h);
        h.state().session().map().unwrap().max_id().unwrap()
    };
    // The one made first lies in the layer above.
    let (above, below) = (place("world.places", 0.0), place("world.terrain", 300.0));
    let role = roles_of(&h, above)[0];
    let name = role_label(role);
    press(&mut h, Modifiers::NONE, Key::V);
    until_index(&mut h);
    click_map(&mut h, [0.0, 0.0], Modifiers::NONE);
    click_map(&mut h, [300.0, 0.0], Modifiers::SHIFT);
    click(&mut h, "Properties ›");
    h.run_steps(2);
    h.get_by_label(&format!("{name}: pick a colour")).click();
    h.run_steps(3);
    assert!(h.query_by_role_and_label(Role::Slider, "Red").is_some(), "the picker opens");
    type_colour(&mut h, &name, "#c8141e");
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert!(own(&h, above, role).is_some() && own(&h, above, role) == own(&h, below, role));
}

/// #786: several symbols are given one colour together, in one undo step, each that paints the
/// role and no other; their different colours are said, and a picker only opened changes none.
#[test]
fn several_symbols_are_recoloured_together_in_one_step() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let mut place = |slot: &str, x: f64| {
        h.state_mut().run("symbol.place", serde_json::json!({"slot":slot,"x":x,"y":0}));
        until_committed(&mut h);
        h.state().session().map().unwrap().max_id().unwrap()
    };
    let (a, b, peak) = (place("settlement.town", 0.0), place("settlement.town", 300.0), place("terrain.mountain", -300.0));
    let of_peak = roles_of(&h, peak);
    let role = *roles_of(&h, a).iter().find(|r| !of_peak.contains(r)).expect("a town paints a role a mountain does not");
    let name = role_label(role);
    h.state_mut().run("object.restyle", serde_json::json!({"ids":[b.raw()],"role":role.as_str(),"colour":"#102030"}));
    until_committed(&mut h);

    press(&mut h, Modifiers::NONE, Key::V);
    until_index(&mut h);
    for x in [0.0, 300.0, -300.0] {
        click_map(&mut h, [x, 0.0], if x == 0.0 { Modifiers::NONE } else { Modifiers::SHIFT });
    }
    assert_eq!(h.state().selection().len(), 3);
    click(&mut h, "Properties ›");
    let colours = |h: &Harness<'_, Editor>| [a, b, peak].map(|id| own(h, id, role));
    let (before, steps) = (colours(&h), undos(&h));
    assert!(description(&h, &name).starts_with("on 2 symbols, mixed"), "{}", description(&h, &name));
    assert_eq!(field_text(&h, &name).unwrap_or_default(), "", "no one colour is theirs");

    // Opened and closed, the picker gives them nothing.
    h.run_steps(2);
    h.get_by_label(&format!("{name}: pick a colour")).click();
    h.run_steps(3);
    tab_to(&mut h, "Done");
    press(&mut h, Modifiers::NONE, Key::Space);
    until_committed(&mut h);
    assert!(h.query_by_role_and_label(Role::Slider, "Red").is_none(), "Done closes it");
    assert_eq!((colours(&h), undos(&h)), (before, steps));

    // Typed: shown on both at once, kept together.
    type_colour(&mut h, &name, "#c8141e");
    let mut shown = h.state().drafts_drawn();
    shown.sort();
    assert_eq!(shown, vec![a, b], "the map shows it on each that paints the role");
    assert_eq!(undos(&h), steps);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    let red = Some([0xc8, 0x14, 0x1e, 255]);
    assert_eq!((colours(&h), undos(&h)), ([red, red, None], steps + 1));
    assert!(description(&h, &name).starts_with("on 2 symbols, a colour of their own"), "{}", description(&h, &name));
    h.state_mut().undo();
    until_committed(&mut h);
    h.run_steps(3);
    assert_eq!((colours(&h), undos(&h)), (before, steps), "one undo gives each its own back");

    // Picked by keyboard, then reset for all of them.
    pick(&mut h, &name);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    let picked = colours(&h);
    assert!(picked[0].is_some() && picked[0] == picked[1] && picked[2].is_none(), "{picked:?}");
    assert_eq!(undos(&h), steps + 1);
    h.get_by_label(&format!("Reset to the look: {name}")).click();
    h.run_steps(2);
    until_committed(&mut h);
    assert_eq!((colours(&h), undos(&h)), ([None; 3], steps + 2));
}

/// #786: more symbols than the map can show changing at once are told so, and still recoloured in
/// one step; a name among the symbols leaves no colours to change.
#[test]
fn many_symbols_are_recoloured_once_kept_and_a_name_among_them_is_said() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let at = |i: usize| [(i % 4) as f64 * 150.0 - 225.0, (i / 4) as f64 * 150.0 - 150.0];
    let ids: Vec<_> = (0..9).map(|i| place_at(&mut h, at(i)[0], at(i)[1], &format!("Peak {i}"))).collect();
    press(&mut h, Modifiers::NONE, Key::V);
    until_index(&mut h);
    for i in 0..ids.len() {
        click_map(&mut h, at(i), if i == 0 { Modifiers::NONE } else { Modifiers::SHIFT });
    }
    assert_eq!(h.state().selection().len(), ids.len());
    click(&mut h, "Properties ›");
    let (role, name) = first_role(&h, ids[0]);
    let steps = undos(&h);
    pick(&mut h, &name);
    assert!(h.query_by_label_contains("once it is kept").is_some(), "the picker says the map does not show it yet");
    assert!(h.state().drafts_drawn().is_empty());
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    let first = own(&h, ids[0], role);
    assert!(first.is_some() && ids.iter().all(|id| own(&h, *id, role) == first));
    assert_eq!(undos(&h), steps + 1);

    h.state_mut().run("label.add", serde_json::json!({"text":"Highwatch","style":"names.default","anchor":{"point":[0,320]}}));
    until_committed(&mut h);
    until_index(&mut h);
    click_map(&mut h, [0.0, 320.0], Modifiers::SHIFT);
    assert_eq!(h.state().selection().len(), ids.len() + 1);
    h.run_steps(2);
    // The name has no colours here: a colour goes to the others, and to how many is said.
    let colours = h.get_by_role_and_label(Role::Group, "Colours").accesskit_node();
    assert_eq!(colours.description().as_deref(), Some("For 9 of the 10 selected: symbols, roads and rivers."));
    click(&mut h, &format!("Reset to the look: {name}"));
    until_committed(&mut h);
    assert!(ids.iter().all(|id| own(&h, *id, role).is_none()), "{:?}", h.state().said());
    assert_eq!(undos(&h), steps + 3);
}

/// D272: a road's colours are in Properties by what they paint, and typing one recolours it in one step. A road and a
/// symbol together are changed together, by the names the map's colours have.
#[test]
fn a_road_is_recoloured_in_properties_alone_and_with_a_symbol() {
    use fantasymapcraft_derive::pack::Role as Paints;
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("route.draw", serde_json::json!({"class":"road","steps":[[-200, 0], [200, 0]]}));
    until_committed(&mut h);
    let peak = place_at(&mut h, 0.0, 250.0, "Peak");
    let road = h.state().session().map().unwrap().objects().iter().find(|o| matches!(o.payload(), Payload::Line(_))).unwrap().id();
    press(&mut h, Modifiers::NONE, Key::V);
    until_index(&mut h);
    click_map(&mut h, [120.0, 0.0], Modifiers::NONE);
    assert_eq!(h.state().selection(), vec![road]);
    click(&mut h, "Properties ›");
    assert!(h.query_by_role_and_label(Role::TextInput, "Surface").is_some());
    let steps = undos(&h);
    type_colour(&mut h, "Lines", "#1a2b3c");
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert_eq!(own(&h, road, Paints::Ink), Some([0x1a, 0x2b, 0x3c, 255]));
    assert_eq!(undos(&h), steps + 1);

    until_index(&mut h);
    click_map(&mut h, [0.0, 250.0], Modifiers::SHIFT);
    assert_eq!(h.state().selection().len(), 2);
    type_colour(&mut h, "Outline, Lines", "#405060");
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    for id in [road, peak] {
        assert_eq!(own(&h, id, Paints::Ink), Some([0x40, 0x50, 0x60, 255]));
    }
}

/// A swatch clicked in the picker is a choice, also of the very colour the look gives the symbol now: it becomes the symbol's own.
#[test]
fn a_swatch_of_the_looks_colour_makes_it_the_symbols_own() {
    let m = Machine::new();
    let mut h = m.editor();
    let (id, role, name) = one_symbol(&mut h);
    let look = h.state().session().map().unwrap().object(id).unwrap().content().style.clone();
    assert!(look.is_empty());
    // One of yours in the look's own colour.
    let shown = h.get_by_role_and_label(Role::TextInput, &name).accesskit_node().value().unwrap();
    h.state_mut().run("look.keep_colour", serde_json::json!({ "name": "Same", "colour": shown }));
    until_committed(&mut h);
    let steps = undos(&h);
    pick_nothing(&mut h, &name);
    until_committed(&mut h);
    assert_eq!(undos(&h), steps, "opened and closed, it changes nothing");
    h.get_by_label(&format!("{name}: pick a colour")).click();
    h.run_steps(3);
    h.get_by_label(&format!("Same, {shown}")).scroll_to_me();
    h.run_steps(2);
    click(&mut h, &format!("Same, {shown}"));
    h.get_by_label("Done").scroll_to_me();
    h.run_steps(2);
    click(&mut h, "Done");
    until_committed(&mut h);
    assert!(own(&h, id, role).is_some() && undos(&h) == steps + 1);
}

/// Opens the picker of `name` and closes it by Done.
fn pick_nothing(h: &mut Harness<'_, Editor>, name: &str) {
    h.get_by_label(&format!("{name}: pick a colour")).click();
    h.run_steps(3);
    tab_to(h, "Done");
    press(h, Modifiers::NONE, Key::Space);
}
