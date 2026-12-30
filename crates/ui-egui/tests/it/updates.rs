//! Update Software (D352, D353) against a host of the test's own: when the editor has it look, what the window says and does in each state, and that
//! a restart goes through the usual questions.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use fantasymapcraft_platform::about;
use fantasymapcraft_ui_egui::{ByHand, Editor, Kept, LookFailed, NewVersion, NotInstalled, UpdateState, UpdateWay, Updates};
use serde_json::json;

use crate::help::{browser, choose, dialog, texts};
use crate::{Machine, click, focused_label, new_world, press, until_committed};

/// What the editor asked of its host, and what that answers.
#[derive(Default)]
struct Host {
    by_itself: bool,
    kept: Kept,
    state: UpdateState,
    found: Option<Arc<NewVersion>>,
    may: bool,
    /// Files are being replaced, though the editor has not heard so.
    replacing: bool,
    closing: bool,
    /// What is kept cannot be written.
    full: bool,
    did: Vec<String>,
}

#[derive(Clone, Default)]
struct Shared(Rc<RefCell<Host>>);

type Wake = Arc<dyn Fn() + Send + Sync>;

impl Updates for Shared {
    fn looks_by_itself(&self) -> bool {
        self.0.borrow().by_itself
    }
    fn kept(&self) -> Kept {
        self.0.borrow().kept
    }
    fn keep(&mut self, change: &mut dyn FnMut(Kept) -> Kept) -> bool {
        let mut host = self.0.borrow_mut();
        if !host.full {
            host.kept = change(host.kept);
        }
        !host.full
    }
    fn look(&mut self, _: Wake) {
        let mut host = self.0.borrow_mut();
        host.state = UpdateState::Looking;
        host.did.push("look".to_owned());
    }
    fn state(&mut self) -> UpdateState {
        self.0.borrow().state.clone()
    }
    fn found(&self) -> Option<Arc<NewVersion>> {
        self.0.borrow().found.clone()
    }
    fn install(&mut self, _: Wake) {
        self.0.borrow_mut().did.push("install".to_owned());
    }
    fn may_install(&mut self, may: bool) {
        self.0.borrow_mut().may = may;
    }
    fn closing(&mut self, closing: bool) -> bool {
        let mut host = self.0.borrow_mut();
        if closing && (host.replacing || host.state == UpdateState::Installing) {
            return false;
        }
        host.closing = closing;
        true
    }
    fn leave(&mut self) {
        // This stand-in has no asynchronous worker to cancel or wait for.
    }
    fn stop(&mut self) {
        self.0.borrow_mut().did.push("stop".to_owned());
    }
    fn restart(&mut self, map: Option<&str>) {
        self.0.borrow_mut().did.push(format!("restart {}", map.unwrap_or("without a map")));
    }
}

impl Shared {
    /// One that looks by itself, of a program that was started before.
    fn daily() -> Shared {
        let host = Shared::default();
        host.0.borrow_mut().by_itself = true;
        host.0.borrow_mut().kept.told = true;
        host
    }

    fn becomes(&self, h: &mut Harness<'_, Editor>, state: UpdateState) {
        if let UpdateState::Found(new) = &state {
            self.0.borrow_mut().found = Some(Arc::clone(new));
        }
        self.0.borrow_mut().state = state;
        h.run_steps(3);
    }

    fn did(&self) -> Vec<String> {
        std::mem::take(&mut self.0.borrow_mut().did)
    }
}

fn editor(m: &Machine, host: &Shared) -> Harness<'static, Editor> {
    m.editor_then(true, |e| e.set_updates(Box::new(host.clone())))
}

/// Lets `seconds` pass on the editor's clock.
fn pass(m: &Machine, h: &mut Harness<'_, Editor>, seconds: u64) {
    m.later.fetch_add(seconds * 1_000_000, Ordering::SeqCst);
    h.run_steps(2);
}

fn new(way: UpdateWay) -> UpdateState {
    let page = format!("{}/tag/v9.0.0", about::RELEASES);
    UpdateState::Found(Arc::new(NewVersion { version: "9.0.0".to_owned(), notes: "## Rivers\n- They run **uphill**".to_owned(), page, way }))
}

const ITSELF: UpdateWay = UpdateWay::Itself { password: true, bytes: 21_400_000 };

/// Whether the note that the program looks by itself is there.
fn noted(h: &Harness<'_, Editor>) -> bool {
    h.query_all_by(|_| true).filter_map(|n| n.accesskit_node().value().or_else(|| n.accesskit_node().label())).any(|t| t.contains("Once a day"))
}

/// Nobody asked: the first start of all only has a note that it will look, by whom and where that is turned off, and nothing is asked before the next.
/// Then at most once a day and not in the first minute, and what is found is a line, with nothing over the work.
#[test]
fn it_looks_by_itself_once_a_day_and_says_so_first() {
    let mut m = Machine::new();
    let host = Shared::daily();
    host.0.borrow_mut().kept.told = false;
    let mut h = editor(&m, &host);
    h.run_steps(2);
    assert!(noted(&h) && ["GitHub", "unless you say yes", "Help"].iter().all(|part| texts(&h).contains(part)), "{}", texts(&h));
    assert_ne!(focused_label(&h).as_deref(), Some("OK"), "it takes the keyboard from nothing");
    // A map begun and an hour of work leave it there; the person lets it go.
    new_world(&mut h);
    pass(&m, &mut h, 3_600);
    assert!(noted(&h) && host.did().is_empty());
    click(&mut h, "OK");
    h.run_steps(2);
    assert!(!noted(&h));
    pass(&m, &mut h, 3_600);
    assert!(host.did().is_empty());

    m.later.store(0, Ordering::SeqCst);
    let mut h = editor(&m, &host);
    h.run_steps(2);
    assert!(!noted(&h), "it was seen");
    pass(&m, &mut h, 30);
    assert!(host.did().is_empty(), "not in the first minute");
    pass(&m, &mut h, 40);
    assert_eq!(host.did(), ["look"]);
    host.becomes(&mut h, new(ITSELF));
    assert!(h.state().said().is_some_and(|s| s.contains("9.0.0")) && dialog(&h).is_none(), "{:?}", h.state().said());
    pass(&m, &mut h, 3_600);
    assert!(host.did().is_empty());

    for (hours, looks) in [(23, 0), (25, 1)] {
        (m.now_ms, host.0.borrow_mut().state) = (1_800_000_000_000 + hours * 3_600_000, UpdateState::Idle);
        m.later.store(0, Ordering::SeqCst);
        let mut h = editor(&m, &host);
        pass(&m, &mut h, 70);
        assert_eq!(host.did().len(), looks, "after {hours} hours");
    }
}

/// A clock that was set back says nothing of how long ago the last look was, so a day begins now: not another look the same day, and one again after it.
/// What cannot be remembered is not done by itself at all.
#[test]
fn a_clock_set_back_and_a_full_disk_bring_no_look_too_many() {
    let mut m = Machine::new();
    let host = Shared::daily();
    let looks = |m: &Machine| {
        host.0.borrow_mut().state = UpdateState::Idle;
        m.later.store(0, Ordering::SeqCst);
        let mut h = editor(m, &host);
        pass(m, &mut h, 70);
        host.did().len()
    };
    assert_eq!(looks(&m), 1);
    let high_water = host.0.borrow().kept.looked_ms;
    m.now_ms -= 2 * 24 * 3_600_000;
    assert_eq!(looks(&m), 0);
    assert_eq!(host.0.borrow().kept.looked_ms, high_water);
    m.now_ms += 2 * 24 * 3_600_000 + 60_000;
    assert_eq!(looks(&m), 0, "restoring the clock does not allow another look");
    assert_eq!(host.0.borrow().kept.looked_ms, high_water);
    // Nor does it where the person had it look meanwhile, by the clock that was set back.
    m.now_ms -= 2 * 24 * 3_600_000;
    let mut h = editor(&m, &host);
    choose(&mut h, "Update Software…");
    h.run_steps(2);
    assert_eq!(host.did(), ["look"]);
    drop(h);
    assert_eq!(host.0.borrow().kept.looked_ms, high_water);
    m.now_ms += 2 * 24 * 3_600_000;
    assert_eq!(looks(&m), 0, "nor after a look that was asked for");
    for (hours, looked) in [(-3, 0), (-2, 0), (20, 0), (22, 0), (25, 1), (-24 * 365, 0), (-24 * 364 + 1, 1)] {
        m.now_ms = 1_800_000_000_000 + hours * 3_600_000;
        assert_eq!(looks(&m), looked, "{hours} hours after the first");
    }
    m.now_ms += 48 * 3_600_000;
    host.0.borrow_mut().full = true;
    assert_eq!(looks(&m), 0);
}

/// The note is there at every start until it was let go or a day has passed, and nothing is asked meanwhile. Who turns the look off needs it no more.
#[test]
fn the_note_of_the_daily_look_stays_until_it_was_seen() {
    let mut m = Machine::new();
    let host = Shared::daily();
    host.0.borrow_mut().kept.told = false;
    for (hours, there) in [(0, true), (5, true), (25, false)] {
        m.now_ms = 1_800_000_000_000 + hours * 3_600_000;
        m.later.store(0, Ordering::SeqCst);
        let mut h = editor(&m, &host);
        pass(&m, &mut h, 70);
        assert_eq!(noted(&h), there, "after {hours} hours");
        assert!(host.did().is_empty(), "after {hours} hours");
    }
    m.later.store(0, Ordering::SeqCst);
    let mut h = editor(&m, &host);
    pass(&m, &mut h, 70);
    assert_eq!(host.did(), ["look"]);

    let host = Shared::daily();
    host.0.borrow_mut().kept.told = false;
    let mut h = editor(&m, &host);
    new_world(&mut h);
    assert!(noted(&h));
    choose(&mut h, "Look for updates once a day");
    h.run_steps(2);
    assert!(!noted(&h) && host.0.borrow().kept.told);
}

/// What it does not find by itself, and why, is not said; nor is a version that is skipped.
#[test]
fn what_nobody_asked_for_is_said_only_when_it_is_news() {
    let failed = UpdateState::NotLooked(LookFailed::Network("dns".to_owned()));
    for (state, skipped) in [(UpdateState::Newest, false), (failed, false), (new(ITSELF), true)] {
        let m = Machine::new();
        let host = Shared::daily();
        let mut h = editor(&m, &host);
        if skipped {
            h.state_mut().run("settings.set", json!({ "key": "updates.skipped", "value": "9.0.0" }));
        }
        pass(&m, &mut h, 70);
        assert_eq!(host.did(), ["look"]);
        let before = h.state().said().map(str::to_owned);
        host.becomes(&mut h, state.clone());
        assert!(h.state().said().map(str::to_owned) == before && dialog(&h).is_none(), "{state:?}: {:?}", h.state().said());
    }
}

/// Off means that nothing is asked before the person asks; a build that does not look by itself has nothing to turn off.
#[test]
fn looking_by_itself_can_be_turned_off_in_help() {
    let switch = "Look for updates once a day";
    let m = Machine::new();
    let host = Shared::daily();
    let mut h = editor(&m, &host);
    new_world(&mut h);
    choose(&mut h, switch);
    pass(&m, &mut h, 70);
    assert!(host.did().is_empty());
    choose(&mut h, "Update Software…");
    assert_eq!(host.did(), ["look"]);

    let trial = Shared::default();
    let mut h = editor(&m, &trial);
    pass(&m, &mut h, 70);
    assert!(trial.did().is_empty());
    click(&mut h, "Help");
    assert!(h.query_by_label("Update Software…").is_some() && h.query_by_label(switch).is_none());
}

/// What mends an installation that was broken off is there however often its window is closed, and who does not have it open is told where it is.
#[test]
fn what_mends_a_broken_installation_stays_to_be_found() {
    let m = Machine::new();
    let host = Shared::default();
    let mut h = editor(&m, &host);
    new_world(&mut h);
    host.becomes(&mut h, UpdateState::Installing);
    host.becomes(&mut h, UpdateState::NotInstalled(NotInstalled::Halfway("the disk is full".to_owned())));
    assert!(h.state().said().is_some_and(|said| said.contains("Help, Update Software")), "{:?}", h.state().said());
    for _ in 0..2 {
        choose(&mut h, "Update Software…");
        h.run_steps(5);
        assert!(texts(&h).contains(fantasymapcraft_ui_egui::MENDS), "{}", texts(&h));
        press(&mut h, Modifiers::NONE, Key::Escape);
        h.run_steps(2);
    }
    assert!(host.did().is_empty());
}

/// Every state says what it is in words, has a way out by the keyboard, and gives the detail of what failed.
#[test]
fn each_state_has_its_words_and_a_way_out() {
    let m = Machine::new();
    let host = Shared::default();
    let mut h = editor(&m, &host);
    let asked = browser(&mut h);
    let by_hand = [ByHand::System, ByHand::Copy, ByHand::Others, ByHand::NoFile, ByHand::Unsigned, ByHand::Draft].map(|why| new(UpdateWay::ByHand(why)));
    let looked =
        [LookFailed::Nothing, LookFailed::Limited, LookFailed::Socks, LookFailed::Network("no route".to_owned()), LookFailed::Answer("not a list".to_owned())];
    let failed = [
        NotInstalled::Elsewhere,
        NotInstalled::NoRoom,
        NotInstalled::Stopped,
        NotInstalled::Connection,
        NotInstalled::Permission,
        NotInstalled::NotVouched,
        NotInstalled::Others,
        NotInstalled::OtherPackages,
        NotInstalled::Halfway("interrupted".to_owned()),
        NotInstalled::Other("disk".to_owned()),
    ];
    let mut states = vec![
        UpdateState::Looking,
        UpdateState::Newest,
        UpdateState::Checking,
        UpdateState::Asking,
        UpdateState::Installing,
        UpdateState::Ready("9.0.0".to_owned()),
    ];
    states.extend([(0, false), (5_000_000, false), (5_000_000, true)].map(|(done, again)| UpdateState::Fetching { done, total: 21_400_000, again }));
    states.push(new(ITSELF));
    states.extend(by_hand);
    states.extend(looked.map(UpdateState::NotLooked));
    states.extend(failed.map(UpdateState::NotInstalled));
    let mut said = std::collections::BTreeSet::new();
    for state in states {
        // A version that is in place was so before the window is opened: put in place while it is, it closes the program.
        let before = matches!(state, UpdateState::Ready(_));
        host.becomes(&mut h, if before { state.clone() } else { UpdateState::Idle });
        choose(&mut h, "Update Software…");
        host.becomes(&mut h, state.clone());
        assert_eq!(dialog(&h).as_deref(), Some("Update Software"), "{state:?}");
        let all = texts(&h);
        if matches!(state, UpdateState::NotInstalled(NotInstalled::Halfway(_))) {
            assert!(all.contains(fantasymapcraft_ui_egui::MENDS), "{all}");
            assert!(!all.contains("goes on working"), "{all}");
        }
        for detail in ["no route", "not a list", "disk"].iter().filter(|d| format!("{state:?}").contains(*d)) {
            assert!(!all.contains(detail), "{state:?}: {all}");
            click(&mut h, "Details");
            h.run_steps(20);
            assert!(texts(&h).contains(detail), "{state:?}: {}", texts(&h));
        }
        assert!(!all.contains("ArtCraft") && !all.contains("launcher"), "{all}");
        assert!(said.insert(all), "{state:?} reads as another state does");
        let on = match &state {
            UpdateState::Found(new) if matches!(new.way, UpdateWay::ByHand(_)) => Some("Open the page"),
            UpdateState::Checking | UpdateState::Asking | UpdateState::Installing | UpdateState::Fetching { .. } => Some("Go on in the background"),
            UpdateState::NotInstalled(NotInstalled::NotVouched) => Some("Close"),
            UpdateState::NotInstalled(NotInstalled::Permission) => Some("Try again"),
            UpdateState::NotInstalled(NotInstalled::Others | NotInstalled::OtherPackages) => Some("Open the page"),
            _ => None,
        };
        if let Some(on) = on {
            assert_eq!(focused_label(&h).as_deref(), Some(on), "{state:?}");
        } else {
            assert!(focused_label(&h).is_some_and(|on| !on.contains("page")), "{state:?}: the keyboard is on {:?}", focused_label(&h));
        }
        if matches!(state, UpdateState::NotInstalled(NotInstalled::NotVouched)) {
            assert!(h.query_by_label("Open the page").is_none(), "nothing leads to the file that was refused");
            click(&mut h, "Report a problem…");
            assert_eq!(dialog(&h).as_deref(), Some("Report a problem"));
            press(&mut h, Modifiers::NONE, Key::Escape);
            h.run_steps(2);
        } else if h.query_by_label("Open the page").is_some() {
            click(&mut h, "Open the page");
            let (address, tell) = asked.borrow_mut().pop().unwrap();
            assert!(address.starts_with(about::RELEASES), "{address}");
            tell.send(Ok(())).unwrap();
            h.run_steps(3);
        } else {
            press(&mut h, Modifiers::NONE, Key::Escape);
            h.run_steps(2);
        }
        assert!(dialog(&h).is_none());
    }
    assert!(host.did().iter().all(|d| d == "look"), "nothing was installed by reading");
    // One state after another in the open window: the keyboard goes to what most want then.
    choose(&mut h, "Update Software…");
    for (state, on) in [(UpdateState::Installing, "Go on in the background"), (UpdateState::NotInstalled(NotInstalled::Permission), "Try again")] {
        host.becomes(&mut h, state);
        assert_eq!(focused_label(&h).as_deref(), Some(on));
    }
}

/// From the menu to the new version by the keyboard alone: what is new, how far it is, and the start again with the map that is open, once that is
/// closed as it always is.
#[test]
fn a_version_is_read_about_fetched_and_started_by_keyboard() {
    let m = Machine::new();
    let host = Shared::default();
    let mut h = editor(&m, &host);
    new_world(&mut h);
    crate::saving::save_as_in_maps(&m, &mut h, "vale.fmap");
    choose(&mut h, "Update Software…");
    host.becomes(&mut h, new(ITSELF));
    let all = texts(&h);
    for part in ["9.0.0", "0.0.0-test", "Rivers", "They run uphill", "21.4 MB", "password"] {
        assert!(all.contains(part), "{part}: {all}");
    }
    assert_eq!(focused_label(&h).as_deref(), Some("Update and restart"));
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(2);
    assert_eq!(host.did(), ["look", "install"]);
    host.becomes(&mut h, UpdateState::Fetching { done: 10_700_000, total: 21_400_000, again: false });
    let bar = h.get_by_role(Role::ProgressIndicator).accesskit_node().value().unwrap();
    assert!(bar.contains("10.7") && bar.contains("21.4"), "{bar}");
    click(&mut h, "Stop");
    assert_eq!(host.did(), ["stop"]);
    // The person waits for it, and it goes on by itself.
    host.0.borrow_mut().state = UpdateState::Ready("9.0.0".to_owned());
    assert!(asks_to_close(&mut h));
    let path = h.state().path().unwrap().to_owned();
    assert!(host.did().is_empty(), "the window is still open");
    assert!(h.state_mut().request_quit(), "{:?}", h.state().said());
    h.state_mut().ends();
    let did = host.did();
    assert_eq!(did, [format!("restart {path}")]);
}

/// Whether the editor asks the window to close within a few frames.
fn asks_to_close(h: &mut Harness<'_, Editor>) -> bool {
    (0..4).any(|_| {
        h.step();
        h.output().viewport_output.values().any(|v| v.commands.contains(&egui::ViewportCommand::Close))
    })
}

/// Fetched while the person works on, it closes nothing: a line says that it is there, and the window has the restart.
#[test]
fn a_version_fetched_in_the_background_waits_for_the_person() {
    let m = Machine::new();
    let host = Shared::default();
    let mut h = editor(&m, &host);
    new_world(&mut h);
    choose(&mut h, "Update Software…");
    host.becomes(&mut h, UpdateState::Fetching { done: 1_000_000, total: 21_400_000, again: false });
    assert_eq!(focused_label(&h).as_deref(), Some("Go on in the background"), "Enter pressed twice stops nothing");
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(2);
    host.0.borrow_mut().state = UpdateState::Ready("9.0.0".to_owned());
    assert!(!asks_to_close(&mut h));
    assert!(h.state().said().is_some_and(|s| s.contains("9.0.0") && s.contains("installed")), "{:?}", h.state().said());
    choose(&mut h, "Update Software…");
    assert_eq!(focused_label(&h).as_deref(), Some("Restart now"));
    h.get_by_label("Restart now").click();
    assert!(asks_to_close(&mut h));
}

/// The restart is a close like any other: it asks about unsaved work, and one that is cancelled there starts nothing, not at a later quit either.
#[test]
fn a_restart_that_is_cancelled_starts_nothing_later() {
    let m = Machine::new();
    for cancel in [false, true] {
        let host = Shared::default();
        let mut h = editor(&m, &host);
        new_world(&mut h);
        h.state_mut().run("map.set_title", json!({ "title": "Unsaved" }));
        until_committed(&mut h);
        host.becomes(&mut h, UpdateState::Ready("9.0.0".to_owned()));
        choose(&mut h, "Update Software…");
        click(&mut h, "Restart now");
        let mut closed = h.state_mut().request_quit();
        h.run_steps(2);
        if h.query_by_label("Don't save").is_some() {
            let asked = h.get_by_role(Role::AlertDialog).accesskit_node().description().unwrap_or_default();
            assert!(asked.contains("9.0.0 is installed") && asked.contains("Cancel"), "it says why it asks: {asked}");
            click(&mut h, if cancel { "Cancel" } else { "Don't save" });
            closed = h.state_mut().request_quit();
            if cancel && !closed {
                h.run_steps(2);
                click(&mut h, "Don't save");
                closed = h.state_mut().request_quit();
            }
        } else {
            assert!(!cancel, "nothing asked: {:?}", h.state().said());
        }
        assert!(closed, "{:?}", h.state().said());
        h.state_mut().ends();
        drop(h);
        assert_eq!(host.did().len(), usize::from(!cancel), "cancelled: {cancel}");
    }
}

/// A saved map whose file went before the restart is asked about as at any close, and what it is saved as is what opens again. One whose drive is
/// away is kept for recovery beside it.
#[test]
fn a_restart_does_not_take_the_only_copy_of_a_map() {
    let restart = |m: &Machine| {
        let host = Shared::default();
        let mut h = editor(m, &host);
        new_world(&mut h);
        crate::saving::save_as_in_maps(m, &mut h, "own.fmap");
        host.becomes(&mut h, UpdateState::Ready("9.0.0".to_owned()));
        (h, host)
    };
    let go = |h: &mut Harness<'_, Editor>| {
        choose(h, "Update Software…");
        click(h, "Restart now");
        let closed = h.state_mut().request_quit();
        h.run_steps(2);
        closed
    };

    let m = Machine::new();
    let (mut h, host) = restart(&m);
    crate::saving::remove_own(&m);
    assert!(!go(&mut h) && crate::asked(&h, "The map's file is gone"), "{:?}", h.state().said());
    m.answers.push("maps/other.fmap");
    click(&mut h, "Save as…");
    h.run_steps(2);
    assert!(h.state_mut().request_quit(), "{:?}", h.state().said());
    h.state_mut().ends();
    assert_eq!(host.did(), ["restart maps/other.fmap"]);

    let m = Machine::new();
    let (mut h, host) = restart(&m);
    m.refuse_reads.store(true, Ordering::SeqCst);
    assert!(go(&mut h), "{:?}", h.state().said());
    let path = "maps/own.fmap";
    h.state_mut().ends();
    assert_eq!(host.did(), [format!("restart {path}")]);
    drop(h);
    // The drive is still away: the map is offered with the reason, and the new version said.
    let start = |m: &Machine| {
        let mut h = m.editor_then(true, |e| {
            e.was_updated("9.0.0".to_owned());
            e.start_again_with(path.to_owned());
        });
        h.run_steps(4);
        h
    };
    let h = start(&m);
    assert!(crate::asked(&h, "Recover a map?") && texts(&h).contains("cannot be read now"), "{}", texts(&h));
    drop(h);
    m.refuse_reads.store(false, Ordering::SeqCst);
    let h = start(&m);
    assert!(h.state().path() == Some(path) && !crate::asked(&h, "Recover a map?"), "{:?}", h.state().said());
}

/// After the restart the map that was open is there first; what else waits for recovery, or a recovery folder that cannot be read, is asked over it.
#[test]
fn the_open_map_is_back_before_anything_is_asked() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    crate::saving::save_as_in_maps(&m, &mut h, "vale.fmap");
    let vale = h.state().session().map().unwrap().meta().id;
    let path = h.state().path().unwrap().to_owned();
    // Another map, lost with its editor.
    new_world(&mut h);
    h.state_mut().run("map.set_title", json!({ "title": "Lost" }));
    until_committed(&mut h);
    drop(h);
    m.fs.reboot();
    let mut h = m.editor_then(true, |e| {
        e.was_updated("9.0.0".to_owned());
        e.start_again_with(path.clone());
    });
    h.run_steps(3);
    assert_eq!(h.state().path(), Some(path.as_str()));
    assert!(crate::asked(&h, "Recover a map?"), "{:?}", h.state().said());
    assert!(h.state().said().is_some_and(|s| s.contains("updated to 9.0.0") && s.contains("vale.fmap")), "{:?}", h.state().said());
    assert!(focused_label(&h).is_some_and(|on| on.contains("Recover, map")), "the question has the keyboard: {:?}", focused_label(&h));
    click(&mut h, "Later");
    h.run_steps(2);
    assert_eq!(h.state().session().map().unwrap().meta().id, vale);
    assert!(h.state_mut().request_quit());
    drop(h);
    // Its folder cannot be read for now: that is said, and the open map stays.
    let lost = m.made.borrow().iter().find(|id| **id != vale.to_string()).cloned().unwrap();
    m.unread.borrow_mut().insert(lost);
    let mut h = m.editor_then(true, |e| e.start_again_with(path.clone()));
    h.run_steps(3);
    assert_eq!(h.state().path(), Some(path.as_str()));
    for _ in 0..2 {
        assert!(crate::asked(&h, "Recover a map?") && texts(&h).contains("permission denied"), "{}", texts(&h));
        assert_eq!(h.state().session().map().map(|m| m.meta().id), Some(vale));
        h.get_by_label_contains("Recover, map").click();
        h.run_steps(3);
    }
    m.unread.borrow_mut().clear();
    h.get_by_label_contains("Recover, map").click();
    h.run_steps(3);
    assert_ne!(h.state().session().map().unwrap().meta().id, vale, "recovered in place of the one that is saved: {:?}", h.state().said());
}

/// In a low window with large text what is new gives way, not the buttons.
#[test]
fn the_buttons_stay_in_a_low_window() {
    // At twice the size: a window of 1280 by 820, and the lowest there is.
    for size in [egui::vec2(640.0, 410.0), egui::vec2(400.0, 280.0)] {
        let mut m = Machine::new();
        (m.size, m.pixels_per_point) = (size, 2.0);
        let host = Shared::default();
        let mut h = editor(&m, &host);
        new_world(&mut h);
        choose(&mut h, "Update Software…");
        let many = (0..40).map(|n| format!("- change number {n}")).collect::<Vec<_>>().join("\n");
        let page = format!("{}/tag/v9.0.0", about::RELEASES);
        host.becomes(&mut h, UpdateState::Found(Arc::new(NewVersion { version: "9.0.0".to_owned(), notes: many, page, way: ITSELF })));
        for label in ["Update and restart", "Later", "Skip this version"] {
            let at = h.get_by_label(label).rect();
            assert!(h.ctx.content_rect().contains_rect(at), "{label} at {at:?} in {size:?}");
        }
    }
}

/// A window that closes for its lost graphics device is no close of the person's: nothing is asked, installed or started, what is under way and what the
/// window of Update Software shows go on in the next one. A restart that the old window did not come to closes the new one, and the newer version starts
/// at that end alone. Without any window the program waits for its files and starts nothing.
#[test]
fn a_window_lost_with_its_graphics_device_neither_quits_nor_updates() {
    let m = Machine::new();
    let host = Shared::default();
    let mut h = editor(&m, &host);
    new_world(&mut h);
    crate::saving::save_as_in_maps(&m, &mut h, "vale.fmap");
    let path = h.state().path().unwrap().to_owned();
    choose(&mut h, "Update Software…");
    host.did();
    let lose = |h: &mut Harness<'_, Editor>| {
        let ctx = h.ctx.clone();
        h.state_mut().graphics_changed(&ctx, None);
    };
    host.becomes(&mut h, UpdateState::Fetching { done: 10_700_000, total: 21_400_000, again: false });
    lose(&mut h);
    assert!(!asks_to_close(&mut h));
    assert!(texts(&h).contains("10.7 of 21.4 MB") && host.did().is_empty(), "{}", texts(&h));

    // Put in place as the device goes: the close it asks for is lost with the window.
    host.0.borrow_mut().state = UpdateState::Ready("9.0.0".to_owned());
    assert!(asks_to_close(&mut h));
    lose(&mut h);
    assert!(host.did().is_empty() && !h.state().is_closed());
    assert!(asks_to_close(&mut h), "asked for once more");
    assert!(h.state_mut().request_quit(), "{:?}", h.state().said());
    assert!(host.did().is_empty(), "the window is still there");
    h.state_mut().ends();
    assert_eq!(host.did(), [format!("restart {path}")]);

    // Its question is there in the next window too, and nothing else closes it.
    let host = Shared::default();
    let mut h = editor(&m, &host);
    new_world(&mut h);
    host.becomes(&mut h, UpdateState::Ready("9.0.0".to_owned()));
    choose(&mut h, "Update Software…");
    click(&mut h, "Restart now");
    assert!(!h.state_mut().request_quit());
    h.run_steps(2);
    lose(&mut h);
    assert!(!asks_to_close(&mut h) && crate::asked(&h, "Save changes?"));

    let said = h.state_mut().leave_without_window();
    h.state_mut().ends();
    assert!(host.did().is_empty() && host.0.borrow().closing, "{said}");
}

/// An update that failed in the very frame in which a new window came after a lost graphics device: both are said, and it stays a failure.
#[test]
fn a_failure_is_not_hidden_by_the_new_window() {
    let m = Machine::new();
    let host = Shared::default();
    let mut h = editor(&m, &host);
    new_world(&mut h);
    host.becomes(&mut h, UpdateState::Installing);
    let ctx = h.ctx.clone();
    h.state_mut().graphics_changed(&ctx, None);
    host.0.borrow_mut().state = UpdateState::NotInstalled(NotInstalled::NoRoom);
    h.run_steps(2);
    let said = h.state().said().unwrap_or_default().to_owned();
    assert!(said.contains("too little room") && said.contains("graphics device"), "{said}");
    let shown = h.query_all_by(|_| true).filter(|n| n.accesskit_node().live() == egui::accesskit::Live::Assertive).count();
    assert!(shown > 0, "it is read out as a failure");
}

/// The first start of the new version says so, also when it opens the map that was open, which has a line of its own.
#[test]
fn the_first_start_after_an_update_says_so() {
    let m = Machine::new();
    let mut h = m.editor_then(true, |e| e.was_updated("9.0.0".to_owned()));
    assert!(h.state().said().is_some_and(|s| s.contains("updated to 9.0.0")), "{:?}", h.state().said());
    new_world(&mut h);
    crate::saving::save_as_in_maps(&m, &mut h, "vale.fmap");
    let path = h.state().path().unwrap().to_owned();
    assert!(h.state_mut().request_quit());
    drop(h);
    let mut h = m.editor_then(true, |e| {
        e.was_updated("9.0.0".to_owned());
        e.start_with(path.clone());
    });
    assert!(crate::step_until(&mut h, |h| h.state().path() == Some(path.as_str())));
    h.run_steps(2);
    assert!(h.state().said().is_some_and(|s| s.contains("updated to 9.0.0") && s.contains("vale.fmap")), "{:?}", h.state().said());
    assert!(h.state_mut().request_quit());
    drop(h);

    // And so does the one that came back because the new one did not start.
    let mut h = m.editor_then(true, |e| {
        e.was_put_back("9.0.0");
        e.start_again_with(path.clone());
    });
    h.run_steps(3);
    assert!(h.state().said().is_some_and(|s| s.contains("9.0.0 did not start") && s.contains("vale.fmap")), "{:?}", h.state().said());
}

/// The files are not replaced while the map is being written, and the program does not end while they are.
#[test]
fn a_write_of_the_map_and_an_installation_wait_for_each_other() {
    let m = Machine::new();
    let host = Shared::default();
    let mut h = editor(&m, &host);
    new_world(&mut h);
    crate::saving::save_as_in_maps(&m, &mut h, "slow.fmap");
    h.run_steps(2);
    assert!(host.0.borrow().may);
    h.state_mut().run("map.set_title", json!({ "title": "Slow" }));
    until_committed(&mut h);
    m.disk.gate.arm();
    press(&mut h, crate::CMD, Key::S);
    assert!(m.disk.gate.wait_held());
    h.run_steps(2);
    assert!(!host.0.borrow().may);
    m.disk.gate.release();
    assert!(crate::step_until(&mut h, |_| host.0.borrow().may));

    host.becomes(&mut h, UpdateState::Installing);
    assert!(!h.state_mut().request_quit());
    host.becomes(&mut h, UpdateState::NotInstalled(NotInstalled::Permission));
    assert!(h.state().said().is_some_and(|s| s.contains("permission")), "its window is not open: {:?}", h.state().said());
}

/// The files are being replaced though the last frame knew nothing of it: a close waits for that, says so, and comes by itself, without a start of the
/// new version that nobody asked for. A close that only asks lets the installation begin again.
#[test]
fn a_close_and_the_replacing_of_the_files_shut_each_other_out() {
    let m = Machine::new();
    let host = Shared::default();
    let mut h = editor(&m, &host);
    new_world(&mut h);
    choose(&mut h, "Update Software…");
    host.becomes(&mut h, UpdateState::Checking);
    host.0.borrow_mut().replacing = true;
    assert!(!h.state_mut().request_quit());
    assert!(h.state().said().is_some_and(|s| s.contains("closes once that is done")), "{:?}", h.state().said());
    {
        let mut host = host.0.borrow_mut();
        (host.replacing, host.state) = (false, UpdateState::Ready("9.0.0".to_owned()));
    }
    assert!(asks_to_close(&mut h));
    host.did();
    assert!(!h.state_mut().request_quit());
    h.run_steps(2);
    assert!(crate::asked(&h, "Save changes?") && !host.0.borrow().closing, "while it asks, nothing is held up");
    click(&mut h, "Don't save");
    assert!(h.state_mut().request_quit() && host.0.borrow().closing);
    h.state_mut().ends();
    assert!(host.did().is_empty());
}

/// Another window put the version in place: it is said, and the window that only looked goes on until the person says so.
#[test]
fn a_version_that_another_window_put_in_place_waits_for_the_person() {
    let m = Machine::new();
    let host = Shared::default();
    let mut h = editor(&m, &host);
    new_world(&mut h);
    choose(&mut h, "Update Software…");
    h.run_steps(2);
    host.0.borrow_mut().state = UpdateState::Ready("9.0.0".to_owned());
    assert!(!asks_to_close(&mut h));
    assert!(texts(&h).contains("9.0.0 is installed"));
    h.get_by_label("Restart now").click();
    assert!(asks_to_close(&mut h));

    // Found as it is about to be fetched: "Update and restart" was the word.
    let host = Shared::default();
    let mut h = editor(&m, &host);
    choose(&mut h, "Update Software…");
    host.becomes(&mut h, new(ITSELF));
    h.get_by_label("Update and restart").click();
    h.step();
    host.0.borrow_mut().state = UpdateState::Ready("10.0.0".to_owned());
    assert!(asks_to_close(&mut h));
}

/// A version that is skipped in the window is not told of any more, and is still there for who asks.
#[test]
fn a_skipped_version_is_not_told_of_again() {
    let m = Machine::new();
    let host = Shared::daily();
    let mut h = editor(&m, &host);
    choose(&mut h, "Update Software…");
    host.becomes(&mut h, new(ITSELF));
    click(&mut h, "Skip this version");
    assert!(dialog(&h).is_none());
    host.becomes(&mut h, UpdateState::Idle);
    host.0.borrow_mut().kept.looked_ms = None;
    pass(&m, &mut h, 70);
    assert_eq!(host.did(), ["look", "look"]);
    let before = h.state().said().map(str::to_owned);
    host.becomes(&mut h, new(ITSELF));
    assert_eq!(h.state().said().map(str::to_owned), before);
    choose(&mut h, "Update Software…");
    host.becomes(&mut h, new(ITSELF));
    assert!(texts(&h).contains("Update and restart"));
}
