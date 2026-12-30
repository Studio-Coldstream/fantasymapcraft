//! A size chosen before placing: for the brush, the fill, the symbol in hand and the next name, kept for the next ones; the
//! map's own scale and what is there already stay as they are.

use egui::accesskit::Role;
use fantasymapcraft_doc::object::SCALE_ONE;
use fantasymapcraft_doc::{Map, Payload};

use super::*;

fn land(h: &mut Harness<'_, Editor>) {
    h.state_mut().run("land.fill_polygon", serde_json::json!({"rings": [[[-950, -700], [950, -700], [950, 700], [-950, 700]]]}));
    until_committed(h);
}

/// The sizes of the map's symbols, as factors, each once.
fn sizes(map: &Map) -> BTreeSet<String> {
    let of = |o: &fantasymapcraft_doc::Object| match o.payload() {
        Payload::Instance { xform, .. } => Some(format!("{:.2}", f64::from(xform.scale) / f64::from(SCALE_ONE))),
        _ => None,
    };
    map.objects().iter().filter_map(|o| of(o)).collect()
}

fn made(h: &Harness<'_, Editor>) -> BTreeSet<String> {
    sizes(h.state().session().map().unwrap())
}

/// Types `percent` into the number called `name`: on the bar where it has room, else in the tool's settings in Properties.
fn choose(h: &mut Harness<'_, Editor>, name: &str, percent: &str) {
    if h.query_by_role_and_label(Role::SpinButton, name).is_none() {
        click(h, "Properties ›");
    }
    h.get_by_role_and_label(Role::SpinButton, name).focus();
    h.run_steps(2);
    press(h, CMD, Key::A);
    h.event(Event::Text(percent.into()));
    press(h, Modifiers::NONE, Key::Enter);
    h.run_steps(2);
}

/// The most the number called `name` takes.
fn most(h: &Harness<'_, Editor>, name: &str) -> f64 {
    h.get_by_role_and_label(Role::SpinButton, name).accesskit_node().data().max_numeric_value().unwrap()
}

fn undo(h: &mut Harness<'_, Editor>) {
    h.state_mut().undo();
    until_committed(h);
}

#[test]
fn brushes_fills_and_symbols_in_hand_are_sized_before_they_are_placed() {
    let mut m = Machine::new();
    m.size = egui::Vec2::new(1600.0, 900.0);
    let mut h = m.editor();
    new_world(&mut h);
    land(&mut h);
    let scale = h.state().session().map().unwrap().settings().symbol_scale();
    tab(&mut h, "Terrain");
    click(&mut h, "Forests brush, tool");
    choose(&mut h, "Symbol size", "50");
    assert!(said(&h).contains("50 %"), "{}", said(&h));
    drag_map(&mut h, &[[-300.0, 0.0], [0.0, 20.0], [300.0, 0.0]], Modifiers::NONE);
    until_committed(&mut h);
    assert_eq!(made(&h), ["0.50".to_owned()].into(), "{}", said(&h));
    undo(&mut h);

    // Another brush has its own; the first keeps the one it was given.
    click(&mut h, "Mountains brush, tool");
    drag_map(&mut h, &[[-300.0, 0.0], [300.0, 0.0]], Modifiers::NONE);
    until_committed(&mut h);
    assert_eq!(made(&h), ["1.00".to_owned()].into());
    undo(&mut h);
    click(&mut h, "Forests brush, tool");
    drag_map(&mut h, &[[-300.0, 0.0], [300.0, 0.0]], Modifiers::NONE);
    until_committed(&mut h);
    assert_eq!(made(&h), ["0.50".to_owned()].into(), "kept for the next ones");
    undo(&mut h);

    // A symbol in hand is shown as large as it will be, and placed so.
    click(&mut h, "Symbols, tool");
    crate::fill::click_symbol(&mut h, "Mountain,");
    hover_map(&mut h, [0.0, 0.0]);
    let wide = |h: &Harness<'_, Editor>| h.state().symbol_ghost().map(|g| g.covers.max().x - g.covers.min().x).unwrap();
    let full = wide(&h);
    choose(&mut h, "Symbol size", "50");
    hover_map(&mut h, [10.0, 0.0]);
    assert!(wide(&h) * 3 < full * 2, "{} of {full}", wide(&h));
    click_map(&mut h, [0.0, 0.0], Modifiers::NONE);
    until_committed(&mut h);
    assert_eq!(made(&h), ["0.50".to_owned()].into(), "{}", said(&h));
    undo(&mut h);

    click(&mut h, "Fill with symbols, tool");
    crate::fill::click_symbol(&mut h, "Conifer,");
    choose(&mut h, "Symbol size", "60");
    drag_map(&mut h, &[[-300.0, -300.0], [300.0, -300.0], [300.0, 300.0], [-300.0, 300.0]], Modifiers::NONE);
    until_committed(&mut h);
    assert_eq!(made(&h), ["0.60".to_owned()].into(), "{}", said(&h));
    assert_eq!(h.state().session().map().unwrap().settings().symbol_scale(), scale, "the map's scale is not touched");
}

/// The next name takes the size chosen beside its style; until one is, it is as much smaller than its style as the map's symbols
/// are than a new map's.
#[test]
fn the_next_names_size_is_chosen_and_begins_with_the_symbols() {
    let mut m = Machine::new();
    m.size = egui::Vec2::new(1600.0, 900.0);
    let mut h = m.editor();
    new_world(&mut h);
    land(&mut h);
    tab(&mut h, "Names");
    click(&mut h, "Name, tool");
    let name = |h: &mut Harness<'_, Editor>, y: f64| -> f64 {
        click_map(h, [0.0, y], Modifiers::NONE);
        h.event(Event::Text("Popehaven".into()));
        h.run_steps(2);
        press(h, Modifiers::NONE, Key::Enter);
        until_committed(h);
        let map = h.state().session().map().unwrap();
        match map.object(map.max_id().unwrap()).unwrap().payload() {
            Payload::Label(l) => l.overrides.size_scale.unwrap_or(1.0),
            _ => panic!("no name was made: {}", said(h)),
        }
    };
    assert_eq!(name(&mut h, -300.0), 1.0, "its style's on a map as it is made");
    let symbols = h.state().session().map().unwrap().settings().symbol_scale();
    h.state_mut().run("map.set_scale", serde_json::json!({ "symbol_scale": symbols / 2.0 }));
    until_committed(&mut h);
    assert_eq!(name(&mut h, -100.0), 0.5, "beside symbols half as large");
    choose(&mut h, "Size", "80");
    assert_eq!(name(&mut h, 100.0), 0.8, "{}", said(&h));
    assert_eq!(name(&mut h, 300.0), 0.8, "kept for the next");
}

/// The bar has the same numbers in every window, on another row where one is full: the size beside a name's style, and of what is
/// sprayed or filled with, which has its density with a slider too.
#[test]
fn the_bar_has_the_sizes_and_densities_in_every_window() {
    for width in [900.0, 1280.0, 1440.0, 1600.0, 2200.0] {
        let mut m = Machine::new();
        m.size = egui::Vec2::new(width, 900.0);
        let mut h = m.editor();
        new_world(&mut h);
        for (layer, tool, name) in [
            ("Terrain", "Forests brush, tool", "Symbol size"),
            ("Terrain", "Mountains brush, tool", "Symbol size"),
            ("Terrain", "Fill with symbols, tool", "Symbol size"),
            ("Names", "Name, tool", "Size"),
        ] {
            tab(&mut h, layer);
            click(&mut h, tool);
            assert!(h.query_by_role_and_label(Role::SpinButton, name).is_some(), "{tool} at {width}");
            if layer == "Terrain" {
                let slider = h.query_by_role_and_label(Role::Slider, "Density").unwrap_or_else(|| panic!("{tool} at {width}: a density"));
                assert!(slider.accesskit_node().value().is_some_and(|v| v.ends_with('%')), "{tool} at {width}: its value is told");
            }
        }
    }
}

#[test]
fn size_changes_the_name_still_being_typed() {
    let mut m = Machine::new();
    m.size = egui::Vec2::new(1600.0, 900.0);
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Names");
    click(&mut h, "Name, tool");
    click_map(&mut h, [0.0, 0.0], Modifiers::NONE);
    h.event(Event::Text("Brightwater".into()));
    h.run_steps(2);
    choose(&mut h, "Size", "80");
    assert_eq!(h.state().label_draft(), Some("Brightwater"), "Size edits this draft");
    assert!(super::labels::labels(&h).is_empty(), "the draft is not committed by Size");
    h.run_steps(2);
    assert_eq!(focused_label(&h).as_deref(), Some("Name"), "the size set, typing goes on");
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    let map = h.state().session().map().unwrap();
    let id = super::labels::labels(&h)[0].0;
    let Payload::Label(label) = map.object(id).unwrap().payload() else { panic!("not a label") };
    assert!(label.overrides.size_scale.is_some_and(|size| size < 1.0), "the chosen size belongs to this name");
}

/// By keyboard alone: from the name being typed to its bar, where it is set, and back to typing it.
#[test]
fn f6_goes_from_the_name_being_typed_to_its_bar_and_back() {
    let mut m = Machine::new();
    m.size = egui::Vec2::new(1600.0, 900.0);
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Names");
    click(&mut h, "Name, tool");
    press(&mut h, Modifiers::NONE, Key::Space);
    h.event(Event::Text("Bright".into()));
    h.run_steps(2);
    press(&mut h, Modifiers::SHIFT, Key::F6);
    h.run_steps(2);
    assert!(focused_label(&h).is_some_and(|l| l.ends_with(", style")), "{:?}", focused_label(&h));
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    assert_eq!(h.state().label_draft(), Some("Bright"), "the style is this name's: {}", said(&h));
    press(&mut h, Modifiers::NONE, Key::F6);
    h.run_steps(2);
    assert_eq!(focused_label(&h).as_deref(), Some("Name"));
    h.event(Event::Text("water".into()));
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    let map = h.state().session().map().unwrap();
    let id = super::labels::labels(&h)[0].0;
    let Payload::Label(label) = map.object(id).unwrap().payload() else { panic!("not a label") };
    assert_eq!(label.text, "Brightwater");
    assert_ne!(label.style.as_str(), "names.default", "the style chosen meanwhile");
}

/// N235 changes only the editor's next note, leaving stored lettering and room numbers alone.
#[test]
fn a_new_battle_note_is_about_half_a_cell_high_without_resizing_stored_text() {
    let mut m = Machine::new();
    m.fonts = fantasymapcraft_tools::host_fonts();
    let mut h = m.editor();
    press(&mut h, CMD, Key::N);
    click(&mut h, "Battle");
    click(&mut h, "Start");
    set_up(&mut h);
    for (text, style, x) in [("Old note", "rooms.note", -100.0), ("1", "rooms.number", 100.0)] {
        h.state_mut().run("label.add", serde_json::json!({"text": text, "style": style, "anchor": {"point": [x, 0.0]}}));
        until_committed(&mut h);
    }
    let map = h.state().session().map().unwrap();
    let old: Vec<_> = map.objects().iter().filter(|o| matches!(o.payload(), Payload::Label(_))).cloned().collect();
    let look = map.look().clone();
    let cell = map.cell_side() as f64 / 1024.0;
    tab(&mut h, "Notes");
    click(&mut h, "Note, tool");
    let centre = super::labels::centre(&h);
    click_map(&mut h, centre, Modifiers::NONE);
    h.event(Event::Text("MMMM".into()));
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    let map = h.state().session().map().unwrap();
    let id = map.objects().iter().find(|o| matches!(o.payload(), Payload::Label(l) if l.text == "MMMM")).unwrap().id();
    let ink = super::labels::ink_box(&h, id);
    let height = ink[3] - ink[1];
    assert!(height > cell * 0.3 && height < cell * 0.6, "new note ink {height} should be about half a cell ({cell})");
    assert_eq!(map.look(), &look, "the stored style is unchanged");
    for object in old {
        assert_eq!(map.object(object.id()), Some(&object), "existing notes and room numbers stay unchanged");
    }
}

#[test]
fn first_hour_malformed_or_out_of_range_size_keeps_the_previous_value() {
    let mut m = Machine::new();
    m.size = egui::vec2(1600.0, 900.0);
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Names");
    click(&mut h, "Name, tool");
    choose(&mut h, "Size", "80");
    let before = h.get_by_role_and_label(Role::SpinButton, "Size").accesskit_node().numeric_value();
    for invalid in ["-50", "5x0", "500", "0", "NaN", "80%%"] {
        choose(&mut h, "Size", invalid);
        assert_eq!(h.get_by_role_and_label(Role::SpinButton, "Size").accesskit_node().numeric_value(), before, "{invalid} must not turn into a different size");
    }
}

/// On a map whose symbols were made small, as on one from before new maps had the size they have, the next symbol can be made as large as on a
/// new map and larger still, and what that takes is told in the settings and as a size is chosen; with symbols as large as on a new map the sizes are
/// as ever.
#[test]
fn on_a_map_of_small_symbols_the_next_can_be_as_large_as_on_a_new_one() {
    let mut m = Machine::new();
    m.size = egui::Vec2::new(1600.0, 900.0);
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Terrain");
    let wide = |h: &mut Harness<'_, Editor>| {
        h.run_steps(3);
        if h.query_all_by_role(Role::ListBoxOption).next().is_none() {
            click(h, "Symbols, tool");
            h.run_steps(3);
        }
        crate::fill::click_symbol(h, "Mountain,");
        hover_map(h, [0.0, 0.0]);
        h.state().symbol_ghost().map(|g| g.covers.max().x - g.covers.min().x).unwrap()
    };
    let small = "Symbols on this map are small.";
    let told = |h: &Harness<'_, Editor>| h.query_all_by_label_contains(small).next().is_some();
    let new = wide(&mut h);
    choose(&mut h, "Symbol size", "100");
    let ordinary = most(&h, "Symbol size");
    assert!(!told(&h) && !said(&h).contains(small), "{}", said(&h));

    h.state_mut().run("map.set_scale", serde_json::json!({ "symbol_scale": 1.0 }));
    until_committed(&mut h);
    let usual = h.state().session().map().unwrap().usual_symbol_scale() * 100.0;
    // Four times as large would be past the 64 times that a symbol is placed at.
    assert!(usual > ordinary && most(&h, "Symbol size") > 2.0 * usual, "{usual} of {}", most(&h, "Symbol size"));
    choose(&mut h, "Symbol size", "150");
    assert!(said(&h).contains(&format!("{usual:.0} % is as large as on a new one")), "{}", said(&h));
    choose(&mut h, "Symbol size", &format!("{usual:.0}"));
    assert!(!said(&h).contains(small), "it is no longer: {}", said(&h));
    let now = wide(&mut h);
    assert!((now - new).abs() * 100 < new, "{now} as {new}");
    click_map(&mut h, [0.0, 0.0], Modifiers::NONE);
    until_committed(&mut h);
    assert_eq!(made(&h), [format!("{:.2}", usual / 100.0)].into(), "{}", said(&h));
    // A brush too, in one stroke, and its settings tell of it.
    click(&mut h, "Properties ›");
    click(&mut h, "Mountains brush, tool");
    h.run_steps(2);
    assert!(told(&h), "in its settings");
    undo(&mut h);

    h.state_mut().run("map.set_scale", serde_json::json!({ "symbol_scale": usual / 100.0 }));
    until_committed(&mut h);
    click(&mut h, "Symbols, tool");
    assert!((wide(&mut h) - new).abs() * 100 < new, "the large size is not taken along to where it is none");
    assert_eq!(most(&h, "Symbol size"), ordinary);
}
