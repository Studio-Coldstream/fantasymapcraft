//! Arrangements a person keeps (N-B-08): the sheet by keyboard, in another map, by another editor, and its refusals.
use super::*;

const SHEET: Modifiers = Modifiers { shift: true, ..CMD };

fn said(h: &Harness<'_, Editor>) -> String {
    h.state().said().unwrap_or_default().to_owned()
}

fn objects(h: &Harness<'_, Editor>) -> usize {
    h.state().session().map().unwrap().layers().iter().flat_map(|c| &c.nodes).map(|n| n.objects().len()).sum()
}

/// Two symbols, selected.
fn two_selected(h: &mut Harness<'_, Editor>) {
    let at = [[-200.0, -400.0], [200.0, -400.0]];
    for (p, name) in at.iter().zip(["Ash Fell", "Kell"]) {
        place_in(h, p[0], p[1], name, "world.terrain");
    }
    until_index(h);
    tab(h, "Terrain");
    click_map(h, at[0], Modifiers::NONE);
    click_map(h, at[1], Modifiers::SHIFT);
    assert_eq!(selected(h).len(), 2);
}

/// By keyboard alone: kept under a name, listed by an editor started later, placed twice in a map of its own, the second
/// beside the first, both undone; removed after asking, when it is gone for the next editor too.
#[test]
fn an_arrangement_is_kept_placed_in_another_map_and_removed_by_keyboard() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    two_selected(&mut h);
    press(&mut h, SHEET, Key::A);
    assert_eq!(focused_label(&h).as_deref(), Some("Name"), "{}", said(&h));
    h.event(Event::Text("Two fells".into()));
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(said(&h).starts_with("Kept as “Two fells”."), "{}", said(&h));
    drop(h);

    let mut h = m.editor();
    new_world(&mut h);
    press(&mut h, SHEET, Key::A);
    let to = |h: &mut Harness<'_, Editor>, label: &str| {
        for _ in 0..12 {
            if focused_label(h).as_deref() == Some(label) {
                return;
            }
            press(h, Modifiers::NONE, Key::Tab);
        }
        panic!("Tab does not reach {label}");
    };
    to(&mut h, "Place Two fells");
    let before = objects(&h);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    let first = selected(&h);
    assert_eq!((objects(&h), first.len()), (before + 2, 2), "{}", said(&h));
    assert_eq!(focused_label(&h).as_deref(), Some("Place Two fells"), "the keyboard stays");
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    let second = selected(&h);
    assert_eq!(objects(&h), before + 4, "{}", said(&h));
    assert!(anchor(h.state(), first[0]) != anchor(h.state(), second[0]), "beside the first");
    press(&mut h, CMD, Key::Z);
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_eq!(objects(&h), before, "each placing is one step");

    to(&mut h, "Remove… Two fells");
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(focused_label(&h).as_deref(), Some("Cancel"), "asked first, and the safe answer has the keyboard");
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(h.query_by_label("Place Two fells").is_some());
    to(&mut h, "Remove… Two fells");
    press(&mut h, Modifiers::NONE, Key::Enter);
    press(&mut h, Modifiers::SHIFT, Key::Tab);
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(said(&h).starts_with("Removed “Two fells”"), "{}", said(&h));
    assert!(focused_label(&h).is_some(), "the keyboard is somewhere");
    drop(h);
    let mut h = m.editor();
    new_world(&mut h);
    press(&mut h, SHEET, Key::A);
    assert!(h.query_by_label("Place Two fells").is_none());
}

/// A name taken or none at all keeps nothing; a file nothing can read, or for another kind of map, is counted and not shown.
#[test]
fn a_name_taken_and_a_file_damaged_are_said() {
    let m = Machine::new();
    let dir = m.fs.dir("arrangements");
    let put = |name: &str, text: &str| fantasymapcraft_base::io::write_durable(&dir, &Name::new(name).unwrap(), text.as_bytes()).unwrap();
    put("7.json", "{\"format\":");
    let town = serde_json::json!({ "version": 1, "map": "city", "at": [0, 0], "size": [0, 0], "things": [] });
    put("8.json", &serde_json::json!({ "format": "fantasymapcraft-arrangement", "version": 1, "name": "Yard", "arrangement": town }).to_string());
    let mut h = m.editor();
    new_world(&mut h);
    two_selected(&mut h);
    press(&mut h, SHEET, Key::A);
    for text in ["One file could not be read and was left alone.", "One more is for another kind of map."] {
        assert!(h.query_by_label(text).is_some(), "{text}");
    }
    assert!(h.query_by_label("Place Yard").is_none());
    click(&mut h, "Keep what is selected");
    assert!(said(&h).starts_with("Not kept: type a name"), "{}", said(&h));
    for expected in ["Kept as “Fells”.", "Not kept: there is already one called “Fells”."] {
        h.get_by_label("Name").focus();
        h.run_steps(2);
        h.event(Event::Text("Fells".into()));
        press(&mut h, Modifiers::NONE, Key::Enter);
        assert!(said(&h).starts_with(expected), "{}", said(&h));
        assert_eq!(focused_label(&h).as_deref(), Some("Name"), "to type the next, or another");
    }
}

/// Two windows with the sheet open: neither takes the other's name or file, and one's old list removes only what it shows.
#[test]
fn two_windows_keep_arrangements_beside_each_other() {
    let m = Machine::new();
    let mut windows = [m.editor(), m.editor()];
    for h in &mut windows {
        new_world(h);
        two_selected(h);
        press(h, SHEET, Key::A);
    }
    let keep = |h: &mut Harness<'_, Editor>, name: &str| {
        h.get_by_label("Name").focus();
        h.run_steps(2);
        press(h, CMD, Key::A);
        h.event(Event::Text(name.into()));
        press(h, Modifiers::NONE, Key::Enter);
        said(h)
    };
    let [a, b] = &mut windows;
    assert!(keep(a, "Castle").starts_with("Kept"));
    assert!(keep(b, "Castle").starts_with("Not kept: there is already one"), "{}", said(b));
    let swap = |h: &mut Harness<'_, Editor>, old: &str, new: &str| {
        click(h, &format!("Remove… {old}"));
        click(h, &format!("Remove {old} for good"));
        assert!(keep(h, new).starts_with("Kept"), "{}", said(h));
    };
    // The first window goes on listing the old one, whose file is the new one's: the clock stands still here.
    swap(b, "Castle", "Forest");
    click(a, "Remove… Castle");
    click(a, "Remove Castle for good");
    assert!(a.query_by_label("Place Forest").is_some(), "{}", said(a));
    swap(b, "Forest", "Mill");
    click(a, "Place Forest");
    assert_eq!(said(a), "“Forest” could not be read.");
    assert!(a.query_by_label("Place Mill").is_some());
    // Held by a third: refused, and nothing is lost.
    let held = m.fs.dir("arrangements").try_lock(&Name::new("lock").unwrap()).unwrap();
    assert!(keep(a, "Tower").starts_with("Not kept: another window"), "{}", said(a));
    drop(held);
    assert!(keep(a, "Tower").starts_with("Kept"), "{}", said(a));
}

/// What was asked about is what is removed: another arrangement a sync program puts in the file meanwhile, under the same name, stays.
#[test]
fn an_arrangement_that_changed_while_its_removal_was_asked_about_stays() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    two_selected(&mut h);
    press(&mut h, SHEET, Key::A);
    h.event(Event::Text("Fells".into()));
    press(&mut h, Modifiers::NONE, Key::Enter);
    let dir = m.fs.dir("arrangements");
    let file = dir.list().unwrap().into_iter().map(|e| e.name).find(|n| n.as_str().ends_with(".json")).unwrap();
    let read = |n: &Name| {
        let mut out = Vec::new();
        dir.open_read(n).and_then(|mut s| s.read_to_end(&mut out)).unwrap();
        out
    };
    let mut theirs: serde_json::Value = serde_json::from_slice(&read(&file)).unwrap();
    theirs["arrangement"]["things"].as_array_mut().unwrap().pop();
    let theirs = serde_json::to_vec(&theirs).unwrap();
    click(&mut h, "Remove… Fells");
    m.fs.plant("arrangements", &file, &theirs);
    click(&mut h, "Remove Fells for good");
    assert!(said(&h).starts_with("Not removed: it was changed meanwhile"), "{}", said(&h));
    assert_eq!(read(&file), theirs);
    // Asked about again, it goes, and nothing stays beside it.
    click(&mut h, "Remove… Fells");
    click(&mut h, "Remove Fells for good");
    assert!(said(&h).starts_with("Removed “Fells”"), "{}", said(&h));
    assert!(!dir.list().unwrap().iter().any(|e| e.name.as_str().contains(".json")), "{:?}", dir.list());
}

/// An arrangement whose removal was cut short is in the list again when the sheet is opened next, which is said; also where another
/// has its file's name by then.
#[test]
fn an_arrangement_whose_removal_was_cut_short_is_listed_again() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    two_selected(&mut h);
    press(&mut h, SHEET, Key::A);
    h.event(Event::Text("Fells".into()));
    press(&mut h, Modifiers::NONE, Key::Enter);
    press(&mut h, SHEET, Key::A);
    let dir = m.fs.dir("arrangements");
    let file = dir.list().unwrap().into_iter().map(|e| e.name).find(|n| n.as_str().ends_with(".json")).unwrap();
    let aside = Name::new(&format!("{file}.removed")).unwrap();
    for taken in [false, true] {
        let mut bytes = Vec::new();
        dir.open_read(&file).and_then(|mut s| s.read_to_end(&mut bytes)).unwrap();
        m.fs.plant("arrangements", &aside, &bytes);
        if !taken {
            dir.remove(&file).unwrap();
        }
        press(&mut h, SHEET, Key::A);
        assert_eq!(said(&h), "The removal of 1 arrangement was cut short: it is in the list again.");
        assert_eq!(h.query_all_by_label("Place Fells").count(), 1 + usize::from(taken));
        press(&mut h, SHEET, Key::A);
    }
}

/// One that cannot be given its file's name back is told of in the sheet, by its own name, with its file and the reason, until it can.
#[test]
fn an_arrangement_that_cannot_be_listed_again_is_told_of() {
    use fantasymapcraft_testkit::memfs::Fault;
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    two_selected(&mut h);
    press(&mut h, SHEET, Key::A);
    h.event(Event::Text("Fells".into()));
    press(&mut h, Modifiers::NONE, Key::Enter);
    press(&mut h, SHEET, Key::A);
    let dir = m.fs.dir("arrangements");
    let file = dir.list().unwrap().into_iter().map(|e| e.name).find(|n| n.as_str().ends_with(".json")).unwrap();
    let aside = Name::new(&format!("{file}.removed")).unwrap();
    dir.replace(&file, &aside).unwrap();
    let told = |h: &Harness<'_, Editor>, why: &str| {
        let text = said(h);
        assert!(text.contains("“Fells” is kept") && text.contains(aside.as_str()) && text.contains(why), "{text}");
        assert!(h.query_all_by_label_contains(aside.as_str()).count() >= 2, "in the sheet too");
        assert!(h.query_by_label("Place Fells").is_none());
    };
    m.fs.inject(m.fs.ops(), Fault::RenameFails);
    press(&mut h, SHEET, Key::A);
    told(&h, "The file operation failed");
    press(&mut h, SHEET, Key::A);
    let held = dir.try_lock(&Name::new("lock").unwrap()).unwrap();
    press(&mut h, SHEET, Key::A);
    told(&h, "already locked");
    press(&mut h, SHEET, Key::A);
    drop(held);
    press(&mut h, SHEET, Key::A);
    assert!(h.query_by_label("Place Fells").is_some() && said(&h).contains("in the list again"), "{}", said(&h));
    assert!(h.query_by_label_contains(aside.as_str()).is_none());
}

/// A disk that fails: an arrangement it did not write is not listed and its name stays to try again; one removed without the
/// disk's word for it is gone from the list, and that it may come back is said.
#[test]
fn what_the_disk_does_not_confirm_is_said_and_the_list_is_as_the_folder() {
    use fantasymapcraft_testkit::memfs::Fault;
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    two_selected(&mut h);
    press(&mut h, SHEET, Key::A);
    h.event(Event::Text("Fells".into()));
    m.fs.inject(m.fs.ops(), Fault::RenameFails);
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(said(&h).starts_with("Not kept: "), "{}", said(&h));
    assert!(h.query_by_label("Place Fells").is_none());
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(said(&h).starts_with("Kept as “Fells”."), "{}", said(&h));
    click(&mut h, "Remove… Fells");
    m.fs.inject(m.fs.ops(), Fault::SyncFails);
    click(&mut h, "Remove Fells for good");
    assert!(said(&h).contains("The disk did not confirm it"), "{}", said(&h));
    assert!(h.query_by_label("Place Fells").is_none());
}

/// A browser that stores nothing more keeps no arrangement, and says so.
#[test]
fn a_page_whose_storage_stopped_keeps_no_arrangement() {
    let page = fantasymapcraft_platform::kept::PageFolders::new(Vec::new(), Arc::new(|_: &[_]| {}));
    let mut m = Machine::new();
    m.page = Some(page.clone());
    let mut h = m.editor();
    new_world(&mut h);
    two_selected(&mut h);
    press(&mut h, SHEET, Key::A);
    h.event(Event::Text("Fells".into()));
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(said(&h).starts_with("Kept"), "{}", said(&h));
    page.stop(IoRefusal::new(RefusalKind::StorageFull, "full"));
    h.run_steps(2);
    assert!(said(&h).contains("Arrangements kept or removed just now"), "{}", said(&h));
    h.event(Event::Text("Two fells".into()));
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(said(&h).starts_with("Not kept: The kept arrangements cannot be reached"), "{}", said(&h));
}

#[test]
fn imported_arrangements_with_unwritable_names_are_counted_as_unreadable() {
    for name in [" ".to_owned(), " Good ".to_owned(), "x".repeat(65), "a\nb".to_owned(), "a\u{202e}b".to_owned()] {
        let m = Machine::new();
        let dir = m.fs.dir("arrangements");
        let bytes = serde_json::to_vec(&serde_json::json!({"format":"fantasymapcraft-arrangement","version":1,"name":name,
            "arrangement":{"version":1,"map":"world","at":[0,0],"size":[0,0],"things":[]}}))
        .unwrap();
        fantasymapcraft_base::io::write_durable(&dir, &Name::new("7.json").unwrap(), &bytes).unwrap();
        let mut h = m.editor();
        new_world(&mut h);
        press(&mut h, SHEET, Key::A);
        assert!(h.query_by_label("One file could not be read and was left alone.").is_some(), "{name:?}");
    }
}
