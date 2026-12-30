//! The Help menu (D352): each entry by the keyboard, over a map and on the start screen; links open in the system's browser or are shown; the report
//! says what it sends and nothing of the map; the licences and what the program is.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::{Sender, channel};

use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use fantasymapcraft_platform::about;
use fantasymapcraft_ui_egui::Editor;

use crate::{Machine, click, focused_label, new_world, press, until_committed};

/// A browser that keeps the addresses it is given, with where each answer goes.
pub(crate) type Asked = Rc<RefCell<Vec<(String, Sender<Result<(), String>>)>>>;

pub(crate) fn browser(h: &mut Harness<'_, Editor>) -> Asked {
    let asked = Asked::default();
    let to = Rc::clone(&asked);
    h.state_mut().set_browser(Box::new(move |address| {
        let (tell, told) = channel();
        to.borrow_mut().push((address.to_owned(), tell));
        told
    }));
    asked
}

/// Chooses `entry` of Help without a pointer: F10, along the bar, down the menu.
pub(crate) fn choose(h: &mut Harness<'_, Editor>, entry: &str) {
    press(h, Modifiers::NONE, Key::F10);
    for _ in 0..3 {
        press(h, Modifiers::NONE, Key::ArrowRight);
    }
    press(h, Modifiers::NONE, Key::ArrowDown);
    h.run_steps(2);
    for _ in 0..12 {
        if focused_label(h).as_deref() == Some(entry) {
            press(h, Modifiers::NONE, Key::Enter);
            h.run_steps(3);
            return;
        }
        press(h, Modifiers::NONE, Key::ArrowDown);
    }
    panic!("{entry} was not reached; the keyboard is on {:?}", focused_label(h));
}

pub(crate) fn dialog(h: &Harness<'_, Editor>) -> Option<String> {
    h.query_all_by_role(Role::Dialog).find_map(|n| n.accesskit_node().label())
}

/// All that is shown and read out now, by label and value.
pub(crate) fn texts(h: &Harness<'_, Editor>) -> String {
    h.query_all_by(|_| true).flat_map(|n| [n.accesskit_node().label(), n.accesskit_node().value()]).flatten().collect::<Vec<_>>().join("\n")
}

#[test]
fn every_entry_of_help_works_by_keyboard_with_a_map_and_without() {
    for map in [true, false] {
        let m = Machine::new();
        let mut h = m.editor();
        if map {
            new_world(&mut h);
        }
        let asked = browser(&mut h);
        for (entry, address) in
            [("Manual (in your browser)", about::MANUAL), ("Project page on GitHub", about::PROJECT), ("Support Development", about::SUPPORT)]
        {
            choose(&mut h, entry);
            let (opened, tell) = asked.borrow_mut().pop().unwrap_or_else(|| panic!("{entry}: {:?}", h.state().said()));
            assert_eq!(opened, address);
            tell.send(Ok(())).unwrap();
            h.run_steps(3);
            assert!(dialog(&h).is_none());
        }
        for (entry, window) in [("Report a problem…", "Report a problem"), ("Licences…", "Licences"), ("About FantasyMapCraft…", "About FantasyMapCraft")]
        {
            choose(&mut h, entry);
            assert_eq!(dialog(&h).as_deref(), Some(window), "map: {map}");
            press(&mut h, Modifiers::NONE, Key::Escape);
            h.run_steps(2);
            assert!(dialog(&h).is_none());
            assert_eq!(focused_label(&h).as_deref(), Some("Help"), "the keyboard is back where it was");
        }
        choose(&mut h, "Keyboard shortcuts…");
        assert!(texts(&h).contains("Do what a click does"), "map: {map}");
        assert!(asked.borrow().is_empty(), "nothing else was opened");
    }
}

/// Where no browser opens a page, or there is none, its address is shown to be copied; one that opened is left alone.
#[test]
fn an_address_is_shown_when_no_browser_opens() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    choose(&mut h, "Manual (in your browser)");
    assert!(texts(&h).contains(about::MANUAL), "there is no browser: {:?}", h.state().said());
    click(&mut h, "Close");
    let asked = browser(&mut h);
    choose(&mut h, "Manual (in your browser)");
    assert!(dialog(&h).is_none(), "not known yet");
    asked.borrow_mut().pop().unwrap().1.send(Err("no program for it".to_owned())).unwrap();
    h.run_steps(3);
    assert_eq!(dialog(&h).as_deref(), Some("No browser opened the page"));
    h.get_by_label("Copy the address").click();
    let copied = (0..4).any(|_| {
        h.step();
        h.output().platform_output.commands.iter().any(|c| matches!(c, egui::OutputCommand::CopyText(t) if t == about::MANUAL))
    });
    assert!(copied);
}

/// Where no browser opens the page for a report, its plain address is shown, and the text beside it, each to copy; not the two in one.
#[test]
fn a_report_that_no_browser_opened_is_an_address_and_a_text() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    choose(&mut h, "Report a problem…");
    let text = h.get_by_label("What is filled in").accesskit_node().value().unwrap();
    // The filled button has the keyboard: Enter does what it says.
    assert_eq!(focused_label(&h).as_deref(), Some("Open the page"));
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(3);
    assert_eq!(dialog(&h).as_deref(), Some("No browser opened the page"));
    assert_eq!(h.get_by_label("The address").accesskit_node().value().as_deref(), Some(about::NEW_ISSUE));
    assert!(!texts(&h).contains("%20"));
    for (button, copied) in [("Copy the address", about::NEW_ISSUE), ("Copy the text", &text)] {
        h.get_by_label(button).click();
        let given = (0..4).any(|_| {
            h.step();
            h.output().platform_output.commands.iter().any(|c| matches!(c, egui::OutputCommand::CopyText(t) if t == copied))
        });
        assert!(given, "{button}");
    }
}

/// Every line of a report is in sight before it is sent, also with large text in a small window and with a device of a long name.
#[test]
fn a_report_is_seen_whole_with_large_text() {
    let mut m = Machine::new();
    m.size = egui::vec2(1280.0, 800.0);
    let mut h = m.editor();
    h.state_mut().run("settings.set", serde_json::json!({ "key": "appearance.text_size", "value": 200 }));
    h.run_steps(3);
    choose(&mut h, "Report a problem…");
    let (text, open) = (h.get_by_label("What is filled in"), h.get_by_label("Open the page"));
    // Two lines more than this computer's would still have room.
    let line = h.ctx.global_style().text_styles[&egui::TextStyle::Body].size;
    assert!(text.rect().height() > 6.0 * line, "all of it is laid out");
    assert!(text.rect().bottom() + 2.0 * line <= open.rect().top(), "{:?} {:?}", text.rect(), open.rect());
    assert!(h.query_all_by_role(Role::Group).all(|n| n.accesskit_node().label().as_deref() != Some("What is filled in")), "nothing of it is scrolled");
    assert!(h.ctx.content_rect().contains_rect(open.rect()));
}

/// The report shows what the page is filled in with, all of it, and that has the version and nothing of the map, its file or where it is.
#[test]
fn a_report_says_what_it_sends_and_nothing_of_the_map() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("map.set_title", serde_json::json!({ "title": "Secret Vale" }));
    until_committed(&mut h);
    m.answers.push("maps/hidden-name.fmap");
    h.state_mut().save(true);
    until_committed(&mut h);
    let path = h.state().path().unwrap().to_owned();
    assert!(path.contains("hidden-name"));
    let asked = browser(&mut h);
    choose(&mut h, "Report a problem…");
    let shown = h.get_by_label("What is filled in").accesskit_node().value().unwrap();
    assert!(asked.borrow().is_empty(), "nothing is opened before it is asked for");
    assert!(shown.contains("Graphics: ") && texts(&h).contains("You need a GitHub account"));
    click(&mut h, "Open the page");
    h.run_steps(2);
    assert!(dialog(&h).is_none(), "it is closed, so nobody opens it twice");
    let (address, _) = asked.borrow_mut().pop().unwrap();
    assert_eq!(Some(&address), about::new_issue(&shown).as_ref());
    assert!(about::is_ours(&address) && shown.contains("Version: FantasyMapCraft") && shown.contains("Graphics: "));
    for secret in ["Secret", "Vale", "hidden-name", "fmap", "maps/"] {
        assert!(!shown.contains(secret), "{secret}: {shown}");
    }
}

/// The licences: first in plain words, then each text whole, scrolled by the keyboard, only what is in sight laid out.
#[test]
fn the_licences_are_read_whole_by_keyboard() {
    let m = Machine::new();
    let mut h = m.editor();
    choose(&mut h, "Licences…");
    for paragraph in about::IN_SHORT {
        assert!(texts(&h).contains(paragraph), "{paragraph}");
    }
    click(&mut h, "Everything in it");
    let notices = about::notices().unwrap();
    let (first, last) = (notices.lines().next().unwrap(), notices.lines().rfind(|l| !l.trim().is_empty()).unwrap());
    assert!(texts(&h).contains(first));
    assert!(!texts(&h).contains("do not edit by hand"), "a note for developers");
    let laid_out = h.query_all_by_role(Role::Label).count();
    assert!(laid_out * 100 < notices.lines().count(), "{laid_out} lines are laid out");
    h.get_by_label("The notices of everything in the program").focus();
    h.run_steps(2);
    let top = texts(&h);
    press(&mut h, Modifiers::NONE, Key::PageDown);
    h.run_steps(2);
    assert_ne!(texts(&h), top);
    press(&mut h, Modifiers::NONE, Key::End);
    h.run_steps(3);
    assert!(texts(&h).contains(last), "the last line: {last}");
}

/// In a small window with large text what does not fit is scrolled by the keyboard, and the buttons stay in sight.
#[test]
fn about_is_read_to_its_end_in_a_small_window_with_large_text() {
    let mut m = Machine::new();
    m.size = egui::vec2(800.0, 560.0);
    let mut h = m.editor();
    h.state_mut().run("settings.set", serde_json::json!({ "key": "appearance.text_size", "value": 200 }));
    h.run_steps(3);
    choose(&mut h, "About FantasyMapCraft…");
    let last = |h: &Harness<'_, Editor>| ["Drawn with"].iter().find_map(|text| h.query_by_label_contains(text)).unwrap().rect().bottom();
    let close = |h: &Harness<'_, Editor>| h.get_by_label("Close").rect();
    assert!(last(&h) > close(&h).top(), "it does not fit");
    assert!(h.ctx.content_rect().contains_rect(close(&h)));
    let text = h.query_all_by_role(Role::Group).find(|n| n.accesskit_node().label().as_deref() == Some("About FantasyMapCraft")).unwrap();
    text.focus();
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::End);
    h.run_steps(3);
    assert!(last(&h) <= close(&h).top(), "its end is in sight");
}

/// Search finds each entry, by its name and by what else it is called.
#[test]
fn search_finds_what_help_has() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let asked = browser(&mut h);
    for (typed, title) in
        [("manual", "Manual (in your browser)"), ("bug", "Report a problem"), ("license", "Licences"), ("version", "About FantasyMapCraft"), ("f1 keys", "")]
    {
        press(&mut h, crate::CMD, Key::K);
        h.run_steps(2);
        h.event(egui::Event::Text(typed.to_owned()));
        h.run_steps(3);
        let found = h.query_all_by_role(Role::ListBoxOption).any(|n| n.accesskit_node().label().is_some_and(|l| l.starts_with(title) && !title.is_empty()));
        assert_eq!(found, !title.is_empty(), "{typed}");
        press(&mut h, Modifiers::NONE, Key::Escape);
        h.run_steps(2);
    }
    press(&mut h, crate::CMD, Key::K);
    h.run_steps(2);
    h.event(egui::Event::Text("project page".to_owned()));
    h.run_steps(3);
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(2);
    assert_eq!(asked.borrow().last().map(|a| a.0.clone()).as_deref(), Some(about::PROJECT));
}

/// A program that opens pages and fails long after the page was said to be open: the address is shown all the same, once no question is in the way.
#[test]
fn a_browser_that_fails_late_still_brings_the_address() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let asked = browser(&mut h);
    choose(&mut h, "Project page on GitHub");
    m.later.fetch_add(30_000_000, std::sync::atomic::Ordering::SeqCst);
    h.run_steps(3);
    assert!(h.state().said().is_some_and(|s| s.contains("handed to your browser")), "{:?}", h.state().said());
    assert!(!h.state_mut().request_quit());
    h.run_steps(2);
    asked.borrow_mut().pop().unwrap().1.send(Err("exit status: 4".to_owned())).unwrap();
    h.run_steps(3);
    assert!(crate::asked(&h, "Save changes?") && dialog(&h).is_none());
    click(&mut h, "Cancel");
    h.run_steps(3);
    assert_eq!(dialog(&h).as_deref(), Some("No browser opened the page"));
    assert!(texts(&h).contains(about::PROJECT));
}

/// A window that only shows something does not keep the program from being closed.
#[test]
fn an_open_window_of_help_does_not_hold_a_quit() {
    let m = Machine::new();
    let mut h = m.editor();
    choose(&mut h, "About FantasyMapCraft…");
    assert!(dialog(&h).is_some());
    assert!(h.state_mut().request_quit(), "{:?}", h.state().said());
}
