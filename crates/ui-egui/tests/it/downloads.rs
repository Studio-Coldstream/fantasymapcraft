//! "To download" (D357, D363) against a host of the test's own: when places are looked at, what is said of them, the way to give an address, and how
//! what was fetched comes to be asked about and never added by itself.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use fantasymapcraft_base::io::DirCap as _;
use fantasymapcraft_pack::list::{Address, Entry, PackageFile};
use fantasymapcraft_pack::{Pack, Sha256};
use fantasymapcraft_testkit::test_pack::{ID, NAME, file};
use fantasymapcraft_ui_egui::{Downloads, Editor, FetchState, Listing, LookState, NoListing, NotFetched, Offer, Place, Wanted};
use serde_json::json;

use crate::{CMD, Machine, click, focused_label, new_world, press, step_until, until_committed};

#[derive(Default)]
struct Host {
    key: bool,
    asked: BTreeMap<Place, i64>,
    states: BTreeMap<Place, LookState>,
    fetched: FetchState,
    did: Vec<String>,
}

#[derive(Clone, Default)]
struct Shared(Rc<RefCell<Host>>);

type Wake = Arc<dyn Fn() + Send + Sync>;

fn called(place: &Place) -> String {
    if let Place::Theirs(address) = place { address.text().to_owned() } else { "ours".to_owned() }
}

impl Downloads for Shared {
    fn knows_a_key(&self) -> bool {
        self.0.borrow().key
    }
    fn asked_ms(&self, place: &Place) -> Option<i64> {
        self.0.borrow().asked.get(place).copied()
    }
    fn look(&mut self, place: &Place, now: Option<i64>, _: Wake) {
        let mut host = self.0.borrow_mut();
        host.did.push(format!("{} {}", if now.is_some() { "ask" } else { "recall" }, called(place)));
        if let Some(now) = now {
            host.asked.insert(place.clone(), now);
        }
    }
    fn looked(&mut self, place: &Place) -> LookState {
        self.0.borrow().states.get(place).cloned().unwrap_or_default()
    }
    fn forget(&mut self, place: &Place) {
        self.0.borrow_mut().states.remove(place);
    }
    fn fetch(&mut self, wanted: &Wanted, _: Wake) {
        let what = match wanted {
            Wanted::Offer(place, entry) => format!("{} {} from {}", entry.name, entry.version, called(place)),
            Wanted::Link { typed, on } => on.clone().unwrap_or_else(|| typed.text().to_owned()),
        };
        let mut host = self.0.borrow_mut();
        host.did.push(format!("fetch {what}"));
        host.fetched = FetchState::Fetching { done: 0, total: 1000 };
    }
    fn fetched(&mut self) -> FetchState {
        let mut host = self.0.borrow_mut();
        if matches!(host.fetched, FetchState::Fetching { .. }) { host.fetched.clone() } else { std::mem::take(&mut host.fetched) }
    }
    fn stop(&mut self) {
        self.0.borrow_mut().fetched = FetchState::Failed(NotFetched::Stopped);
    }
}

impl Shared {
    fn with_a_key() -> Shared {
        let host = Shared::default();
        host.0.borrow_mut().key = true;
        host
    }

    fn did(&self) -> Vec<String> {
        std::mem::take(&mut self.0.borrow_mut().did)
    }

    fn has(&self, h: &mut Harness<'_, Editor>, place: &Place, state: LookState) {
        self.0.borrow_mut().states.insert(place.clone(), state);
        h.run_steps(3);
    }

    fn comes(&self, h: &mut Harness<'_, Editor>, state: FetchState) {
        self.0.borrow_mut().fetched = state;
        h.run_steps(2);
        assert!(step_until(h, |h| !h.state().packages_at_work()));
        h.run_steps(3);
    }
}

fn editor(m: &Machine, host: &Shared) -> Harness<'static, Editor> {
    m.editor_then(true, |e| e.set_downloads(Box::new(host.clone())))
}

/// Opens the window at "To download".
fn open(h: &mut Harness<'_, Editor>) {
    h.state_mut().open_packages();
    assert!(step_until(h, |h| !h.state().packages_at_work()));
    h.get_by_role_and_label(Role::RadioButton, "To download, packages").click();
    h.run_steps(3);
}

fn close(h: &mut Harness<'_, Editor>) {
    press(h, Modifiers::NONE, Key::Escape);
    h.run_steps(2);
}

fn says(h: &Harness<'_, Editor>, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

/// What a list says of version `n` of the test package.
fn entry(n: u32) -> Entry {
    let bytes = file(n).unwrap().0;
    let pack: Pack = fantasymapcraft_tools::shelf::read(&bytes, &[], &mut || true).unwrap();
    Entry::of(&pack, PackageFile::read("test.fmpack").unwrap(), bytes.len() as u64, Sha256([n as u8; 32])).unwrap()
}

fn here(entries: impl IntoIterator<Item = Entry>) -> LookState {
    let offers = entries.into_iter().map(|entry| Offer { entry: Arc::new(entry), pack: None }).collect();
    LookState::Here(Arc::new(Listing { offers, ..Listing::default() }))
}

fn theirs(text: &str) -> Place {
    Place::Theirs(Address::read(text).unwrap())
}

fn type_link(h: &mut Harness<'_, Editor>, text: &str) {
    h.get_by_role_and_label(Role::TextInput, "Link").focus();
    h.run_steps(2);
    press(h, CMD, Key::A);
    h.event(egui::Event::Text(text.to_owned()));
    h.run_steps(2);
    press(h, Modifiers::NONE, Key::Enter);
    h.run_steps(3);
}

/// Our list is asked for as "To download" is opened and not before, and by itself not again within the hour, in this start or the next; with the switch in
/// Help off only when the person says so.
#[test]
fn our_list_is_looked_at_as_it_is_opened_and_once_an_hour() {
    let mut m = Machine::new();
    let host = Shared::with_a_key();
    let mut h = editor(&m, &host);
    h.state_mut().open_packages();
    h.run_steps(5);
    assert!(host.did().is_empty());
    close(&mut h);
    open(&mut h);
    assert_eq!(host.did(), ["ask ours"]);
    host.has(&mut h, &Place::Ours, here([entry(1)]));
    assert!(says(&h, NAME));
    close(&mut h);
    open(&mut h);
    assert!(host.did().is_empty() && says(&h, NAME));
    click(&mut h, "Look again, From FantasyMapCraft");
    assert_eq!(host.did(), ["ask ours"]);
    drop(h);
    host.0.borrow_mut().states.clear();
    for (minutes, does) in [(59, "recall ours"), (61, "ask ours"), (-200, "ask ours")] {
        let at = m.now_ms;
        m.now_ms += minutes * 60_000;
        host.0.borrow_mut().asked.insert(Place::Ours, at);
        let mut h = editor(&m, &host);
        open(&mut h);
        assert_eq!(host.did(), [does], "{minutes}");
        m.now_ms = at;
    }
    host.0.borrow_mut().asked.clear();
    let mut h = editor(&m, &host);
    h.state_mut().run("settings.set", json!({ "key": "updates.at_start", "value": false }));
    open(&mut h);
    assert_eq!(host.did(), ["recall ours"]);
    click(&mut h, "Look for packages, From FantasyMapCraft");
    assert_eq!(host.did(), ["ask ours"]);
}

/// Without a key of ours nobody is asked: the page says that there is nothing yet, and has the way to add an address.
#[test]
fn without_a_key_there_is_nothing_of_ours_yet() {
    let (m, host) = (Machine::new(), Shared::default());
    let mut h = editor(&m, &host);
    open(&mut h);
    assert!(says(&h, "No packages are offered here yet.") && host.did().is_empty());
    assert!(h.query_by_role_and_label(Role::Button, "Choose a folder…").is_some() && h.query_by_label_contains("Look for packages").is_none());
}

/// A package is fetched as the person asks, can be stopped, and is then asked about as one from a file is: nothing is added by itself. Where it is
/// from, and that nobody has checked it, is told on its card and before it is added.
#[test]
fn what_is_fetched_is_asked_about_and_not_added() {
    let (m, host) = (Machine::new(), Shared::with_a_key());
    let mut h = editor(&m, &host);
    open(&mut h);
    type_link(&mut h, "https://Example.org/anna");
    let place = theirs("https://example.org/anna");
    assert_eq!(host.did(), ["ask ours", "ask https://example.org/anna/packages.toml"]);
    host.has(&mut h, &place, here([entry(1), entry(2)]));
    assert!(says(&h, "The link is in your list. None of its packages is added yet."));
    let from = "From https://example.org/anna/packages.toml. Nobody has checked it";
    assert!(says(&h, from));
    let get = format!("Download {NAME}");
    assert_eq!(h.query_all_by_label(&get).count(), 1, "the newest version alone");
    h.get_by_role_and_label(Role::Button, &get).focus();
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(2);
    assert_eq!(host.did(), [format!("fetch {NAME} 2 from https://example.org/anna/packages.toml")]);
    let stop = format!("Stop {NAME}");
    assert_eq!(focused_label(&h), Some(stop.clone()), "the keyboard stays with it");
    host.comes(&mut h, FetchState::Fetching { done: 400_000, total: 1_000_000 });
    assert!(says(&h, "0.4 of 1.0 MB"));
    // Its Stop is there also where its card is not: in the other part, and where the list has it no more.
    h.get_by_role_and_label(Role::RadioButton, "Installed (6), packages").click();
    h.run_steps(3);
    assert!(h.query_by_label(&stop).is_some());
    h.get_by_role_and_label(Role::RadioButton, "To download, packages").click();
    host.has(&mut h, &place, here([]));
    assert!(h.query_by_label(&stop).is_some());
    host.has(&mut h, &place, here([entry(1), entry(2)]));
    h.get_by_label(&stop).focus();
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(3);
    assert!(says(&h, "Stopped. Nothing was added."));
    assert_eq!(focused_label(&h), Some(format!("Try again, {NAME}")));

    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(2);
    assert_eq!(host.did().last().map(String::as_str), Some(format!("fetch {NAME} 2 from https://example.org/anna/packages.toml").as_str()));
    host.comes(&mut h, FetchState::Here(file(2).unwrap().0.into()));
    let told = h.get_by_role_and_label(Role::Dialog, "Add a package").accesskit_node().description().unwrap_or_default();
    assert!(told.contains(from), "{told}");
    assert!(m.fs.dir("packs").list().unwrap().iter().all(|e| !e.name.as_str().ends_with(".fmpack")), "nothing is added");
    assert_eq!(focused_label(&h).as_deref(), Some("Cancel"));
    click(&mut h, "Add");
    assert!(step_until(&mut h, |h| !h.state().packages_at_work()));
    h.run_steps(3);
    assert!(says(&h, "You have it") && h.query_by_label(&get).is_none(), "the list is gone on with");

    // One that calls itself newer: only ours is taken at its word.
    let mut newer = entry(2);
    newer.version = 3;
    host.has(&mut h, &place, here([newer.clone()]));
    assert!(says(&h, &format!("It says it is a newer version of your “{NAME}”.")) && !says(&h, "This is a newer version."));
    host.has(&mut h, &Place::Ours, here([newer]));
    assert!(says(&h, "This is a newer version. You have version 2."));
    host.has(&mut h, &Place::Ours, here([]));
    // What came is not what the list told of.
    h.get_by_label(&get).click_accesskit();
    h.run_steps(2);
    host.comes(&mut h, FetchState::Here(file(1).unwrap().0.into()));
    assert!(says(&h, "It is not the package its list tells of.") && h.query_by_role_and_label(Role::Button, "Add").is_none());
    assert!(h.query_by_role_and_label(Role::Dialog, "Not added").is_some());
}

/// A link that leads on to another place is asked about, with the keyboard on Stop, and followed only where the person says so. The link stays in its field until
/// what it is of has come.
#[test]
fn a_link_that_leads_on_is_asked_about() {
    let (m, host) = (Machine::new(), Shared::default());
    let mut h = editor(&m, &host);
    open(&mut h);
    let link = "https://example.org/x.fmpack";
    let typed = |h: &Harness<'_, Editor>| h.get_by_role_and_label(Role::TextInput, "Link").accesskit_node().value().unwrap_or_default();
    let on = "https://files.example.com/kept/1?for=a+moment";
    type_link(&mut h, link);
    host.comes(&mut h, FetchState::Failed(NotFetched::LeadsOn(on.to_owned())));
    assert!(says(&h, "This link leads on to files.example.com. Go there?") && !says(&h, "a+moment"));
    assert_eq!((focused_label(&h).as_deref(), typed(&h).as_str()), (Some("Stop"), link));
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(3);
    assert_eq!((host.did(), focused_label(&h).as_deref(), typed(&h).as_str()), (vec![format!("fetch {link}")], Some("Link"), link));
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(2);
    host.comes(&mut h, FetchState::Failed(NotFetched::LeadsOn(on.to_owned())));
    click(&mut h, "Go there");
    h.run_steps(2);
    assert_eq!(host.did(), [format!("fetch {link}"), format!("fetch {on}")]);
    host.comes(&mut h, FetchState::Failed(NotFetched::NotThere));
    assert!(says(&h, "There is no file at this link.") && focused_label(&h).as_deref() == Some("Link") && typed(&h) == link);
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(2);
    host.comes(&mut h, FetchState::Here(file(1).unwrap().0.into()));
    let told = h.get_by_role_and_label(Role::Dialog, "Add a package").accesskit_node().description().unwrap_or_default();
    assert!(told.contains(&format!("From {link}. Nobody has checked it")), "{told}");
    click(&mut h, "Cancel");
    h.run_steps(3);
    assert_eq!(typed(&h), "");
}

/// With large text the buttons come after all there is to know: the question is met before Add, which is not in sight from the start, and the keyboard is at the
/// beginning of the text.
#[test]
fn with_large_text_the_question_comes_before_add() {
    let (m, host) = (Machine::new(), Shared::default());
    let mut h = editor(&m, &host);
    h.state_mut().run("settings.set", json!({ "key": "appearance.text_size", "value": 200 }));
    for n in [1, 2] {
        m.fs.plant("user", &fantasymapcraft_base::io::Name::new("test.fmpack").unwrap(), &file(n).unwrap().0);
        h.state_mut().take_package("test.fmpack");
        assert!(step_until(&mut h, |h| h.query_by_role_and_label(Role::Button, "Add").is_some()));
        h.run_steps(5);
        if n == 1 {
            h.get_by_role_and_label(Role::Button, "Add").click_accesskit();
            assert!(step_until(&mut h, |h| h.query_by_role_and_label(Role::Dialog, "Add a package").is_none() && !h.state().packages_at_work()));
            close(&mut h);
        }
    }
    let top = |h: &Harness<'_, Editor>, role, name: &str| h.get_by_role_and_label(role, name).rect().top();
    let add = top(&h, Role::Button, "Add");
    assert!(add > h.ctx.content_rect().bottom(), "{add}");
    assert!(top(&h, Role::RadioButton, "No, keep them apart") < add);
    assert!(h.query_all_by_label(NAME).any(|n| n.accesskit_node().is_focused()));
}

/// One that comes when its window is closed waits, is told of, and is asked about when the window is opened.
#[test]
fn what_comes_after_the_window_was_closed_waits_for_it() {
    let (m, host) = (Machine::new(), Shared::with_a_key());
    let mut h = editor(&m, &host);
    open(&mut h);
    type_link(&mut h, "https://example.org/x.fmpack");
    assert_eq!(host.did(), ["ask ours", "fetch https://example.org/x.fmpack"]);
    assert!(h.state().session().map().is_none());
    close(&mut h);
    host.comes(&mut h, FetchState::Here(file(1).unwrap().0.into()));
    assert!(h.query_by_role(Role::Dialog).is_none() && h.state().said().unwrap_or_default().contains("has been downloaded"), "{:?}", h.state().said());
    h.state_mut().open_packages();
    h.run_steps(2);
    assert!(step_until(&mut h, |h| h.query_by_role_and_label(Role::Button, "Add").is_some()));
}

/// A link or a folder is kept once something was found there, and between two starts; one that is refused, is none or is here already is not, says why and stays
/// in its field. A folder is looked at whenever the page is opened.
#[test]
fn links_and_folders_are_kept_once_they_were_found() {
    let mut m = Machine::new();
    let folder = fantasymapcraft_testkit::kill::process::TempFolder(
        std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("addresses-{:x}", u128::from_le_bytes(fantasymapcraft_platform::authority::session_nonce()))),
    );
    m.data = Some(Arc::new(fantasymapcraft_platform::authority::AppPrivate::at(folder.0.clone()).unwrap()));
    let host = Shared::default();
    let mut h = editor(&m, &host);
    open(&mut h);
    let typed = |h: &Harness<'_, Editor>| h.get_by_role_and_label(Role::TextInput, "Link").accesskit_node().value().unwrap_or_default();
    for (text, why) in [("http://example.org/a", "begins with http://"), ("example.org/a", "not a whole link")] {
        type_link(&mut h, text);
        assert!(says(&h, why) && typed(&h) == text, "{text}");
        assert_eq!(focused_label(&h).as_deref(), Some("Link"));
    }
    assert!(host.did().is_empty());
    m.answers.0.borrow_mut().queued.push("/home/anna/packages".to_owned());
    click(&mut h, "Choose a folder…");
    h.run_steps(2);
    host.has(&mut h, &theirs("/home/anna/packages"), here([]));
    assert!(says(&h, "The folder is in your list. None of its packages is added yet."));
    type_link(&mut h, "/home/anna/packages");
    assert!(says(&h, "This is in your list already."));
    let link = "https://example.org/a";
    type_link(&mut h, link);
    assert_eq!(host.did(), ["ask /home/anna/packages", "ask https://example.org/a/packages.toml"]);
    host.has(&mut h, &theirs(link), LookState::Failed(NoListing::Elsewhere("example.com".to_owned())));
    assert!(says(&h, "leads on to example.com, so it was not followed") && !says(&h, "The link is in your list"));
    assert!(typed(&h) == link && h.query_by_label_contains("From a link").is_none());
    host.has(&mut h, &theirs(link), here([]));
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(4);
    assert!(says(&h, "The link is in your list.") && typed(&h).is_empty());
    host.did();
    drop(h);

    let mut h = editor(&m, &host);
    open(&mut h);
    assert_eq!(host.did(), ["ask /home/anna/packages", "recall https://example.org/a/packages.toml"], "the web not within the hour");
    h.get_by_label("Remove from this list: https://example.org/a/packages.toml").click_accesskit();
    h.run_steps(3);
    assert!(h.query_by_label_contains("From a link").is_none() && says(&h, "Files and packages you have added stay."));
    drop(h);
    let mut h = editor(&m, &host);
    open(&mut h);
    assert_eq!(host.did(), ["ask /home/anna/packages"]);
}

/// A map that lacks a package that a list known here has offers to download it: that very version, asked about before it is added, and the map is whole again. Nobody
/// on the web is asked for that before the person says so.
#[test]
fn a_map_gets_what_it_lacks_from_a_list() {
    let (m, host) = (Machine::new(), Shared::with_a_key());
    m.fs.plant("user", &fantasymapcraft_base::io::Name::new("test.fmpack").unwrap(), &file(1).unwrap().0);
    let mut h = editor(&m, &host);
    new_world(&mut h);
    h.state_mut().take_package("test.fmpack");
    assert!(step_until(&mut h, |h| h.query_by_role_and_label(Role::Button, "Add").is_some()));
    click(&mut h, "Add");
    assert!(step_until(&mut h, |h| !h.state().packages_at_work()));
    close(&mut h);
    h.state_mut().run("symbol.place", json!({ "slot": "terrain.dune", "pack": ID, "x": 0, "y": 0 }));
    until_committed(&mut h);
    h.state_mut().open_packages();
    h.run_steps(2);
    click(&mut h, &format!("Remove… {NAME}"));
    click(&mut h, "Remove");
    assert!(step_until(&mut h, |h| !h.state().packages_at_work()));
    close(&mut h);
    assert!(step_until(&mut h, |h| h.query_by_label("Add its file…").is_some()));
    h.run_steps(3);
    assert_eq!(host.did(), ["recall ours"]);
    host.has(&mut h, &Place::Ours, here([entry(2)]));
    assert!(h.query_by_label("Download").is_none(), "another version is not what it lacks");
    host.has(&mut h, &Place::Ours, here([entry(2), entry(1)]));
    assert!(says(&h, "It is in FantasyMapCraft's own list."));
    click(&mut h, "Download");
    h.run_steps(2);
    assert!(host.did().contains(&format!("fetch {NAME} 1 from ours")));
    host.comes(&mut h, FetchState::Here(file(1).unwrap().0.into()));
    click(&mut h, "Add");
    assert!(step_until(&mut h, |h| h.state().lacks().is_none()));
}

/// A package that our list withdrew is offered to nobody, and who has it is told why.
#[test]
fn a_withdrawn_package_is_told_to_who_has_it() {
    let (m, host) = (Machine::new(), Shared::with_a_key());
    m.fs.plant("user", &fantasymapcraft_base::io::Name::new("test.fmpack").unwrap(), &file(1).unwrap().0);
    let mut h = editor(&m, &host);
    let mut old = entry(1);
    old.withdrawn = Some("Two drawings were not its maker's".to_owned());
    open(&mut h);
    host.has(&mut h, &Place::Ours, here([old]));
    assert!(says(&h, "No packages are offered here yet.") && !says(&h, "Two drawings"));
    close(&mut h);
    h.state_mut().take_package("test.fmpack");
    assert!(step_until(&mut h, |h| h.query_by_role_and_label(Role::Button, "Add").is_some()));
    click(&mut h, "Add");
    assert!(step_until(&mut h, |h| !h.state().packages_at_work()));
    h.run_steps(3);
    assert!(says(&h, "FantasyMapCraft's list offers it no more: “Two drawings were not its maker's”"));
}

/// A long list shows some of its cards at first, and a little picture that is none is not shown.
#[test]
fn a_long_list_is_shown_in_parts() {
    let (m, host) = (Machine::new(), Shared::with_a_key());
    let mut h = editor(&m, &host);
    open(&mut h);
    let many = (0..90).map(|n| {
        let mut one = entry(1);
        (one.id, one.name) = (fantasymapcraft_pack::PackId::new(format!("anna.p{n}")).unwrap(), format!("Package {n}"));
        (one.sha256, one.preview) = (Sha256([n; 32]), Some(vec![n; 100]));
        one
    });
    host.has(&mut h, &Place::Ours, here(many));
    let cards =
        |h: &Harness<'_, Editor>| h.query_all_by_role(Role::Button).filter(|n| n.accesskit_node().label().is_some_and(|l| l.starts_with("Download "))).count();
    let first = cards(&h);
    assert!(first > 0 && first < 90);
    h.get_by_label("Show 40 more").click_accesskit();
    h.run_steps(2);
    assert!(cards(&h) > first);
}
