//! Asset packages (D357): what is installed, shown or not, added from a file, removed, and what a map lacks.
use super::*;
use egui::accesskit::Role;
use fantasymapcraft_doc::{MapKind, Payload, SymbolChoice};
use fantasymapcraft_testkit::test_pack::{ID, NAME, file};

/// A file let go over the window.
#[derive(Debug)]
struct LetGo(std::path::PathBuf);

impl egui::DroppedFile for LetGo {
    fn path(&self) -> &std::path::Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        Err("read by its path".to_owned())
    }
}

/// Puts version `n` of the test package among the person's files.
fn give(m: &Machine, n: u32) -> String {
    let name = format!("test-{n}.fmpack");
    m.fs.plant("user", &Name::new(&name).unwrap(), &file(n).unwrap().0);
    name
}

/// Steps until the folder of packages rests.
pub(crate) fn rest(h: &mut Harness<'_, Editor>) {
    assert!(step_until(h, |h| !h.state().packages_at_work()), "{:?}", h.state().said());
    h.run_steps(3);
}

/// Adds version `n` of the test package through the window's own button, which the dialog answers, by the keyboard.
pub(crate) fn add(m: &Machine, h: &mut Harness<'_, Editor>, n: u32) {
    let name = give(m, n);
    m.answers.0.borrow_mut().queued.push(name);
    if h.query_by_role_and_label(Role::Dialog, "Asset packages").is_none() {
        h.state_mut().open_packages();
        rest(h);
    }
    click(h, "Add a package…");
    rest(h);
    assert!(h.query_by_role_and_label(Role::Dialog, "Add a package").is_some());
}

fn ticked(h: &Harness<'_, Editor>, name: &str) -> bool {
    h.get_by_role_and_label(Role::CheckBox, &format!("Show, {name}")).accesskit_node().toggled() == Some(egui::accesskit::Toggled::True)
}

/// The Symbols sheet's entries.
fn symbols(h: &Harness<'_, Editor>) -> Vec<String> {
    h.query_all_by_role(Role::ListBoxOption).map(|n| n.accesskit_node().label().unwrap_or_default()).collect()
}

/// A package is chosen as a file, tells what it is before anything is taken (Enter alone takes nothing), is added by the keyboard, and brings its symbols, its paper and
/// its look to the lists, from where they come onto the map; with its tick off the lists are without them, the map is drawn the same, and the
/// lists say why they are shorter.
#[test]
fn a_package_is_added_shown_and_not_shown() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    add(&m, &mut h, 1);
    let told = h.get_by_role_and_label(Role::Dialog, "Add a package").accesskit_node().description().unwrap_or_default();
    let place = |what: &str| told.find(what).unwrap_or_else(|| panic!("{what}: {told}"));
    let order = [
        NAME,
        "for ",
        "Nobody has checked",
        "You can remove it again.",
        "It can't run programs.",
        "Made by: ",
        "It did not come with the program.",
        "How it was drawn: ",
        "Licence: free to use for anything (CC0)",
    ];
    assert!(order.is_sorted_by_key(|what| place(what)), "read out as the dialog opens: {told}");
    assert!(!told.contains(ID), "no ids: {told}");
    assert!(m.fs.dir("packs").list().unwrap().iter().all(|e| !e.name.as_str().ends_with(".fmpack")), "looking adds nothing");
    assert_eq!(focused_label(&h).as_deref(), Some("Cancel"));
    tab_to(&mut h, "Add");
    press(&mut h, Modifiers::NONE, Key::Enter);
    rest(&mut h);
    assert!(h.query_all_by_label_contains("is added").count() >= 2, "in the window as on the status line");
    assert!(ticked(&h, NAME) && h.state().said().unwrap_or_default().contains("is added"), "{:?}", h.state().said());
    press(&mut h, Modifiers::NONE, Key::Escape);
    h.run_steps(2);

    tab(&mut h, "Terrain");
    click(&mut h, "Symbols, tool");
    h.run_steps(3);
    let theirs = format!("From {NAME}");
    assert!(h.query_by_role_and_label(Role::ListBox, &theirs).is_some(), "a part of its own");
    let dune = symbols(&h).into_iter().find(|s| s.starts_with("Dune")).unwrap_or_else(|| panic!("{:?}", symbols(&h)));
    h.get_by_role_and_label(Role::ListBoxOption, &dune).click_accesskit();
    h.run_steps(3);
    let at = h.state().screen_of([0.0, 0.0]);
    click_at(&mut h, at);
    until_committed(&mut h);
    let placed = |h: &Harness<'_, Editor>| {
        let map = h.state().session().map().unwrap().clone();
        let choice = map.objects().iter().find_map(|o| if let Payload::Instance { choice, .. } = o.payload() { Some(choice.clone()) } else { None });
        (choice, map.packs().iter().any(|p| p.id.as_str() == ID))
    };
    let (Some(choice), true) = placed(&h) else { panic!("{:?}", h.state().said()) };
    assert!(matches!(&choice, SymbolChoice::Slot { slot, .. } if slot.as_str() == "terrain.dune"), "{choice:?}");
    tab(&mut h, "Paper");
    click(&mut h, "Set paper, tool");
    h.run_steps(2);
    let slate = |h: &Harness<'_, Editor>| h.query_all_by_role(Role::RadioButton).any(|n| n.accesskit_node().label().is_some_and(|l| l.starts_with("Slate")));
    assert!(slate(&h));

    h.state_mut().open_packages();
    rest(&mut h);
    let map = h.state().session().map().unwrap().semantic_hash();
    click(&mut h, &format!("Show, {NAME}"));
    rest(&mut h);
    assert!(!ticked(&h, NAME));
    press(&mut h, Modifiers::NONE, Key::Escape);
    h.run_steps(3);
    let not_here = format!("Not shown here: {NAME}.");
    assert!(!slate(&h) && h.query_all_by_label(&not_here).next().is_some());
    tab(&mut h, "Terrain");
    click(&mut h, "Symbols, tool");
    h.run_steps(3);
    assert!(h.query_by_role_and_label(Role::ListBox, &theirs).is_none() && h.query_all_by_label(&not_here).next().is_some());
    assert!(h.state().session().map().unwrap().semantic_hash() == map && h.state().lacks().is_none(), "the map is as it was, and lacks nothing");

    // Another editor of this machine finds it as it was left.
    drop(h);
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().open_packages();
    rest(&mut h);
    assert!(!ticked(&h, NAME));
}

/// Of the program's own, those without which a kind of map has no look, or maps have no paper, stay shown and say why; another one's
/// look leaves the start screen with its tick, and the next one there is chosen in its place.
#[test]
fn our_own_packages_can_be_hidden_but_not_the_last_of_a_kind() {
    let m = Machine::new();
    let mut h = m.editor();
    rest(&mut h);
    h.state_mut().open_packages();
    rest(&mut h);
    let stays = |h: &Harness<'_, Editor>, name: &str, why: &str| {
        let named = format!("Show, {name}");
        let tick = h.get_by_role_and_label(Role::CheckBox, &named);
        let node = tick.accesskit_node();
        !node.is_disabled() && node.is_read_only() && node.description().is_some_and(|d| d.contains("Always shown") && d.contains(why))
    };
    for (name, why) in [("Market Town", "look for City maps"), ("Stone and Timber", "look for Battle maps"), ("Basics", "own papers")] {
        assert!(stays(&h, name, why), "{name}");
        // The keyboard reaches it, and pressing it changes nothing but says why.
        h.get_by_role_and_label(Role::CheckBox, &format!("Show, {name}")).focus();
        h.run_steps(2);
        press(&mut h, Modifiers::NONE, Key::Space);
        rest(&mut h);
        assert!(ticked(&h, name) && h.state().said().is_some_and(|s| s.contains(why)), "{name}: {:?}", h.state().said());
    }
    let first = h.state().start_recipe(MapKind::World).look;
    for name in ["Parchment", "Pencil"] {
        click(&mut h, &format!("Show, {name}"));
        rest(&mut h);
    }
    assert!(first.is_none() && h.state().start_recipe(MapKind::World).look.is_some_and(|l| l.pack == "world-marker"));
    // Now Marker is the last one for World maps.
    assert!(stays(&h, "Marker", "look for World maps"));
}

/// With another version of a package here, it is asked whether this one may be used in its place: No, until the person says otherwise. The
/// answer is what the maps made with the other one go by.
#[test]
fn another_version_is_asked_about() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    add(&m, &mut h, 1);
    click(&mut h, "Add");
    rest(&mut h);
    add(&m, &mut h, 2);
    assert!(h.query_all_by_label_contains("version 1. This file says it is version 2 of it").next().is_some());
    let chosen = |h: &Harness<'_, Editor>, name: &str| {
        h.get_by_role_and_label(Role::RadioButton, name).accesskit_node().toggled() == Some(egui::accesskit::Toggled::True)
    };
    let (yes, no) = ("Yes, use this one instead", "No, keep them apart");
    assert!(chosen(&h, no) && !chosen(&h, yes) && focused_label(&h).as_deref() == Some("Cancel"));
    click(&mut h, "Add");
    rest(&mut h);
    assert!(ticked(&h, &format!("{NAME}, version 1")) && ticked(&h, &format!("{NAME}, version 2")), "both are here, told apart");
    // The very same file again is told of, and nothing is added.
    add(&m, &mut h, 2);
    assert!(h.query_all_by_label_contains("is here already").next().is_some() && h.query_by_role_and_label(Role::Button, "Add").is_none());
    // Escape goes back to the list, and from there out.
    press(&mut h, Modifiers::NONE, Key::Escape);
    h.run_steps(2);
    assert!(h.query_by_role_and_label(Role::Dialog, "Asset packages").is_some());
    press(&mut h, Modifiers::NONE, Key::Escape);
    h.run_steps(2);
    assert!(h.query_by_role_and_label(Role::Dialog, "Asset packages").is_none());
}

/// Of two versions only the older is shown: every list means that one, and what is chosen there is what the commands take and the map then has, on the open map
/// as on the start screen, though the newer is loaded too. With both shown it is the newer.
#[test]
fn the_lists_mean_the_version_that_is_shown() {
    use fantasymapcraft_testkit::test_pack::{LOOK, PAPER};
    let version = |h: &Harness<'_, Editor>| h.state().session().map().unwrap().packs().iter().find(|p| p.id.as_str() == ID).map(|p| p.version);
    for (both, wanted) in [(false, 1), (true, 2)] {
        let m = Machine::new();
        let mut h = m.editor();
        new_world(&mut h);
        for n in [1, 2] {
            add(&m, &mut h, n);
            click(&mut h, "Add");
            rest(&mut h);
        }
        if !both {
            click(&mut h, &format!("Show, {NAME}, version 2"));
            rest(&mut h);
        }
        press(&mut h, Modifiers::NONE, Key::Escape);
        h.run_steps(2);
        // By each list whose choice names a version in the map.
        for list in ["look", "symbol"] {
            assert_eq!(version(&h), None);
            match list {
                "look" => {
                    tab(&mut h, "Paper");
                    h.get_by_label_contains("Look, tool").click();
                    h.run_steps(2);
                    click(&mut h, "Chalk");
                }
                _ => {
                    tab(&mut h, "Terrain");
                    click(&mut h, "Symbols, tool");
                    h.run_steps(3);
                    let dune = symbols(&h).into_iter().find(|s| s.starts_with("Dune")).unwrap();
                    h.get_by_role_and_label(Role::ListBoxOption, &dune).click_accesskit();
                    h.run_steps(3);
                    let at = h.state().screen_of([0.0, 0.0]);
                    click_at(&mut h, at);
                }
            }
            h.run_steps(2);
            until_committed(&mut h);
            assert_eq!(version(&h), Some(wanted), "{list}: {:?}", h.state().said());
            h.state_mut().undo();
            until_committed(&mut h);
        }
        // A new map begun with its look and its paper.
        let mut recipe = h.state().start_recipe(MapKind::World);
        recipe.look = Some(fantasymapcraft_ui_egui::app::StartLook { pack: ID.to_owned(), look: LOOK.to_owned(), name: "Chalk".to_owned() });
        recipe.paper.as_mut().unwrap().pack = ID.to_owned();
        recipe.paper.as_mut().unwrap().preset = PAPER.to_owned();
        recipe.land = fantasymapcraft_ui_egui::app::StartLand::Empty;
        h.state_mut().start_map(recipe);
        h.run_steps(2);
        if h.query_by_label("Don't save").is_some() {
            click(&mut h, "Don't save");
        }
        assert!(step_until(&mut h, |h| h.state().session().map().is_some_and(|m| m.paper().is_some_and(|p| p.preset.id.as_str() == PAPER))));
        until_committed(&mut h);
        assert_eq!(version(&h), Some(wanted), "a new map");
    }
}

/// A package removed while the open map uses it leaves the map as it is, with a line that says what is missing and asks for its file at once;
/// added again, all is as it was. What is no package is refused in words, and nothing is kept of it; another package than the one that is
/// missing is told apart.
#[test]
fn a_map_says_what_it_lacks_until_the_package_is_back() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    add(&m, &mut h, 1);
    click(&mut h, "Add");
    rest(&mut h);
    press(&mut h, Modifiers::NONE, Key::Escape);
    h.state_mut().run("symbol.place", serde_json::json!({ "slot": "terrain.dune", "pack": ID, "x": 0, "y": 0 }));
    until_committed(&mut h);
    let map = h.state().session().map().unwrap().semantic_hash();
    h.state_mut().open_packages();
    rest(&mut h);
    click(&mut h, &format!("Remove… {NAME}"));
    assert!(ticked(&h, NAME), "it is asked first");
    click(&mut h, "Remove");
    rest(&mut h);
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert!(step_until(&mut h, |h| h.query_all_by_label_contains("1 symbol is shown as a box").next().is_some()), "{:?}", h.state().said());
    let named = format!("“{NAME}”");
    assert!(h.query_all_by_label_contains(&named).next().is_some() && h.query_all_by_label_contains(ID).next().is_none(), "by its name");
    m.fs.plant("user", &Name::new("bad.fmpack").unwrap(), b"no package");
    m.answers.0.borrow_mut().queued.push("bad.fmpack".to_owned());
    click(&mut h, "Add its file…");
    rest(&mut h);
    assert!(h.query_all_by_label_contains("“bad.fmpack” is not a FantasyMapCraft package").next().is_some());
    assert!(h.query_by_role_and_label(Role::Button, "Add").is_none());
    // Another version is not what the map needs, and that is said before it is added.
    let other = give(&m, 2);
    m.answers.0.borrow_mut().queued.push(other);
    click(&mut h, "Choose another file…");
    rest(&mut h);
    assert!(h.query_all_by_label_contains("This map needs version 1 of it, and this is version 2").next().is_some());
    click(&mut h, "Cancel");
    add(&m, &mut h, 1);
    assert!(h.query_all_by_label_contains("This map needs").next().is_none());
    click(&mut h, "Add");
    rest(&mut h);
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert!(step_until(&mut h, |h| h.state().lacks().is_none()));
    assert_eq!(h.state().session().map().unwrap().semantic_hash(), map);
    // "Not now" lets it be for this map.
    h.state_mut().open_packages();
    rest(&mut h);
    click(&mut h, &format!("Remove… {NAME}"));
    click(&mut h, "Remove");
    rest(&mut h);
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert!(step_until(&mut h, |h| h.query_by_label("Not now").is_some()));
    click(&mut h, "Not now");
    h.run_steps(3);
    assert!(h.query_by_label("Add its file…").is_none() && h.state().lacks().is_some());
}

/// A file larger than any package is refused in words; one that is given up while it is read is forgotten, and the next one chosen is shown.
#[test]
fn a_file_too_large_is_refused_and_one_given_up_is_forgotten() {
    let m = Machine::new();
    let mut h = m.editor();
    rest(&mut h);
    let large = vec![0; usize::try_from(fantasymapcraft_format::fmpack::MAX_FILE_BYTES).unwrap() + 1];
    m.fs.plant("user", &Name::new("large.fmpack").unwrap(), &large);
    let good = give(&m, 1);
    h.state_mut().take_package("large.fmpack");
    rest(&mut h);
    assert!(h.query_all_by_label_contains("“large.fmpack” was not added").next().is_some());
    assert!(h.query_all_by_label_contains("larger than a package can be").next().is_some());
    click(&mut h, "Close");
    // Read for as long as it takes to give it up.
    *m.on_read.hangs.write().unwrap() = Some("large.fmpack".to_owned());
    h.state_mut().take_package("large.fmpack");
    h.step();
    click(&mut h, "Cancel");
    *m.on_read.hangs.write().unwrap() = None;
    h.state_mut().take_package(&good);
    rest(&mut h);
    assert!(h.query_by_role_and_label(Role::Button, "Add").is_some() && h.query_all_by_label_contains("large.fmpack").next().is_none());
}

/// The drawings of the packages are made while the window is there to show them, and go on where they were when it is opened again.
#[test]
fn drawings_are_made_only_while_the_window_shows_them() {
    let m = Machine::new();
    let mut h = m.editor();
    rest(&mut h);
    assert_eq!(h.state().package_drawings(), (false, 0));
    h.state_mut().open_packages();
    assert!(step_until(&mut h, |h| h.state().package_drawings().1 > 0));
    press(&mut h, Modifiers::NONE, Key::Escape);
    h.run_steps(3);
    let (making, some) = h.state().package_drawings();
    assert!(!making && h.query_by_role_and_label(Role::Dialog, "Asset packages").is_none());
    h.state_mut().open_packages();
    assert!(step_until(&mut h, |h| h.state().package_drawings().0));
    assert!(step_until(&mut h, |h| !h.state().package_drawings().0), "it comes to an end");
    let all = h.state().package_drawings().1;
    let cards = h.query_all_by_role(Role::CheckBox).filter(|n| n.accesskit_node().label().is_some_and(|l| l.starts_with("Show, "))).count();
    assert!(all > some && all <= cards * 9, "{all} of {cards} cards, {some} before");
}

/// A map that lacks two packages says so in one line, which leads to the window; there each has a line of its own, by the name the map keeps of it.
#[test]
fn a_map_that_lacks_two_packages_leads_to_the_window() {
    use fantasymapcraft_doc::{Bookkeeping, LoadedMap};
    use serde_json::{Value, json};
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    for x in [-300, 300] {
        h.state_mut().run("symbol.place", json!({"slot": "terrain.boulder", "x": x, "y": 0, "seed": 1}));
        until_committed(&mut h);
    }
    let mut text = serde_json::to_value(h.state().session().map().unwrap()).unwrap();
    let packs = text["packs"].as_array_mut().unwrap();
    for (id, name) in [("cara.sand", "Sand"), ("ben.ice", "Ice")] {
        packs.push(json!({"id": id, "version": 1, "content_hash": vec![7; 32], "name": name}));
    }
    packs.sort_by_key(|p| p["id"].as_str().unwrap().to_owned());
    // Each symbol is one of a package of its own.
    let mut of = ["cara.sand", "ben.ice"].into_iter();
    fn ask(v: &mut Value, of: &mut impl Iterator<Item = &'static str>) {
        match v {
            Value::Object(o) if o.get("choice").is_some_and(|c| c["slot"]["slot"] == "terrain.boulder") => {
                let pack = json!({"id": of.next().unwrap(), "version": 1, "content_hash": vec![7; 32]});
                o.insert("choice".to_owned(), json!({"pinned": {"pack": pack, "symbol": "boulder"}}));
            }
            Value::Object(o) => o.values_mut().for_each(|v| ask(v, of)),
            Value::Array(a) => a.iter_mut().for_each(|v| ask(v, of)),
            _ => {}
        }
    }
    ask(&mut text, &mut of);
    let map = serde_json::from_value::<LoadedMap>(text).unwrap().into_map(&mut Bookkeeping::default()).unwrap();
    crate::open_map(&m, &mut h, map, "two.fmap");
    crate::until_drawn(&mut h);
    assert!(
        h.query_by_label_contains("This map uses 2 packages that are not here. 2 symbols are shown as boxes.").is_some(),
        "{:?}",
        h.state().canvas_notices()
    );
    click(&mut h, "See which…");
    rest(&mut h);
    for name in ["Sand", "Ice"] {
        let line = format!("This map uses the package “{name}”, which is not here. 1 symbol is shown as a box.");
        assert!(h.query_by_label(&line).is_some(), "{name}");
    }
}

/// The window is reached from the File menu, with a map and without one, and by Search, by what people look for; it says plainly that
/// nothing can be downloaded where no host does that; and a package's file let go over the window is looked at.
#[test]
fn the_window_is_found_and_takes_a_dropped_file() {
    let m = Machine::new();
    let mut h = m.editor();
    click(&mut h, "Asset packages…");
    rest(&mut h);
    assert!(h.query_by_role_and_label(Role::Dialog, "Asset packages").is_some(), "beside the looks and papers of the start screen");
    h.get_by_role_and_label(Role::RadioButton, "To download, packages").click();
    h.run_steps(2);
    assert!(h.query_all_by_label_contains("No packages can be downloaded here.").next().is_some());
    press(&mut h, Modifiers::NONE, Key::Escape);
    h.run_steps(2);
    new_world(&mut h);
    click(&mut h, "File");
    click(&mut h, "Asset packages…");
    rest(&mut h);
    assert!(h.query_by_role_and_label(Role::Dialog, "Asset packages").is_some());
    press(&mut h, Modifiers::NONE, Key::Escape);
    h.run_steps(2);
    for word in ["packs", "download"] {
        press(&mut h, CMD, Key::K);
        h.event(Event::Text(word.to_owned()));
        h.run_steps(3);
        press(&mut h, Modifiers::NONE, Key::Enter);
        rest(&mut h);
        assert!(h.query_by_role_and_label(Role::Dialog, "Asset packages").is_some(), "{word}");
        press(&mut h, Modifiers::NONE, Key::Escape);
        h.run_steps(2);
    }
    let name = give(&m, 1);
    h.input_mut().dropped_files.push(Arc::new(LetGo(name.into())));
    h.step();
    rest(&mut h);
    assert!(h.query_by_role_and_label(Role::Dialog, "Add a package").is_some() && h.query_all_by_label_contains(NAME).next().is_some());
}
