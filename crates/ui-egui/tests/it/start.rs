//! Start and its setup (R5 V8a, the V8 brief §2 "Start and its setup", review rulings 1, 6 and
//! 7, verify ruling 1), driven by `Editor::start_map`: one Start is one replacement whose
//! follow-ups run only on the map it made; setup is one state, the map not editable and its first
//! file write held back until every step has settled; a failed step keeps what committed and
//! says so. A [`super::Gate`] holds a write where a test needs it in flight.

use std::sync::atomic::Ordering;
use std::time::Duration;

use egui::accesskit::Role;
use egui::{Event, Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use fantasymapcraft_base::MapId;
use fantasymapcraft_base::io::Name;
use fantasymapcraft_doc::{MapKind, SemanticHash};
use fantasymapcraft_engine::Session;
use fantasymapcraft_format::BundleLimits;
use fantasymapcraft_testkit::memfs::Fault;
use fantasymapcraft_tools::world::LandKind;
use fantasymapcraft_ui_egui::{Editor, StartLand, StartLook, StartRecipe};
use serde_json::json;

use super::{
    CMD, DRAWN_WITHIN, Machine, asked, click, fill_triangle_by_clicks, focused_label, land_objects, new_world, press, set_up, start_empty, tab_to,
    until_committed, until_drawn, written,
};

/// The semantic hash of the map the maps folder's file `name` holds.
fn file_hash(m: &Machine, name: &str) -> SemanticHash {
    Session::from_bundle(&m.disk.read(name).unwrap(), None, &BundleLimits::default()).unwrap().map().unwrap().semantic_hash()
}

/// The open map's committed hash.
fn hash(h: &Harness<'_, Editor>) -> SemanticHash {
    h.state().session().map().unwrap().semantic_hash()
}

fn map_id(h: &Harness<'_, Editor>) -> MapId {
    h.state().session().map().unwrap().meta().id
}

fn said(h: &Harness<'_, Editor>) -> String {
    h.state().said().unwrap_or_default().to_owned()
}

fn has_paper(h: &Harness<'_, Editor>) -> bool {
    h.state().session().map().unwrap().paper().is_some()
}

/// The maps folder's file the open map is written to.
fn own_file(m: &Machine, h: &Harness<'_, Editor>) -> String {
    m.disk.maps().into_iter().find(|n| h.state().path().is_some_and(|p| p.ends_with(n.as_str()))).unwrap()
}

/// The defaults for World (paper, generated land), with the detail kept low for the tests' time.
fn world(h: &Harness<'_, Editor>) -> StartRecipe {
    let mut recipe = h.state().start_recipe(MapKind::World);
    if let StartLand::Generated(g) = &mut recipe.land {
        g.detail = 2;
    }
    recipe
}

/// Draws frames until the setup has ended (at most 30), its steps' results waited for.
fn until_set_up(h: &mut Harness<'_, Editor>) {
    for _ in 0..30 {
        if !h.state().setting() {
            return;
        }
        assert!(h.state_mut().wait_for_engine(DRAWN_WITHIN), "the engine's work did not come back");
        h.step();
    }
    panic!("the setup did not end: {:?}", h.state().said());
}

/// A map made and saved in the maps folder as `name`, then closed cleanly: its id.
pub(crate) fn closed_map(m: &Machine, name: &str) -> MapId {
    let mut h = m.editor();
    new_world(&mut h);
    m.answers.push(&format!("maps/{name}"));
    press(&mut h, CMD, Key::S);
    written(&mut h);
    let id = map_id(&h);
    assert!(h.state_mut().request_quit(), "{}", said(&h));
    id
}

/// Ruling 1: a Start that does not make its map runs its follow-ups on no map. A held write makes
/// the close of A time out, so Start is refused; then B is opened: neither gains paper or land.
/// The close prompt cancelled, and a newer Start superseding an asked one, likewise.
#[test]
fn a_refused_start_runs_no_follow_up_on_any_map() {
    let m = Machine::new();
    let b = "b.fmap".to_owned();
    let b_id = closed_map(&m, &b);
    let b_hash = file_hash(&m, &b);
    let mut h = m.editor();
    h.state_mut().set_write_wait(Duration::from_millis(200));
    new_world(&mut h);
    m.answers.push("maps/a.fmap");
    press(&mut h, CMD, Key::S);
    written(&mut h);
    fill_triangle_by_clicks(&mut h);
    h.run_steps(3);
    let (a_id, a_hash, a_file) = (map_id(&h), hash(&h), own_file(&m, &h));
    m.disk.gate.arm();
    press(&mut h, CMD, Key::S);
    assert!(m.disk.gate.wait_held(), "A's save is in flight");
    let recipe = world(&h);
    h.state_mut().start_map(recipe);
    assert!(said(&h).contains("not closed") && said(&h).contains("No new map was made"), "{}", said(&h));
    assert_eq!((map_id(&h), hash(&h)), (a_id, a_hash), "A stays open as it was");
    m.disk.gate.release();
    written(&mut h);
    h.run_steps(5);
    // A was made on Empty sea with its paper (R5 V8b): nothing ran on it if it is as it was.
    assert!(!h.state().setting() && hash(&h) == a_hash, "nothing ran on A");
    m.answers.push(&format!("maps/{b}"));
    press(&mut h, CMD, Key::O);
    h.run_steps(5);
    assert_eq!(map_id(&h), b_id, "{}", said(&h));
    assert!(!h.state().setting() && land_objects(h.state()) == 0, "nothing ran on B");
    assert_eq!(hash(&h), b_hash, "B as its file holds it (its paper the one it was made with)");
    assert_eq!(file_hash(&m, &a_file), a_hash, "A's file holds A as it was");
    assert!(!m.disk.gate.overran());

    // Without a data folder a map has no file: Start asks first. Cancel, and nothing follows.
    let mut h = m.editor_with(false);
    new_world(&mut h);
    let (first, first_hash) = (map_id(&h), hash(&h));
    let recipe = world(&h);
    h.state_mut().start_map(recipe);
    h.run_steps(2);
    click(&mut h, "Cancel");
    h.run_steps(3);
    assert_eq!(map_id(&h), first);
    assert!(!h.state().setting() && hash(&h) == first_hash && land_objects(h.state()) == 0, "{}", said(&h));
    // A newer Start supersedes one still asked for: only the newer is made, with its own steps.
    let recipe = world(&h);
    h.state_mut().start_map(recipe);
    let battle = h.state().start_recipe(MapKind::Battle);
    h.state_mut().start_map(battle);
    h.run_steps(2);
    click(&mut h, "Don't save");
    until_set_up(&mut h);
    let map = h.state().session().map().unwrap();
    assert!(map.meta().id != first && map.kind() == MapKind::Battle && map.paper().is_none(), "{}", said(&h));
}

/// Ruling 7: until every step has settled the map is not editable (an edit and an editing key
/// are refused, saying "Making your map…"), the title says so and nothing is announced as made;
/// then one announcement, and editing works. A quit asked meanwhile waits, then goes on.
#[test]
fn setup_ends_only_when_every_step_has_settled() {
    let m = Machine::new();
    let mut h = m.editor();
    let recipe = world(&h);
    h.state_mut().start_map(recipe);
    // An editing key is refused. Pressed only, in one frame: one that is laid out twice, as when the tool row changes its rows, takes
    // up a step of the setup each time, and the setup has two.
    h.event(Event::Key { key: Key::B, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE });
    h.step();
    assert!(h.state().setting() && h.state().brush().is_none(), "B is refused: {}", said(&h));
    assert!(said(&h).contains("Making your map…"), "{}", said(&h));
    let mut frames = 1;
    while h.state().setting() {
        assert_eq!(h.state().save_text(), ("Making your map…".to_owned(), false));
        assert!(!said(&h).contains("Made a new"), "{}", said(&h));
        h.state_mut().run("layer.add", json!({ "core": "world.land", "name": "Early" }));
        assert!(said(&h).contains("Making your map…"), "{}", said(&h));
        assert!(h.state().pending().iter().all(|p| p.tool != "layer.add"), "the edit is refused");
        assert!(h.state_mut().wait_for_engine(DRAWN_WITHIN), "the engine's work did not come back");
        h.step();
        frames += 1;
        assert!(frames < 1000, "the setup ended");
    }
    assert!(frames >= 2, "two steps, one after the other: {frames}");
    assert!(has_paper(&h) && land_objects(h.state()) > 0);
    assert_eq!(said(&h).matches("Made a new").count(), 1, "{}", said(&h));
    assert!(said(&h).starts_with("Made a new World map"), "{}", said(&h));
    written(&mut h);
    let nodes = h.state().session().map().unwrap().layer(fantasymapcraft_doc::CoreKind::WorldLand).unwrap().nodes.len();
    h.state_mut().run("layer.add", json!({ "core": "world.land", "name": "After" }));
    until_committed(&mut h);
    let after = h.state().session().map().unwrap().layer(fantasymapcraft_doc::CoreKind::WorldLand).unwrap().nodes.len();
    assert_eq!(after, nodes + 1, "editing works");

    let recipe = world(&h);
    h.state_mut().start_map(recipe);
    h.run_steps(2);
    click(&mut h, "Don't save");
    assert!(h.state().setting());
    assert!(!h.state_mut().request_quit(), "the quit waits for the setup");
    until_set_up(&mut h);
    h.step();
    assert!(asked(&h, "Save changes?"), "after setup, quit asks before discarding the unsaved map");
    click(&mut h, "Don't save");
    assert!(h.state().is_closed(), "then it goes on: {}", said(&h));
}

/// D170, ruling 7: Start claims no `.fmap` file during or after setup; Ctrl S is refused while
/// setup runs, and once setup ends asks for a name (defaulting to the title in the maps folder)
/// and writes the map with its paper and land.
#[test]
fn start_claims_no_file_and_ctrl_s_waits_until_setup_ends() {
    let m = Machine::new();
    let mut h = m.editor();
    let recipe = world(&h);
    h.state_mut().start_map(recipe);
    while h.state().setting() {
        h.state_mut().save(false);
        assert!(said(&h).contains("Making your map…"), "Ctrl S refused during setup: {}", said(&h));
        assert!(m.disk.maps().is_empty(), "no file while the setup runs: {:?}", m.disk.maps());
        h.step();
    }
    assert!(has_paper(&h) && land_objects(h.state()) > 0, "{}", said(&h));
    assert!(m.disk.maps().is_empty(), "Start claims no file: {:?}", m.disk.maps());
    assert_eq!(m.disk.replaced.load(Ordering::SeqCst), 0, "no write at Start");
    assert_eq!(h.state().save_text(), ("Edited, not saved".to_owned(), false));

    m.answers.push("maps/my-world.fmap");
    press(&mut h, CMD, Key::S);
    written(&mut h);
    assert_eq!(m.answers.last_save(), Some(("Untitled.fmap".to_owned(), Some("maps".to_owned()))));
    assert_eq!(m.disk.replaced.load(Ordering::SeqCst), 1, "one write on Ctrl S");
    assert_eq!(file_hash(&m, &own_file(&m, &h)), hash(&h), "the file holds the map with its paper and land");
    assert_eq!(h.state().save_text(), ("Saved".to_owned(), false));
}

/// A look or a paper that cannot be set stops the steps after it, which are named; land that cannot
/// be generated keeps the paper. Each is said as "Made the map, but …", claims no file until saved, and Ctrl S writes
/// the map as it is.
#[test]
fn a_failed_step_keeps_what_committed_and_says_so() {
    let cases = [("its look", "Left out too: the paper, the land."), ("the paper", "Left out too: the land."), ("the land", "")];
    for (what, left_out) in cases {
        let m = Machine::new();
        let mut h = m.editor();
        let mut recipe = world(&h);
        match (what, &mut recipe.land) {
            ("its look", _) => recipe.look = Some(StartLook { pack: "world-pencil".into(), look: "no-such-look".into(), name: "No such look".into() }),
            ("the paper", _) => recipe.paper.as_mut().unwrap().preset = "no-such-paper".into(),
            (_, StartLand::Generated(g)) => g.land_share = 0.0,
            (_, StartLand::Empty | StartLand::Page) => panic!("a world starts with generated land"),
        }
        h.state_mut().start_map(recipe);
        until_set_up(&mut h);
        assert!(said(&h).starts_with(&format!("Made the map, but {what} could not be made")), "{}", said(&h));
        assert!(said(&h).contains(left_out) && said(&h).contains("Left out too") != left_out.is_empty(), "{}", said(&h));
        assert_eq!(has_paper(&h), what == "the land", "what committed stays");
        assert_eq!(land_objects(h.state()), 0, "no land");
        assert!(m.disk.maps().is_empty(), "no file written automatically");
        m.answers.push("maps/partial.fmap");
        press(&mut h, CMD, Key::S);
        written(&mut h);
        assert_eq!(m.disk.replaced.load(Ordering::SeqCst), 1, "written once on Ctrl S");
        assert_eq!(file_hash(&m, &own_file(&m, &h)), hash(&h), "as it is");
    }
}

/// A fault in the journal's write during the setup leaves a step in doubt: the setup ends, said
/// as "Made the map, but …", the title shows row 1 with Retry, and Save elsewhere… writes the
/// committed map.
#[test]
fn a_journal_failure_during_setup_ends_it_and_shows_retry() {
    let found = (0..64u64).flat_map(|step| [Fault::SyncFails, Fault::PartialWrite { keep: 10 }].map(move |f| (step, f))).find_map(|(step, fault)| {
        let m = Machine::new();
        let mut h = m.editor();
        let mut recipe = world(&h);
        // One step, so each try is short.
        recipe.land = StartLand::Empty;
        h.state_mut().start_map(recipe);
        m.fs.inject(m.fs.ops() + step, fault);
        until_set_up(&mut h);
        h.state().session().in_doubt()?;
        Some((m, h))
    });
    let (m, mut h) = found.expect("a write or sync failure left the paper in doubt");
    assert!(said(&h).starts_with("Made the map, but the paper"), "{}", said(&h));
    let (text, bad) = h.state().save_text();
    assert!(bad && text.contains("Editing is paused"), "{text}");
    assert!(h.state().save_actions().contains(&"Retry"));
    assert!(m.disk.maps().is_empty(), "no file written automatically");
    m.answers.push("maps/in-doubt.fmap");
    click(&mut h, "Save elsewhere…");
    assert_eq!(file_hash(&m, &own_file(&m, &h)), hash(&h), "the committed map is written");
}

/// A generated map saved with Ctrl S, closed cleanly and reopened is unchanged.
#[test]
fn a_generated_map_saved_closed_and_reopened_is_unchanged() {
    let m = Machine::new();
    let mut h = m.editor();
    let recipe = world(&h);
    h.state_mut().start_map(recipe);
    until_set_up(&mut h);
    m.answers.push("maps/generated.fmap");
    press(&mut h, CMD, Key::S);
    written(&mut h);
    let (name, made) = (own_file(&m, &h), hash(&h));
    assert!(has_paper(&h) && land_objects(h.state()) > 0);
    assert!(h.state_mut().request_quit());
    let mut h = m.editor();
    m.answers.push(&format!("maps/{name}"));
    press(&mut h, CMD, Key::O);
    h.run_steps(2);
    assert_eq!(hash(&h), made, "{}", said(&h));
}

/// Ruling 6: City starts empty with paper, Battle empty with none; both end their setup with
/// nothing refused or said to be unsupported.
#[test]
fn city_and_battle_start_empty() {
    let m = Machine::new();
    let mut h = m.editor();
    for kind in [MapKind::City, MapKind::Battle] {
        let recipe = h.state().start_recipe(kind);
        h.state_mut().start_map(recipe);
        h.run_steps(2);
        if h.query_by_label("Don't save").is_some() {
            click(&mut h, "Don't save");
        }
        until_set_up(&mut h);
        let map = h.state().session().map().unwrap();
        assert_eq!(map.kind(), kind);
        assert_eq!(map.paper().is_some(), kind == MapKind::City, "{}", said(&h));
        let text = said(&h).to_lowercase();
        assert!(text.starts_with("made a new"), "{text}");
        for bad in ["could not", "refused", "not supported", "not finished", "unsupported"] {
            assert!(!text.contains(bad), "{text}");
        }
    }
}

/// A City map is drawn in Market Town's look with its houses in the sheet, and the screen's symbol
/// scale follows the kind of map until it is changed by hand.
#[test]
fn a_city_map_starts_with_its_own_look_and_symbol_scale() {
    let m = Machine::new();
    let mut h = m.editor();
    let world = h.state().screen_recipe().symbol_scale;
    click(&mut h, "City");
    let city = h.state().screen_recipe().symbol_scale;
    assert!(city < world, "houses, not signs: {city} and {world}");
    click(&mut h, "World");
    assert_eq!(h.state().screen_recipe().symbol_scale, world, "and back");
    click(&mut h, "City");
    let recipe = h.state().screen_recipe();
    h.state_mut().start_map(recipe);
    until_set_up(&mut h);
    let session = h.state().session();
    assert_eq!(session.map().unwrap().settings().symbol_scale(), city);
    assert_eq!(session.look(), Some(&fantasymapcraft_tools::packs::host_look(MapKind::City).unwrap()));
}

/// Verify ruling 1: with no recovery folder the setup runs in memory only; the warning is said at
/// Start, before the setup's edits, the title shows the storage-unavailable state, and nothing
/// says the map is kept for recovery.
#[test]
fn a_start_without_a_recovery_folder_warns_first_and_promises_no_recovery() {
    let m = Machine::new();
    let mut h = m.editor_with(false);
    let recipe = world(&h);
    h.state_mut().start_map(recipe);
    assert!(h.state().setting() && !h.state().session().is_durable());
    assert!(said(&h).contains("no recovery folder"), "{}", said(&h));
    let (text, bad) = h.state().save_text();
    assert!(bad && text.contains("no data folder"), "{text}");
    until_set_up(&mut h);
    assert!(has_paper(&h) && land_objects(h.state()) > 0, "the map is made: {}", said(&h));
    for promise in ["saved to the recovery folder", "kept for recovery", "offered"] {
        assert!(!said(&h).contains(promise), "{}", said(&h));
    }
    assert!(said(&h).contains("memory"), "{}", said(&h));
}

/// Verify ruling 1: the map is attached before its setup, so a crash between two steps recovers
/// every step acknowledged by then.
#[test]
fn a_crash_between_setup_steps_recovers_every_acknowledged_step() {
    let m = Machine::new();
    {
        let mut h = m.editor();
        let recipe = world(&h);
        h.state_mut().start_map(recipe);
        while !has_paper(&h) {
            h.step();
        }
        assert!(h.state().setting(), "between the paper and the land");
        assert!(m.disk.maps().is_empty());
        // Dropped mid-setup: nothing is closed or written to a file.
    }
    m.fs.reboot();
    let mut h = m.editor();
    assert!(asked(&h, "Recover a map?"), "the next start offers the map");
    h.get_by_label_contains("Recover, map").click();
    h.run_steps(2);
    assert!(has_paper(&h), "the acknowledged paper is recovered: {}", said(&h));
}

// ---- the start screen (R5 V8b) ------------------------------------------------------------------

/// D164, rule 15: a release build refuses a map format that is a draft (architecture §6.0), so until it is frozen it can
/// neither open, save nor recover a map; at launch, before any map, it says so on the start screen, on Start
/// (which has the keyboard) and in the live region, naming the build that saves. Its map then
/// claims no file, the title names the build with no action, and closing it offers only Discard
/// and Cancel. A development build says nothing of it, attaches and saves. In `RELEASE_TESTS`
/// (`cargo xtask gate`), so the release path runs too.
#[test]
fn release_builds_say_they_cannot_save() {
    let release = !cfg!(debug_assertions) && fantasymapcraft_format::bundle::DRAFT;
    assert_eq!(fantasymapcraft_format::bundle::SAVES, !release, "which build this is");
    let m = Machine::new();
    let mut h = m.editor();
    assert!(h.state().session().map().is_none(), "at launch, before any map");
    let command = "cargo run --profile release-checked -p fantasymapcraft";
    let in_live_region = said(&h).contains("cannot open, save or recover maps") && said(&h).contains(command);
    assert_eq!(in_live_region, release, "in the live region: {}", said(&h));
    // The status line draws the live region's text; the screen shows it besides.
    let shown = h.query_all_by_label_contains(command).count();
    assert_eq!(shown > usize::from(in_live_region), release, "on the start screen");
    let start = h.get_by_label("Start").accesskit_node().description().unwrap_or_default().to_owned();
    assert_eq!(start.contains(command), release, "on Start: {start}");
    assert_eq!(h.state().said().is_none(), !release, "a development build says nothing at launch: {}", said(&h));
    let recipe = world(&h);
    h.state_mut().start_map(recipe);
    until_set_up(&mut h);
    written(&mut h);
    assert!(h.state().session().map().is_some(), "the map is made either way: {}", said(&h));
    assert_eq!(h.state().session().is_durable(), !release, "the notice is true: {}", said(&h));
    assert!(m.disk.maps().is_empty(), "no file claimed at Start: {:?}", m.disk.maps());
    let (title, bad) = h.state().save_text();
    assert_eq!(bad && title.contains("this build cannot save"), release, "{title}");
    if release {
        assert!(h.state().save_actions().is_empty(), "no action that cannot work: {:?}", h.state().save_actions());
        // Closing it (a new map over it) asks, offering only what can work.
        start_empty(&mut h);
        assert!(h.query_by_label("Save").is_none() && h.query_by_label("Keep for recovery").is_none(), "nothing that saves");
        assert!(h.query_by_label("Don't save").is_some() && h.query_by_label("Cancel").is_some());
        click(&mut h, "Cancel");
        assert!(m.disk.maps().is_empty(), "still no file: {:?}", m.disk.maps());
    }
}

/// U1, N-S-05, D170: Enter at launch makes a World map with generated land on paper, claiming no
/// file and asking nothing first.
#[test]
fn start_with_the_defaults_makes_a_world_with_land_and_paper_and_asks_nothing() {
    let m = Machine::new();
    let mut h = m.editor();
    assert_eq!(focused_label(&h).as_deref(), Some("Start"), "Start has the keyboard at launch");
    press(&mut h, Modifiers::NONE, Key::Enter);
    set_up(&mut h);
    let map = h.state().session().map().expect("a map");
    assert_eq!(map.kind(), MapKind::World);
    assert!(has_paper(&h) && land_objects(h.state()) > 0, "paper and land: {}", said(&h));
    assert!(m.disk.maps().is_empty(), "no file claimed at Start: {:?}", m.disk.maps());
    assert_eq!(m.answers.asked(), 0, "no file dialog");
    let asked = ["Save changes?", "Recover a map?"].iter().any(|q| asked(&h, q));
    assert!(!asked && h.query_by_label("Start").is_none() && h.state().pending().is_empty(), "nothing else asked: {}", said(&h));
    assert!(said(&h).starts_with("Made a new World map"), "{}", said(&h));
}

/// Tabs once round the screen from the control with the keyboard: every label focused on the way.
fn tab_round(h: &mut Harness<'_, Editor>) -> Vec<String> {
    let first = focused_label(h);
    let mut seen = Vec::new();
    for _ in 0..80 {
        press(h, Modifiers::NONE, Key::Tab);
        let now = focused_label(h);
        seen.push(now.clone().unwrap_or_default());
        if now == first {
            return seen;
        }
    }
    panic!("Tab did not come back round: {seen:?}");
}

/// Rule 21: every control of the screen is reached by Tab with egui's focus, named by its visible
/// label first; the choices move by the arrows, and a change that hides controls is said. Battle
/// leaves the paper step out of the focus order, and Enter starts it.
#[test]
fn the_start_screen_is_used_by_keyboard_alone() {
    let m = Machine::new();
    let mut h = m.editor();
    let papers = ["Aged sheet", "Plain sheet", "Rolled sheet"];
    // A command the screen holds back says so, and a repeat is not said again (rule 15).
    press(&mut h, CMD, Key::K);
    assert!(said(&h).starts_with("Not available on the start screen"), "{}", said(&h));
    let round = tab_round(&mut h);
    let visible = [
        "Open a map…",
        "New map",
        "World",
        "City",
        "Battle",
        "Generated land",
        "Empty sea",
        "Three lands",
        "Islands",
        "Land share",
        "Roughness",
        "−",
        "Landmasses",
        "+",
        "More",
        "Seed",
        "Try another",
        "Parchment",
        "Pencil, Graphite",
        "Start",
    ];
    for label in visible.iter().chain(&papers) {
        assert!(round.iter().any(|r| r.starts_with(label)), "{label} is reached by Tab: {round:?}");
    }
    assert!(round.iter().all(|r| !r.is_empty()), "every control has a name: {round:?}");
    // More opens Size spread and Detail, then reached by Tab too.
    tab_to(&mut h, "More");
    press(&mut h, Modifiers::NONE, Key::Enter);
    let round = tab_round(&mut h);
    for label in ["Size spread", "Detail"] {
        assert!(round.iter().any(|r| r.starts_with(label)), "{label} is reached by Tab: {round:?}");
    }
    // − and + change a value shown elsewhere: the new count is said (rule 21).
    tab_to(&mut h, "+");
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(said(&h), "4 landmasses.");
    // A kind of land by the arrows: it sets the numbers below it, and none is marked once one is changed.
    let chosen =
        |h: &Harness<'_, Editor>, label| h.get_by_role_and_label(Role::RadioButton, label).accesskit_node().toggled() == Some(egui::accesskit::Toggled::True);
    assert!(!chosen(&h, "Three lands"), "four landmasses are not three lands' settings");
    tab_to(&mut h, "Mainland and islands");
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    assert!(chosen(&h, "Islands"));
    assert!(said(&h).starts_with("Islands"), "{}", said(&h));
    let StartLand::Generated(land) = h.state().screen_recipe().land else { panic!("generated land") };
    assert_eq!(land.landmasses, LandKind::Islands.settings().landmasses, "the settings are the kind's");
    // The kind by the arrows: Battle, said, with a start of its own to choose and no paper in the order. The
    // arrows stay in the group at its ends.
    tab_to(&mut h, "World");
    press(&mut h, Modifiers::NONE, Key::ArrowLeft);
    assert_eq!(focused_label(&h).as_deref(), Some("World"), "the left arrow stops at the group's start");
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    assert_eq!(focused_label(&h).as_deref(), Some("Battle"), "the arrows move focus and choice together");
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    assert_eq!(focused_label(&h).as_deref(), Some("Battle"), "the right arrow stops at the group's end");
    assert!(said(&h).contains("Start makes a Battle map") && said(&h).contains("no paper"), "{}", said(&h));
    let round = tab_round(&mut h);
    for gone in papers.iter().chain(&["Generated land", "Empty sea", "Land share", "Seed", "Pencil"]) {
        assert!(!round.iter().any(|r| r.starts_with(gone)), "{gone} is not in Battle's order: {round:?}");
    }
    tab_to(&mut h, "Start");
    press(&mut h, Modifiers::NONE, Key::Enter);
    set_up(&mut h);
    let map = h.state().session().map().expect("a map");
    assert!(map.kind() == MapKind::Battle && map.paper().is_none(), "{}", said(&h));
}

/// C7: New map over an open map shows the screen over it, its keys held back; Back (Escape or its
/// button) returns to the same map as it was, with no new file; Start then replaces it, and its
/// file holds it as it was. (The close barrier writes the file again, as every close does, so its
/// journal's sequence in the bundle's metadata moves: what it holds is compared, not its bytes.)
#[test]
fn new_map_over_an_open_map_keeps_it_until_start_and_back_returns_to_it() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    fill_triangle_by_clicks(&mut h);
    h.run_steps(3);
    m.answers.push("maps/kept.fmap");
    press(&mut h, CMD, Key::S);
    written(&mut h);
    let (id, made, file) = (map_id(&h), hash(&h), own_file(&m, &h));
    let files = m.disk.maps();
    let bytes = m.disk.read(&file).unwrap();
    assert_eq!(file_hash(&m, &file), made, "the file is current");
    for back_by_escape in [true, false] {
        press(&mut h, CMD, Key::N);
        assert!(h.query_by_label("Start").is_some(), "the screen is over the map");
        assert!(h.query_all_by_label_contains(", layer ").next().is_none(), "the bars are hidden");
        // The editor's keys do not reach the map behind.
        for key in [Key::B, Key::Delete, Key::V] {
            press(&mut h, Modifiers::NONE, key);
        }
        for key in [Key::Z, Key::A, Key::D, Key::S] {
            press(&mut h, CMD, key);
        }
        h.run_steps(3);
        assert!((map_id(&h), hash(&h)) == (id, made) && h.state().pending().is_empty(), "the keys changed nothing: {}", said(&h));
        if back_by_escape {
            press(&mut h, Modifiers::NONE, Key::Escape);
        } else {
            h.get_by_label_contains("Back to ").click();
            h.run_steps(2);
        }
        assert!(h.query_by_label("Start").is_none() && h.query_all_by_label_contains(", layer ").next().is_some(), "back to the editor: {}", said(&h));
        assert_eq!((map_id(&h), hash(&h)), (id, made), "the same map as it was");
        assert_eq!(m.disk.maps(), files, "no new file");
    }
    start_empty(&mut h);
    assert_ne!(map_id(&h), id, "Start replaced the map: {}", said(&h));
    assert_eq!(m.disk.read(&file).unwrap(), bytes, "the old map's file bytes are untouched");
}

/// O3 (a): Your maps lists the maps folder's maps by name, and a row opens its map, as Open does,
/// over an open map too; with no maps folder, the list says why.
#[test]
fn your_maps_lists_the_maps_folder_and_opens_a_row() {
    let m = Machine::new();
    let (a, b) = ("first.fmap".to_owned(), "second.fmap".to_owned());
    let a_id = closed_map(&m, &a);
    let b_id = closed_map(&m, &b);
    let dialogs_before = m.answers.asked();
    let row = |name: &str| name.strip_suffix(".fmap").unwrap().to_owned();
    let mut h = m.editor();
    for name in [&a, &b] {
        assert!(h.query_by_label(&row(name)).is_some(), "{name} is listed");
    }
    click(&mut h, &row(&a));
    assert!(h.state().session().map().is_none(), "selection does not open");
    assert_eq!(h.get_by_role_and_label(egui::accesskit::Role::Button, "first").accesskit_node().is_selected(), Some(true));
    click(&mut h, "Open map");
    assert_eq!(map_id(&h), a_id, "{}", said(&h));
    press(&mut h, CMD, Key::N);
    click(&mut h, &row(&b));
    click(&mut h, "Open map");
    assert_eq!(map_id(&h), b_id, "{}", said(&h));
    assert!(h.query_by_label("Start").is_none(), "the screen is let go");
    assert_eq!(m.answers.asked(), dialogs_before, "no file dialog");
    // Over B, B's own row goes back to it, as Back does.
    press(&mut h, CMD, Key::N);
    click(&mut h, &row(&b));
    click(&mut h, "Open map");
    assert!(map_id(&h) == b_id && h.query_by_label("Start").is_none() && said(&h).starts_with("Back to"), "{}", said(&h));
    // A Start that closes B and makes no map lets the screen go of B: B opened again from its row
    // shows as itself, not under the screen.
    press(&mut h, CMD, Key::N);
    let mut broken = h.state().start_recipe(MapKind::World);
    broken.half_extent_mu = 0;
    h.state_mut().start_map(broken);
    h.run_steps(2);
    assert!(h.state().session().map().is_none(), "B closed and no map made: {}", said(&h));
    click(&mut h, &row(&b));
    click(&mut h, "Open map");
    assert!(map_id(&h) == b_id && h.query_by_label("Start").is_none(), "B, not the screen: {}", said(&h));
    // `.fmap` in any case is listed.
    m.fs.plant("maps", &Name::new("Upper.FMAP").unwrap(), &m.disk.read(&a).unwrap());
    let h = m.editor();
    assert!(h.query_by_label("Upper").is_some(), "Upper.FMAP is listed");

    let h = m.editor_with(false);
    assert!(h.query_by_label(&row(&a)).is_none());
    assert!(shown(&h, "no data folder"), "the list says why outside the live region");
    assert!(said(&h).contains("no data folder"), "the folder refusal is also announced");
}

// ---- the live picture (R5 V8c) --------------------------------------------------------------------

/// Draws frames until the picture's slot has nothing left to do, each running worker waited for.
fn pictured(h: &mut Harness<'_, Editor>) {
    for _ in 0..40 {
        if !h.state().picture_busy() {
            return;
        }
        assert!(h.state_mut().wait_for_picture(Duration::from_secs(120)), "a picture's worker ended");
        h.step();
    }
    panic!("the picture's slot did not settle: {}", h.state().said().unwrap_or_default());
}

/// Whether the screen shows `text` outside the status line (a node that is no live region).
fn shown(h: &Harness<'_, Editor>, text: &str) -> bool {
    h.query_all(egui_kittest::kittest::by().predicate(|n| n.live() == egui::accesskit::Live::Off && n.value().is_some_and(|v| v.contains(text))))
        .next()
        .is_some()
}

/// Each land object's outline digest, in layer order, as the picture's facts give them.
fn land_digests(h: &Harness<'_, Editor>) -> Vec<String> {
    let map = h.state().session().map().unwrap();
    let land = map.layer(fantasymapcraft_doc::CoreKind::WorldLand).unwrap();
    land.nodes
        .iter()
        .flat_map(|n| n.objects().iter())
        .map(|id| match map.object(*id).unwrap().payload() {
            fantasymapcraft_doc::Payload::Painted { painted, .. } => fantasymapcraft_tools::preview::land_digest(&painted.outline.to_region()),
            _ => panic!("not land"),
        })
        .collect()
}

/// The open map's paper as the picture's facts give it: pack, preset and seed.
fn paper_of(h: &Harness<'_, Editor>) -> Option<(String, String, u64)> {
    h.state().session().map().unwrap().paper().map(|p| (p.preset.pack.as_str().to_owned(), p.preset.id.as_str().to_owned(), p.seed.0))
}

/// Moves the slider named `label` by `steps` presses of an arrow (right when positive).
fn nudge(h: &mut Harness<'_, Editor>, label: &str, steps: i32) {
    tab_to(h, label);
    let key = if steps > 0 { Key::ArrowRight } else { Key::ArrowLeft };
    for _ in 0..steps.unsigned_abs() {
        press(h, Modifiers::NONE, key);
    }
}

/// The detail lowered to 2 (More, then the Detail slider), for the tests' time.
fn low_detail(h: &mut Harness<'_, Editor>) {
    if h.query_by_label("Detail").is_none() {
        click(h, "More");
    }
    nudge(h, "Detail", -2);
}

/// A look chosen on the screen is the picture's and the new map's, with the land and the paper; the
/// look marked at first is the one a new map has always had, and adds no step.
#[test]
fn a_look_chosen_on_the_screen_is_the_pictures_and_the_maps() {
    let m = Machine::new();
    let mut h = m.editor();
    let at_first = h.state().screen_recipe();
    assert!(at_first.look.is_none() && h.query_by_label("Parchment").is_some(), "Parchment, with no step of its own");
    low_detail(&mut h);
    pictured(&mut h);
    let parchment = h.state().picture().expect("a picture").fingerprint;
    tab_to(&mut h, "Parchment");
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    assert!(said(&h).contains("drawn in “Pencil, Graphite”"), "{}", said(&h));
    // A look is one kind's: City does not take World's, and World back is in its own again.
    tab_to(&mut h, "World");
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    assert!(h.state().screen_recipe().look.is_none(), "City is not given World's look");
    press(&mut h, Modifiers::NONE, Key::ArrowLeft);
    assert!(h.state().screen_recipe().look.is_none() && !said(&h).contains("Pencil"), "{}", said(&h));
    low_detail(&mut h);
    tab_to(&mut h, "Parchment");
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    pictured(&mut h);
    let shown = h.state().picture().expect("a picture");
    assert_eq!(shown.recipe, h.state().screen_recipe(), "the picture is of the choices");
    assert_eq!(shown.look.as_deref(), Some("graphite"), "in the look chosen");
    assert_ne!(shown.fingerprint, parchment, "which draws it another way");
    tab_to(&mut h, "Start");
    press(&mut h, Modifiers::NONE, Key::Enter);
    set_up(&mut h);
    let map = h.state().session().map().expect("a map");
    assert_eq!(map.look().uniform_look().map(|l| l.id.as_str()), Some("graphite"), "{}", said(&h));
    assert!(map.paper().is_some() && land_objects(h.state()) > 0, "with its paper and its land");
}

/// The line under the choices follows the paper chosen, as it does the look: it never tells of the one before.
#[test]
fn the_line_under_the_choices_follows_the_paper() {
    let m = Machine::new();
    let mut h = m.editor();
    low_detail(&mut h);
    tab_to(&mut h, "Parchment");
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    let before = said(&h);
    tab_to(&mut h, "Aged sheet");
    assert!(before.contains("on “Aged sheet”"), "{before}");
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    let paper = h.state().screen_recipe().paper.unwrap().preset;
    assert!(said(&h).starts_with("Start makes a World map") && !said(&h).contains("Aged sheet"), "{paper}: {}", said(&h));
}

/// Ruling 3, E7.4: Start makes the land and paper the picture showed (the same land objects'
/// digests, the paper's pack, preset and seed), at two settings and two seeds; the picture was
/// drawn, its image and texture there.
#[test]
fn the_new_map_holds_the_land_and_paper_the_picture_showed() {
    let m = Machine::new();
    let mut h = m.editor();
    let mut lands = Vec::new();
    for (more, another) in [(false, false), (false, true), (true, false), (true, true)] {
        if h.query_by_label("Start").is_none() {
            press(&mut h, CMD, Key::N);
        }
        low_detail(&mut h);
        if more {
            click(&mut h, "+, more landmasses");
        }
        if another {
            click(&mut h, "Try another");
        }
        pictured(&mut h);
        let shown = h.state().picture().expect("a picture");
        assert!(shown.textured && shown.size.iter().all(|s| *s > 0), "drawn, its image and texture there");
        assert_eq!(shown.recipe, h.state().screen_recipe(), "the picture is of the choices");
        tab_to(&mut h, "Start");
        press(&mut h, Modifiers::NONE, Key::Enter);
        if h.query_by_label("Don't save").is_some() {
            click(&mut h, "Don't save");
        }
        set_up(&mut h);
        assert!(!shown.land.is_empty(), "{}", said(&h));
        assert_eq!(land_digests(&h), shown.land, "the map holds the land the picture showed: {}", said(&h));
        assert_eq!(paper_of(&h), shown.paper, "and its paper");
        lands.push(shown.land);
    }
    lands.dedup();
    assert_eq!(lands.len(), 4, "each setting and seed made other land");
}

/// #789: the shape is chosen by the arrows, said and drawn: the picture and the map made from it are
/// as much wider than high as a 16:9 screen, as long as the square one was.
#[test]
fn a_shape_chosen_by_keyboard_is_the_pictures_and_the_maps() {
    let m = Machine::new();
    let mut h = m.editor();
    low_detail(&mut h);
    let square = {
        pictured(&mut h);
        h.state().picture().unwrap().size
    };
    let (first, last) = (h.get_by_label("Square").rect(), h.get_by_label("21:9").rect());
    assert!(last.max.x - first.min.x <= fantasymapcraft_ui_egui::theme::START_CONTROLS, "the choices fit their column: {first:?} {last:?}");
    tab_to(&mut h, "Square");
    for _ in 0..4 {
        press(&mut h, Modifiers::NONE, Key::ArrowRight);
    }
    assert_eq!((focused_label(&h).as_deref(), said(&h).as_str()), (Some("16:9"), "Shape: 16:9."));
    pictured(&mut h);
    let picture = h.state().picture().expect("a picture");
    assert_eq!(square[0], square[1]);
    let ratio = |w: f64, high: f64| w / high * 9.0 / 16.0 - 1.0;
    assert!(ratio(picture.size[0].into(), picture.size[1].into()).abs() < 0.01, "{:?}", picture.size);
    let drawn = h.get_by(|n| n.role() == egui::accesskit::Role::Image && n.label().is_some_and(|l| l.starts_with("Picture of the map"))).rect();
    assert!(ratio(drawn.width().into(), drawn.height().into()).abs() < 0.01, "not stretched: {drawn:?}");
    tab_to(&mut h, "Start");
    press(&mut h, Modifiers::NONE, Key::Enter);
    set_up(&mut h);
    let extent = h.state().session().map().unwrap().meta().extent;
    let (w, high) = (extent.max().x - extent.min().x, extent.max().y - extent.min().y);
    assert!(ratio(w as f64, high as f64).abs() < 0.001 && land_digests(&h) == picture.land, "{extent:?}");
    assert_eq!(w, 2 * i64::from(fantasymapcraft_engine::tools::map::DEFAULT_HALF_EXTENT_MU) * 1024, "as long as a square map");
}

/// D272: a page stands on its shorter side when asked, in the picture and in the map; a square does not ask.
#[test]
fn an_upright_page_is_the_pictures_and_the_maps() {
    let m = Machine::new();
    let mut h = m.editor();
    low_detail(&mut h);
    pictured(&mut h);
    assert!(h.get_by_label("Upright").accesskit_node().is_disabled());
    tab_to(&mut h, "Square");
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    tab_to(&mut h, "Upright");
    press(&mut h, Modifiers::NONE, Key::Space);
    assert!(said(&h).starts_with("The map stands"), "{}", said(&h));
    pictured(&mut h);
    let [wide, high] = h.state().picture().expect("a picture").size;
    assert!(high > wide, "{wide} by {high}");
    tab_to(&mut h, "Start");
    press(&mut h, Modifiers::NONE, Key::Enter);
    set_up(&mut h);
    let extent = h.state().session().map().unwrap().meta().extent;
    assert!(extent.max().y - extent.min().y > extent.max().x - extent.min().x, "{extent:?}");
}

/// D263 6a: a Battle map's Sizes step asks its cells, typed or stepped by keyboard and said; the map made is that many
/// cells, on stone, and a new Battle map is 30 by 20 unless asked.
#[test]
fn a_battle_maps_cells_are_asked_by_keyboard_and_made() {
    let m = Machine::new();
    let mut h = m.editor();
    tab_to(&mut h, "World");
    for _ in 0..2 {
        press(&mut h, Modifiers::NONE, Key::ArrowRight);
    }
    assert_eq!(h.state().screen_recipe().kind, MapKind::Battle);
    assert_eq!(h.state().screen_recipe().cells, Some([30, 20]), "30 by 20 unless asked");
    assert!(h.query_by_label("Square").is_none(), "a Battle map is sized in cells, not by a shape");
    tab_to(&mut h, "Cells wide");
    h.event(egui::Event::Text("12".to_owned()));
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(2);
    assert_eq!(said(&h), "12 by 20 cells.");
    tab_to(&mut h, "Cells high");
    for _ in 0..2 {
        press(&mut h, Modifiers::NONE, Key::ArrowUp);
    }
    assert_eq!(said(&h), "12 by 22 cells.");
    tab_to(&mut h, "Start");
    press(&mut h, Modifiers::NONE, Key::Enter);
    set_up(&mut h);
    let map = h.state().session().map().unwrap();
    let (extent, side) = (map.meta().extent, map.cell_side());
    assert_eq!(((extent.max().x - extent.min().x) / side, (extent.max().y - extent.min().y) / side), (12, 22));
    assert!(map.settings().ground.is_some(), "on stone");
}

/// A City map is a village, a town, which is chosen first, or a city, or as wide as is typed, all by the keyboard; and it is made so.
#[test]
fn a_city_map_starts_as_a_village_a_town_or_a_city() {
    let m = Machine::new();
    let mut h = m.editor();
    tab_to(&mut h, "World");
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    let town = h.state().screen_recipe();
    assert_eq!(town.kind, MapKind::City);
    assert!(said(&h).contains("500 m across"), "{}", said(&h));
    tab_to(&mut h, "Town");
    press(&mut h, Modifiers::NONE, Key::ArrowLeft);
    assert_eq!(said(&h), "A village, 250 m across.");
    let village = h.state().screen_recipe();
    assert!(village.half_extent_mu < town.half_extent_mu);
    for _ in 0..2 {
        press(&mut h, Modifiers::NONE, Key::ArrowRight);
    }
    assert!(h.state().screen_recipe().half_extent_mu > town.half_extent_mu, "{}", said(&h));

    tab_to(&mut h, "Width");
    h.event(egui::Event::Text("300".to_owned()));
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(2);
    assert_eq!(said(&h), "300 m across.");
    // Another kind of map is as large as ever, and back again the width is there.
    tab_to(&mut h, "City");
    press(&mut h, Modifiers::NONE, Key::ArrowLeft);
    assert_eq!((h.state().screen_recipe().kind, h.state().screen_recipe().settlement), (MapKind::World, None));
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    let typed = h.state().screen_recipe();
    assert!(village.half_extent_mu < typed.half_extent_mu && typed.half_extent_mu < town.half_extent_mu);
    tab_to(&mut h, "Start");
    press(&mut h, Modifiers::NONE, Key::Enter);
    set_up(&mut h);
    let map = h.state().session().map().unwrap();
    let across = (map.meta().extent.max().to_mu().0.0 - map.meta().extent.min().to_mu().0.0) * map.settings().distance.as_ref().unwrap().per_mu;
    assert!((across - 300.0).abs() < 1.0, "{across} m");
}

/// D338: a Battle map starts on rock or, by the keyboard, outdoors on grass: said, shown in the picture, and what the map made lies on. The
/// choice is a Battle map's alone and is there again when one comes back to it; `map.new` from All commands takes it too.
#[test]
fn a_battle_map_starts_on_rock_or_outdoors() {
    use fantasymapcraft_doc::GroundCover;
    let m = Machine::new();
    let mut h = m.editor();
    click(&mut h, "Battle");
    let rock = h.state().screen_recipe();
    assert!(!rock.outdoors && said(&h).contains("on rock"), "{}", said(&h));
    tab_to(&mut h, "Rock");
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    assert_eq!(focused_label(&h).as_deref(), Some("Outdoors"));
    assert!(h.state().screen_recipe().outdoors && said(&h).contains("outdoors, on grass"), "{}", said(&h));
    click(&mut h, "World");
    assert!(!h.state().screen_recipe().outdoors && h.query_by_label("Outdoors").is_none());
    click(&mut h, "Battle");
    assert!(h.state().screen_recipe().outdoors);
    tab_to(&mut h, "Start");
    press(&mut h, Modifiers::NONE, Key::Enter);
    set_up(&mut h);
    let lies = |h: &Harness<'_, Editor>| h.state().session().map().unwrap().settings().ground;
    assert_eq!(lies(&h), Some(GroundCover::Grass), "{}", said(&h));
    h.state_mut().run("map.new", json!({"kind":"battle","ground":"grass","cells":[7, 5]}));
    set_up(&mut h);
    assert_eq!(lies(&h), Some(GroundCover::Grass));
}

/// Review of #896: `map.new` in the editor reads its parameters as the command does: cells beside an extent, or on
/// another kind of map, are refused and said, making no map, and cells alone make a map of that many.
#[test]
fn map_new_in_the_editor_refuses_the_cells_the_command_refuses() {
    let m = Machine::new();
    let mut h = m.editor();
    for bad in [json!({"kind":"battle","cells":[7, 5],"half_extent_mu":512}), json!({"kind":"world","cells":[7, 5]})] {
        h.state_mut().run("map.new", bad.clone());
        h.run_steps(2);
        assert!(h.state().session().map().is_none(), "{bad}: no map made");
        assert!(said(&h).contains("cells"), "{bad}: said why: {}", said(&h));
    }
    h.state_mut().run("map.new", json!({"kind":"battle","cells":[7, 5]}));
    set_up(&mut h);
    let map = h.state().session().map().unwrap();
    let (extent, side) = (map.meta().extent, map.cell_side());
    assert_eq!(((extent.max().x - extent.min().x) / side, (extent.max().y - extent.min().y) / side), (7, 5));
}

/// N-W-01: a slider keeps every seed; Try another changes only the land's seed, to one that can be
/// replayed from the seed before it.
#[test]
fn a_slider_keeps_the_seed_and_try_another_changes_it() {
    let m = Machine::new();
    let mut h = m.editor();
    let seeds = |r: &StartRecipe| match &r.land {
        StartLand::Generated(g) => (r.map_seed, r.paper.as_ref().map(|p| p.seed), g.land_seed),
        StartLand::Empty | StartLand::Page => panic!("generated"),
    };
    let share = |r: &StartRecipe| match &r.land {
        StartLand::Generated(g) => g.land_share,
        StartLand::Empty | StartLand::Page => panic!("generated"),
    };
    low_detail(&mut h);
    pictured(&mut h);
    let first = h.state().picture().unwrap().recipe;
    nudge(&mut h, "Land share", 3);
    pictured(&mut h);
    let moved = h.state().picture().unwrap().recipe;
    assert!(share(&moved) > share(&first), "the slider moved the share");
    assert_eq!(seeds(&moved), seeds(&first), "and kept every seed");
    click(&mut h, "Try another");
    pictured(&mut h);
    let tried = h.state().picture().unwrap().recipe;
    let (map_seed, paper_seed, land_seed) = seeds(&tried);
    assert!((map_seed, paper_seed) == (seeds(&moved).0, seeds(&moved).1) && land_seed != seeds(&moved).2, "only the land's seed changed");
    assert_eq!(share(&tried), share(&moved), "the settings kept");
    assert!(said(&h).contains("Another seed"), "said: {}", said(&h));
    // The seed before typed back in, Try another gives the same seed again.
    tab_to(&mut h, "Seed");
    press(&mut h, Modifiers::NONE, Key::End);
    for _ in 0..24 {
        press(&mut h, Modifiers::NONE, Key::Backspace);
    }
    h.event(egui::Event::Text(seeds(&moved).2.to_string()));
    h.run_steps(2);
    click(&mut h, "Try another");
    assert_eq!(seeds(&h.state().screen_recipe()).2, land_seed, "Try another replays from its seed");
}

/// Ruling 4: Start pressed while the picture of the choices is held waits for it: the choices
/// frozen and "Updating…" shown and said; let go, the map holds the land of that picture.
#[test]
fn start_during_a_held_preview_waits_for_that_picture() {
    let m = Machine::new();
    let mut h = m.editor();
    low_detail(&mut h);
    pictured(&mut h);
    let before = h.state().picture().unwrap();
    h.state_mut().hold_pictures(true);
    nudge(&mut h, "Land share", 5);
    let asked = h.state().screen_recipe();
    tab_to(&mut h, "Start");
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(h.state().start_waiting() && h.state().session().map().is_none(), "Start waits: {}", said(&h));
    assert!(h.query_by_label("Updating…").is_some() && said(&h).starts_with("Updating…"), "{}", said(&h));
    // The choices are frozen: a click on Empty sea changes nothing.
    h.get_by_label("Empty sea").click();
    h.run_steps(3);
    assert_eq!(h.state().screen_recipe(), asked, "the choices are frozen");
    assert!(h.state().start_waiting());
    h.state_mut().hold_pictures(false);
    set_up(&mut h);
    let shown = h.state().last_picture().unwrap();
    assert!(shown.recipe == asked && shown.land != before.land, "the picture of the moved slider");
    assert_eq!(land_digests(&h), shown.land, "the map holds the land of that picture: {}", said(&h));
}

/// Ruling 4: a picture that fails is removed and its reason shown and said; Start reads "Start
/// with empty land" and makes the map with no land (its paper kept).
#[test]
fn start_after_a_failed_preview_says_so_and_starts_with_empty_land() {
    let m = Machine::new();
    let mut h = m.editor();
    low_detail(&mut h);
    pictured(&mut h);
    assert!(h.state().picture().is_some());
    h.state_mut().hold_pictures(true);
    // No land at a share of 0.
    nudge(&mut h, "Land share", -100);
    h.state_mut().hold_pictures(false);
    pictured(&mut h);
    assert!(h.state().picture().is_none(), "the picture is removed");
    assert!(said(&h).starts_with("No picture:") && said(&h).contains("land share"), "{}", said(&h));
    assert!(h.query_all_by_label_contains("No picture:").next().is_some(), "and shown in the picture's place");
    // Said at once: the status line's live region (drawn on the next frame) is assertive.
    h.step();
    let live = h.query_all(
        egui_kittest::kittest::by().predicate(|n| n.value().is_some_and(|v| v.starts_with("No picture:")) && n.live() != egui::accesskit::Live::Off),
    );
    assert!(live.map(|n| egui_kittest::kittest::NodeT::accesskit_node(&n).live()).any(|l| l == egui::accesskit::Live::Assertive), "said assertively");
    assert!(h.query_by_label("Start").is_none());
    click(&mut h, "Start with empty land");
    set_up(&mut h);
    assert!(h.state().session().map().is_some(), "{}", said(&h));
    assert_eq!(land_objects(h.state()), 0, "no land");
    assert!(has_paper(&h), "its paper");
}

/// Ruling 5: changes made while a picture's worker is held start no other worker; once it is let
/// go only the newest choices are drawn. Over an open map the picture is counted with the caches;
/// Back lets its texture go at once and the slot empties, and the count falls, once its worker
/// exits.
#[test]
fn previews_run_one_at_a_time_and_are_released() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    // Measured at rest (#328 PR 3a fix round 4): the tiles drawn, and no probe of the recent maps
    // under way (`new_world` waits for it), whose bound would leave the count as it ends.
    until_drawn(&mut h);
    let caches = |h: &Harness<'_, Editor>| h.state().session().memory().caches;
    let alone = caches(&h);
    press(&mut h, CMD, Key::N);
    low_detail(&mut h);
    pictured(&mut h);
    assert!(h.state().picture_bytes() > 0 && caches(&h) >= alone + h.state().picture_bytes(), "the picture is counted with the caches");
    h.state_mut().hold_pictures(true);
    let started = h.state().pictures_started();
    nudge(&mut h, "Land share", 5);
    assert_eq!(h.state().pictures_started(), started + 1, "five changes, one worker");
    h.state_mut().hold_pictures(false);
    pictured(&mut h);
    assert_eq!(h.state().pictures_started(), started + 2, "then only the newest");
    assert_eq!(h.state().picture().unwrap().recipe, h.state().screen_recipe(), "the newest choices are drawn");
    // Back with a worker held: the texture goes at once; the worker's bound stays counted.
    h.state_mut().hold_pictures(true);
    nudge(&mut h, "Land share", 1);
    let held = caches(&h);
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert!(h.query_by_label("Start").is_none(), "back: {}", said(&h));
    assert!(h.state().picture().is_none() && h.state().picture_busy(), "the texture went at once, the worker is kept");
    assert!(caches(&h) >= h.state().picture_bytes() && h.state().picture_bytes() > 0, "and counted");
    h.state_mut().hold_pictures(false);
    pictured(&mut h);
    h.step();
    assert_eq!(h.state().picture_bytes(), 0, "the slot is empty once its worker exited");
    assert!(caches(&h) < held, "the count fell");
}

/// The picture's session is never attached and has no files: drawing pictures, Try another and a
/// change of kind touch no file.
#[test]
fn previewing_writes_nothing_to_disk() {
    let m = Machine::new();
    // The launch picture held from before the first frame: the baseline is taken before any
    // picture's work.
    let mut h = m.editor_then(true, |e| e.hold_pictures(true));
    let ops = m.fs.ops();
    let made = m.made.borrow().clone();
    assert!(h.state().picture_busy() && h.state().picture().is_none(), "the launch picture is held");
    h.state_mut().hold_pictures(false);
    pictured(&mut h);
    low_detail(&mut h);
    pictured(&mut h);
    click(&mut h, "Try another");
    pictured(&mut h);
    click(&mut h, "City");
    pictured(&mut h);
    assert!(h.state().pictures_started() >= 3 && h.state().picture().is_some());
    assert_eq!(m.fs.ops(), ops, "no file operation");
    assert!(m.disk.maps().is_empty() && *m.made.borrow() == made, "no file and no folder");
}

/// N-S-32 (03b §26): an empty-sea World map shows a card naming its first tool, the Land brush
/// (B), which takes it; a map started with land shows none.
#[test]
fn an_empty_sea_map_shows_the_card_naming_its_first_tool() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let card = |h: &Harness<'_, Editor>| h.query_all_by_label_contains("Empty sea: nothing is painted yet").next().is_some();
    assert!(card(&h), "the card on empty sea");
    assert!(h.query_by_label("Land brush (B)").is_some(), "naming its first tool");
    let canvas = h.get_by_role(egui::accesskit::Role::Canvas).rect();
    let button = h.get_by_label("Land brush (B)").rect();
    assert!(canvas.contains_rect(button), "inside the canvas: {button:?} in {canvas:?}");
    // Anything on the map, though not land, and it is no longer empty sea.
    super::place_symbol(&mut h);
    assert!(land_objects(h.state()) == 0 && !card(&h), "no card once a symbol is placed: {}", said(&h));
    press(&mut h, CMD, Key::Z);
    h.run_steps(2);
    assert!(card(&h), "back with the symbol undone");
    click(&mut h, "Land brush (B)");
    assert!(h.state().brush().is_some() && !card(&h), "it takes the Land brush, and goes: {}", said(&h));
    press(&mut h, CMD, Key::N);
    low_detail(&mut h);
    pictured(&mut h);
    tab_to(&mut h, "Start");
    press(&mut h, Modifiers::NONE, Key::Enter);
    click(&mut h, "Don't save");
    set_up(&mut h);
    assert!(land_objects(h.state()) > 0 && !card(&h), "no card on a map with land");
}

/// Verify ruling 2: when the memory left cannot hold the picture's stated bound, no worker starts,
/// the screen says "Preview unavailable: not enough memory", and Start still makes the map.
#[test]
fn without_the_memory_for_a_picture_the_screen_says_so_and_start_still_works() {
    let mut m = Machine::new();
    let bound = Editor::picture_bound(&m.editor().state().screen_recipe());
    // Beside the packs, which are in memory though no map is open to count them.
    let short = crate::beside_packs(bound) - 1;
    m.memory.budget = short + (1 << 20);
    m.memory.history_cap = m.memory.history_cap.min(short);
    let mut h = m.editor();
    h.run_steps(3);
    assert!(h.state().pictures_started() > 0, "there is room: {}", said(&h));
    drop(h);
    m.memory.budget = short;
    let mut h = m.editor();
    h.run_steps(3);
    assert_eq!(h.state().pictures_started(), 0, "no worker");
    assert!(said(&h).starts_with("Preview unavailable: not enough memory"), "said: {}", said(&h));
    assert!(h.query_all_by_label_contains("Preview unavailable: not enough memory").next().is_some(), "and shown");
    press(&mut h, Modifiers::NONE, Key::Enter);
    set_up(&mut h);
    assert!(has_paper(&h) && land_objects(h.state()) > 0, "Start still works: {}", said(&h));

    // "Unavailable" is never said of a picture being drawn: with room again, the same choices
    // asked anew are drawn, and Start waits for them.
    let m = Machine::new();
    let mut h = m.editor();
    low_detail(&mut h);
    pictured(&mut h);
    h.state_mut().cap_picture_room(Some(0));
    nudge(&mut h, "Land share", 1);
    pictured(&mut h);
    let unseen = h.state().screen_recipe();
    assert!(shown(&h, "Preview unavailable"), "unavailable without room");
    h.state_mut().cap_picture_room(None);
    h.state_mut().hold_pictures(true);
    nudge(&mut h, "Land share", -1);
    nudge(&mut h, "Land share", 1);
    assert_eq!(h.state().screen_recipe(), unseen, "the same choices again");
    assert!(!shown(&h, "Preview unavailable") && shown(&h, "Updating…"), "not shown while its picture is drawn");
    tab_to(&mut h, "Start");
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(h.state().start_waiting() && h.state().session().map().is_none(), "Start waits for it, unseen nothing made");
    h.state_mut().hold_pictures(false);
    set_up(&mut h);
    assert_eq!(h.state().last_picture().unwrap().recipe, unseen, "made after its picture: {}", said(&h));
}

/// Ruling 4: a Start waiting for its picture never goes on under a prompt, and gives way to Open:
/// the picture arriving later neither makes a map nor takes over Open's question.
#[test]
fn a_waiting_start_never_takes_over_an_open_prompt() {
    let m = Machine::new();
    let b = "b.fmap".to_owned();
    let b_id = closed_map(&m, &b);
    // No data folder: the open map has no file, so Open asks first.
    let mut h = m.editor_with(false);
    new_world(&mut h);
    let first = map_id(&h);
    press(&mut h, CMD, Key::N);
    low_detail(&mut h);
    pictured(&mut h);
    h.state_mut().hold_pictures(true);
    nudge(&mut h, "Land share", 2);
    tab_to(&mut h, "Start");
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(h.state().start_waiting());
    m.answers.push(&format!("maps/{b}"));
    click(&mut h, "Open a map…");
    assert!(h.query_by_label("Don't save").is_some(), "Open asks first");
    assert!(!h.state().start_waiting(), "the wait gave way to Open");
    h.state_mut().hold_pictures(false);
    pictured(&mut h);
    h.run_steps(3);
    assert_eq!(map_id(&h), first, "no map was made under the prompt: {}", said(&h));
    click(&mut h, "Don't save");
    h.run_steps(3);
    assert_eq!(map_id(&h), b_id, "the answer went to Open: {}", said(&h));
}

/// Ruling 4, nit 9: Escape while Start waits stops the wait and does nothing else, even in the
/// frame its picture arrives: the choices are free again and no map is made; a second Escape goes
/// Back to the map behind.
#[test]
fn escape_while_start_waits_stops_the_wait_and_a_second_goes_back() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let (first, made) = (map_id(&h), hash(&h));
    press(&mut h, CMD, Key::N);
    low_detail(&mut h);
    pictured(&mut h);
    h.state_mut().hold_pictures(true);
    nudge(&mut h, "Land share", 2);
    tab_to(&mut h, "Start");
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(h.state().start_waiting());
    // The picture is ready for the next frame, and Escape is pressed in it.
    h.state_mut().hold_pictures(false);
    assert!(h.state_mut().wait_for_picture(Duration::from_secs(120)));
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert!(!h.state().start_waiting() && said(&h).starts_with("Start stopped waiting"), "{}", said(&h));
    assert!(h.query_by_label("Start").is_some(), "still on the screen");
    assert_eq!((map_id(&h), hash(&h)), (first, made), "no map was made");
    // The choices are free again.
    let before = h.state().screen_recipe();
    // Tabbing to Start may have scrolled past it.
    h.get_by_label("Empty sea").scroll_to_me();
    h.run_steps(3);
    click(&mut h, "Empty sea");
    assert_ne!(h.state().screen_recipe(), before, "the choices change again");
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert!(h.query_by_label("Start").is_none() && said(&h).starts_with("Back to"), "a second Escape goes back: {}", said(&h));
    assert_eq!((map_id(&h), hash(&h)), (first, made));
}

/// D179: the actual saved map is rendered, superseded work never lands, no preview writes,
/// and arrival keeps focus. The image and button expose their map in AccessKit.
#[test]
fn saved_previews_draw_the_selected_file_and_replace_older_work() {
    let m = Machine::new();
    closed_map(&m, "first.fmap");
    // Give the second file a different picture, title and kind from both first and the recipe.
    let mut maker = m.editor();
    click(&mut maker, "City");
    click(&mut maker, "Start");
    set_up(&mut maker);
    maker.state_mut().run("map.set_title", json!({"title": "Rivergate"}));
    m.answers.push("maps/second.fmap");
    press(&mut maker, CMD, Key::S);
    written(&mut maker);
    assert!(maker.state_mut().request_quit());
    m.fs.plant("maps", &Name::new("third.fmap").unwrap(), &m.disk.read("first.fmap").unwrap());
    let mut h = m.editor();
    click(&mut h, "first");
    pictured(&mut h);
    let first = h.state().picture().unwrap();
    assert!(first.source.as_deref().is_some_and(|p| p.ends_with("first.fmap")));
    assert!(first.textured && first.size.iter().all(|s| *s > 0));
    h.state_mut().hold_pictures(true);
    click(&mut h, "second");
    h.step();
    assert!(h.query_by_label("Loading preview…").is_some());
    let running = h.state().pictures_started();
    click(&mut h, "first");
    click(&mut h, "third");
    assert_eq!(h.state().pictures_started(), running, "one held worker, newest request pending");
    let files = m.disk.maps();
    let bytes = m.disk.read("second.fmap").unwrap();
    let folders = m.made.borrow().clone();
    let writes = m.disk.replaced.load(Ordering::SeqCst);
    h.state_mut().hold_pictures(false);
    pictured(&mut h);
    let replaced = h.state().picture().unwrap();
    assert!(replaced.source.as_deref().is_some_and(|p| p.ends_with("third.fmap")), "newest selection wins");
    assert_eq!(replaced.fingerprint, first.fingerprint);
    click(&mut h, "second");
    pictured(&mut h);
    let second = h.state().picture().unwrap();
    assert!(second.source.as_deref().is_some_and(|p| p.ends_with("second.fmap")));
    assert_ne!(second.fingerprint, first.fingerprint, "a different saved picture");
    assert_eq!(focused_label(&h).as_deref(), Some("second"), "arrival keeps row focus");
    let title = second.title.as_deref().unwrap();
    assert_eq!(title, "Rivergate", "title from the file rather than its filename");
    let image_name = format!("Preview of {title}");
    let image_node = h.get_by_role_and_label(egui::accesskit::Role::Image, &image_name);
    let window = egui::Rect::from_min_size(egui::Pos2::ZERO, m.size);
    assert!(image_node.rect().is_positive() && window.contains_rect(image_node.rect()), "the picture is visible inside the window");
    assert!(window.contains_rect(h.get_by_label("Open map").rect()), "confirmation is visible inside the window");
    assert!(h.get_by_label("Open map").accesskit_node().description().unwrap().contains(title));
    assert_eq!(m.disk.maps(), files, "no file created");
    assert_eq!(m.disk.read("second.fmap").unwrap(), bytes);
    assert_eq!(*m.made.borrow(), folders, "no recovery folder attached");
    assert_eq!(m.disk.replaced.load(Ordering::SeqCst), writes, "no write");
    // Compare the image with a direct whole-file preview through the same public command.
    let mut session = Session::from_bundle(&m.disk.read("second.fmap").unwrap(), None, &BundleLimits::default())
        .unwrap()
        .with_packs(fantasymapcraft_tools::packs::host_packs().unwrap())
        .with_fonts(fantasymapcraft_tools::host_fonts())
        .with_look(fantasymapcraft_tools::packs::host_look(MapKind::City).unwrap());
    let registry = fantasymapcraft_tools::registry().unwrap();
    let image = registry
        .invoke(
            &mut session,
            "render.preview",
            json!({"max_side": 768}),
            &fantasymapcraft_engine::Authority::without_files(fantasymapcraft_engine::Caller::Ui),
            &fantasymapcraft_derive::CancelToken::new(),
            &fantasymapcraft_derive::NoProgress,
        )
        .unwrap()
        .image
        .unwrap();
    let fingerprint = image.rgba().iter().fold(0u64, |h, b| h.wrapping_mul(31).wrapping_add(u64::from(*b)));
    assert_eq!(second.fingerprint, fingerprint, "the saved map, not the new-map recipe");
}

/// D179: row focus selects and announces, arrows move real focus, Enter confirms; Escape and
/// new-map choices restore Start and the recipe picture without opening anything.
#[test]
fn saved_preview_keyboard_selection_and_return_to_choices() {
    let m = Machine::new();
    let first = closed_map(&m, "first.fmap");
    closed_map(&m, "second.fmap");
    let mut h = m.editor();
    tab_to(&mut h, "first");
    assert!(h.state().session().map().is_none());
    assert!(said(&h).contains("first selected"), "{}", said(&h));
    h.step();
    assert!(
        h.query_all(
            egui_kittest::kittest::by().predicate(|n| n.live() != egui::accesskit::Live::Off && n.value().is_some_and(|v| v.contains("first selected")))
        )
        .next()
        .is_some()
    );
    press(&mut h, Modifiers::NONE, Key::ArrowDown);
    assert_eq!(focused_label(&h).as_deref(), Some("second"));
    assert_eq!(h.get_by_role_and_label(egui::accesskit::Role::Button, "second").accesskit_node().is_selected(), Some(true));
    assert_eq!(h.get_by_role_and_label(egui::accesskit::Role::Button, "first").accesskit_node().is_selected(), Some(false));
    press(&mut h, Modifiers::NONE, Key::ArrowUp);
    assert_eq!(focused_label(&h).as_deref(), Some("first"));
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert!(h.query_by_label("Open map").is_none() && h.query_by_label("Start").is_some());
    pictured(&mut h);
    assert!(h.state().picture().unwrap().source.is_none());
    click(&mut h, "second");
    click(&mut h, "City");
    pictured(&mut h);
    assert!(h.query_by_label("Open map").is_none() && h.state().picture().unwrap().source.is_none());
    tab_to(&mut h, "first");
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(map_id(&h), first);
}

/// #657: a New map row at the top of Your maps is selected while the choices show; choosing it by
/// pointer, Enter or the arrows returns to the choices as they were (kind and the typed seed),
/// also after Open was cancelled or failed.
#[test]
fn selecting_a_map_then_new_map_returns_to_the_choices_by_pointer_and_keyboard() {
    let m = Machine::new();
    closed_map(&m, "first.fmap");
    let mut h = m.editor();
    tab_to(&mut h, "Seed");
    press(&mut h, Modifiers::NONE, Key::End);
    for _ in 0..24 {
        press(&mut h, Modifiers::NONE, Key::Backspace);
    }
    h.event(egui::Event::Text("4242".to_owned()));
    h.run_steps(2);
    click(&mut h, "City");
    assert_eq!(h.state().screen_recipe().kind, MapKind::City);
    assert!(h.query_by_role_and_label(egui::accesskit::Role::Button, "New map").is_some(), "the New map row is listed");
    assert_eq!(
        h.get_by_role_and_label(egui::accesskit::Role::Button, "New map").accesskit_node().is_selected(),
        Some(true),
        "New map is selected while its choices show"
    );
    click(&mut h, "first");
    pictured(&mut h);
    assert!(h.query_by_label("Start").is_none() && h.query_by_label("Open map").is_some());
    assert_eq!(h.get_by_role_and_label(egui::accesskit::Role::Button, "New map").accesskit_node().is_selected(), Some(false));
    assert_eq!(h.get_by_role_and_label(egui::accesskit::Role::Button, "first").accesskit_node().is_selected(), Some(true));
    click(&mut h, "New map");
    pictured(&mut h);
    assert!(h.query_by_label("Start").is_some() && h.query_by_label("Open map").is_none(), "by pointer: {}", said(&h));
    assert_eq!(h.state().screen_recipe().kind, MapKind::City, "the kind as it was");
    click(&mut h, "first");
    pictured(&mut h);
    press(&mut h, Modifiers::NONE, Key::ArrowUp);
    assert_eq!(focused_label(&h).as_deref(), Some("New map"), "the up arrow moves real focus to New map");
    assert!(h.query_by_label("Start").is_some() && h.query_by_label("Open map").is_none(), "by arrow: {}", said(&h));
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(h.query_by_label("Start").is_some(), "Enter on New map keeps the choices");
    press(&mut h, Modifiers::NONE, Key::ArrowDown);
    assert_eq!(focused_label(&h).as_deref(), Some("first"), "the down arrow moves real focus back to the map");
    assert!(h.query_by_label("Open map").is_some() && h.query_by_label("Start").is_none());
    // Tab passing New map, either way, keeps the chosen map; Enter there chooses New map.
    press(&mut h, Modifiers::SHIFT, Key::Tab);
    assert_eq!(focused_label(&h).as_deref(), Some("New map"));
    press(&mut h, Modifiers::SHIFT, Key::Tab);
    press(&mut h, Modifiers::NONE, Key::Tab);
    assert_eq!(focused_label(&h).as_deref(), Some("New map"));
    assert!(h.query_by_label("Open map").is_some() && h.query_by_label("Start").is_none(), "passed by Tab: {}", said(&h));
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(h.query_by_label("Start").is_some() && h.query_by_label("Open map").is_none(), "Enter on New map: {}", said(&h));
    click(&mut h, "first");
    pictured(&mut h);
    // Open cancelled: still on the selected map, and New map still returns.
    click(&mut h, "Open a map…");
    assert!(h.state().session().map().is_none() && h.query_by_label("Open map").is_some(), "{}", said(&h));
    click(&mut h, "New map");
    pictured(&mut h);
    assert!(h.query_by_label("Start").is_some(), "after a cancelled Open: {}", said(&h));
    // Open failed (a chosen file that is not a map): still on the selected map, and New map returns.
    click(&mut h, "first");
    pictured(&mut h);
    // Planted only now, so it does not sit above `first` in the list during the arrow checks.
    m.fs.plant("maps", &Name::new("broken.fmap").unwrap(), b"not a map");
    m.answers.push("maps/broken.fmap");
    click(&mut h, "Open a map…");
    h.run_steps(2);
    assert!(h.state().session().map().is_none() && h.query_by_label("Open map").is_some(), "{}", said(&h));
    click(&mut h, "New map");
    pictured(&mut h);
    assert!(h.query_by_label("Start").is_some(), "after a failed Open: {}", said(&h));
    click(&mut h, "World");
    match &h.state().screen_recipe().land {
        StartLand::Generated(g) => assert_eq!(g.land_seed, 4242, "the typed seed as it was"),
        StartLand::Empty | StartLand::Page => panic!("generated land"),
    }
}

/// D179: unreadable/invalid files say Open's refusal, while preview admission never blocks Open.
#[test]
fn saved_preview_failures_and_memory_leave_open_working() {
    let m = Machine::new();
    let id = closed_map(&m, "first.fmap");
    m.fs.plant("maps", &Name::new("broken.fmap").unwrap(), b"not a map");
    let mut h = m.editor();
    click(&mut h, "broken");
    pictured(&mut h);
    let why = said(&h);
    assert!(!why.is_empty() && h.state().picture().is_none());
    assert!(h.query_all_by_label_contains(&why).next().is_some());
    // What cannot be opened says so, and its button does nothing; its row says the same.
    let button = |h: &Harness<'_, Editor>| {
        let node = h.get_by_role_and_label(egui::accesskit::Role::Button, "Open map");
        (node.accesskit_node().is_disabled(), node.accesskit_node().description().unwrap_or_default().to_owned())
    };
    assert_eq!(button(&h), (true, why.clone()));
    h.get_by_role_and_label(egui::accesskit::Role::Button, "broken").focus();
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(said(&h), why, "the same decoder refusal");
    assert!(h.state().session().map().is_none());
    // So of a map only a later program reads, which is left as it is.
    let later = fantasymapcraft_testkit::newer::file(&m.disk.read("first.fmap").unwrap()).unwrap();
    m.fs.plant("maps", &Name::new("later.fmap").unwrap(), &later);
    let mut h = m.editor();
    click(&mut h, "later");
    pictured(&mut h);
    assert_eq!(said(&h), fantasymapcraft_testkit::newer::says_of("later"));
    assert_eq!(button(&h), (true, said(&h)));
    assert!(h.state().picture().is_none());
    assert_eq!(m.disk.read("later.fmap").unwrap(), later);
    h.state_mut().cap_picture_room(Some(0));
    click(&mut h, "first");
    pictured(&mut h);
    assert!(shown(&h, "Preview unavailable: not enough memory"));
    click(&mut h, "Open map");
    assert_eq!(map_id(&h), id);
    assert!(h.state_mut().request_quit());

    // Room can also disappear after the capped read, before decode/render admission.
    let mut h = m.editor();
    pictured(&mut h);
    h.state_mut().hold_pictures(true);
    click(&mut h, "first");
    let started = h.state().pictures_started();
    h.state_mut().hold_pictures(false);
    assert!(h.state_mut().wait_for_picture(Duration::from_secs(30)));
    h.state_mut().cap_picture_room(Some(0));
    h.run_steps(2);
    assert_eq!(h.state().pictures_started(), started, "decode/render never starts without room");
    assert!(shown(&h, "Preview unavailable: not enough memory"));
    click(&mut h, "Open map");
    assert_eq!(map_id(&h), id);
}

/// D179: a pointer double-click confirms a selected row without a dialog.
#[test]
fn a_double_click_on_a_saved_map_opens_it() {
    let m = Machine::new();
    let id = closed_map(&m, "first.fmap");
    let mut h = m.editor();
    let pos = h.get_by_role_and_label(egui::accesskit::Role::Button, "first").rect().center();
    h.event(egui::Event::PointerMoved(pos));
    h.step();
    // The harness defaults to 250 ms frames: explicit times model two clicks inside the double-click window.
    for n in 0..2 {
        h.input_mut().time = Some(1000.0 + f64::from(n) * 0.1);
        h.event(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
        h.step();
        h.input_mut().time = Some(1000.05 + f64::from(n) * 0.1);
        h.event(egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
        h.step();
    }
    h.run_steps(3);
    assert!(
        h.state().session().map().is_some(),
        "double click: {} focus {:?} selected {:?}",
        said(&h),
        focused_label(&h),
        h.get_by_role_and_label(egui::accesskit::Role::Button, "first").accesskit_node().is_selected()
    );
    assert_eq!(map_id(&h), id);
}

#[test]
fn a_file_removed_after_listing_shows_opens_read_refusal() {
    use fantasymapcraft_base::io::DirCap;
    let m = Machine::new();
    closed_map(&m, "gone.fmap");
    let mut h = m.editor();
    m.disk.dir.remove(&Name::new("gone.fmap").unwrap()).unwrap();
    click(&mut h, "gone");
    pictured(&mut h);
    let why = said(&h);
    assert!(!why.is_empty() && h.state().picture().is_none());
    assert!(shown(&h, &why));
    click(&mut h, "Open map");
    assert_eq!(said(&h), why, "the same file read refusal");
    assert!(h.state().session().map().is_none());
}

pub(crate) fn recent_entries(m: &Machine) -> Vec<serde_json::Value> {
    use fantasymapcraft_base::io::DirCap;
    let mut bytes = Vec::new();
    m.fs.dir("data").open_read(&Name::new("recent.json").unwrap()).unwrap().read_to_end(&mut bytes).unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

#[test]
fn recent_save_as_outside_maps_survives_restart_newest_first_once() {
    let mut m = Machine::new();
    m.recent = true;
    let mut h = m.editor();
    new_world(&mut h);
    m.answers.push("outside.fmap");
    press(&mut h, CMD, Key::S);
    written(&mut h);
    let first = recent_entries(&m);
    assert!(first[0]["path"].as_str().unwrap().ends_with("outside.fmap"));
    m.answers.push("elsewhere.fmap");
    h.state_mut().save(true);
    written(&mut h);
    // Save again uses the worker and updates the same entry, without duplicating it.
    press(&mut h, CMD, Key::S);
    written(&mut h);
    let entries = recent_entries(&m);
    assert_eq!(entries.len(), 2);
    assert!(entries[0]["path"].as_str().unwrap().ends_with("elsewhere.fmap"));
    assert!(entries[1]["path"] == first[0]["path"]);
    assert!(entries[0]["seen"].as_str().unwrap().parse::<jiff::Timestamp>().unwrap() >= first[0]["seen"].as_str().unwrap().parse::<jiff::Timestamp>().unwrap());
    assert!(h.state_mut().request_quit());
    let mut restarted = m.editor();
    // #656: the rows are labelled by file name, not by their (default) title.
    assert!(restarted.query_by_role_and_label(egui::accesskit::Role::Button, "outside").is_some());
    assert!(restarted.query_by_role_and_label(egui::accesskit::Role::Button, "elsewhere").is_some());
    let path = entries[0]["path"].as_str().unwrap();
    restarted.state_mut().open_path(path);
    restarted.run_steps(2);
    assert!(restarted.state().path() == Some(path));
    assert_eq!(recent_entries(&m).len(), 2);
}

/// A map saved and closed is in the start page's list at once, in the same window.
#[test]
fn a_map_saved_and_closed_is_listed_on_the_start_page() {
    let mut m = Machine::new();
    m.recent = true;
    let mut h = m.editor();
    assert!(h.query_by_label_contains("No maps yet").is_some());
    new_world(&mut h);
    m.answers.push("outside.fmap");
    press(&mut h, CMD, Key::S);
    written(&mut h);
    press(&mut h, CMD, Key::W);
    h.run_steps(4);
    assert!(h.state().session().map().is_none(), "{}", said(&h));
    assert!(h.query_by_role_and_label(egui::accesskit::Role::Button, "outside").is_some());
    assert!(h.query_by_label_contains("No maps yet").is_none());
}

#[test]
fn opening_external_maps_bounds_the_recent_list_and_drops_the_oldest() {
    use fantasymapcraft_base::io::DirCap;
    let mut m = Machine::new();
    m.recent = true;
    let mut h = m.editor();
    new_world(&mut h);
    m.answers.push("source.fmap");
    press(&mut h, CMD, Key::S);
    written(&mut h);
    assert!(h.state_mut().request_quit());
    let source = super::read(&m.fs, "source.fmap").unwrap();
    // Each copy is opened by a fresh editor, releasing the shared map's recovery lock first.
    for i in 0..52 {
        let name = format!("external-{i}.fmap");
        m.fs.plant("user", &Name::new(&name).unwrap(), &source);
        let mut h = m.editor();
        h.state_mut().open_path(&name);
        h.run_steps(2);
        assert!(h.state().session().map().is_some(), "{}", said(&h));
        assert!(h.state_mut().request_quit());
    }
    let entries = recent_entries(&m);
    assert_eq!(entries.len(), 50);
    assert!(entries[0]["path"].as_str().unwrap().ends_with("external-51.fmap"));
    assert!(entries.iter().all(|e| !e["path"].as_str().unwrap().ends_with("external-0.fmap")));
    // No maps were written to the default folder just by opening them.
    assert!(m.fs.dir("maps").list().unwrap().is_empty());
}

#[test]
fn missing_recent_maps_cannot_open_and_can_be_removed_by_button_or_delete() {
    use fantasymapcraft_base::io::DirCap;
    for keyboard in [false, true] {
        let mut m = Machine::new();
        m.recent = true;
        let mut h = m.editor();
        new_world(&mut h);
        m.answers.push("gone.fmap");
        press(&mut h, CMD, Key::S);
        written(&mut h);
        assert!(h.state_mut().request_quit());
        m.fs.dir("user").remove(&Name::new("gone.fmap").unwrap()).unwrap();
        let mut h = m.editor();
        wait_missing(&mut h, "gone — Not found");
        click(&mut h, "gone — Not found");
        assert!(h.query_by_label("Remove from list").is_some());
        assert!(h.query_by_label("Open map").is_some());
        press(&mut h, Modifiers::NONE, Key::Enter);
        assert!(h.state().session().map().is_none());
        assert!(said(&h).contains("no such file"), "{}", said(&h));
        if keyboard {
            press(&mut h, Modifiers::NONE, Key::Delete);
        } else {
            click(&mut h, "Remove from list");
        }
        assert!(recent_entries(&m).is_empty());
        assert!(h.query_by_label("gone — Not found").is_none());
        assert!(said(&h).contains("removed"));
        assert_eq!(focused_label(&h).as_deref(), Some("Start"), "removing the last row returns real focus to Start");
    }
}

#[test]
fn a_missing_or_damaged_recent_list_does_not_prevent_starting_or_saving() {
    for damaged in [false, true] {
        let mut m = Machine::new();
        m.recent = true;
        if damaged {
            m.fs.plant("data", &Name::new("recent.json").unwrap(), b"damaged JSON");
        }
        let mut h = m.editor();
        assert_eq!(h.query_all_by_label_contains("Recent maps could not be read").next().is_some(), damaged);
        if damaged {
            assert!(said(&h).contains("Recent maps could not be read"));
        }
        new_world(&mut h);
        m.answers.push("still-saves.fmap");
        press(&mut h, CMD, Key::S);
        written(&mut h);
        assert!(super::read(&m.fs, "still-saves.fmap").is_some());
        assert_eq!(recent_entries(&m).len(), 1);
    }
}

#[test]
fn a_recent_map_is_not_repeated_by_its_maps_folder_or_an_alias() {
    let mut m = Machine::new();
    m.recent = true;
    closed_map(&m, "home.fmap");
    let mut h = m.editor();
    // #656: labelled by file name, once: the folder copy of the row is omitted.
    assert_eq!(h.query_all_by_label("home").count(), 1);
    h.state_mut().open_path("link/home.fmap");
    h.run_steps(2);
    assert!(h.state().session().map().is_some());
    assert_eq!(recent_entries(&m).len(), 1);
    assert!(h.state_mut().request_quit());
    let mut h = m.editor();
    click(&mut h, "home");
    let entries = recent_entries(&m);
    assert!(shown(&h, entries[0]["path"].as_str().unwrap()), "the preview identifies the folder");
    assert!(h.get_by_role_and_label(egui::accesskit::Role::Button, "home").accesskit_node().description().unwrap().contains("maps"));
}

#[test]
fn recent_frames_do_not_reopen_files_and_delete_leaves_present_maps() {
    let mut m = Machine::new();
    m.recent = true;
    closed_map(&m, "home.fmap");
    let mut h = m.editor();
    click(&mut h, "home");
    pictured(&mut h);
    super::until_probed(&mut h);
    let before = m.reads.load(Ordering::SeqCst);
    h.run_steps(5);
    assert_eq!(m.reads.load(Ordering::SeqCst), before, "rows and selected preview use cached existence");
    let entries = recent_entries(&m);
    assert!(h.query_by_label("Remove from list").is_none());
    press(&mut h, Modifiers::NONE, Key::Delete);
    assert_eq!(recent_entries(&m), entries, "Delete cannot remove a present map");
    assert!(h.query_by_role_and_label(egui::accesskit::Role::Button, "home").is_some());
}

#[test]
fn oversized_recent_entries_are_damaged() {
    for (field, length) in [("path", 4097), ("title", 1025)] {
        let mut m = Machine::new();
        m.recent = true;
        let mut entry = json!({"path": "/virtual/a.fmap", "title": "A", "seen": "2026-01-01T00:00:00Z"});
        entry[field] = if field == "path" { format!("/{}", "a".repeat(length)) } else { "a".repeat(length) }.into();
        m.fs.plant("data", &Name::new("recent.json").unwrap(), &serde_json::to_vec(&vec![entry]).unwrap());
        let h = m.editor();
        assert!(h.query_all_by_label_contains("Recent maps could not be read").next().is_some());
    }
}

#[test]
fn exports_and_failed_saves_do_not_record_recent_maps() {
    use fantasymapcraft_base::io::DirCap;
    let mut m = Machine::new();
    m.recent = true;
    let mut h = m.editor();
    new_world(&mut h);
    assert!(m.fs.dir("data").list().unwrap().is_empty(), "recovery alone is not history");
    m.answers.push("failed.fmap");
    m.refuse_writes.store(true, Ordering::SeqCst);
    press(&mut h, CMD, Key::S);
    written(&mut h);
    assert!(said(&h).contains("Not saved"));
    assert!(m.fs.dir("data").list().unwrap().is_empty(), "failed save creates no history");
    m.refuse_writes.store(false, Ordering::SeqCst);
    m.answers.push("saved.fmap");
    press(&mut h, CMD, Key::S);
    written(&mut h);
    let entries = recent_entries(&m);
    assert!(entries.iter().all(|e| !e["path"].as_str().unwrap().ends_with("failed.fmap")));
    h.state_mut().run("map.set_title", json!({"title": "Edited after saving"}));
    h.run_steps(3);
    for (tool, out) in [("export.png", "picture.png"), ("export.svg", "picture.svg")] {
        let params = if tool == "export.png" { json!({"out": out, "width": 64}) } else { json!({"out": out}) };
        h.state_mut().run(tool, params);
        super::wait_for_job(&mut h);
        assert!(super::read(&m.fs, out).is_some(), "export completed: {}", said(&h));
        assert_eq!(recent_entries(&m), entries, "export does not update history");
    }
}

#[test]
fn a_recent_worker_save_records_the_written_title_before_later_edits() {
    let mut m = Machine::new();
    m.recent = true;
    closed_map(&m, "snapshot.fmap");
    let mut h = m.editor();
    h.state_mut().open_path("maps/snapshot.fmap");
    h.run_steps(3);
    h.state_mut().run("map.set_title", json!({"title": "Written title"}));
    until_committed(&mut h);
    m.disk.gate.arm();
    press(&mut h, CMD, Key::S);
    assert!(m.disk.gate.wait_held());
    h.state_mut().run("map.set_title", json!({"title": "Later title"}));
    until_committed(&mut h);
    m.disk.gate.release();
    written(&mut h);
    assert_ne!(recent_entries(&m)[0]["title"], h.state().session().map().unwrap().meta().title);
    let bytes = m.disk.read("snapshot.fmap").unwrap();
    let saved = Session::from_bundle(&bytes, None, &BundleLimits::default()).unwrap();
    assert_eq!(recent_entries(&m)[0]["title"], saved.map().unwrap().meta().title);
}

#[test]
fn a_recent_permission_refusal_is_not_reported_as_missing() {
    let mut m = Machine::new();
    m.recent = true;
    closed_map(&m, "private.fmap");
    m.refuse_reads.store(true, Ordering::SeqCst);
    let mut h = m.editor();
    assert!(h.query_by_label("private — Not found").is_none());
    click(&mut h, "private");
    assert!(h.query_by_label("Remove from list").is_none());
    click(&mut h, "Open map");
    assert!(h.state().session().map().is_none());
    assert!(said(&h).contains("permission denied"), "{}", said(&h));
}

/// #656: a map saved under a name other than its title is listed by its file name (without
/// `.fmap`), not by its recorded title; its title, differing from the file name and not the
/// default, shows dimmed in its detail, and the row still names its file for its folder.
#[test]
fn a_map_saved_under_a_name_other_than_its_title_is_listed_by_its_file_name() {
    let mut m = Machine::new();
    m.recent = true;
    let mut maker = m.editor();
    new_world(&mut maker);
    maker.state_mut().run("map.set_title", json!({ "title": "Rivergate" }));
    maker.run_steps(3);
    m.answers.push("UT5.fmap");
    press(&mut maker, CMD, Key::S);
    written(&mut maker);
    assert!(maker.state_mut().request_quit());
    let mut h = m.editor();
    assert!(h.query_by_role_and_label(egui::accesskit::Role::Button, "UT5").is_some(), "listed by its file name");
    assert!(h.query_by_role_and_label(egui::accesskit::Role::Button, "Rivergate").is_none(), "not listed by its title alone");
    let description = h.get_by_role_and_label(egui::accesskit::Role::Button, "UT5").accesskit_node().description().unwrap_or_default().to_owned();
    assert!(description.contains("UT5.fmap"), "the row names its file: {description}");
    click(&mut h, "UT5");
    pictured(&mut h);
    assert!(h.state().picture().unwrap().source.as_deref().is_some_and(|p| p.ends_with("UT5.fmap")), "of the selected file");
    assert!(shown(&h, "Rivergate"), "its title is shown in its detail");
    assert!(shown(&h, "UT5"), "its file name heads its detail");
}

/// The user test's case: a map saved with the default title is called by its file name, in its
/// detail and by its Open button too, and "Untitled" is said nowhere.
#[test]
fn a_map_with_the_default_title_is_called_by_its_file_name_everywhere() {
    let mut m = Machine::new();
    m.recent = true;
    let mut maker = m.editor();
    new_world(&mut maker);
    m.answers.push("harbour.fmap");
    press(&mut maker, CMD, Key::S);
    written(&mut maker);
    assert!(maker.state_mut().request_quit());
    let mut h = m.editor();
    click(&mut h, "harbour");
    pictured(&mut h);
    let open = h.get_by_role_and_label(egui::accesskit::Role::Button, "Open map").accesskit_node().description().unwrap_or_default().to_owned();
    assert!(open.contains("harbour"), "the Open button names the file: {open}");
    assert!(h.query_by_label_contains("Untitled").is_none(), "the default title is shown or said");
}

#[test]
fn stored_recent_paths_are_not_canonicalised_again() {
    let mut m = Machine::new();
    m.recent = true;
    let entries: Vec<_> = (0..10)
        .map(|i| {
            json!({
                "path": if cfg!(windows) { format!("C:/virtual/old-{i}.fmap") } else { format!("/virtual/old-{i}.fmap") },
                "title": format!("Old {i}"), "seen": "2026-01-01T00:00:00Z"
            })
        })
        .collect();
    m.fs.plant("data", &Name::new("recent.json").unwrap(), &serde_json::to_vec(&entries).unwrap());
    let before = m.canonical_calls.load(Ordering::SeqCst);
    let mut h = m.editor();
    assert_eq!(m.canonical_calls.load(Ordering::SeqCst), before, "listing stored paths needs no canonicalisation");
    new_world(&mut h);
    m.answers.push("new.fmap");
    press(&mut h, CMD, Key::S);
    written(&mut h);
    assert!(m.canonical_calls.load(Ordering::SeqCst) - before < entries.len() as u64, "only the newly recorded path is canonicalised");
}

fn wait_missing(h: &mut Harness<'_, Editor>, label: &str) {
    let found = super::step_until(h, |h| h.query_by_role_and_label(egui::accesskit::Role::Button, label).is_some());
    assert!(found, "the probe never reported the missing map");
}

#[test]
fn a_held_recent_probe_keeps_rows_frames_and_preview_usable() {
    use fantasymapcraft_base::io::DirCap;
    let mut m = Machine::new();
    m.recent = true;
    closed_map(&m, "home.fmap");
    m.fs.dir("maps").remove(&Name::new("home.fmap").unwrap()).unwrap();
    m.read_gate.arm();
    let mut h = m.editor();
    assert!(m.read_gate.wait_held());
    pictured(&mut h);
    h.run_steps(5);
    assert!(!m.read_gate.overran(), "drawing frames must not wait for the probe");
    assert!(h.query_by_label("home").is_some());
    assert!(h.query_by_label("home — Not found").is_none(), "no row says Not found while the probe is held");
    assert!(h.state().recent_probe_running(), "the probe is still held");
    // While it is held the editor asks for no further timed repaint (#438): the worker wakes
    // the window itself when it answers. Immediate requests (delay zero) are not timed ones.
    let delays = std::sync::Arc::new(std::sync::RwLock::new(Vec::new()));
    let recorded = delays.clone();
    h.ctx.set_request_repaint_callback(move |info| {
        if let Ok(mut delays) = recorded.write() {
            delays.push(info.delay);
        }
    });
    h.run_steps(3);
    assert!(h.state().recent_probe_running(), "the probe is still held after those frames");
    let delays = delays.read().unwrap();
    assert!(delays.iter().all(|d| *d == Duration::ZERO), "no timed repaint while the probe is held: {delays:?}");
    drop(delays);
    click(&mut h, "home");
    assert!(h.query_by_label("Open map").is_some());
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(h.state().session().map().is_none());
    assert!(said(&h).contains("no such file"), "{}", said(&h));
    m.read_gate.release();
    wait_missing(&mut h, "home — Not found");
    assert!(!m.read_gate.overran());
}

/// #438: an empty recent list has nothing to probe, so a rebuild starts no probe worker
/// (its bound counted with the caches until a frame took its empty answer).
#[test]
fn an_empty_recent_list_starts_no_probe() {
    let mut m = Machine::new();
    m.recent = true;
    let mut h = m.editor();
    assert!(h.query_all_by_label_contains("No maps yet").next().is_some(), "the list is shown empty");
    assert!(!h.state().recent_probe_running(), "no probe is under way or waiting for an empty list");
    assert_eq!(h.state().recent_probes_started(), 0, "an empty recent list starts no probe");
    // Neither does a rebuild over an open map.
    new_world(&mut h);
    press(&mut h, CMD, Key::N);
    h.run_steps(3);
    assert_eq!(h.state().recent_probes_started(), 0, "a rebuild over an empty list starts no probe either");
}

/// #435: a small saved map previews under a room the old read admission (the whole read cap,
/// about 294 MiB, admitted before reading) would have refused: admission is the file's own
/// size, read first through the file capability.
#[test]
fn a_small_saved_map_previews_under_a_room_the_read_cap_would_refuse() {
    let m = Machine::new();
    closed_map(&m, "first.fmap");
    let bytes = m.disk.read("first.fmap").unwrap();
    assert!(bytes.len() < (1 << 20), "the saved map is small: {} bytes", bytes.len());
    let mut h = m.editor();
    pictured(&mut h);
    // 64 MiB is far below the old admission (twice the 128 MiB read cap, plus fixed parts and
    // the pictures) and above this file's decode bound (66 times its bytes, plus the same
    // fixed parts), so the preview is made only if admission follows the file's size.
    h.state_mut().cap_picture_room(Some(64 << 20));
    click(&mut h, "first");
    pictured(&mut h);
    assert!(h.state().picture().is_some(), "the small file's preview is made: {}", said(&h));
    let picture = h.state().picture().unwrap();
    assert!(picture.source.as_deref().is_some_and(|p| p.ends_with("first.fmap")), "of the selected file");
    assert!(picture.textured && picture.size.iter().all(|s| *s > 0), "drawn");
}

/// #435: a file that grows past the size admitted for it (read first through the file
/// capability) is refused, not read past it, and said to have changed, not to be too large.
#[test]
fn a_saved_map_that_grows_past_its_admitted_size_is_refused_not_read_past_it() {
    let m = Machine::new();
    closed_map(&m, "first.fmap");
    let mut h = m.editor();
    pictured(&mut h);
    h.state_mut().hold_pictures(true);
    click(&mut h, "first");
    h.step();
    assert!(h.state().picture_busy(), "the first stage is under way");
    h.state_mut().hold_pictures(false);
    assert!(h.state_mut().wait_for_picture(Duration::from_secs(30)), "the sizing stage ended");
    h.state_mut().hold_pictures(true);
    h.step();
    assert!(h.state().picture_busy(), "the reading stage is under way, held before it opens the file");
    let mut grown = m.disk.read("first.fmap").unwrap();
    grown.resize(grown.len() + 4096, b'x');
    m.fs.plant("maps", &Name::new("first.fmap").unwrap(), &grown);
    h.state_mut().hold_pictures(false);
    pictured(&mut h);
    assert!(h.state().picture().is_none(), "the grown file is not drawn: {}", said(&h));
    assert!(said(&h).contains("changed while it was being read"), "refused: {}", said(&h));
    assert!(shown(&h, "changed while it was being read"), "and shown");
}

#[test]
fn a_restored_recent_map_opens_despite_its_cached_missing_flag() {
    use fantasymapcraft_base::io::DirCap;
    let mut m = Machine::new();
    m.recent = true;
    closed_map(&m, "home.fmap");
    let bytes = m.disk.read("home.fmap").unwrap();
    m.fs.dir("maps").remove(&Name::new("home.fmap").unwrap()).unwrap();
    let mut h = m.editor();
    wait_missing(&mut h, "home — Not found");
    click(&mut h, "home — Not found");
    m.fs.plant("maps", &Name::new("home.fmap").unwrap(), &bytes);
    click(&mut h, "Open map");
    assert!(h.state().session().map().is_some(), "{}", said(&h));
    assert!(!said(&h).contains("not opened"));
}

#[test]
fn a_persistent_recent_notice_is_not_announced_again_after_rebuild() {
    let mut m = Machine::new();
    m.recent = true;
    m.fs.plant("data", &Name::new("recent.json").unwrap(), b"damaged JSON");
    let mut h = m.editor();
    assert!(said(&h).contains("Recent maps could not be read"));
    // Showing Start again rebuilds its list; its still-visible notice must not replace feedback.
    new_world(&mut h);
    press(&mut h, CMD, Key::N);
    h.run_steps(3);
    assert!(h.query_all_by_label_contains("Recent maps could not be read").next().is_some());
    assert!(!said(&h).contains("Recent maps could not be read"));
}

/// D272: a World map of an inland region starts as land over the whole page, and its Water layer outlines a lake.
#[test]
fn a_map_can_start_as_land_all_over_and_take_a_lake() {
    let m = Machine::new();
    let mut h = m.editor();
    h.state_mut().offer_lake_tool();
    h.run_steps(4);
    click(&mut h, "Land all over");
    click(&mut h, "Start");
    crate::set_up(&mut h);
    until_set_up(&mut h);
    let map = h.state().session().map().unwrap();
    let land = map
        .layer(fantasymapcraft_doc::CoreKind::WorldLand)
        .unwrap()
        .nodes
        .iter()
        .flat_map(|n| n.objects())
        .filter_map(|o| map.object(*o))
        .next()
        .map(|o| o.payload().clone());
    let Some(fantasymapcraft_doc::Payload::Painted { painted, .. }) = land else { panic!("land: {land:?}") };
    let (page, body) = (map.meta().extent, painted.outline.bounds().unwrap());
    assert!(body.min().x < page.min().x && body.max().y > page.max().y, "{body:?} over {page:?}");
    assert!(said(&h).contains("Water for rivers"), "{}", said(&h));
    crate::tab(&mut h, "Water");
    h.get_by_label_contains("Lake, tool").click();
    h.run_steps(3);
    assert!(h.state().outlining_lake());
}

/// In a small window the steps go on under Start's footer, plainly: a line lies above it, and what it cuts is a row of choices, not the end
/// of a step; the picture is in sight beside them.
#[test]
fn in_a_small_window_the_steps_plainly_go_on_and_the_picture_is_in_sight() {
    for size in [egui::Vec2::new(900.0, 700.0), egui::Vec2::new(960.0, 640.0), egui::Vec2::new(900.0, 600.0)] {
        let mut m = Machine::new();
        m.size = size;
        let mut h = m.editor();
        for _ in 0..200 {
            assert!(h.state_mut().wait_for_picture(Duration::from_secs(120)), "a picture's worker ended");
            h.step();
            if !h.state().picture_busy() {
                break;
            }
        }
        h.run_steps(2);
        let start = h.get_by_role_and_label(Role::Button, "Start").rect();
        let lines = h.output().shapes.iter().filter_map(|s| match &s.shape {
            egui::Shape::LineSegment { points: [a, b], .. } if a.y == b.y && (b.x - a.x).abs() > size.x / 2.0 => Some(a.y),
            _ => None,
        });
        let line = lines.filter(|y| *y < start.top()).fold(0.0, f32::max);
        assert!(line > size.y / 2.0 && start.top() - line < 60.0, "{size}: a line at {line} above {start:?}");
        let rows: Vec<egui::Rect> = [Role::RadioButton, Role::Slider, Role::SpinButton, Role::TextInput]
            .into_iter()
            .flat_map(|r| h.query_all_by_role(r).map(|n| n.rect()).collect::<Vec<_>>())
            .collect();
        assert!(rows.iter().any(|r| r.top() < line && r.bottom() > line), "{size}: a row is cut at {line}: {rows:?}");
        let picture = h
            .query_all_by_role(Role::Image)
            .find(|n| n.accesskit_node().label().is_some_and(|l| l.starts_with("Picture of the map")))
            .expect("one picture")
            .rect();
        // It is no saved map, and what is too small on it to be made out is not spoken of.
        assert!(h.query_by_label("Preview").is_some_and(|n| n.rect().bottom() <= picture.top()) && h.query_by_label_contains("For size").is_none());
        assert!(picture.width() > 100.0 && picture.bottom() < size.y && picture.right() < start.left(), "{size}: {picture:?}");
    }
}

#[test]
fn a_compressed_saved_preview_counts_unpacked_bytes_before_decoding() {
    use fantasymapcraft_format::{
        BundleLimits,
        zip::{self, Entry},
    };
    let m = Machine::new();
    closed_map(&m, "first.fmap");
    let bytes = m.disk.read("first.fmap").unwrap();
    let mut entries = zip::read(&bytes, &BundleLimits::default()).unwrap();
    let document = entries.iter_mut().find(|e| e.name == "document.json").unwrap();
    let mut padded = document.data.to_vec();
    padded.resize(padded.len() + (2 << 20), b' ');
    *document = Entry::deflated("document.json", &padded);
    let compressed = zip::write(&entries, &BundleLimits::default()).unwrap();
    assert!(compressed.len() < (64 << 10));
    m.fs.plant("maps", &Name::new("first.fmap").unwrap(), &compressed);
    let mut h = m.editor();
    pictured(&mut h);
    h.state_mut().cap_picture_room(Some(64 << 20));
    click(&mut h, "first");
    pictured(&mut h);
    assert!(h.state().picture().is_none(), "unpacked document does not fit");
    assert!(shown(&h, "not enough memory"));
}
