//! The editor while the recovery folder's disk is slow, silent or broken (#328 3c-2c): the journal's
//! writes are on a thread, held or broken here through the lane's hooks.
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use fantasymapcraft_engine::SaveState;
use fantasymapcraft_ui_egui::CloseChoice;
use serde_json::json;

use super::*;

fn said(h: &Harness<'_, Editor>) -> String {
    h.state().said().unwrap_or_default().to_owned()
}

/// The disk stops answering from now on, until the switch given back is cleared.
fn hold(h: &mut Harness<'_, Editor>) -> Arc<AtomicBool> {
    h.state_mut().pace_disk_lane(false);
    h.state_mut().set_write_wait(Duration::from_millis(40));
    let hold = h.state().disk_lane_hooks().0;
    hold.store(true, Ordering::SeqCst);
    hold
}

/// The disk answers again.
fn answer(h: &mut Harness<'_, Editor>, hold: &AtomicBool) {
    hold.store(false, Ordering::SeqCst);
    h.state_mut().pace_disk_lane(true);
}

fn rename(h: &mut Harness<'_, Editor>, title: &str) {
    h.state_mut().run("map.set_title", json!({ "title": title }));
}

fn title(h: &Harness<'_, Editor>) -> String {
    h.state().session().map().unwrap().meta().title.clone()
}

/// After a crash now: the title of the map the next start recovers, how many strokes wait to be
/// restored in it and how many objects it has.
fn after_a_crash(m: &Machine) -> (String, usize, usize) {
    m.fs.reboot();
    let mut h = m.editor();
    h.get_by_label_contains("Recover, map").click();
    h.run_steps(2);
    let session = h.state().session();
    (title(&h), session.recovered_strokes().len(), session.map().unwrap().objects().iter().count())
}

/// A silent disk stops nobody: a stroke, a name and an undo go on, the title says from two seconds on
/// that the last edits are not saved, once, and never "Saved"; when the disk answers, all of them are
/// stored, with no input.
#[test]
fn every_edit_goes_on_while_the_disk_is_silent_and_is_stored_once_it_answers() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let held = hold(&mut h);
    rename(&mut h, "Old Harbour");
    h.step();
    assert!(h.state().disk_lane().0, "the edit's write is out");
    assert_eq!(h.state().session().save_state(), SaveState::Saving);
    assert_eq!(title(&h), "Untitled", "committed before the disk has it");
    let mut heard = 0;
    for _ in 0..40 {
        let before = said(&h);
        h.step();
        heard += usize::from(said(&h).starts_with("The disk is slow") && !before.starts_with("The disk is slow"));
        assert!(!h.state().save_text().0.starts_with("Saved"), "{:?}", h.state().save_text());
    }
    assert!(heard == 1 && h.state().save_text().0.starts_with("The disk is slow"), "heard {heard} times: {:?}", h.state().save_text());
    paint_land(&mut h, &wave([-200.0, 0.0], [200.0, 40.0], 12, 20.0), |_| {});
    h.state_mut().run("symbol.place", json!({ "slot": "terrain.hill", "x": 0.0, "y": 0.0 }));
    h.step();
    h.state_mut().undo();
    assert!(said(&h).starts_with("Undone: "), "{}", said(&h));
    rename(&mut h, "New Harbour");
    h.step();
    assert!(h.state().session().pending().count() >= 3, "an edit was refused: {}", said(&h));

    answer(&mut h, &held);
    until_committed(&mut h);
    assert_eq!(h.state().session().save_state(), SaveState::Saved);
    assert!(!h.state().save_text().0.starts_with("The disk is slow"), "{:?}", h.state().save_text());
    let objects = h.state().session().map().unwrap().objects().iter().count();
    assert!(objects > 0, "the stroke is on the map");
    drop(h);
    assert_eq!(after_a_crash(&m), ("New Harbour".to_owned(), 0, objects));
}

/// Close, its Save and its Don't save are each refused within the wait while the disk is silent,
/// with the map and its edits as they were; the same close works once the disk answers.
#[test]
fn a_close_is_refused_while_the_disk_is_silent_and_works_after() {
    for choice in [CloseChoice::Save, CloseChoice::DontSave] {
        let m = Machine::new();
        let mut h = m.editor();
        new_world(&mut h);
        let held = hold(&mut h);
        rename(&mut h, "Old Harbour");
        h.step();
        h.state_mut().close();
        h.state_mut().answer_close(choice);
        assert!(said(&h).contains("the disk is not answering"), "{choice:?}: {}", said(&h));
        assert!(h.state().session().map().is_some() && h.state().session().pending().count() == 1, "{choice:?}: an edit went");

        answer(&mut h, &held);
        m.answers.push("maps/a.fmap");
        h.state_mut().close();
        h.state_mut().answer_close(choice);
        assert!(h.state().session().map().is_none(), "{choice:?}: {}", said(&h));
    }
}

/// The wait bounds a close, not one write of it: the first edit's write comes back, the second's
/// hangs, and the close is refused all the same.
#[test]
fn a_close_is_bounded_when_the_second_write_hangs() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    rename(&mut h, "Old Harbour");
    rename(&mut h, "New Harbour");
    h.step();
    let first = h.state().disk_lane();
    assert!(first.0, "the first edit's write is out");
    assert!(h.state_mut().wait_for_disk(DRAWN_WITHIN));
    let held = hold(&mut h);
    h.state_mut().close();
    h.state_mut().answer_close(CloseChoice::Save);
    assert!(said(&h).contains("the disk is not answering"), "{}", said(&h));
    assert!(h.state().disk_lane().1 > first.1, "the second write did not leave");
    assert_eq!(title(&h), "Old Harbour", "the first edit was stored");
    answer(&mut h, &held);
    until_committed(&mut h);
    assert_eq!(title(&h), "New Harbour");
}

/// An undo of the edit being written waits for it and undoes that edit, never the one before; past
/// the wait it says so and changes nothing.
#[test]
fn an_undo_during_a_held_commit_undoes_that_edit() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    rename(&mut h, "Old Harbour");
    until_committed(&mut h);
    let held = hold(&mut h);
    rename(&mut h, "New Harbour");
    h.step();
    h.state_mut().undo();
    assert!(said(&h).starts_with("Undo waits"), "{}", said(&h));
    assert_eq!((title(&h), h.state().pending().len()), ("Old Harbour".to_owned(), 1));
    // Back within the wait.
    h.state_mut().release_disk_on_wait(held.clone());
    h.state_mut().undo();
    assert!(!held.load(Ordering::SeqCst), "the undo did not wait for the disk");
    assert_eq!(title(&h), "New Harbour", "stored first: {}", said(&h));
    h.state_mut().pace_disk_lane(true);
    until_committed(&mut h);
    assert_eq!(title(&h), "Old Harbour");

    // A redo of the undo being written waits for it in the same way.
    rename(&mut h, "Third Harbour");
    until_committed(&mut h);
    h.state_mut().pace_disk_lane(false);
    held.store(true, Ordering::SeqCst);
    h.state_mut().undo();
    h.step();
    h.state_mut().release_disk_on_wait(held.clone());
    h.state_mut().redo();
    assert!(!held.load(Ordering::SeqCst), "the redo did not wait for the disk");
    h.state_mut().pace_disk_lane(true);
    until_committed(&mut h);
    assert_eq!(title(&h), "Third Harbour", "{}", said(&h));
}

/// Opening another map while the disk is silent leaves the open one as it was.
#[test]
fn another_map_is_not_opened_over_a_write_that_is_out() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    m.answers.push("maps/other.fmap");
    h.state_mut().save(true);
    h.state_mut().close();
    new_world(&mut h);
    let held = hold(&mut h);
    rename(&mut h, "Old Harbour");
    h.step();
    let id = h.state().session().map().unwrap().meta().id;
    for choice in [CloseChoice::Save, CloseChoice::DontSave] {
        m.answers.push("maps/other.fmap");
        press(&mut h, CMD, Key::O);
        h.state_mut().answer_close(choice);
        assert!(said(&h).contains("the disk is not answering"), "{choice:?}: {}", said(&h));
        assert_eq!(h.state().session().map().unwrap().meta().id, id, "{choice:?}");
        assert_eq!(h.state().session().pending().count(), 1, "{choice:?}");
    }
    answer(&mut h, &held);
    until_committed(&mut h);
    assert_eq!(title(&h), "Old Harbour");
}

/// Many quick writes do not add up past the short wait: by controlled steps, without a clock, edits
/// within the bound are all included in the save, while a longer queue stops at the bound, writes
/// that committed snapshot to the file, and commits the rest afterwards.
#[test]
fn a_saves_short_wait_is_bounded_over_many_quick_writes() {
    let stepped = || {
        fantasymapcraft_ui_egui::threads::as_in_a_browser();
        let m = Machine::new();
        let mut h = m.editor();
        new_world(&mut h);
        m.answers.push("maps/a.fmap");
        h.state_mut().save(true);
        assert!(h.state_mut().wait_for_file(DRAWN_WITHIN));
        h.step();

        let slice = h.state().engine_wait_slice();
        let bound = (Duration::from_millis(250).as_nanos() / slice.as_nanos()) as usize;
        assert!(bound > 1);

        // Well within the bound, which the file's own mark takes a slice of too: every edit is in the file.
        let few = bound / 2;
        for i in 0..few {
            rename(&mut h, &format!("Within {i}"));
        }
        h.state_mut().save(false);
        assert_eq!(h.state().session().pending().count(), 0, "edits within the bound must all drain before the snapshot");
        assert_eq!(title(&h), format!("Within {}", few - 1));
        assert!(h.state_mut().wait_for_file(DRAWN_WITHIN));
        h.step();
        assert_eq!(h.state().save_text().0, "Saved", "{}", said(&h));

        // Past the bound: each completed write still counts a whole slice, so at most `bound`
        // writes are waited for before the snapshot is taken.
        let many = 4 * bound;
        let sent_before = h.state().disk_lane().1;
        for i in 0..many {
            rename(&mut h, &format!("Harbour {i}"));
        }
        h.state_mut().save(false);
        let left = h.state().session().pending().count();
        let stored = many - left;
        let (busy, sent_after, _) = h.state().disk_lane();
        let waited = (sent_after - sent_before).saturating_sub(u64::from(busy)) as usize;
        assert!(stored > 0 && stored <= bound, "stored {stored} edits before saving, bound is {bound}");
        assert!(waited > 0 && waited <= bound, "waited {waited} slices before saving, bound is {bound}");
        assert!(left > 0, "edits past the bound must remain pending");
        let snapshot_title = format!("Harbour {}", stored - 1);
        assert_eq!(title(&h), snapshot_title);

        assert!(h.state_mut().wait_for_file(DRAWN_WITHIN));
        let mut saved_bytes = Vec::new();
        m.fs.dir("maps").open_read(&Name::new("a.fmap").unwrap()).unwrap().read_to_end(&mut saved_bytes).unwrap();
        let saved = fantasymapcraft_engine::Session::from_bundle(&saved_bytes, None, &Default::default()).unwrap();
        assert_eq!(saved.map().unwrap().meta().title, snapshot_title, "the saved file holds the bounded snapshot");

        until_committed(&mut h);
        assert_eq!(title(&h), format!("Harbour {}", many - 1));
        assert!(h.state().save_text().0.starts_with("Edited, not saved"), "{:?}", h.state().save_text());
    };
    std::thread::scope(|s| s.spawn(stepped).join()).unwrap();
}

/// A write's thread that ends without a word is decided by the file: before the write the edit is
/// not kept and is said; after the sync it is there and goes on. No later edit is lost.
#[test]
fn a_write_whose_thread_ends_is_decided_by_the_file() {
    for after_sync in [false, true] {
        let m = Machine::new();
        let mut h = m.editor();
        new_world(&mut h);
        h.state().disk_lane_hooks().1[usize::from(after_sync)].store(1, Ordering::SeqCst);
        rename(&mut h, "Old Harbour");
        h.run_steps(3);
        assert!(matches!(h.state().session().save_state(), SaveState::NotSaved(_)), "after the sync {after_sync}: {}", said(&h));
        click(&mut h, "Retry");
        h.run_steps(2);
        assert_eq!(title(&h) == "Old Harbour", after_sync, "{}", said(&h));
        let last = title(&h);
        paint_land(&mut h, &wave([-200.0, 0.0], [200.0, 40.0], 12, 20.0), |_| {});
        until_committed(&mut h);
        let objects = h.state().session().map().unwrap().objects().iter().count();
        assert!(objects > 0);
        drop(h);
        assert_eq!(after_a_crash(&m), (last, 0, objects));
    }
}

/// With no thread to be had, the writes run on the frame: edits are stored and the map closes.
#[test]
fn a_write_whose_thread_cannot_start_runs_on_the_frame() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state().disk_lane_hooks().1[2].store(u32::MAX, Ordering::SeqCst);
    h.state().engine_lane_spawn_fails().store(u32::MAX, Ordering::SeqCst);
    let before = h.state().disk_lane();
    paint_land(&mut h, &wave([-200.0, 0.0], [200.0, 40.0], 12, 20.0), |_| {});
    h.state_mut().close();
    m.answers.push("maps/a.fmap");
    h.state_mut().answer_close(CloseChoice::Save);
    h.run_steps(4);
    let after = h.state().disk_lane();
    assert!(after.1 == before.1 && after.2 > before.2, "{before:?} {after:?}");
    assert!(h.state().session().map().is_none(), "{}", said(&h));
}

/// The map's file is written while the journal's disk is silent: the map is saved, and the recovery
/// folder is told once it can be.
#[test]
fn a_file_written_while_the_journal_is_busy_is_saved() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let held = hold(&mut h);
    rename(&mut h, "Old Harbour");
    h.step();
    m.answers.push("maps/a.fmap");
    h.state_mut().save(true);
    h.step();
    assert!(said(&h).starts_with("Saved to"), "{}", said(&h));
    assert!(h.state().save_text().0.starts_with("Edited, not saved"), "the name is not in the file: {:?}", h.state().save_text());
    answer(&mut h, &held);
    until_committed(&mut h);
    assert_eq!(title(&h), "Old Harbour");
    assert_eq!(h.state().session().save_state(), SaveState::Saved);
}

/// Ctrl S saves what the person sees: an edit still on its way to a disk that answers is in the file.
#[test]
fn a_save_right_after_an_edit_holds_it() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    m.answers.push("maps/a.fmap");
    h.state_mut().save(true);
    let held = hold(&mut h);
    rename(&mut h, "Old Harbour");
    h.step();
    h.state_mut().release_disk_on_wait(held.clone());
    h.state_mut().save(false);
    assert!(!held.load(Ordering::SeqCst), "the save did not wait for the disk");
    h.state_mut().pace_disk_lane(true);
    for _ in 0..200 {
        if h.state_mut().wait_for_file(DRAWN_WITHIN) && h.state().save_text().0 == "Saved" {
            break;
        }
        h.step();
    }
    assert_eq!(h.state().save_text().0, "Saved", "{}", said(&h));
    assert_eq!(title(&h), "Old Harbour");
}

/// A quit is refused while the disk is silent; the next one asks, by how many edits are not kept yet,
/// and leaves without touching the folder: the next start offers what had reached it.
#[test]
fn a_second_quit_leaves_and_the_next_start_offers_what_was_kept() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    rename(&mut h, "Old Harbour");
    until_committed(&mut h);
    let held = hold(&mut h);
    rename(&mut h, "New Harbour");
    h.step();
    assert!(!h.state_mut().request_quit());
    h.state_mut().answer_close(CloseChoice::DontSave);
    assert!(!h.state().is_closed() && said(&h).contains("the disk is not answering"), "{}", said(&h));
    assert!(!h.state_mut().request_quit());
    h.run_steps(3);
    assert!(h.query_by_label_contains("1 edit is not saved yet").is_some(), "what is at stake is not said");
    // Cancel has the keyboard, and stays.
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(!h.state().is_closed() && !asked(&h, "Quit anyway?"));
    assert!(!h.state_mut().request_quit());
    h.run_steps(3);
    click(&mut h, "Quit anyway");
    assert!(h.state().is_closed());
    drop(h);
    m.fs.reboot();
    held.store(false, Ordering::SeqCst);
    assert_eq!(after_a_crash(&m), ("Old Harbour".to_owned(), 0, 0));
}

/// Once the disk answered, a quit is the usual one again, not "Quit anyway?".
#[test]
fn a_quit_after_the_disk_answered_asks_nothing_new() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let held = hold(&mut h);
    rename(&mut h, "Old Harbour");
    h.step();
    assert!(!h.state_mut().request_quit());
    h.state_mut().answer_close(CloseChoice::DontSave);
    assert!(!h.state().is_closed());
    answer(&mut h, &held);
    until_committed(&mut h);
    assert!(!h.state_mut().request_quit());
    h.run_steps(3);
    assert!(asked(&h, "Save changes?") && !asked(&h, "Quit anyway?"));
}
