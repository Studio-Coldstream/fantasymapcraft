//! The Palette sheet (#787): the map's colours as swatches, each changed for the whole map and put
//! back, one undo step each, by pointer and by keyboard.
use egui::accesskit::Role;
use egui::{Event, Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use fantasymapcraft_ui_egui::Editor;

use crate::{CMD, Machine, click, focused_label, new_world, press, said, tab, tab_to, until_committed};

/// The map's own colours, as `role #rrggbb`.
fn own(h: &Harness<'_, Editor>) -> Vec<String> {
    let colours = &h.state().session().map().unwrap().look().overrides.colours;
    colours.iter().map(|c| format!("{} #{:02x}{:02x}{:02x}", c.role.as_str(), c.rgba[0], c.rgba[1], c.rgba[2])).collect()
}

fn type_hex(h: &mut Harness<'_, Editor>, name: &str, text: &str) {
    h.get_by_role_and_label(Role::TextInput, name).focus();
    h.run_steps(2);
    press(h, CMD, Key::A);
    h.event(Event::Text(text.into()));
    press(h, Modifiers::NONE, Key::Enter);
    until_committed(h);
}

#[test]
fn a_map_colour_is_typed_picked_and_reset_on_the_palette_sheet() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Paper");
    h.get_by_label_contains("Palette, tool").click();
    h.run_steps(2);
    let swatch = |h: &Harness<'_, Editor>, name: &str| {
        let node = h.get_all_by_role(Role::RadioButton).find(|n| n.accesskit_node().label().unwrap_or_default().starts_with(&format!("{name}, #")));
        node.unwrap_or_else(|| panic!("no {name}")).accesskit_node().label().unwrap_or_default()
    };
    let plain = swatch(&h, "Land");
    click(&mut h, &plain);

    type_hex(&mut h, "Land", "#12ab34");
    assert_eq!(own(&h), ["ground #12ab34"], "{}", said(&h));
    assert!(said(&h).contains("Land is now #12ab34") && h.query_by_label("Own colour").is_some(), "{}", said(&h));
    assert_eq!(swatch(&h, "Land"), "Land, #12ab34", "the swatch follows");
    type_hex(&mut h, "Land", "green");
    assert!(own(&h) == ["ground #12ab34"] && said(&h).contains("#rrggbb"), "a wrong value changes nothing and is said: {}", said(&h));

    // By keyboard: an arrow to the next colour, its picker, one channel moved, Escape, then Enter.
    h.get_by_label("Land, #12ab34").focus();
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    let sea = focused_label(&h).unwrap_or_default();
    assert!(sea.starts_with("Sea, "), "{sea}");
    for keep in [false, true] {
        tab_to(&mut h, "Change… the colour of Sea");
        press(&mut h, Modifiers::NONE, Key::Enter);
        h.run_steps(2);
        press(&mut h, Modifiers::NONE, Key::ArrowLeft);
        assert_eq!(own(&h).len(), 1, "nothing is kept while picking");
        press(&mut h, Modifiers::NONE, if keep { Key::Enter } else { Key::Escape });
        until_committed(&mut h);
        h.run_steps(2);
        assert_eq!(own(&h).iter().any(|c| c.starts_with("sea ")), keep, "{} {:?}", said(&h), own(&h));
        assert_eq!(focused_label(&h).as_deref(), Some("Change… the colour of Sea"), "{keep}");
    }

    // A colour still being picked is kept when the sheet is left; undo takes each back alone.
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(2);
    let before = own(&h);
    press(&mut h, Modifiers::NONE, Key::ArrowLeft);
    click(&mut h, "Close");
    until_committed(&mut h);
    assert!(own(&h) != before && own(&h).len() == 2, "{:?}", own(&h));
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_eq!(own(&h), before);

    h.get_by_label_contains("Palette, tool").click();
    h.run_steps(2);
    // The sheet opens at its first colour, which has the keyboard; this one is further down.
    h.get_by_label("Reset to the look: Sea").focus();
    h.run_steps(2);
    click(&mut h, "Reset to the look: Sea");
    until_committed(&mut h);
    assert_eq!(own(&h), ["ground #12ab34"]);
    h.get_by_label("Reset all colours to the look").focus();
    h.run_steps(2);
    click(&mut h, "Reset all colours to the look");
    until_committed(&mut h);
    assert!(own(&h).is_empty() && swatch(&h, "Land") == plain, "{}", said(&h));
}

/// What is done with the chosen colour is in sight in a small window too, whichever colour that is.
#[test]
fn what_is_done_with_the_chosen_colour_is_in_sight_in_a_small_window() {
    let mut m = Machine::new();
    m.size = egui::Vec2::new(900.0, 700.0);
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Paper");
    h.get_by_label_contains("Palette, tool").click();
    h.run_steps(3);
    let panel = h.get_by_role(Role::Splitter).rect();
    h.get_by_label_contains("Land, #").click();
    h.run_steps(2);
    let change = h.get_by_label("Change… the colour of Land").rect();
    assert!(change.top() > panel.center().y && change.bottom() <= panel.bottom(), "{change:?} in {panel:?}");
}

/// Your colours as `name #rrggbb`.
fn yours(h: &Harness<'_, Editor>) -> Vec<String> {
    let map = h.state().session().map().unwrap();
    map.settings().own_colours().iter().map(|c| format!("{} #{:02x}{:02x}{:02x}", c.name, c.rgb[0], c.rgb[1], c.rgb[2])).collect()
}

/// Presses the control `label` by keyboard, wherever the sheet has scrolled it.
fn press_on(h: &mut Harness<'_, Editor>, label: &str) {
    h.get_by_label(label).focus();
    h.run_steps(2);
    press(h, Modifiers::NONE, Key::Space);
    h.run_steps(2);
}

/// The ink of every placed symbol of the map that has its own.
fn inks(h: &Harness<'_, Editor>) -> Vec<[u8; 4]> {
    let map = h.state().session().map().unwrap();
    map.objects().iter().flat_map(|o| o.content().style.colours.iter().filter(|c| c.role.as_str() == "ink").map(|c| c.rgba)).collect()
}

/// #787 (D251): a colour of the mix is kept as one of yours, renamed, changed (asking whether what
/// is painted in it follows, each time) and removed, each one undo step, by keyboard and pointer.
#[test]
fn a_colour_of_your_own_is_kept_renamed_changed_and_removed() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("symbol.place", serde_json::json!({"slot":"terrain.mountain","x":0,"y":0,"seed":1}));
    h.run_steps(2);
    let id = h.state().session().map().unwrap().objects().iter().next().unwrap().id().raw();
    tab(&mut h, "Paper");
    h.get_by_label_contains("Palette, tool").click();
    h.run_steps(2);
    assert!(h.query_by_label_contains("None yet").is_some(), "an empty group says how to fill it");
    press_on(&mut h, "Moss, #6d7c49");
    press_on(&mut h, "Save to my colours: Moss");
    until_committed(&mut h);
    assert_eq!(yours(&h), ["Moss #6d7c49"], "{}", said(&h));
    h.run_steps(3);
    assert_eq!(focused_label(&h).as_deref(), Some("Moss, #6d7c49"), "the kept colour takes the keyboard");
    // Kept twice, it takes a name of its own: the mix's Moss is the last of the two.
    h.get_all_by_label("Moss, #6d7c49").last().unwrap().focus();
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Space);
    h.run_steps(2);
    press_on(&mut h, "Save to my colours: Moss");
    until_committed(&mut h);
    assert_eq!(yours(&h), ["Moss #6d7c49", "Moss 2 #6d7c49"], "{}", said(&h));
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);

    // Yours come before the mix.
    h.get_all_by_label("Moss, #6d7c49").next().unwrap().focus();
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Space);
    h.run_steps(2);
    type_hex(&mut h, "Name", "Lichen");
    assert_eq!(yours(&h), ["Lichen #6d7c49"], "{}", said(&h));

    // Something painted in it: changing it asks, and each answer does what it says.
    h.state_mut().run("object.restyle", serde_json::json!({"ids":[id],"role":"ink","colour":"#6d7c49"}));
    h.run_steps(2);
    type_hex(&mut h, "Lichen", "#123456");
    assert_eq!(yours(&h), ["Lichen #6d7c49"], "nothing changes before the answer");
    assert_eq!(focused_label(&h).as_deref(), Some("Repaint it"), "the question has the keyboard: {}", said(&h));
    assert!(said(&h).contains("1 thing is painted") && said(&h).contains("“Lichen”"), "a single painted object and the unchanged colour name: {}", said(&h));
    press(&mut h, Modifiers::NONE, Key::Escape);
    h.run_steps(2);
    assert_eq!(yours(&h), ["Lichen #6d7c49"], "Escape changes nothing");
    for (answer, ink) in [("Leave it as it is", [0x6d, 0x7c, 0x49, 255]), ("Repaint it", [0x12, 0x34, 0x56, 255])] {
        type_hex(&mut h, "Lichen", "#123456");
        press_on(&mut h, answer);
        until_committed(&mut h);
        assert_eq!((yours(&h), inks(&h)), (vec!["Lichen #123456".to_owned()], vec![ink]), "{answer}: {}", said(&h));
        press(&mut h, CMD, Key::Z);
        until_committed(&mut h);
        assert_eq!((yours(&h), inks(&h)), (vec!["Lichen #6d7c49".to_owned()], vec![[0x6d, 0x7c, 0x49, 255]]), "one undo step");
    }

    press_on(&mut h, "Remove Lichen from your colours");
    until_committed(&mut h);
    h.run_steps(3);
    assert!(focused_label(&h).is_some_and(|l| l.starts_with("Brick, #")), "the mix takes the keyboard: {:?}", focused_label(&h));
    assert!(yours(&h).is_empty() && inks(&h) == [[0x6d, 0x7c, 0x49, 255]], "what is painted keeps a removed colour");
}

/// #787 (D251 3a): with a symbol in hand, the context bar's Colour menu chooses the colour what is
/// placed next is painted in, from yours and the mix; the look's colours again by the menu.
#[test]
fn a_colour_chosen_in_the_bar_paints_what_is_placed_next() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    crate::tab(&mut h, "Terrain");
    click(&mut h, "Symbols, tool");
    h.get_all_by_role(Role::ListBoxOption).find(|n| n.accesskit_node().label().unwrap_or_default().starts_with("Mountain,")).unwrap().click();
    h.run_steps(2);
    let painted = |h: &Harness<'_, Editor>| -> Vec<Vec<[u8; 4]>> {
        let map = h.state().session().map().unwrap();
        map.objects().iter().map(|o| o.content().style.colours.iter().map(|c| c.rgba).collect()).collect()
    };
    let place = |h: &mut Harness<'_, Editor>, x: f64| {
        let at = h.state().screen_of([x, 0.0]);
        crate::click_at(h, at);
        until_committed(h);
    };
    for (choice, x) in [(Some("Moss, #6d7c49"), -40.0), (None, 40.0)] {
        h.get_by_label_contains("is painted in it").click();
        h.run_steps(2);
        click(&mut h, choice.unwrap_or("The look's colours"));
        assert!(said(&h).contains("place next"), "{}", said(&h));
        place(&mut h, x);
    }
    let painted = painted(&h);
    assert!(
        painted.len() == 2 && painted[0].contains(&[0x6d, 0x7c, 0x49, 255]) && painted[1].is_empty(),
        "the first in Moss, the second in the look's: {painted:?}"
    );
}
