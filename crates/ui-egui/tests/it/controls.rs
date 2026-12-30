//! Every control has a name, says its state and can be hit without care (R8 A1; WCAG 4.1.2 and 2.5.8).

use std::collections::BTreeMap;

use egui::accesskit::{Action, Role};
use egui::{Key, Modifiers, Vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use fantasymapcraft_doc::MapKind;
use fantasymapcraft_ui_egui::{Editor, theme::TARGET};

use crate::{CMD, Machine, click, press, set_up, until_committed, until_drawn};

/// Adds to `found` what is wrong with the controls shown now, with `at`, where it was seen first. Text that can be
/// selected, scroll bars and the side panel's edge are no targets: the keyboard and the wheel do what those two do.
fn look(h: &Harness<'_, Editor>, at: &str, found: &mut BTreeMap<String, String>) -> usize {
    let (scale, least) = (f64::from(h.ctx.pixels_per_point()), f64::from(TARGET) - 0.1);
    let (mut stack, mut seen): (Vec<_>, usize) = (h.root().children().collect(), 0);
    while let Some(n) = stack.pop() {
        stack.extend(n.children());
        let node = n.accesskit_node();
        let role = node.role();
        let acts = [Action::Click, Action::SetValue].into_iter().any(|a| node.data().supports_action(a));
        if !acts || node.is_disabled() || matches!(role, Role::Label | Role::ListItem | Role::ScrollBar | Role::Splitter) {
            continue;
        }
        seen += 1;
        let name = node.label().unwrap_or_default();
        let mut wrong = |what: &str| {
            found.entry(format!("{role:?} {name:?} {what}")).or_insert_with(|| at.to_owned());
        };
        if name.trim().is_empty() {
            wrong("has no name");
        }
        if node.bounding_box().is_none_or(|b| b.width() / scale < least || b.height() / scale < least) {
            wrong("is small");
        }
        if matches!(role, Role::CheckBox | Role::RadioButton | Role::Switch) && node.toggled().is_none() {
            wrong("does not say whether it is on");
        }
    }
    seen
}

/// On the start screen, and in every mode with every tool in hand and every sheet open.
#[test]
fn every_control_has_a_name_its_state_and_room_to_be_hit() {
    let (mut found, mut seen) = (BTreeMap::new(), 0);
    for kind in [MapKind::World, MapKind::City, MapKind::Battle] {
        let mut m = Machine::new();
        m.size = Vec2::new(1280.0, 1000.0);
        let mut h = m.editor();
        seen += look(&h, "start", &mut found);
        let recipe = h.state().start_recipe(kind);
        h.state_mut().start_map(recipe);
        set_up(&mut h);
        until_committed(&mut h);
        until_drawn(&mut h);
        click(&mut h, "Properties ›");
        h.run_steps(3);
        seen += look(&h, &format!("{kind:?}, properties"), &mut found);
        for layer in [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8] {
            press(&mut h, Modifiers::ALT, layer);
            h.run_steps(3);
            for tool in tools(&h) {
                let Some(button) = h.query_all_by_label(&tool).next() else { continue };
                button.click();
                h.run_steps(4);
                let on = h.query_all_by_label(&tool).next().and_then(|n| n.accesskit_node().toggled());
                if on.is_none() {
                    found.insert(format!("{tool} does not say whether it is in hand"), format!("{kind:?}"));
                }
                seen += look(&h, &format!("{kind:?}, {tool}"), &mut found);
                press(&mut h, Modifiers::NONE, Key::Escape);
                h.run_steps(2);
            }
        }
        // The status line's and the tray's are not cut off by their panel; the harness leaves 8 points round the editor.
        let room = h.ctx.content_rect().shrink(8.0);
        for shown in ["Hide panels", "Show panels"] {
            let button = h.get_by_label(shown).rect();
            assert!(room.contains_rect(button), "{kind:?}: {shown} is cut off: {button:?} in {room:?}");
            click(&mut h, shown);
            h.run_steps(4);
        }
        for sheet in ["Export", "History", "Search map and commands", "Layers ›"] {
            click(&mut h, sheet);
            h.run_steps(4);
            seen += look(&h, &format!("{kind:?}, {sheet}"), &mut found);
            press(&mut h, Modifiers::NONE, Key::Escape);
            h.run_steps(2);
        }
    }
    assert!(found.is_empty(), "{found:#?}");
    assert!(seen > 1000, "{seen} controls looked at");
}

/// Every sheet a command opens, in every mode, as All commands opens it.
#[test]
fn every_commands_sheet_has_controls_with_a_name_a_state_and_room_to_be_hit() {
    let (mut found, mut seen) = (BTreeMap::new(), 0);
    for kind in [MapKind::World, MapKind::City, MapKind::Battle] {
        let mut m = Machine::new();
        m.size = Vec2::new(1280.0, 1000.0);
        let mut h = m.editor();
        let recipe = h.state().start_recipe(kind);
        h.state_mut().start_map(recipe);
        set_up(&mut h);
        until_committed(&mut h);
        until_drawn(&mut h);
        for spec in fantasymapcraft_tools::registry().unwrap().all().filter(|s| s.id != "map.new") {
            press(&mut h, CMD, Key::K);
            h.run_steps(2);
            h.get_all_by_label_contains("All commands").find(|n| n.accesskit_node().role() == Role::ListBoxOption).unwrap().click_accesskit();
            h.run_steps(2);
            // One for another kind of map says so, and cannot be pressed.
            if !spec.modes.contains(kind) {
                let title = format!("{} (not for {kind:?} maps)", spec.title);
                assert!(h.get_by_label(&title).accesskit_node().is_disabled(), "{kind:?}, {}", spec.id);
                continue;
            }
            let said = h.state().said().map(str::to_owned);
            h.get_all_by_label(spec.title).last().unwrap().click_accesskit();
            h.run_steps(4);
            assert!(h.query_by_label("file.close").is_none() || h.state().said() != said.as_deref(), "{kind:?}, {}: nothing opened or was said", spec.id);
            seen += look(&h, &format!("{kind:?}, {}", spec.id), &mut found);
            press(&mut h, Modifiers::NONE, Key::Escape);
            press(&mut h, Modifiers::NONE, Key::Escape);
            h.run_steps(2);
        }
    }
    assert!(found.is_empty(), "{found:#?}");
    assert!(seen > 1000, "{seen} controls looked at");
}

/// The tools of the layer whose tray shows.
fn tools(h: &Harness<'_, Editor>) -> Vec<String> {
    let mut stack: Vec<_> = h.root().children().collect();
    let mut tools = Vec::new();
    while let Some(n) = stack.pop() {
        stack.extend(n.children());
        tools.extend(n.accesskit_node().label().filter(|l| l.contains(", tool") && !n.accesskit_node().is_disabled()));
    }
    tools
}
