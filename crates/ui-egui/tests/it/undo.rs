//! What Undo and Redo say (#669): the step they moved, by its name in the History list.
use std::sync::atomic::Ordering;

use super::*;
use fantasymapcraft_engine::SaveState;
use fantasymapcraft_testkit::memfs::Fault;
use serde_json::json;

fn said(h: &Harness<'_, Editor>) -> String {
    h.state().said().unwrap_or_default().to_owned()
}

/// Two edits of different commands, committed, and their names as the History list has them, the
/// newest first.
fn two_steps(h: &mut Harness<'_, Editor>) -> [String; 2] {
    h.state_mut().run("map.set_title", json!({ "title": "Old Harbour" }));
    until_committed(h);
    h.state_mut().run("layer.add", json!({ "core": "world.land", "name": "Extra" }));
    until_committed(h);
    let mut names: Vec<String> = h.state().session().history().undo_steps().map(|s| s.name.to_owned()).collect();
    names.reverse();
    names.truncate(2);
    assert_ne!(names[0], names[1]);
    names.try_into().unwrap()
}

/// One way to ask for Undo, or for Redo (true).
type Way<'a> = &'a dyn Fn(&mut Harness<'_, Editor>, bool);

/// #669: keys, the title bar, the History sheet and All commands' way each say which step was undone
/// or redone, two in a row each their own, and with none left that there is none.
#[test]
fn undo_and_redo_say_the_step_whatever_asked_for_them() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let [last, first] = two_steps(&mut h);
    let key = |h: &mut Harness<'_, Editor>, redo: bool| press(h, if redo { CMD | Modifiers::SHIFT } else { CMD }, Key::Z);
    let button = |h: &mut Harness<'_, Editor>, redo: bool| click(h, if redo { "Redo" } else { "Undo" });
    let command = |h: &mut Harness<'_, Editor>, redo: bool| h.state_mut().run(if redo { "history.redo" } else { "history.undo" }, serde_json::Value::Null);
    // With the History sheet open there are two buttons of each name; the sheet's has the lower place.
    let sheet = |h: &mut Harness<'_, Editor>, redo: bool| {
        click(h, "History");
        let name = if redo { "Redo" } else { "Undo" };
        assert!(h.query_all_by_label(name).count() == 2 && h.query_by_label(&format!("{last} · You, committed")).is_some() != redo);
        let of_sheet = h.query_all_by_label(name).max_by(|a, b| a.rect().top().total_cmp(&b.rect().top())).unwrap();
        of_sheet.click();
        h.run_steps(2);
        press(h, CMD, Key::H);
    };
    let ways: [Way<'_>; 4] = [&key, &button, &command, &sheet];
    for (i, way) in ways.iter().enumerate() {
        way(&mut h, false);
        until_committed(&mut h);
        assert_eq!(said(&h), format!("Undone: {last}."), "way {i}");
        way(&mut h, true);
        until_committed(&mut h);
        assert_eq!(said(&h), format!("Redone: {last}."), "way {i}");
    }

    for step in [&last, &first] {
        key(&mut h, false);
        until_committed(&mut h);
        assert_eq!(said(&h), format!("Undone: {step}."));
    }
    while h.state().session().history().undo_steps().next().is_some() {
        key(&mut h, false);
        until_committed(&mut h);
    }
    key(&mut h, false);
    assert_eq!(said(&h), "There is nothing to undo.");
}

/// #669: an undo waits for its commit like any edit, and is said only once it has happened; one that
/// withdraws an edit still pending happens at once, and says the edit with the command's notice.
#[test]
fn an_undo_is_said_when_it_has_happened_with_its_notice() {
    let m = Machine::new();
    // No recovery folder, so the command has something to say of its own.
    let mut h = m.editor_with(false);
    new_world(&mut h);
    let [last, _] = two_steps(&mut h);
    h.state_mut().undo();
    assert!(!h.state().pending().is_empty() && !said(&h).contains("Undone"), "{}", said(&h));
    until_committed(&mut h);
    assert_eq!(said(&h), format!("Undone: {last}."));

    h.state_mut().run("map.set_title", json!({ "title": "New Harbour" }));
    let pending = h.state().pending().last().unwrap().title;
    h.state_mut().undo();
    assert_eq!(said(&h), format!("Undone: {pending}. {}", fantasymapcraft_engine::session::NOT_SAVED));
}

/// #669: an undo that withdraws an edit and takes what it made out of the selection says both, in
/// that order, as one that had to commit does (`the_selection_is_pruned_after_undoing_…`).
#[test]
fn withdrawing_a_duplicate_says_the_step_and_what_left_the_selection() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let p = [100.0, -400.0];
    place_at(&mut h, p[0], p[1], "Scar");
    until_index(&mut h);
    let at = h.state().screen_of(p);
    click_at(&mut h, at);
    // The key's press alone: one frame, at whose end the copy still waits for its commit.
    h.event(Event::Key { key: Key::D, physical_key: None, pressed: true, repeat: false, modifiers: CMD });
    h.step();
    assert!(!h.state().pending().is_empty(), "the copy has not committed yet");
    h.state_mut().undo();
    h.run_steps(2);
    let said = said(&h);
    let (undone, left) = (said.find("Undone: Duplicate"), said.find("left the selection"));
    assert!(undone.is_some() && undone < left, "{said}");
}

/// #669: what an undo takes out of the selection is said once, with the step whose undo took it,
/// also when the next undo comes straight after.
#[test]
fn two_quick_undos_each_say_once_what_left_the_selection() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let places = [("terrain.mountain", [-200.0, -400.0]), ("terrain.hill", [200.0, -400.0])];
    for (slot, p) in places {
        h.state_mut().run("symbol.place", json!({ "slot": slot, "x": p[0], "y": p[1] }));
        until_committed(&mut h);
    }
    until_index(&mut h);
    for ((_, p), modifiers) in places.into_iter().zip([Modifiers::NONE, Modifiers::SHIFT]) {
        click_map(&mut h, p, modifiers);
    }
    assert_eq!(h.state().selection().len(), 2, "{}", said(&h));

    let mut seen = h.state().said_seq();
    let mut heard = Vec::new();
    // A frame each: pressed, let go, pressed again.
    for pressed in [Some(true), Some(false), Some(true), Some(false), None, None] {
        if let Some(pressed) = pressed {
            h.event(Event::Key { key: Key::Z, physical_key: None, pressed, repeat: false, modifiers: CMD });
        }
        h.step();
        if std::mem::replace(&mut seen, h.state().said_seq()) != h.state().said_seq() {
            heard.push(said(&h));
        }
    }
    let gone = |slot| format!("Undone: Place {slot}. {slot}, symbol left the selection: it is no longer on the map.");
    assert_eq!(heard, [gone("Hill"), gone("Mountain")]);
}

/// An undo of a stroke not committed yet is done at once; that it happened waits for the disk
/// (#328), which is no warning (#647), also when the disk refuses it once: it is written again, and a
/// crash after that offers the stroke no more.
#[test]
fn an_undo_is_recorded_after_the_disk_refused_it_once() {
    for refused in [false, true] {
        let m = Machine::new();
        {
            let mut h = m.editor();
            new_world(&mut h);
            press(&mut h, Modifiers::NONE, Key::B);
            let [from, to] = [[-100.0, 0.0], [100.0, 0.0]].map(|p| h.state().screen_of(p));
            h.event(Event::PointerMoved(from));
            h.event(Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
            h.event(Event::PointerMoved(to));
            h.step();
            h.event(Event::PointerButton { pos: to, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
            h.step();
            assert_eq!(h.state().pending().len(), 1, "the stroke waits for its commit");
            assert!(h.state_mut().wait_for_disk(super::DRAWN_WITHIN), "the stroke's seal is on the disk");
            h.state_mut().undo();
            if refused {
                m.fs.inject(m.fs.ops(), Fault::DiskFull);
            }
            let text = said(&h);
            assert!(text.starts_with("Undone: "), "{text}");
            assert_eq!(h.state().session().save_state(), SaveState::Saving, "not recorded yet");
            h.step();
            let warned = h.get_by_label(&text).accesskit_node().live() == egui::accesskit::Live::Assertive;
            assert!(!warned, "{text}");
            h.run_steps(4);
            assert_eq!(h.state().session().save_state(), SaveState::Saved, "{}", said(&h));
        }
        m.fs.reboot();
        let mut h = m.editor();
        h.get_by_label_contains("Recover, map").click();
        h.run_steps(2);
        assert!(h.state().session().recovered_strokes().is_empty(), "an undone stroke was offered, refused once: {refused}");
    }
}

/// A hill and a mountain, the mountain placed last and selected, and one frame of its undo: the undo
/// waits for its commit and the mountain is off the map shown and out of the selection.
fn undo_under_way(m: &Machine) -> (Harness<'static, Editor>, Vec<fantasymapcraft_base::ObjectId>) {
    let mut h = m.editor();
    new_world(&mut h);
    for (slot, x) in [("terrain.hill", 200.0), ("terrain.mountain", -200.0)] {
        h.state_mut().run("symbol.place", json!({ "slot": slot, "x": x, "y": -400.0 }));
        until_committed(&mut h);
    }
    until_index(&mut h);
    click_map(&mut h, [-200.0, -400.0], Modifiers::NONE);
    let mountain = h.state().selection();
    assert_eq!(mountain.len(), 1, "{}", said(&h));
    // Its write leaves, and waits.
    h.state_mut().pace_disk_lane(false);
    h.state().disk_lane_hooks().0.store(true, Ordering::SeqCst);
    h.state_mut().undo();
    h.step();
    assert!(!h.state().pending().is_empty() && h.state().selection().is_empty(), "{}", said(&h));
    (h, mountain)
}

/// #669: an undo withdrawn before its write leaves gives back what it took out of the selection.
#[test]
fn an_undo_withdrawn_gives_the_selection_back() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("symbol.place", json!({ "slot": "terrain.mountain", "x": -200.0, "y": -400.0 }));
    until_committed(&mut h);
    until_index(&mut h);
    click_map(&mut h, [-200.0, -400.0], Modifiers::NONE);
    let mountain = h.state().selection();
    assert_eq!(mountain.len(), 1, "{}", said(&h));
    // The disk is busy with a save's mark.
    h.state_mut().pace_disk_lane(false);
    h.state().disk_lane_hooks().0.store(true, Ordering::SeqCst);
    m.answers.push("maps/a.fmap");
    h.state_mut().save(true);
    h.step();
    assert!(h.state().disk_lane().0, "the mark's write is out: {}", said(&h));
    h.state_mut().undo();
    h.step();
    assert!(!h.state().pending().is_empty() && h.state().selection().is_empty(), "{}", said(&h));
    h.state_mut().undo();
    h.run_steps(3);
    assert_eq!(h.state().selection(), mountain, "{}", said(&h));
}

/// #669: an undo the disk did not take never loses the selection without a word. While it is in doubt
/// the map shown is the one after it, and what left the selection is said, without "Undone"; once
/// Retry finds that it did not happen, what it took is selected again, but never over what the user
/// selected since.
#[test]
fn an_undo_that_fails_gives_the_selection_back_unless_it_changed_since() {
    for select_other in [false, true] {
        let m = Machine::new();
        let (mut h, mountain) = undo_under_way(&m);
        m.fs.inject(m.fs.ops(), Fault::DiskFull);
        h.state().disk_lane_hooks().0.store(false, Ordering::SeqCst);
        h.state_mut().pace_disk_lane(true);
        while h.state().session().in_doubt().is_none() {
            assert!(!h.state().pending().is_empty(), "the undo is in doubt: {}", said(&h));
            assert!(h.state_mut().wait_for_engine(super::DRAWN_WITHIN), "the engine's work did not come back");
            h.step();
        }
        let refused = said(&h);
        assert!(refused.contains("left the selection") && !refused.contains("Undone"), "{refused}");
        if select_other {
            press(&mut h, CMD, Key::A);
        }
        let chosen = h.state().selection();
        assert_eq!(chosen.len(), usize::from(select_other), "{}", said(&h));

        h.run_steps(2);
        click(&mut h, "Retry");
        h.run_steps(2);
        assert!(h.state().session().map().unwrap().object(mountain[0]).is_some(), "the undo did not happen: {}", said(&h));
        assert_eq!(h.state().selection(), if select_other { chosen } else { mountain }, "{}", said(&h));
    }
}

/// R5 E6.6: what an automation client did for one request is one group in History, named by what
/// was asked. Undo and Redo take it whole while it comes next; once something was done after it,
/// its button says that this goes back too.
#[test]
fn an_agent_request_is_one_history_group_that_undoes_together() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let client = agents::Client::on(&mut h);
    let north = agents::request(1, "Put two islands in the north");
    let hash = |h: &Harness<'_, Editor>| fantasymapcraft_doc::semantic_hash(h.state().session().map().unwrap());
    let before = hash(&h);
    for x in [-200.0, 100.0] {
        client.ask(&mut h, &north, "land.fill_polygon", json!({ "rings": [[[x, -300.0], [x + 100.0, -300.0], [x, -200.0]]] })).unwrap();
    }
    let made = hash(&h);
    click(&mut h, "History");
    assert!(h.query_by_label("Put two islands in the north · Scribe · 2 steps, committed").is_some());

    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_eq!((hash(&h), said(&h)), (before, "Undone: 2 steps of “Put two islands in the north”. Redo brings them back.".to_owned()));
    assert!(h.query_by_label("Put two islands in the north · Scribe · 2 steps · undone").is_some());
    press(&mut h, CMD | Modifiers::SHIFT, Key::Z);
    until_committed(&mut h);
    assert_eq!((hash(&h), said(&h)), (made, "Redone: 2 steps of “Put two islands in the north”.".to_owned()));
    click(&mut h, "Undo request (2 steps): Put two islands in the north");
    until_committed(&mut h);
    assert_eq!(hash(&h), before);
    h.state_mut().redo();
    until_committed(&mut h);

    // Another request, then an edit by hand: each undone by itself, the first only with both.
    client.ask(&mut h, &agents::request(2, "Name the map"), "map.set_title", json!({ "title": "Skerries" })).unwrap();
    h.state_mut().run("layer.add", json!({ "core": "world.land", "name": "Extra" }));
    until_committed(&mut h);
    assert!(h.query_by_label_contains("Undo request").is_none(), "neither comes next");
    assert!(h.query_by_label("Also undoes 2 later steps.").is_some() && h.query_by_label("Also undoes 1 later step.").is_some());
    h.state_mut().undo();
    until_committed(&mut h);
    assert!(h.query_by_label("Undo request (1 step): Name the map").is_some(), "the edit by hand went alone");
    click(&mut h, "Undo back to before this request: Put two islands in the north");
    until_committed(&mut h);
    assert_eq!((hash(&h), said(&h)), (before, "Undone: 3 steps.".to_owned()));
}

/// The lines of History, top to bottom.
fn lines(h: &Harness<'_, Editor>) -> Vec<String> {
    h.query_all_by_role(egui::accesskit::Role::TreeItem).filter_map(|n| n.accesskit_node().label()).collect()
}

/// A request is one line that opens to its steps, by a click and by the keyboard; from there its last step is taken back alone, again and again,
/// and Redo gives them back.
#[test]
fn the_last_step_of_a_request_is_undone_alone() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let client = agents::Client::on(&mut h);
    let hills = agents::request(1, "Three hills");
    let hash = |h: &Harness<'_, Editor>| fantasymapcraft_doc::semantic_hash(h.state().session().map().unwrap());
    let mut maps = vec![hash(&h)];
    for (slot, x) in [("terrain.hill", -200.0), ("terrain.mountain", 0.0), ("terrain.hill", 200.0)] {
        client.ask(&mut h, &hills, "symbol.place", json!({ "slot": slot, "x": x, "y": 0.0 })).unwrap();
        maps.push(hash(&h));
    }
    click(&mut h, "History");
    let heading = "Three hills · Scribe · 3 steps, committed";
    assert!(lines(&h).iter().any(|l| l == heading) && !lines(&h).iter().any(|l| l.starts_with("Place")), "{:?}", lines(&h));
    assert!(h.query_by_label_contains("Undo last step").is_none());
    h.get_by_label(heading).click();
    h.run_steps(2);
    assert_eq!(lines(&h).iter().filter(|l| l.starts_with("Place")).count(), 3, "{:?}", lines(&h));
    // Closed and opened by the arrows.
    h.get_by_label(heading).focus();
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::ArrowLeft);
    assert!(!lines(&h).iter().any(|l| l.starts_with("Place")));
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    assert_eq!(lines(&h).iter().filter(|l| l.starts_with("Place")).count(), 3);
    for (back, last) in [(2, "Place Hill"), (1, "Place Mountain")] {
        // The button says what goes, and one request stays one entry, with what is undone in it.
        click(&mut h, &format!("Undo last step: {last}: Three hills"));
        until_committed(&mut h);
        assert_eq!(hash(&h), maps[back], "{}", said(&h));
        assert!(said(&h).starts_with(&format!("Undone: {last}")), "{}", said(&h));
        let heads: Vec<String> = lines(&h).into_iter().filter(|l| l.starts_with("Three hills")).collect();
        assert_eq!(heads, [format!("Three hills · Scribe · {back} of 3 steps, committed")]);
        assert_eq!(lines(&h).iter().filter(|l| l.starts_with("Place") && l.ends_with("undone")).count(), 3 - back, "{:?}", lines(&h));
    }
    // The rest goes in one: all of it is undone then, and Redo has all of it.
    h.state_mut().undo();
    until_committed(&mut h);
    assert_eq!((hash(&h), said(&h)), (maps[0], "Undone: Place Hill.".to_owned()));
    assert!(lines(&h).iter().any(|l| l == "Three hills · Scribe · 3 steps · undone"), "{:?}", lines(&h));
    h.state_mut().redo();
    until_committed(&mut h);
    assert_eq!(hash(&h), maps[3]);
    // After a step of one's own the last of the request is not the last there is.
    h.state_mut().run("layer.add", json!({ "core": "world.land", "name": "Extra" }));
    until_committed(&mut h);
    assert!(h.query_by_label_contains("Undo last step").is_none());
}

/// A step says what it changed, by name or by how many, the person's own too; the same again and again is one line; and a line chosen shows
/// its things on the map, as far as they are there.
#[test]
fn history_names_what_was_changed_and_shows_it() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let place = |h: &mut Harness<'_, Editor>, slot: &str, x: f64| {
        h.state_mut().run("symbol.place", json!({ "slot": slot, "x": x, "y": 0.0 }));
        until_committed(h);
        h.state().session().map().unwrap().max_id().unwrap()
    };
    let hills: Vec<_> = [-300.0, -200.0, -100.0].map(|x| place(&mut h, "terrain.hill", x)).to_vec();
    let mill = place(&mut h, "terrain.mountain", 200.0);
    let run = |h: &mut Harness<'_, Editor>, tool: &str, params: serde_json::Value| {
        h.state_mut().run(tool, params);
        until_committed(h);
    };
    run(&mut h, "object.rename", json!({ "id": mill, "name": "Kilefair" }));
    run(&mut h, "object.move", json!({ "ids": [mill], "offset": [10, 0] }));
    run(&mut h, "object.move", json!({ "ids": hills, "offset": [0, 10] }));
    run(&mut h, "object.delete", json!({ "ids": hills[1..] }));
    click(&mut h, "History");
    let all = lines(&h);
    for (n, words) in [(1, "Place Hill, 3 times · You"), (1, "Move Kilefair, mountain · You"), (1, "Move 3 hills · You"), (1, "Delete 2 hills · You")] {
        assert_eq!(all.iter().filter(|l| l.starts_with(words)).count(), n, "{words}: {all:?}");
    }
    until_index(&mut h);
    let choose = |h: &mut Harness<'_, Editor>, of: &str| {
        let line = h.get_all_by_role(egui::accesskit::Role::TreeItem).find(|n| n.accesskit_node().label().is_some_and(|l| l.starts_with(of)));
        line.unwrap().click();
        h.run_steps(2);
    };
    choose(&mut h, "Move Kilefair");
    assert_eq!(h.state().selection(), [mill], "{}", said(&h));
    // Of three that were moved one is left.
    choose(&mut h, "Move 3 hills");
    assert_eq!(h.state().selection(), hills[..1], "{}", said(&h));
    assert!(said(&h).contains("2 of 3 are gone"), "{}", said(&h));
    choose(&mut h, "Delete 2 hills");
    assert!(said(&h).contains("no longer on the map") && h.state().selection() == hills[..1], "{}", said(&h));
    h.state_mut().undo();
    until_committed(&mut h);
    assert!(said(&h).starts_with("Undone: Delete 2 hills"), "{}", said(&h));
}

/// A request the client gave no name is told by what came and when.
#[test]
fn a_request_without_a_name_is_told_by_its_time() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let client = agents::Client::on(&mut h);
    let nameless = agents::request(1, "");
    client.ask(&mut h, &nameless, "map.set_title", json!({ "title": "Skerries" })).unwrap();
    click(&mut h, "History");
    let line = lines(&h).into_iter().find(|l| l.starts_with("Scribe, ")).unwrap();
    let time = line.trim_start_matches("Scribe, ").chars().take(5).collect::<String>();
    assert!(time.chars().filter(char::is_ascii_digit).count() == 4 && time.contains(':'), "{line}");
}

/// A map opened after another has its own History: its steps have the numbers the other's had, and not their words.
#[test]
fn another_maps_history_is_told_afresh() {
    let m = Machine::new();
    let mut h = m.editor();
    let rows =
        |h: &Harness<'_, Editor>| -> Vec<String> { h.get_all_by_role(egui::accesskit::Role::TreeItem).filter_map(|n| n.accesskit_node().label()).collect() };
    let mut told = Vec::new();
    for slot in ["terrain.hill", "terrain.mountain"] {
        new_world(&mut h);
        if h.query_by_label("Don't save").is_some() {
            click(&mut h, "Don't save");
            crate::set_up(&mut h);
            crate::written(&mut h);
        }
        h.state_mut().run("symbol.place", serde_json::json!({ "slot": slot, "x": 0, "y": 0 }));
        until_committed(&mut h);
        if h.query_by_label("Close History").is_none() && h.query_all_by_role(egui::accesskit::Role::TreeItem).next().is_none() {
            click(&mut h, "History");
        }
        h.run_steps(3);
        told.push(rows(&h));
    }
    let has = |rows: &[String], what: &str| rows.iter().any(|r| r.contains(what));
    assert!(has(&told[0], "Place Hill") && has(&told[1], "Place Mountain") && !has(&told[1], "Place Hill"), "{told:?}");
}

/// What the buttons that undo say on hover, read out too.
fn undo_says(h: &mut Harness<'_, Editor>) -> String {
    h.run_steps(2);
    let buttons = h.query_all_by_label("Undo").chain(h.query_all_by_label_contains("Undo request"));
    let all: Vec<String> = buttons.filter_map(|n| n.accesskit_node().description()).collect();
    assert!(!all.is_empty());
    all[0].clone()
}

/// What an undo takes is said before it is pressed: a step by its name, a request by how many steps it has, one of several alike as one of them.
#[test]
fn an_undo_says_beforehand_what_it_takes() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let client = agents::Client::on(&mut h);
    h.state_mut().run("symbol.place", json!({ "slot": "terrain.mountain", "x": 0, "y": 0 }));
    until_committed(&mut h);
    assert!(undo_says(&mut h).starts_with("Undo: Place Mountain. "));
    let hills = agents::request(1, "Three hills");
    for x in [-200.0, 0.0, 200.0] {
        client.ask(&mut h, &hills, "symbol.place", json!({ "slot": "terrain.hill", "x": x, "y": 100.0 })).unwrap();
    }
    let says = undo_says(&mut h);
    assert!(says.starts_with("Undo 3 steps of “Three hills”"), "{says}");
    click(&mut h, "History");
    h.get_by_label("Three hills · Scribe · 3 steps, committed").click();
    h.run_steps(2);
    assert!(h.query_by_label("Undo request (3 steps)").is_some(), "the button at the top says so too");
    click(&mut h, "Undo last step: Place Hill, 1 of 3: Three hills");
    until_committed(&mut h);
    assert_eq!(h.state().session().map().unwrap().objects().len(), 3, "{}", said(&h));
    assert!(undo_says(&mut h).starts_with("Undo 2 steps of “Three hills”"));
    let redo = h.query_all_by_label("Redo").next().unwrap().accesskit_node().description().unwrap();
    assert!(redo.starts_with("Redo: Place Hill"), "{redo}");
}

/// A request another came into is two lines, each its own: the keyboard goes through both, and both are open or folded as the request is.
#[test]
fn a_request_another_came_into_is_two_lines_of_their_own() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let client = agents::Client::on(&mut h);
    let [a, b] = [(1, "Hills"), (2, "Mountains")].map(|(id, title)| agents::request(id, title));
    for (request, slot, x) in [(&a, "terrain.hill", -200.0), (&b, "terrain.mountain", 0.0), (&a, "terrain.hill", 200.0)] {
        client.ask(&mut h, request, "symbol.place", json!({ "slot": slot, "x": x, "y": 0.0 })).unwrap();
    }
    click(&mut h, "History");
    // Which of the three has the keyboard, top to bottom.
    let at = |h: &Harness<'_, Editor>| -> Vec<bool> {
        let of = |n: &egui_kittest::Node<'_>| n.accesskit_node().label().is_some_and(|l| l.contains("Scribe"));
        h.query_all_by_role(egui::accesskit::Role::TreeItem).filter(of).map(|n| n.accesskit_node().is_focused()).collect()
    };
    h.query_all_by_label_contains("Hills · Scribe · 1 step").last().unwrap().focus();
    h.run_steps(2);
    assert_eq!(at(&h), [false, false, true]);
    for now in [[false, true, false], [true, false, false]] {
        press(&mut h, Modifiers::NONE, Key::ArrowUp);
        h.run_steps(2);
        assert_eq!(at(&h), now);
    }
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    h.run_steps(2);
    assert_eq!(lines(&h).iter().filter(|l| l.starts_with("Place Hill")).count(), 2, "{:?}", lines(&h));
}

/// A step is about what it changed: a duplicate about its copies, and one thing a person did in several parts about all of it.
#[test]
fn a_duplicate_is_about_its_copies_and_a_great_edit_about_all_of_it() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    until_index(&mut h);
    let more: Vec<_> = (1..1500).map(|i| json!({ "x": (i % 50) * 12 - 300, "y": (i / 50) * 12 - 200 })).collect();
    for part in more.chunks(500) {
        h.state_mut().run("symbol.place", json!({ "slot": "terrain.hill", "x": -300, "y": -200, "more": part }));
        until_committed(&mut h);
    }
    let ids = |h: &Harness<'_, Editor>| -> std::collections::BTreeSet<_> { h.state().session().map().unwrap().objects().iter().map(|o| o.id()).collect() };
    let all = ids(&h);
    let first = *all.first().unwrap();
    h.state_mut().run("object.duplicate", json!({ "ids": [first.raw()], "offset": [0, 250] }));
    until_committed(&mut h);
    let copy = *ids(&h).difference(&all).next().unwrap_or_else(|| panic!("{}", said(&h)));
    click(&mut h, "History");
    let choose = |h: &mut Harness<'_, Editor>, of: &str| {
        until_index(h);
        let line = h.query_all_by_role(egui::accesskit::Role::TreeItem).find(|n| n.accesskit_node().label().is_some_and(|l| l.starts_with(of)));
        line.unwrap_or_else(|| panic!("{of}: {:?}", lines(h))).click();
        h.run_steps(2);
    };
    choose(&mut h, "Duplicate");
    assert_eq!(h.state().selection(), [copy], "{}", said(&h));
    // All of them locked by one press: more than one command takes.
    let n = ids(&h).len();
    assert!(n > fantasymapcraft_tools::object::MAX_IDS);
    let steps = h.state().session().history().undo_steps().count();
    agents::Client::on(&mut h);
    h.run_steps(2);
    click(&mut h, "Automation connected");
    click(&mut h, "Lock what is on the map now");
    until_committed(&mut h);
    assert!(h.state().session().history().undo_steps().count() > steps + 1, "{}", said(&h));
    let shown_n = fantasymapcraft_ui_egui::i18n::integer(n as u64);
    let whole = format!("Lock {shown_n} hills");
    choose(&mut h, &whole);
    // They are locked, so none is selected, and that is said.
    assert!(said(&h).starts_with(&whole) && said(&h).contains(&format!("{shown_n} of {shown_n} are locked")), "{}", said(&h));
    h.state_mut().undo();
    until_committed(&mut h);
    assert!(said(&h).starts_with(&format!("Undone: {whole}")), "{}", said(&h));
}

/// Of a line's things only what can be seen and changed is selected; the rest is counted.
#[test]
fn what_is_hidden_is_said_and_not_selected() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let place = |h: &mut Harness<'_, Editor>, core: &str, x: f64| {
        h.state_mut().run("symbol.place", json!({ "slot": "terrain.hill", "x": x, "y": 0.0, "core": core }));
        until_committed(h);
        h.state().session().map().unwrap().max_id().unwrap()
    };
    let hidden = place(&mut h, "world.places", -100.0);
    let seen = place(&mut h, "world.terrain", 100.0);
    h.state_mut().run("object.move", json!({ "ids": [hidden, seen], "offset": [0, 10] }));
    until_committed(&mut h);
    h.state_mut().run("layer.set_visible", json!({ "core": "world.places", "on": false }));
    until_committed(&mut h);
    click(&mut h, "History");
    until_index(&mut h);
    let line = h.query_all_by_role(egui::accesskit::Role::TreeItem).find(|n| n.accesskit_node().label().is_some_and(|l| l.starts_with("Move 2 hills")));
    line.unwrap().click();
    h.run_steps(3);
    assert_eq!(h.state().selection(), [seen]);
    assert!(said(&h).contains("1 of 2 is hidden"), "{}", said(&h));
}

/// The name of a request and of the program are whole, in as many lines as they need.
#[test]
fn a_long_request_is_not_cut() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let client = agents::Client::on(&mut h);
    let long = "Put a deep old forest in the north, with a winding road through it, and three villages along the river that runs down from the mountains";
    for (id, title) in [(1, "Hills"), (2, long)] {
        client.ask(&mut h, &agents::request(id, title), "symbol.place", json!({ "slot": "terrain.hill", "x": id * 50, "y": 0.0 })).unwrap();
    }
    click(&mut h, "History");
    let high = |h: &Harness<'_, Editor>, of: &str| h.get_by_label(&format!("{of} · Scribe · 1 step, committed")).rect().height();
    assert!(high(&h, long) > 1.5 * high(&h, "Hills"));
}
