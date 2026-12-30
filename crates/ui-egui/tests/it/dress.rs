//! The Dress tool: rivers, mountains, forests, settlements and names proposed on the map's land, kept as
//! they were shown in one undo step, or discarded with nothing changed.
use super::generate::undos;
use super::*;
use egui::accesskit::Role;
use fantasymapcraft_doc::{Map, Payload};
use serde_json::json;

const TOOL: &str = "Decorate, tool";

/// Every river, fill, symbol and name of `map`, in drawing order, without its id; a settlement (a symbol of no
/// fill) starts "town", a name "name".
fn dressing(map: &Map) -> Vec<String> {
    let ids = map.layers().iter().flat_map(|c| &c.nodes).flat_map(|n| n.objects());
    ids.filter_map(|&id| match map.object(id)?.payload() {
        Payload::Line(l) => Some(format!("{:?} {:?}", l.shape, l.seed)),
        Payload::FillArea(f) => Some(format!("{:?} {:?}", f.shape, f.seed)),
        Payload::Instance { choice, xform, area: None, .. } => Some(format!("town {choice:?} {xform:?}")),
        Payload::Instance { choice, xform, .. } => Some(format!("{choice:?} {xform:?}")),
        Payload::Label(l) => Some(format!("name {:?} {:?}", l.text, l.anchor)),
        _ => None,
    })
    .collect()
}

fn stored(h: &Harness<'_, Editor>) -> Vec<String> {
    dressing(h.state().session().map().unwrap())
}

/// Steps until what the settings make is on the canvas.
fn proposed(h: &mut Harness<'_, Editor>) -> Vec<String> {
    super::generate::proposed(h);
    dressing(h.state().proposed_map().unwrap())
}

/// Whether the panel tells `what` of the dressing shown.
fn told(h: &Harness<'_, Editor>, what: &str) -> bool {
    h.query_all_by_label_contains(what).any(|n| n.accesskit_node().live() != egui::accesskit::Live::Off)
}

#[test]
fn a_dressing_is_shown_before_enter_keeps_exactly_it_in_one_step() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("world.generate", json!({"seed": 5, "detail": 2}));
    until_committed(&mut h);
    let steps = undos(&mut h);
    click(&mut h, TOOL);
    let shown = proposed(&mut h);
    assert!(!shown.is_empty() && told(&h, "Rivers:"), "the panel tells what is made: {}", said(&h));
    assert!(stored(&h).is_empty() && undos(&mut h) == steps, "nothing is kept yet");
    for (layer, proposed) in [("Water", true), ("Terrain", true), ("Places", true), ("Names", true), ("Land", false)] {
        assert_eq!(
            h.query_by_label_contains(&format!("{layer}, layer ")).is_some_and(|n| n.accesskit_node().label().unwrap().contains("proposed")),
            proposed,
            "{layer}"
        );
    }

    // A setting keeps the seed; Try another changes it.
    let seed = |h: &Harness<'_, Editor>| h.get_by_role_and_label(Role::TextInput, "Seed").value().unwrap();
    let first = seed(&h);
    h.get_by_role_and_label(Role::Slider, "Forests").focus();
    h.step();
    for _ in 0..10 {
        press(&mut h, Modifiers::NONE, Key::ArrowRight);
    }
    let wooded = proposed(&mut h);
    assert!(wooded.len() > shown.len() && seed(&h) == first, "{} then {}", shown.len(), wooded.len());
    h.get_all_by_label("Try another").next().unwrap().click();
    h.run_steps(2);
    let other = proposed(&mut h);
    assert!(other != wooded && seed(&h) != first);

    to_canvas(&mut h);
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(undos(&mut h), steps + 1);
    assert_eq!(stored(&h), other, "what was shown is what was kept");
    assert!(h.state().proposed_map().is_none(), "the tool is put away");

    // Taken again, it shows another dressing in the place of the one kept; Escape keeps that one.
    click(&mut h, TOOL);
    let again = proposed(&mut h);
    assert!(!again.iter().any(|o| other.contains(o)));
    click(&mut h, "Replace the last decoration");
    let added = proposed(&mut h);
    // Beside it: the symbols of the fills there give way to the new rivers.
    let kept = other.iter().filter(|o| !o.contains("Slot"));
    assert!(kept.clone().count() > 0 && kept.clone().all(|o| added.contains(o)) && added.len() > other.len());
    to_canvas(&mut h);
    press(&mut h, Modifiers::NONE, Key::Escape);
    h.run_steps(2);
    assert!(h.state().proposed_map().is_none() && !h.state().candidate_drawn());
    // The choice stays: taken again, it still adds.
    click(&mut h, TOOL);
    let still = proposed(&mut h);
    assert!(kept.clone().all(|o| still.contains(o)) && still.len() > other.len(), "Replace stays as it was left");
    to_canvas(&mut h);
    press(&mut h, Modifiers::NONE, Key::Escape);
    h.run_steps(2);
    assert_eq!((stored(&h), undos(&mut h)), (other, steps + 1));
    h.state_mut().undo();
    until_committed(&mut h);
    assert!(stored(&h).is_empty());
}

/// On a map with no land the tool says so, and Enter keeps nothing.
#[test]
fn a_map_with_no_land_to_dress_is_said() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let land: Vec<u64> = h.state().session().map().unwrap().objects().iter().map(|o| o.id().raw()).collect();
    h.state_mut().run("object.delete", json!({ "ids": land }));
    until_committed(&mut h);
    let steps = undos(&mut h);
    click(&mut h, TOOL);
    for _ in 0..200 {
        h.state_mut().wait_for_proposal(std::time::Duration::from_secs(10));
        h.step();
        if said(&h).contains("no land to dress") {
            break;
        }
    }
    assert!(said(&h).contains("no land to decorate"), "{}", said(&h));
    to_canvas(&mut h);
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(said(&h).contains("Nothing to keep") && undos(&mut h) == steps, "{}", said(&h));
}

/// Settlements, names and roads are shown with the rest before Enter, and their settings are reached and
/// changed by keyboard: Towns down to none, Names off, Roads none to many, each step said by name; the dressing
/// shown is the one asked for (its record's `roads`).
#[test]
fn towns_names_and_roads_are_shown_and_set_by_keyboard() {
    use fantasymapcraft_doc::LineShape;
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("world.generate", json!({"seed": 5, "detail": 2}));
    until_committed(&mut h);
    click(&mut h, TOOL);
    let count = |shown: &[String], what: &str| shown.iter().filter(|o| o.starts_with(what)).count();
    let shown = proposed(&mut h);
    assert!(count(&shown, "town") > 0 && count(&shown, "name") > count(&shown, "town"), "settlements and names are shown: {shown:?}");
    assert!(told(&h, "Settlements:"), "{}", said(&h));

    // The proposed roads, and how many were asked for (0 none, 1 few, 2 many) as the dressing's record says.
    let roads = |h: &mut Harness<'_, Editor>| {
        super::generate::proposed(h);
        let map = h.state().proposed_map().unwrap();
        let ids = map.layers().iter().flat_map(|c| &c.nodes).flat_map(|n| n.objects());
        let count =
            ids.filter(|&&id| matches!(map.object(id).map(|o| o.payload()), Some(Payload::Line(l)) if matches!(l.shape, LineShape::Route { .. }))).count();
        let asked = map.records().last().and_then(|r| r.params.iter().find(|p| p.name.as_str() == "roads")).map(|p| p.value);
        (count, asked)
    };
    let (few, asked) = roads(&mut h);
    assert!(few > 0 && asked == Some(1.0) && told(&h, "Roads:"), "roads are shown: {}", said(&h));
    let slider = |h: &Harness<'_, Editor>| h.get_by_role_and_label(Role::Slider, "Roads").value().unwrap();
    assert_eq!(slider(&h), "Few");

    h.get_by_role_and_label(Role::Slider, "Roads").focus();
    h.step();
    press(&mut h, Modifiers::NONE, Key::ArrowLeft);
    assert_eq!((roads(&mut h), slider(&h).as_str()), ((0, Some(0.0)), "None"), "no roads");
    assert!(!proposed(&mut h).is_empty(), "the rest still shown");
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    let (many, asked) = roads(&mut h);
    assert!(many > 0 && asked == Some(2.0) && slider(&h) == "Many", "{many} roads, asked {asked:?}");

    // Then the settlements and names.

    h.get_by_role_and_label(Role::Slider, "Towns").focus();
    h.step();
    for _ in 0..usize::try_from(fantasymapcraft_tools::dress::MAX_TOWNS).unwrap() {
        press(&mut h, Modifiers::NONE, Key::ArrowLeft);
    }
    let none = proposed(&mut h);
    assert!(count(&none, "town") == 0 && count(&none, "name") > 0, "no settlements, the rest still named");
    // Tab from the slider's typed value to the Names box, and Space turns it off.
    press(&mut h, Modifiers::NONE, Key::Tab);
    press(&mut h, Modifiers::NONE, Key::Tab);
    h.step();
    assert!(h.get_by_role_and_label(Role::CheckBox, "Names").is_focused(), "Names is reached by Tab");
    press(&mut h, Modifiers::NONE, Key::Space);
    let unnamed = proposed(&mut h);
    assert!(count(&unnamed, "name") == 0 && !unnamed.is_empty(), "nothing named, the rest still shown");
}

/// D267: the names' language, length and forms are a row of choices each below Names, reached by Tab
/// and chosen by Space; the look's language is the first choice and says which it is.
#[test]
fn the_names_language_length_and_forms_are_chosen_by_keyboard() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("world.generate", json!({"seed": 5, "detail": 2}));
    until_committed(&mut h);
    click(&mut h, TOOL);
    let names = |shown: &[String]| shown.iter().filter(|o| o.starts_with("name")).cloned().collect::<Vec<_>>();
    let plain = names(&proposed(&mut h));
    assert!(!plain.is_empty());

    h.get_by_role_and_label(Role::CheckBox, "Names").focus();
    h.step();
    press(&mut h, Modifiers::NONE, Key::Tab);
    h.step();
    assert!(h.get_by_role_and_label(Role::RadioButton, "The look's (Plain)").is_focused(), "the look's language comes first, named");
    // Past Plain to Northern.
    press(&mut h, Modifiers::NONE, Key::Tab);
    press(&mut h, Modifiers::NONE, Key::Tab);
    h.step();
    assert!(h.get_by_role_and_label(Role::RadioButton, "Northern").is_focused());
    press(&mut h, Modifiers::NONE, Key::Space);
    let northern = names(&proposed(&mut h));
    assert!(!northern.is_empty() && northern.iter().all(|n| !plain.contains(n)), "other names: {northern:?}");

    h.get_by_role_and_label(Role::RadioButton, "Long, length of the names").focus();
    h.step();
    press(&mut h, Modifiers::NONE, Key::Space);
    let long = names(&proposed(&mut h));
    assert!(long != northern, "longer names");

    // Each row is a radio group named by its heading, holding its choices, the chosen one checked.
    let in_group = |h: &Harness<'_, Editor>, choice: &str| {
        let n = h.get_by_role_and_label(Role::RadioButton, choice);
        let chosen = n.accesskit_node().toggled() == Some(egui::accesskit::Toggled::True);
        let mut up = n.accesskit_node().parent();
        while let Some(p) = up.as_ref().filter(|p| p.role() != Role::RadioGroup) {
            up = p.parent();
        }
        (up.and_then(|g| g.label()).map(|l| l.to_string()).unwrap_or_default(), chosen)
    };
    assert_eq!(in_group(&h, "Northern"), ("Language of the names".to_owned(), true));
    assert_eq!(in_group(&h, "Plain"), ("Language of the names".to_owned(), false));
    assert_eq!(in_group(&h, "Long, length of the names"), ("Length of the names".to_owned(), true));
    assert_eq!(in_group(&h, "Some, endings and forms"), ("Endings and forms such as Port or Green".to_owned(), true), "some forms by default");

    // The forms by keyboard: from the length's last choice on to Many.
    h.get_by_role_and_label(Role::RadioButton, "Long, length of the names").focus();
    h.step();
    for _ in 0..3 {
        press(&mut h, Modifiers::NONE, Key::Tab);
    }
    h.step();
    assert!(h.get_by_role_and_label(Role::RadioButton, "Many, endings and forms").is_focused(), "Tab reaches the forms");
    press(&mut h, Modifiers::NONE, Key::Space);
    let many = names(&proposed(&mut h));
    assert!(in_group(&h, "Many, endings and forms").1, "Many is chosen");
    assert!(many != long, "other forms: {many:?}");
}

#[test]
fn words_decoration_counts_do_not_require_plural_nouns() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("world.generate", json!({"seed": 5, "detail": 2}));
    until_committed(&mut h);
    click(&mut h, TOOL);
    h.get_by_role_and_label(Role::Slider, "Rivers").focus();
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Home);
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    proposed(&mut h);
    assert!(told(&h, "Rivers: ") && told(&h, "Settlements:") && !told(&h, "1 rivers"), "{}", said(&h));
}

/// Keep, pressed while what Decorate or Generate shows is being made anew, waits: what the map shows last is kept, whatever was set in between, in
/// one step; and Discard ends the wait.
#[test]
fn keep_pressed_too_early_keeps_what_is_shown_last() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("world.generate", json!({"seed": 5, "detail": 2}));
    until_committed(&mut h);
    for (tool, slider, param) in [(TOOL, "Forests", "forests"), ("Generate, tool", "Land share", "land_share")] {
        let steps = undos(&mut h);
        tab(&mut h, "Land");
        click(&mut h, tool);
        super::generate::proposed(&mut h);
        let more = |h: &mut Harness<'_, Editor>| {
            h.get_by_role_and_label(Role::Slider, slider).focus();
            h.step();
            press(h, Modifiers::NONE, Key::ArrowRight);
        };
        // The button says so and cannot be pressed again, and the line is there once.
        let waits = |h: &Harness<'_, Editor>| {
            let button = h.query_by_role_and_label(Role::Button, "Keeping…").is_some_and(|n| n.accesskit_node().is_disabled());
            let line = "It is kept as soon as the map shows it. Escape discards it.";
            button && said(h) == line && h.query_all_by_label_contains("as soon as the map shows it").count() == 1
        };
        // Given up while it waits: nothing comes of it.
        h.state_mut().hold_proposals(true);
        more(&mut h);
        to_canvas(&mut h);
        press(&mut h, Modifiers::NONE, Key::Enter);
        assert!(waits(&h), "{}", said(&h));
        press(&mut h, Modifiers::NONE, Key::Escape);
        h.state_mut().hold_proposals(false);
        h.run_steps(2);
        assert!(h.state().proposed_map().is_none() && undos(&mut h) == steps);

        click(&mut h, tool);
        super::generate::proposed(&mut h);
        h.state_mut().hold_proposals(true);
        more(&mut h);
        click(&mut h, "Keep");
        assert!(waits(&h), "{}", said(&h));
        more(&mut h);
        let asked = h.get_by_role_and_label(Role::Slider, slider).accesskit_node().numeric_value();
        h.state_mut().hold_proposals(false);
        assert!(step_until(&mut h, |h| said(h).contains("kept: ")), "{}", said(&h));
        assert!(h.state().proposed_map().is_none(), "the tool is put away");
        assert_eq!(undos(&mut h), steps + 1, "{}", said(&h));
        let records = h.state().session().map().unwrap().records();
        let share = records.iter().rev().flat_map(|r| &r.params).find(|p| p.name.as_str() == param).unwrap().value;
        assert!((share * 100.0 - asked.unwrap()).abs() < 1e-6, "{share} for {asked:?}");
    }
}

/// What was made last gives way to the next only while nobody changed it: then it stays unless that is asked for, and how many changes would go is said.
#[test]
fn what_was_changed_by_hand_is_not_replaced_unasked() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("world.generate", json!({"seed": 5, "detail": 2}));
    until_committed(&mut h);
    click(&mut h, TOOL);
    proposed(&mut h);
    click(&mut h, "Keep");
    until_committed(&mut h);

    let ticked = |h: &mut Harness<'_, Editor>, tool: &str, replace: &str| {
        tab(h, "Land");
        click(h, tool);
        super::generate::proposed(h);
        let on = h.get_by_role_and_label(Role::CheckBox, replace).accesskit_node().toggled() == Some(egui::accesskit::Toggled::True);
        to_canvas(h);
        press(h, Modifiers::NONE, Key::Escape);
        h.run_steps(2);
        on
    };
    let last = "Replace the last decoration";
    assert!(ticked(&mut h, TOOL, last), "nothing was changed");

    let of = |h: &Harness<'_, Editor>, what: fn(&Payload) -> bool| {
        h.state().session().map().unwrap().objects().iter().find(|o| what(o.payload())).unwrap().id().raw()
    };
    let town = of(&h, |p| matches!(p, Payload::Instance { area: None, .. }));
    // Only put into a layer of its own.
    h.state_mut().run("object.to_layer", json!({"ids": [town], "core": "world.places", "new": "Mine"}));
    until_committed(&mut h);
    assert!(!ticked(&mut h, TOOL, last));
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert!(ticked(&mut h, TOOL, last), "back where it was made");
    let tree = of(&h, |p| matches!(p, Payload::Instance { area: Some(_), .. }));
    h.state_mut().run("object.move", json!({"ids": [town], "offset": [3, 0]}));
    until_committed(&mut h);
    h.state_mut().run("object.delete", json!({"ids": [tree]}));
    until_committed(&mut h);
    let steps = undos(&mut h);
    assert!(!ticked(&mut h, TOOL, last));
    click(&mut h, TOOL);
    let beside = proposed(&mut h);
    let told = |h: &Harness<'_, Editor>, words: &str| h.query_by_label_contains(words).is_some();
    let words = h.query_all_by_label_contains("decorated last").map(|n| n.accesskit_node().value().unwrap_or_default()).collect::<Vec<_>>();
    assert!(told(&h, "You made 2 changes to what was decorated last, so it stays"), "the panel says how many: {words:?}");
    let towns = |all: &[String]| all.iter().filter(|o| o.starts_with("town")).cloned().collect::<Vec<_>>();
    assert!(towns(&stored(&h)).iter().all(|t| beside.contains(t)), "what is there stays");
    click(&mut h, last);
    assert!(!proposed(&mut h).iter().any(|o| towns(&stored(&h)).contains(o)));
    assert!(told(&h, "your 2 changes are lost"));
    click(&mut h, last);
    to_canvas(&mut h);
    press(&mut h, Modifiers::NONE, Key::Escape);
    h.run_steps(2);
    assert_eq!(undos(&mut h), steps);

    // The generated land goes on being replaced: what is painted on it stays anyway. Moved, it is kept.
    let land = "Replace the generated land";
    assert!(ticked(&mut h, "Generate, tool", land));
    let coast = of(&h, |p| matches!(p, Payload::Painted { .. }));
    h.state_mut().run("object.move", json!({"ids": [coast], "offset": [40, 0]}));
    until_committed(&mut h);
    assert!(!ticked(&mut h, "Generate, tool", land));
}

/// A worker that was told to stop, while it works or when it is done already, says nothing of what is asked for now: it is made again, and a Keep that waits is kept.
#[test]
fn cancelled_proposals_retry_and_keep_the_latest_for_both_tools() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("world.generate", json!({"seed": 5, "detail": 2}));
    until_committed(&mut h);
    let within = std::time::Duration::from_secs(60);
    for tool in [TOOL, "Generate, tool"] {
        for done in [false, true] {
            let steps = undos(&mut h);
            tab(&mut h, "Land");
            h.state_mut().hold_proposals(true);
            click(&mut h, tool);
            click(&mut h, "Keep");
            if done {
                h.state_mut().hold_proposals(false);
                assert!(h.state_mut().wait_for_proposal(within));
                h.state_mut().cancel_proposal();
            } else {
                h.state_mut().cancel_proposal();
                assert!(h.state_mut().wait_for_proposal(within));
                h.state_mut().hold_proposals(false);
            }
            h.step();
            assert!(!said(&h).contains("cancelled"), "{tool}, done {done}: {}", said(&h));
            assert!(step_until(&mut h, |h| said(h).contains("kept: ")), "{tool}, done {done}: {}", said(&h));
            assert_eq!(undos(&mut h), steps + 1);
            assert!(h.state().proposed_map().is_none());
        }
    }
}

/// Keep pressed in one tool and another taken before it was made: neither is kept, then or when the first is taken again.
#[test]
fn a_keep_that_waits_is_forgotten_with_its_tool() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("world.generate", json!({"seed": 5, "detail": 2}));
    until_committed(&mut h);
    let steps = undos(&mut h);
    h.state_mut().hold_proposals(true);
    click(&mut h, TOOL);
    click(&mut h, "Keep");
    click(&mut h, "Generate, tool");
    h.run_steps(2);
    h.state_mut().hold_proposals(false);
    proposed(&mut h);
    click(&mut h, TOOL);
    proposed(&mut h);
    h.run_steps(3);
    assert_eq!(undos(&mut h), steps, "{}", said(&h));
    assert!(h.state().proposed_map().is_some());
}

#[test]
fn a_waiting_keep_follows_look_and_undo_but_ends_at_close() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("world.generate", json!({"seed": 5, "detail": 2}));
    until_committed(&mut h);
    for (tool, slider) in [(TOOL, "Forests"), ("Generate, tool", "Land share")] {
        for change in ["close", "look", "undo"] {
            tab(&mut h, "Land");
            click(&mut h, tool);
            super::generate::proposed(&mut h);
            let before = h.state().session().map().unwrap().semantic_hash();
            let steps = undos(&mut h);
            h.state_mut().hold_proposals(true);
            h.get_by_role_and_label(Role::Slider, slider).focus();
            h.step();
            press(&mut h, Modifiers::NONE, Key::ArrowRight);
            click(&mut h, "Keep");
            match change {
                "close" => click(&mut h, "Close"),
                "look" => h.state_mut().run("look.apply", json!({"pack": "world-pencil", "look": "graphite"})),
                _ => h.state_mut().undo(),
            }
            // Cancelled work has exited before we allow its successor to start.
            h.step();
            until_committed(&mut h);
            let base = h.state().session().map().unwrap().semantic_hash();
            h.state_mut().hold_proposals(false);
            if change == "close" {
                assert!(h.state_mut().wait_for_proposal(std::time::Duration::from_secs(30)));
                h.run_steps(2);
                assert_eq!(h.state().session().map().unwrap().semantic_hash(), before);
                assert_eq!(undos(&mut h), steps);
                assert!(h.state().proposed_map().is_none());
                // Reopening the same choices must not inherit the abandoned Keep.
                click(&mut h, tool);
                super::generate::proposed(&mut h);
                assert_eq!(undos(&mut h), steps);
                click(&mut h, "Discard");
            } else {
                assert!(step_until(&mut h, |h| said(h).contains("kept: ")), "{tool}, {change}: {}", said(&h));
                assert!(!said(&h).contains("cancelled"));
                assert!(h.state().proposed_map().is_none());
                // The command kept on the changed base, never on the cancelled worker's map.
                // An undo waits only a moment for the edit's write (`slow_disk`), so it is asked once none is out.
                assert!(h.state_mut().wait_for_disk(DRAWN_WITHIN));
                h.state_mut().undo();
                until_committed(&mut h);
                assert_eq!(h.state().session().map().unwrap().semantic_hash(), base);
            }
        }
    }
}
