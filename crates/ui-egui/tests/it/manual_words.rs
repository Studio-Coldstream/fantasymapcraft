//! The manual's names and keyboard instructions agree with the controls they reach.
use super::*;
use egui::accesskit::Role;

#[test]
fn manual_all_commands_menu_opens_the_full_list() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    click(&mut h, "Edit");
    click(&mut h, "All commands…");
    assert!(h.query_by_role_and_label(Role::Dialog, "Search").is_none(), "All commands must open the list directly");
    assert!(h.query_all_by_label("All commands").next().is_some());
}

#[test]
fn manual_search_menu_and_shortcut_open_search() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    click(&mut h, "Edit");
    click(&mut h, "Search…");
    assert!(h.query_by_role_and_label(Role::Dialog, "Search").is_some());
    press(&mut h, Modifiers::NONE, Key::Escape);
    press(&mut h, CMD, Key::K);
    assert!(h.query_by_role_and_label(Role::Dialog, "Search").is_some());
}

#[test]
fn manual_mixed_shore_explains_its_beaches_and_rocky_runs() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    click(&mut h, "Outline to land, tool");
    let mixed = h.get_by_role_and_label(Role::RadioButton, "Mixed, shore");
    let description = mixed.accesskit_node().description().unwrap_or_default();
    assert!(description.contains("beach") && description.contains("rock"), "{description}");
}

#[test]
fn manual_both_river_tools_call_their_number_river_width() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Water");
    click(&mut h, "Paint river, tool");
    assert!(h.query_by_role_and_label(Role::SpinButton, "River width").is_some());
    click(&mut h, "River by points, tool");
    assert!(h.query_by_role_and_label(Role::SpinButton, "River width").is_some());
}

#[test]
fn manual_battle_export_says_notes_and_offers_no_decorations() {
    let m = Machine::new();
    let mut h = super::battle::battle(&m, "Notes");
    click(&mut h, "Export");
    for format in ["PNG, format", "SVG, format", "PDF, format", "3D model, format"] {
        click(&mut h, format);
        assert!(h.query_by_role_and_label(Role::CheckBox, "Include room numbers and notes").is_some(), "{format}");
        assert!(h.query_by_role_and_label(Role::CheckBox, "Include decorations").is_none(), "{format}");
    }
    click(&mut h, "PNG, format");
    click(&mut h, "Include room numbers and notes");
    m.answers.push("battle-notes-off.png");
    click(&mut h, "Export to a file…");
    wait_for_job(&mut h);
    let (_, params) = h.state().export_request().unwrap();
    assert_eq!(params["text"], false);
    assert_eq!(params["decorations"], false);
}

#[test]
fn manual_alt_eight_reaches_notes_and_alt_zero_focuses_grid() {
    let m = Machine::new();
    let mut h = super::battle::battle(&m, "Walls");
    press(&mut h, Modifiers::ALT, Key::Num8);
    assert!(h.state().said().unwrap_or_default().contains("Entered Notes"));
    let before = h.get_by_role_and_label(Role::CheckBox, "Grid").accesskit_node().toggled();
    press(&mut h, Modifiers::ALT, Key::Num0);
    assert_eq!(focused_label(&h).as_deref(), Some("Grid"));
    assert_eq!(h.get_by_role_and_label(Role::CheckBox, "Grid").accesskit_node().toggled(), before, "reaching Grid does not toggle it");
    press(&mut h, Modifiers::NONE, Key::Space);
    assert_ne!(h.get_by_role_and_label(Role::CheckBox, "Grid").accesskit_node().toggled(), before);
}

#[test]
fn words_template_arguments_stay_literal() {
    let rendered = fantasymapcraft_ui_egui::i18n::trf("Duplicated {names}{where}.", &[("names", "{where}"), ("where", " beside the original")]);
    assert_eq!(rendered, "Duplicated {where} beside the original.");
}

#[test]
fn words_duplicate_confirmation_keeps_a_name_that_looks_like_a_placeholder() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("label.add", serde_json::json!({"text":"{where}","style":"names.default","anchor":{"point":[0,0]}}));
    until_committed(&mut h);
    press(&mut h, Modifiers::NONE, Key::V);
    until_index(&mut h);
    let id = super::labels::labels(&h)[0].0;
    let b = super::labels::ink_box(&h, id);
    click_map(&mut h, [(b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0], Modifiers::NONE);
    press(&mut h, CMD, Key::D);
    until_committed(&mut h);
    assert!(said(&h).contains("{where}"), "{}", said(&h));
}

#[test]
fn words_title_box_help_describes_the_box() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Finish");
    let description = h.get_by_label("Title box, tool").accesskit_node().description().unwrap_or_default();
    assert!(description.contains("title box on the map"), "{description}");
}
