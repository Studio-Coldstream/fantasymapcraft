//! The Look sheet (R4 K3), by keyboard and accessible names.
use super::*;
use egui::accesskit::{Role, Toggled};

/// The look marked as the map's.
fn marked(h: &Harness<'_, Editor>) -> Vec<String> {
    let on = h.query_all_by_role(Role::RadioButton).map(|n| n.accesskit_node()).filter(|n| n.toggled() == Some(Toggled::True));
    // The canvas's own choice of a selection shape is one too.
    on.filter_map(|n| n.label()).filter(|l| !l.ends_with("selection shape")).collect()
}

/// Another look is chosen by keyboard, drawn at once, said and one undo step; undo takes it back.
#[test]
fn a_look_is_chosen_by_keyboard_and_taken_back_by_undo() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let place = |h: &mut Harness<'_, Editor>, slot: &str| h.state_mut().run("symbol.place", serde_json::json!({ "slot": slot, "x": 0, "y": 0 }));
    place(&mut h, "terrain.mountain");
    // Marker has no drawing of its own for this kind.
    place(&mut h, "tree.dry");
    until_committed(&mut h);
    let look = |h: &Harness<'_, Editor>| h.state().session().look_for(h.state().session().view().0).unwrap().id.as_str().to_owned();
    let steps = |h: &Harness<'_, Editor>| h.state().session().history().undo_steps().count();
    let before = steps(&h);

    tab(&mut h, "Paper");
    h.get_by_label_contains("Look, tool").click();
    h.run_steps(2);
    let first = marked(&h);
    assert_eq!((first.len(), look(&h).as_str()), (1, "parchment"), "{first:?}");
    assert!(h.get_by_role_and_label(Role::RadioButton, &first[0]).is_focused(), "the keyboard starts on the looks");
    press(&mut h, Modifiers::NONE, Key::ArrowDown);
    h.run_steps(2);
    assert!(focused_label(&h).is_some_and(|l| l != first[0]), "the down arrow moves along the looks: {:?}", focused_label(&h));
    press(&mut h, Modifiers::NONE, Key::ArrowUp);
    h.run_steps(2);
    assert_eq!(focused_label(&h).as_deref(), Some(first[0].as_str()), "and the up arrow back");
    tab_to(&mut h, "Marker");
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert_eq!((look(&h).as_str(), marked(&h)), ("black", vec!["Marker".to_owned()]));
    assert_eq!(steps(&h), before + 1);
    // Opened again, the sheet starts on the map's own look, wherever it is in the list.
    for _ in 0..2 {
        h.get_by_label_contains("Look, tool").click();
        h.run_steps(2);
    }
    assert_eq!(focused_label(&h).as_deref(), Some("Marker"), "the keyboard starts on the map's own look");
    let said = h.state().said().unwrap().to_owned();
    assert!(said.contains("Marker") && said.contains("Dry tree"), "what it has no drawing for is said: {said}");

    // Chosen again, it is no new step.
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert_eq!(steps(&h), before + 1);
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_eq!((look(&h).as_str(), marked(&h)), ("parchment", first));
}

/// #992: a map made with a version of its look's pack that is not here any more: the sheet offers that pack's looks, marks the
/// map's own, and another is chosen as on any map, the version it names from then on said; one undo takes both back.
#[test]
fn a_map_from_an_earlier_pack_version_changes_look() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("look.apply", serde_json::json!({ "pack": "world-pencil", "look": "graphite" }));
    until_committed(&mut h);
    let map = h.state().session().map().unwrap().clone();
    let mut packs = map.packs().to_vec();
    let pencil = |packs: &[fantasymapcraft_doc::PackRef]| packs.iter().position(|p| p.id.as_str() == "world-pencil").unwrap();
    let (at, now) = (pencil(&packs), packs[pencil(&packs)].version);
    packs[at].version = now - 1;
    packs[at].content_hash = [7; 32];
    open_map(&m, &mut h, map.with_look(map.look().clone(), packs).unwrap(), "earlier.fmap");
    let names = |h: &Harness<'_, Editor>| {
        let map = h.state().session().map().unwrap();
        (map.look().uniform_look().unwrap().id.as_str().to_owned(), map.packs()[pencil(map.packs())].version)
    };

    tab(&mut h, "Paper");
    h.get_by_label_contains("Look, tool").click();
    h.run_steps(2);
    assert_eq!(marked(&h), ["Pencil, Graphite"], "the map's own look is marked, though its version is newer");
    tab_to(&mut h, "Pencil, Ink");
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert_eq!((names(&h), marked(&h)), (("ink".to_owned(), now), vec!["Pencil, Ink".to_owned()]));
    let said = h.state().said().unwrap().to_owned();
    assert!(said.contains(&format!("version {}", now - 1)) && said.contains(&format!("version {now}")), "{said}");
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_eq!((names(&h), marked(&h)), (("graphite".to_owned(), now - 1), vec!["Pencil, Graphite".to_owned()]));
}
