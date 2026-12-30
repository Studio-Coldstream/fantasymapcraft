//! Command search (Ctrl K and the title bar's Search button; R5 V2g):
//! - Ctrl K finds a label by part of its name, previews it on the status line ("shown, not
//!   selected"), and Enter selects it, centres it in view and closes the popup;
//! - Escape closes the popup, returns real egui focus to where it was and changes nothing;
//! - tools and library symbols are taken in hand by name;
//! - commands open their forms and "All commands" stays last in Commands;
//! - a second word narrows in any order, and a name nothing has says so;
//! - after a rename the new name is found and the old is not;
//! - locked or hidden layers' objects are still found and state their lock/visibility;
//! - Tab/Shift+Tab jump between groups, arrows move across groups, and mouse hover does not move
//!   the keyboard choice.

use egui::accesskit::Role;
use egui::{Event, Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use fantasymapcraft_base::ObjectId;
use fantasymapcraft_doc::Payload;
use fantasymapcraft_ui_egui::Editor;
use fantasymapcraft_ui_egui::canvas::brush::Brush;
use serde_json::json;

use crate::{CMD, Machine, click, focused_label, new_world, press, tab, until_committed};

fn map_hash(h: &Harness<'_, Editor>) -> fantasymapcraft_doc::SemanticHash {
    h.state().session().map().unwrap().semantic_hash()
}

fn add_label(h: &mut Harness<'_, Editor>, text: &str, at: [f64; 2]) -> ObjectId {
    h.state_mut().run("label.add", json!({ "text": text, "style": "names.default", "anchor": { "point": at } }));
    until_committed(h);
    let map = h.state().session().map().unwrap();
    map.objects().iter().find(|o| matches!(o.payload(), Payload::Label(l) if l.text == text)).expect("added label on map").id()
}

fn type_search(h: &mut Harness<'_, Editor>, text: &str) {
    h.event(Event::Text(text.into()));
    h.run_steps(3);
}

fn search_options(h: &Harness<'_, Editor>) -> Vec<(String, bool)> {
    h.query_all_by_role(Role::ListBoxOption)
        .map(|n| (n.accesskit_node().label().unwrap_or_default().to_owned(), n.accesskit_node().is_selected() == Some(true)))
        .collect()
}

fn search_open(h: &Harness<'_, Editor>) -> bool {
    h.query_by_role_and_label(Role::Dialog, "Search").is_some()
}

/// A tool renamed (D284) is found by its new name and by the one it had.
#[test]
fn a_renamed_tool_is_found_by_its_old_name() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    press(&mut h, CMD, Key::K);
    for (old, new) in [
        ("dress", "Decorate"),
        ("find room", "Tidy names"),
        ("river", "River by points"),
        ("river brush", "Paint river"),
        ("label", "Name"),
        ("land polygon", "Land by points"),
        ("biome", "Ground colour brush"),
    ] {
        for typed in [old, new] {
            press(&mut h, CMD, Key::A);
            type_search(&mut h, typed);
            let found = search_options(&h);
            assert!(found.iter().any(|(name, _)| name.starts_with(new)), "{typed:?} finds {new}: {found:?}");
        }
    }
}

/// A tool found from another tab is taken on its own, by the keyboard alone, on every kind of map; one that the tab in hand has too is taken
/// there.
#[test]
fn a_tool_is_taken_on_the_tab_it_belongs_to() {
    let world: &[[&str; 4]] = &[
        ["Land", "river by points", "Water", "River by points: "],
        ["Water", "road", "Places", "Road: "],
        ["Water", "land polygon", "Land", "Land by points: "],
        ["Water", "outline to land", "Land", "Outline to land: "],
        ["Land", "realm", "Realms", "Realm: "],
        ["Land", "fill with", "Terrain", "Fill with symbols: "],
        ["Land", "name", "Names", ""],
        ["Terrain", "decorate", "Land", ""],
    ];
    let city: &[[&str; 4]] = &[
        ["Names", "street", "Streets", "Street: "],
        ["Names", "houses", "Buildings", "Houses: "],
        ["Streets", "houses", "Streets", "Houses: "],
        ["Names", "area", "Ground", "Area: "],
        ["Names", "river by points", "Water", "River by points: "],
        ["Streets", "name", "Names", ""],
    ];
    let battle: &[[&str; 4]] = &[
        ["Props", "room", "Walls", "Room: "],
        ["Floors", "room", "Floors", "Room: "],
        ["Floors", "door", "Walls", "Door or window: "],
        ["Props", "join", "Walls", "Join: "],
        ["Props", "cave", "Ground", "Cave: "],
        ["Trees", "fill with", "Trees", "Fill with symbols: "],
        ["Ground", "note", "Notes", ""],
    ];
    for (kind, tools) in [("World", world), ("City", city), ("Battle", battle)] {
        let m = Machine::new();
        let mut h = m.editor();
        press(&mut h, CMD, Key::N);
        click(&mut h, kind);
        click(&mut h, "Start");
        crate::set_up(&mut h);
        for &[from, typed, to, hint] in tools {
            tab(&mut h, from);
            press(&mut h, CMD, Key::K);
            type_search(&mut h, typed);
            press(&mut h, Modifiers::NONE, Key::Enter);
            h.run_steps(3);
            let marked = |tab: &str| h.get_by_label_contains(&format!("{tab}, layer ")).accesskit_node().toggled() == Some(egui::accesskit::Toggled::True);
            let said = h.state().said().unwrap_or_default();
            assert!(marked(to) && (from == to || !marked(from)) && said.contains(hint), "{kind}, {typed} from {from}: {said}");
            press(&mut h, Modifiers::NONE, Key::Escape);
            h.run_steps(2);
        }
    }
}

/// Ctrl K, type part of a label's name, Enter: the label is selected and centred in view, and
/// the popup closes. While highlighted before Enter, the status line says "shown, not selected".
#[test]
fn ctrl_k_finds_a_label_selects_and_centres_it_and_closes_the_popup() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let target = [320.0, 260.0];
    let id = add_label(&mut h, "Silverpeak", target);

    // Zoom in so the target point starts away from the canvas centre.
    for _ in 0..4 {
        click(&mut h, "+, zoom in");
    }
    let canvas_rect = h.get_by_label_contains("Map canvas").rect();
    let before_dist = (h.state().screen_of(target) - canvas_rect.center()).length();

    press(&mut h, CMD, Key::K);
    assert!(search_open(&h), "Ctrl K opens the command search popup");
    assert!(
        h.query_by(|n| n.is_focused()).is_some_and(|n| n.accesskit_node().role() == Role::TextInput),
        "opening gives real egui focus to the search text field"
    );

    type_search(&mut h, "silver");
    let opts = search_options(&h);
    assert!(opts.iter().any(|(l, sel)| l.starts_with("Silverpeak") && *sel), "Silverpeak is the selected option: {opts:?}");
    assert!(h.query_by_label_contains("shown, not selected").is_some(), "status line previews the current object without selecting it");
    assert!(h.state().selection().is_empty(), "previewing does not select the object");

    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(!search_open(&h), "Enter closes the popup");
    assert_eq!(h.state().selection(), vec![id], "Enter selects the found label");
    let after = h.state().screen_of(target);
    let after_dist = (after - canvas_rect.center()).length();
    assert!(canvas_rect.contains(after), "the found label is in view at {after:?} inside {canvas_rect:?}");
    assert!(after_dist < before_dist && after_dist < canvas_rect.height() / 4.0, "the view centred on the label: before {before_dist}, after {after_dist}");
}

/// Escape closes the popup, returns real egui focus to the widget that had it before Ctrl K, and
/// leaves the map and selection unchanged.
#[test]
fn escape_returns_focus_and_changes_nothing() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    add_label(&mut h, "Harrowmere", [80.0, 80.0]);
    tab(&mut h, "Water");
    let before_focus = focused_label(&h).expect("Water tab focused before Ctrl K");
    let before_hash = map_hash(&h);
    let before_sel = h.state().selection();

    press(&mut h, CMD, Key::K);
    assert!(search_open(&h));
    type_search(&mut h, "harrow");
    press(&mut h, Modifiers::NONE, Key::Escape);

    assert!(!search_open(&h), "Escape closes the popup");
    assert_eq!(focused_label(&h), Some(before_focus), "Escape returns real egui focus to where it was");
    assert_eq!(map_hash(&h), before_hash, "Escape changes nothing on the map");
    assert_eq!(h.state().selection(), before_sel, "Escape leaves the selection unchanged");
    assert!(h.query_by_label_contains("shown, not selected").is_none(), "preview clears on close");
}

/// Typing a tool's name and pressing Enter takes that tool in hand; typing a symbol's tag/name
/// from Library arms that symbol.
#[test]
fn a_tool_and_a_library_item_are_taken_by_name() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);

    press(&mut h, CMD, Key::K);
    type_search(&mut h, "land br");
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(!search_open(&h));
    assert_eq!(h.state().brush(), Some(Brush::Land), "Land brush taken in hand by name");

    press(&mut h, CMD, Key::K);
    type_search(&mut h, "castle");
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(!search_open(&h));
    assert_eq!(h.state().armed_symbol(), Some("landmark.castle"), "Library symbol armed by name");

    press(&mut h, CMD, Key::K);
    type_search(&mut h, "realms");
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(!search_open(&h));
    assert!(
        h.query_all_by_role(Role::Tab).any(|n| n.accesskit_node().label().is_some_and(|l| l.starts_with("Realms"))
            && (n.accesskit_node().is_selected() == Some(true) || n.accesskit_node().toggled() == Some(egui::accesskit::Toggled::True))),
        "Realms layer tab activated by name; said: {:?}",
        h.state().said()
    );
}

/// Typing a command's name opens its form; "All commands" is always the last command and opens
/// the All commands sheet.
#[test]
fn a_command_by_name_opens_its_form_and_all_commands_is_last() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);

    press(&mut h, CMD, Key::K);
    type_search(&mut h, "opacity");
    let opts = search_options(&h);
    let cmd_opts: Vec<&str> = opts.iter().filter(|(l, _)| l.ends_with(", Commands")).map(|(l, _)| l.as_str()).collect();
    assert!(cmd_opts.first().is_some_and(|l| l.starts_with("Set layer opacity")), "opacity matches Set layer opacity: {cmd_opts:?}");
    assert!(cmd_opts.last().is_some_and(|l| l.starts_with("All commands")), "All commands is always last in Commands: {cmd_opts:?}");

    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(!search_open(&h));
    assert!(h.query_by_label("Set layer opacity").is_some(), "command sheet opened for Set layer opacity");
    assert!(h.query_by_label("Run").is_some(), "command form shows Run button");
}

/// A second typed word narrows matches regardless of word order; a query matching nothing says so
/// in the popup and through the live region.
#[test]
fn a_second_word_narrows_and_an_unknown_name_says_so() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    add_label(&mut h, "Old Ironhold", [40.0, 40.0]);
    add_label(&mut h, "New Ironhold", [80.0, 40.0]);

    press(&mut h, CMD, Key::K);
    type_search(&mut h, "ironhold");
    let both = search_options(&h);
    assert!(both.iter().any(|(l, _)| l.starts_with("Old Ironhold")), "{both:?}");
    assert!(both.iter().any(|(l, _)| l.starts_with("New Ironhold")), "{both:?}");

    // A second word narrows to only New Ironhold (even after the first word, in reverse order).
    type_search(&mut h, " new");
    let narrowed = search_options(&h);
    assert!(narrowed.iter().any(|(l, _)| l.starts_with("New Ironhold")), "{narrowed:?}");
    assert!(!narrowed.iter().any(|(l, _)| l.starts_with("Old Ironhold")), "Old Ironhold filtered out: {narrowed:?}");

    // Clear and type a name nothing on the map, tools, commands or library has.
    press(&mut h, CMD, Key::A);
    type_search(&mut h, "zzznosuchthing");
    assert!(search_options(&h).is_empty(), "no options match");
    assert!(h.query_all_by_label_contains("Nothing matches").next().is_some(), "popup says nothing matches");
    assert!(h.state().said().is_some_and(|s| s.contains("Nothing matches")), "live region says nothing matches: {:?}", h.state().said());
}

/// After an edit renames an object, Ctrl K finds it under its new name and no longer under its
/// old name.
#[test]
fn after_a_rename_the_new_name_is_found_and_the_old_is_not() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let id = add_label(&mut h, "Oldshire", [60.0, 60.0]);

    press(&mut h, CMD, Key::K);
    type_search(&mut h, "Oldshire");
    assert!(search_options(&h).iter().any(|(l, _)| l.starts_with("Oldshire")));
    press(&mut h, Modifiers::NONE, Key::Escape);

    h.state_mut().run("object.rename", json!({ "id": id.raw(), "name": "Goldhaven" }));
    until_committed(&mut h);
    press(&mut h, CMD, Key::K);
    type_search(&mut h, "Goldhaven");
    assert!(search_options(&h).iter().any(|(l, _)| l.starts_with("Goldhaven")), "renamed object found by new name");
    press(&mut h, CMD, Key::A);
    type_search(&mut h, "Oldshire");
    assert!(search_options(&h).is_empty(), "old name no longer matches");
}

/// An object on a locked or hidden layer is still found by Ctrl K and states its locked/hidden
/// status; choosing it announces why it was not selected.
#[test]
fn a_locked_or_hidden_layers_object_is_still_found_and_says_its_state() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    add_label(&mut h, "Quietvale", [60.0, 60.0]);

    // Lock the Names core layer.
    h.state_mut().run("layer.set_locked", json!({ "core": "world.names", "on": true }));
    until_committed(&mut h);

    press(&mut h, CMD, Key::K);
    type_search(&mut h, "Quietvale");
    let opts = search_options(&h);
    assert!(opts.iter().any(|(l, _)| l.starts_with("Quietvale") && l.contains("locked")), "locked object found and says locked: {opts:?}");
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(h.state().selection().is_empty(), "locked object is not selected");
    assert!(h.state().said().is_some_and(|s| s.contains("locked")), "refusal says locked: {:?}", h.state().said());

    // Unlock and hide the Names core layer.
    h.state_mut().run("layer.set_locked", json!({ "core": "world.names", "on": false }));
    h.state_mut().run("layer.set_visible", json!({ "core": "world.names", "on": false }));
    until_committed(&mut h);

    press(&mut h, CMD, Key::K);
    type_search(&mut h, "Quietvale");
    let opts = search_options(&h);
    assert!(opts.iter().any(|(l, _)| l.starts_with("Quietvale") && l.contains("hidden")), "hidden object found and says hidden: {opts:?}");
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(h.state().selection().is_empty(), "hidden object is not selected");
    assert!(h.state().said().is_some_and(|s| s.contains("hidden")), "refusal says hidden: {:?}", h.state().said());
}

/// Title bar button opens the popup; Tab and Shift+Tab jump between groups announcing group
/// headings; Up and Down step through all results; hovering the mouse over another result does
/// not move the keyboard choice.
#[test]
fn tab_moves_between_groups_and_hover_does_not_move_keyboard_choice() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);

    click(&mut h, "Search map and commands");
    assert!(search_open(&h), "title bar Search button opens the popup");

    // Empty field shows Tools and "All commands" in Commands.
    let initial = search_options(&h);
    let first_label = initial.first().map(|(l, _)| l.clone()).expect("at least one tool");
    let second_label = initial.get(1).map(|(l, _)| l.clone()).expect("second tool");
    assert!(initial[0].1, "first option is selected initially: {initial:?}");
    assert!(initial.last().is_some_and(|(l, _)| l.starts_with("All commands")), "All commands is last: {initial:?}");

    // Hovering the second option must NOT move the keyboard's selection.
    h.get_by_role_and_label(Role::ListBoxOption, &second_label).hover();
    h.run_steps(2);
    let after_hover = search_options(&h);
    assert!(after_hover[0].1 && !after_hover[1].1, "mouse hover did not move keyboard choice: {after_hover:?}");

    // ArrowDown moves to the second option.
    press(&mut h, Modifiers::NONE, Key::ArrowDown);
    let after_down = search_options(&h);
    assert!(after_down[1].1 && !after_down[0].1, "Down moved to second option: {after_down:?}");

    // Tab jumps to the next group (Commands: All commands) and announces the group heading.
    press(&mut h, Modifiers::NONE, Key::Tab);
    let after_tab = search_options(&h);
    assert!(after_tab.last().is_some_and(|(l, sel)| l.starts_with("All commands") && *sel), "Tab jumped to Commands: {after_tab:?}");
    assert!(h.state().said().is_some_and(|s| s.contains("Commands")), "Tab announced Commands heading: {:?}", h.state().said());

    // Shift+Tab jumps back to Tools (first item).
    press(&mut h, Modifiers::SHIFT, Key::Tab);
    let after_stab = search_options(&h);
    assert!(after_stab.first().is_some_and(|(l, sel)| *l == first_label && *sel), "Shift+Tab returned to Tools: {after_stab:?}");
    assert!(h.state().said().is_some_and(|s| s.contains("Tools")), "Shift+Tab announced Tools heading: {:?}", h.state().said());
}

#[test]
fn a_name_being_typed_waits_while_search_is_open_and_is_added_before_a_result_is_done() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Names");
    click(&mut h, "Name, tool");
    press(&mut h, Modifiers::NONE, Key::Space);
    h.event(Event::Text("Sarn".into()));
    h.run_steps(2);
    let before = map_hash(&h);

    press(&mut h, CMD, Key::K);
    type_search(&mut h, "road");
    press(&mut h, Modifiers::NONE, Key::Escape);
    h.run_steps(2);
    assert_eq!(h.state().label_draft(), Some("Sarn"), "the name is still being typed: {:?}", h.state().said());
    assert_eq!(focused_label(&h).as_deref(), Some("Name"));
    assert_eq!(map_hash(&h), before);

    press(&mut h, CMD, Key::K);
    type_search(&mut h, "select");
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert_eq!(h.state().label_draft(), None);
    assert!(h.state().session().map().unwrap().objects().iter().any(|o| matches!(o.payload(), Payload::Label(l) if l.text == "Sarn")), "nothing typed is lost");
}

#[test]
fn keys_that_an_input_method_is_composing_with_choose_no_result() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    press(&mut h, CMD, Key::K);
    h.event(Event::Ime(egui::ImeEvent::Preedit { text: "pa".into(), active_range_chars: None }));
    // In the very frame the composing starts, and after it.
    press(&mut h, Modifiers::NONE, Key::Escape);
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Enter);
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert!(h.query_by_label("Search results").is_some(), "the popup is still open");
    h.event(Event::Ime(egui::ImeEvent::Commit("pan".into())));
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(h.query_by_label("Search results").is_none());
    assert!(h.state().said().is_some_and(|s| s.starts_with("Pan")), "and then Enter does the result found for the composed text");
}

#[test]
fn a_change_of_the_map_keeps_the_result_the_user_is_on() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let first = add_label(&mut h, "Harrow", [0.0, 0.0]);
    let _second = add_label(&mut h, "Harbour", [100.0, 100.0]);
    let third = add_label(&mut h, "Harvest", [200.0, 200.0]);
    press(&mut h, CMD, Key::K);
    type_search(&mut h, "har");
    press(&mut h, Modifiers::NONE, Key::ArrowDown);
    press(&mut h, Modifiers::NONE, Key::ArrowDown);
    h.state_mut().run("object.delete", json!({ "ids": [first.raw()] }));
    until_committed(&mut h);
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(2);
    assert_eq!(h.state().selection(), [third], "not another one that took its place");
}

/// A command for another kind of map says so where it is found, and gives no tool that could not work.
#[test]
fn a_command_for_another_kind_of_map_says_so_and_puts_nothing_in_hand() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let select =
        |h: &Harness<'_, Editor>| h.query_all_by_label_contains("Select, ").any(|n| n.accesskit_node().toggled() == Some(egui::accesskit::Toggled::True));
    let before = map_hash(&h);
    assert!(select(&h), "Select is in hand");
    tab(&mut h, "Water");
    let focus = focused_label(&h).expect("the Water tab has the keyboard");
    press(&mut h, CMD, Key::K);
    type_search(&mut h, "battle.cave");
    assert!(search_options(&h)[0].0.contains("not for World maps"), "{:?}", search_options(&h));
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(h.state().said().unwrap().contains("does not work on World maps"), "{:?}", h.state().said());
    assert!(select(&h), "Select still is");
    assert_eq!(focused_label(&h), Some(focus), "the keyboard is where it was");
    assert_eq!(map_hash(&h), before);
}

/// What the frame cuts away whole is not selected from a search or by Tab, and Search says why; what is partly seen is found, and so
/// is all of it once the map goes on past the frame.
#[test]
fn what_the_frame_cuts_away_is_not_selected_by_search_or_keyboard() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let edge = h.state().session().map().unwrap().meta().extent.min().to_mu().0.0;
    h.state_mut().run("finish.frame", json!({ "inset": 300 }));
    until_committed(&mut h);
    for (name, x) in [("Gonemark", edge + 90.0), ("Halfmark", edge + 298.0), ("Heremark", 0.0)] {
        h.state_mut().run("label.add", json!({ "text": name, "size": 30, "anchor": { "point": [x, 0.0] } }));
        until_committed(&mut h);
    }
    // A name is where its letters are: one put inside and raised past the frame is outside it, and the other way round.
    let top = h.state().session().map().unwrap().meta().extent.min().to_mu().1.0;
    for (name, x, y, raised) in [("Upmark", 200.0, top + 312.0, 120.0), ("Downmark", -200.0, top + 250.0, -120.0)] {
        let label = json!({ "text": name, "size": 30, "anchor": { "point": [x, y] }, "overrides": { "offset_mu": raised } });
        h.state_mut().run("label.add", label);
        until_committed(&mut h);
    }
    let picked = |h: &mut Harness<'_, Editor>, name: &str| {
        press(h, CMD, Key::K);
        type_search(h, name);
        let told = search_options(h).iter().any(|(l, _)| l.starts_with(name) && l.contains("outside the frame"));
        press(h, Modifiers::NONE, Key::Enter);
        h.run_steps(2);
        let said = h.state().said().unwrap_or_default().to_owned();
        let found = !h.state().selection().is_empty();
        press(h, Modifiers::NONE, Key::Escape);
        h.run_steps(2);
        (found, told, said.contains("outside the frame"))
    };
    let nodes = |h: &mut Harness<'_, Editor>| {
        crate::until_index(h);
        h.run_steps(4);
        let names: Vec<String> = search_options(h).into_iter().map(|(l, _)| l).collect();
        ["Gonemark", "Halfmark", "Heremark"].map(|n| names.iter().any(|l| l.starts_with(n)))
    };
    tab(&mut h, "Names");
    press(&mut h, Modifiers::NONE, Key::V);
    assert_eq!(nodes(&mut h), [false, true, true], "by keyboard");
    assert_eq!(picked(&mut h, "Gonemark"), (false, true, true));
    // From a view that shows neither.
    crate::to_canvas(&mut h);
    for _ in 0..14 {
        press(&mut h, CMD, Key::Equals);
    }
    // An edit has what is hit worked out again, for this view alone.
    h.state_mut().run("label.add", json!({ "text": "Nearmark", "size": 30, "anchor": { "point": [0.0, 40.0] } }));
    until_committed(&mut h);
    crate::until_index(&mut h);
    let canvas = h.get_by_role(egui::accesskit::Role::Canvas).rect();
    assert!(!canvas.contains(h.state().screen_of([200.0, top + 312.0])));
    assert_eq!(picked(&mut h, "Upmark"), (false, true, true));
    assert_eq!(picked(&mut h, "Downmark"), (true, false, false));
    assert_eq!(picked(&mut h, "Halfmark"), (true, false, false));
    h.state_mut().run("finish.frame", json!({ "outside": "map" }));
    until_committed(&mut h);
    assert_eq!(picked(&mut h, "Gonemark"), (true, false, false));
}

/// What is looked for by a word: every tool and brush with it, then commands, then what is on the map; things of one name are one line
/// that says how many they are and selects them all, and one alone is found as ever.
#[test]
fn tools_come_first_and_things_of_one_name_are_one_line() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    for i in 0..12 {
        add_label(&mut h, "Brushwood", [-300.0 + 50.0 * f64::from(i), 0.0]);
    }
    add_label(&mut h, "Brushford", [0.0, 200.0]);
    press(&mut h, Modifiers::COMMAND, Key::K);
    type_search(&mut h, "brush");
    let found: Vec<String> = search_options(&h).into_iter().map(|(name, _)| name).collect();
    let group = |name: &str| ["Tools", "Commands", "On this map", "Library"].iter().position(|g| name.ends_with(g)).unwrap_or_else(|| panic!("{name}"));
    let order: Vec<usize> = found.iter().map(|name| group(name)).collect();
    assert!(order.is_sorted() && order[0] == 0, "{found:?}");
    for tool in ["Land brush", "Mountains", "Forests"] {
        assert!(found.iter().any(|name| name.starts_with(tool) && group(name) == 0), "{tool}: {found:?}");
    }
    let wood: Vec<&String> = found.iter().filter(|name| name.starts_with("Brushwood")).collect();
    assert!(wood.len() == 1 && wood[0].contains("12"), "{wood:?}");
    assert!(found.iter().any(|name| name.starts_with("Brushford") && !name.contains(" of them")));

    // The rest of the word: it is called just that, so Enter takes it.
    type_search(&mut h, "wood");
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(2);
    assert!(!search_open(&h));
    let map = h.state().session().map().unwrap();
    let selected = h.state().selection();
    let names = selected.iter().map(|id| if let Payload::Label(l) = map.object(*id).unwrap().payload() { l.text.as_str() } else { "" });
    assert!(selected.len() == 12 && names.clone().all(|name| name == "Brushwood"), "{:?} {:?}", names.collect::<Vec<_>>(), h.state().said());

    // A command for another kind of map comes before the map's things, and is not what Enter takes where there is something else.
    add_label(&mut h, "Cavern", [0.0, -200.0]);
    press(&mut h, CMD, Key::K);
    type_search(&mut h, "cav");
    // Without the selected things of the map, which are options too.
    let found: Vec<(String, bool)> = search_options(&h).into_iter().filter(|(name, _)| !name.starts_with("Brushwood")).collect();
    assert!(found[0].0.contains("not for World maps") && found.iter().any(|(name, current)| *current && name.starts_with("Cavern")), "{found:?}");
}

/// What is called just what was typed is found, however many things begin with it.
#[test]
fn a_thing_called_what_was_typed_is_not_cut_by_those_that_begin_with_it() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    for i in 0..9 {
        add_label(&mut h, &format!("Oakham {i}"), [-300.0 + 50.0 * f64::from(i), 0.0]);
    }
    add_label(&mut h, "Oakham", [0.0, 200.0]);
    press(&mut h, Modifiers::COMMAND, Key::K);
    type_search(&mut h, "oakham");
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(2);
    let map = h.state().session().map().unwrap();
    let names: Vec<_> = h
        .state()
        .selection()
        .iter()
        .map(|id| if let Payload::Label(l) = map.object(*id).unwrap().payload() { l.text.clone() } else { String::new() })
        .collect();
    assert_eq!(names, ["Oakham"]);
}
