//! Explicit saving, recovery, File › Close and Open (D170, R5 V3c2, R5 V3d):
//! - Edits go only to the recovery folder (journal); `.fmap` files change only when the user
//!   explicitly saves (Ctrl S, Save as…, or Save in the close prompt).
//! - A new or recovered map claims no file; its first Ctrl S asks for a name (defaulting to the
//!   title in the maps folder). Save as… continues in the new file and never writes the earlier
//!   one again.
//! - The title bar says "Saved" or "Edited, not saved" (with a tooltip saying edits are kept for
//!   recovery), and "Saving…" while an explicit Ctrl S write runs on its worker (C4).
//! - Close, New, Open and Quit with unsaved edits ask Save, Don't save, or Cancel; Don't save
//!   and clean closes clear the recovery folder, leaving nothing to recover.
//! - Ownership and failures (R5 V3d): Open attaches before closing another map, Save as holds its
//!   destination's lock from check to publication, and the journal's Retry decides an edit in
//!   doubt.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use fantasymapcraft_base::MapId;
use fantasymapcraft_base::io::{DirCap, IoRefusal, Name, RefusalKind};
use fantasymapcraft_doc::CoreKind;
use fantasymapcraft_doc::SemanticHash;
use fantasymapcraft_engine::{SaveState, Session};
use fantasymapcraft_format::BundleLimits;
use fantasymapcraft_testkit::memfs::Fault;
use fantasymapcraft_ui_egui::Editor;
use serde_json::json;

use super::{
    CMD, Machine, asked, click, drag, fill_triangle_by_clicks, land_objects, new_world, press, read, start_empty, tab, until_committed, until_drawn, wave,
    written,
};

/// The map a map file holds.
fn file_map(bytes: &[u8]) -> fantasymapcraft_doc::Map {
    Session::from_bundle(bytes, None, &BundleLimits::default()).unwrap().map().unwrap().clone()
}

/// The semantic hash of the map the maps folder's file `name` holds.
fn file_hash(m: &Machine, name: &str) -> SemanticHash {
    file_map(&m.disk.read(name).unwrap()).semantic_hash()
}

/// The open map's committed hash.
fn hash(h: &Harness<'_, Editor>) -> SemanticHash {
    h.state().session().map().unwrap().semantic_hash()
}

/// The open map's id.
fn map_id(h: &Harness<'_, Editor>) -> MapId {
    h.state().session().map().unwrap().meta().id
}

/// Saves the open map with Ctrl S into `maps/<name>` (first save asks the dialog; subsequent ones
/// write directly), waiting for the write to finish.
pub(crate) fn save_as_in_maps(m: &Machine, h: &mut Harness<'_, Editor>, name: &str) {
    m.answers.push(&format!("maps/{name}"));
    press(h, CMD | Modifiers::SHIFT, Key::S);
    written(h);
}

/// Saves the open map with Ctrl S (assuming it already has a file), waiting for the worker write, and for the question it may
/// end in: that is drawn in the frame after the one that takes the worker's answer.
fn ctrl_s(h: &mut Harness<'_, Editor>) {
    press(h, CMD, Key::S);
    written(h);
    h.run_steps(2);
}

/// A map made and saved in the maps folder as `name`, then closed cleanly (its recovery folder
/// cleared, its lock let go): its id.
fn closed_map(m: &Machine, name: &str) -> MapId {
    let mut h = m.editor();
    new_world(&mut h);
    save_as_in_maps(m, &mut h, name);
    let id = map_id(&h);
    assert!(h.state_mut().request_quit(), "{}", said(&h));
    id
}

/// Opens `path` by keyboard (Ctrl O, the dialog answering with it).
fn open(m: &Machine, h: &mut Harness<'_, Editor>, path: &str) {
    m.answers.push(path);
    press(h, CMD, Key::O);
    h.run_steps(2);
}

fn said(h: &Harness<'_, Editor>) -> String {
    h.state().said().unwrap_or_default().to_owned()
}

/// Gives the keyboard to the control called `label` and presses Enter.
fn by_keyboard(h: &mut Harness<'_, Editor>, label: &str) {
    h.get_by_label(label).focus();
    h.run_steps(2);
    assert!(h.get_by_label(label).is_focused(), "{label} takes the keyboard");
    press(h, Modifiers::NONE, Key::Enter);
}

/// How many layers and groups the open map's committed land layer holds.
fn land_nodes(h: &Harness<'_, Editor>) -> usize {
    h.state().session().map().unwrap().layer(CoreKind::WorldLand).unwrap().nodes.len()
}

// ---- D170: explicit saving, File › Close, Open, Don't save -----------------------------------

/// D170 (N114): a new map claims no file; its first Ctrl S asks for a name (default: the title,
/// in the maps folder). Save A, edit, Save as B (map continues in B; later edits and Ctrl S write
/// only B), then reopen A: A equals the first save.
#[test]
fn save_edit_save_as_b_and_reopen_a_gives_the_first_save() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    assert!(m.disk.maps().is_empty(), "a new map claims no file: {:?}", m.disk.maps());
    assert_eq!(h.state().path(), None);
    assert_eq!(h.state().save_text(), ("Edited, not saved".to_owned(), false));

    // Rename the map so the first Ctrl S suggests its title in the maps folder.
    h.state_mut().run("map.set_title", json!({ "title": "Realm One" }));
    until_committed(&mut h);
    m.answers.push("maps/a.fmap");
    press(&mut h, CMD, Key::S);
    written(&mut h);
    assert_eq!(m.answers.last_save(), Some(("Realm One.fmap".to_owned(), Some("maps".to_owned()))), "first Ctrl S defaults to title in maps folder");
    assert_eq!(h.state().save_text(), ("Saved".to_owned(), false));
    let a_hash = hash(&h);
    let a_bytes = m.disk.read("a.fmap").expect("a.fmap written");

    // Edit the map: a.fmap is untouched.
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    assert_ne!(hash(&h), a_hash);
    assert_eq!(h.state().save_text(), ("Edited, not saved".to_owned(), false));
    assert_eq!(m.disk.read("a.fmap").as_ref(), Some(&a_bytes), "edits do not change a.fmap");

    // Save as B: the map continues in B; a.fmap is never written again.
    save_as_in_maps(&m, &mut h, "b.fmap");
    assert_eq!(h.state().path(), Some("maps/b.fmap"));
    assert_eq!(h.state().save_text(), ("Saved".to_owned(), false));
    let b_hash_1 = hash(&h);
    assert_eq!(file_hash(&m, "b.fmap"), b_hash_1);
    assert_eq!(m.disk.read("a.fmap").as_ref(), Some(&a_bytes), "Save as B leaves A unchanged");

    // Edit again and press Ctrl S: writes B, never A.
    h.state_mut().run("layer.add", json!({ "core": "world.land", "name": "Extra" }));
    until_committed(&mut h);
    ctrl_s(&mut h);
    assert_eq!(file_hash(&m, "b.fmap"), hash(&h), "Ctrl S continues in B");
    assert_eq!(m.disk.read("a.fmap").as_ref(), Some(&a_bytes), "A is never written again");

    // Reopen A directly from the File menu: A equals the first save.
    m.answers.push("maps/a.fmap");
    click(&mut h, "File");
    click(&mut h, "Open map…");
    h.run_steps(2);
    assert_eq!(h.state().path(), Some("maps/a.fmap"), "{}", said(&h));
    assert_eq!(hash(&h), a_hash, "reopening A gives the first save");
    assert_eq!(land_objects(h.state()), 0);
    assert_eq!(h.state().save_text(), ("Saved".to_owned(), false));
}

/// D170: edits after a save go only to the recovery folder and never change the file's bytes,
/// even after many idle seconds. The title bar says "Edited, not saved" (a live region, with a
/// tooltip saying edits are kept for recovery) until explicit Ctrl S writes the file.
#[test]
fn edits_after_a_save_do_not_change_the_files_bytes() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    save_as_in_maps(&m, &mut h, "map.fmap");
    let saved_bytes = m.disk.read("map.fmap").expect("saved");
    let writes_before = m.disk.replaced.load(Ordering::SeqCst);

    // Several commits and plenty of idle time.
    for _ in 0..3 {
        fill_triangle_by_clicks(&mut h);
        until_committed(&mut h);
    }
    assert_eq!(land_objects(h.state()), 3);
    assert_eq!(h.state().session().save_state(), SaveState::Saved, "edits are durable in the journal");
    m.later.fetch_add(15_000_000, Ordering::SeqCst);
    h.run_steps(5);

    assert_eq!(m.disk.replaced.load(Ordering::SeqCst), writes_before, "no automatic write happened");
    assert_eq!(m.disk.read("map.fmap").as_ref(), Some(&saved_bytes), "file bytes are completely unchanged");

    let (text, bad) = h.state().save_text();
    assert!(!bad && text == "Edited, not saved", "{text}");
    let node = h.get_by_label("Edited, not saved").accesskit_node();
    assert!(node.live() != egui::accesskit::Live::Off, "title state is a live region: {:?}", node.live());
    let desc = node.description().unwrap_or_default();
    assert!(desc.contains("kept for recovery"), "tooltip explains recovery: {desc}");

    // Explicit Ctrl S updates the file and switches the title to "Saved".
    ctrl_s(&mut h);
    assert_ne!(m.disk.read("map.fmap").as_ref(), Some(&saved_bytes), "Ctrl S wrote the file");
    assert_eq!(file_hash(&m, "map.fmap"), hash(&h));
    assert_eq!(h.state().save_text(), ("Saved".to_owned(), false));
}

/// D170: a kill (crash/reboot) after unsaved edits leaves the saved file unchanged, and recovery
/// offers the edits. Recovering a map that has a file must not write that file (nor claim a new
/// `(recovered)` file) until the owner explicitly saves; repeated crashes leave it untouched too.
#[test]
fn a_kill_after_unsaved_edits_leaves_the_file_unchanged_and_recovery_offers_the_edits() {
    let m = Machine::new();
    let (saved_bytes, edited_hash) = {
        let mut h = m.editor();
        new_world(&mut h);
        save_as_in_maps(&m, &mut h, "world.fmap");
        let saved_bytes = m.disk.read("world.fmap").expect("saved");
        fill_triangle_by_clicks(&mut h);
        until_committed(&mut h);
        let edited_hash = hash(&h);
        assert_ne!(file_hash(&m, "world.fmap"), edited_hash);
        // Killed with the map open and unsaved edits in the recovery folder.
        (saved_bytes, edited_hash)
    };

    for _ in 0..2 {
        m.fs.reboot();
        assert_eq!(m.disk.read("world.fmap").as_ref(), Some(&saved_bytes), "kill left the file unchanged");
        let mut h = m.editor();
        assert!(asked(&h, "Recover a map?"), "recovery offers the unsaved edits");
        h.get_by_label_contains("Recover, map").click();
        h.run_steps(2);
        assert_eq!(hash(&h), edited_hash, "recovered the unsaved edits: {}", said(&h));
        assert_eq!(land_objects(h.state()), 1);
        assert_eq!(m.disk.maps(), vec!["world.fmap".to_owned()], "recovery created no extra file");
        assert_eq!(m.disk.read("world.fmap").as_ref(), Some(&saved_bytes), "recovering did not write the earlier file");
        assert_eq!(h.state().save_text(), ("Edited, not saved".to_owned(), false));
        // Killed again without saving: still untouched.
    }

    // Now recover and explicitly Save to a file.
    m.fs.reboot();
    let mut h = m.editor();
    h.get_by_label_contains("Recover, map").click();
    h.run_steps(2);
    m.answers.push("maps/world-recovered.fmap");
    press(&mut h, CMD, Key::S);
    written(&mut h);
    assert_eq!(file_hash(&m, "world-recovered.fmap"), edited_hash);
    assert_eq!(m.disk.read("world.fmap").as_ref(), Some(&saved_bytes), "the original file is still untouched");
}

/// D170 (N115): File › Close (and Close map in Ctrl K) closes a clean map immediately back to the
/// start screen with no map open; when the map has unsaved edits, it prompts Save, Don't save,
/// Cancel.
#[test]
fn a_map_is_not_let_go_on_a_save_the_host_cannot_vouch_for() {
    let m = Machine::new();
    m.answers.cannot_tell();
    let mut h = m.editor_with(false);
    new_world(&mut h);
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    let map = hash(&h);
    h.state_mut().close();
    h.run_steps(2);
    m.answers.push("maps/a.fmap");
    click(&mut h, "Save");
    assert_eq!(file_hash(&m, "a.fmap"), map);
    assert!(!h.state().save_text().0.contains("Saved"), "{:?}", h.state().save_text());
    // Enter on what has the keyboard keeps the map.
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(hash(&h), map, "the map is still here");

    h.state_mut().run("land.fill_polygon", serde_json::json!({ "rings": [[[0, 0], [400, 0], [400, 400]]] }));
    until_committed(&mut h);
    let map = hash(&h);
    h.state_mut().close();
    h.run_steps(2);
    click(&mut h, "Save");
    click(&mut h, "I have the file, go on");
    assert!(h.state().session().map().is_none(), "{}", said(&h));
    assert_eq!(file_hash(&m, "a.fmap"), map);
}

#[test]
fn close_returns_to_the_start_screen_prompting_only_when_edited() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    save_as_in_maps(&m, &mut h, "clean.fmap");
    let clean_bytes = m.disk.read("clean.fmap").unwrap();

    // Clean map: File › Close returns directly to the start screen with no prompt.
    click(&mut h, "File");
    click(&mut h, "Close");
    assert!(!asked(&h, "Save changes?"), "no prompt for a clean map");
    assert!(h.state().session().map().is_none(), "no map open");
    assert!(h.query_by_label("Start").is_some(), "back on the start screen");
    assert_eq!(m.disk.read("clean.fmap").as_ref(), Some(&clean_bytes), "clean close did not rewrite file");

    // Reopen, edit, File › Close asks Save / Don't save / Cancel; Cancel stays on the map.
    open(&m, &mut h, "maps/clean.fmap");
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    let edited_hash = hash(&h);
    click(&mut h, "File");
    click(&mut h, "Close");
    assert!(asked(&h, "Save changes?"), "prompt shown for edited map");
    assert!(h.query_by_label("Save").is_some() && h.query_by_label("Don't save").is_some() && h.query_by_label("Cancel").is_some());
    click(&mut h, "Cancel");
    assert_eq!(hash(&h), edited_hash, "Cancel keeps the map and its edits");

    // Ctrl K opens command search, whose last command opens All commands, offering Close map;
    // choosing Save writes the file and returns to the start screen.
    press(&mut h, CMD, Key::K);
    super::all_commands(&mut h);
    click(&mut h, "Close map");
    assert!(asked(&h, "Save changes?"));
    click(&mut h, "Save");
    assert!(h.state().session().map().is_none(), "closed to start screen: {}", said(&h));
    assert!(h.query_by_label("Start").is_some(), "back on the start screen");
    assert_eq!(file_hash(&m, "clean.fmap"), edited_hash, "Save wrote the edits before closing");

    // Clean close leaves nothing to recover.
    drop(h);
    m.fs.reboot();
    let next = m.editor();
    assert!(!asked(&next, "Recover a map?"), "clean close left nothing to recover");
}

/// D170 (N115): Open works with no map open (from the File menu, from Open a map… on the start
/// screen, from Your maps, and after File › Close), and also when reopening an earlier version
/// from the File menu over a Save-as copy or over the start screen.
#[test]
fn open_works_with_no_map_open_and_from_the_file_menu() {
    let m = Machine::new();
    let x_id = closed_map(&m, "saved.fmap");
    let path = "maps/saved.fmap";

    // 1. File › Open map… at launch with no map open.
    {
        let mut h = m.editor();
        assert!(h.state().session().map().is_none());
        m.answers.push(path);
        click(&mut h, "File");
        click(&mut h, "Open map…");
        h.run_steps(3);
        assert_eq!(h.state().session().map().map(|m| m.meta().id), Some(x_id), "{}", said(&h));
        assert!(h.query_by_label("Start").is_none(), "start screen dismissed");
        assert!(h.query_by_role(egui::accesskit::Role::Canvas).is_some(), "canvas shown");
        // The tiles are drawn off the frame.
        crate::until_drawn(&mut h);
        assert!(h.state().canvas_tiles() > 0, "map tiles drawn");

        // 2. File › Close back to no map open, then File › Open map… again.
        click(&mut h, "File");
        click(&mut h, "Close");
        assert!(h.state().session().map().is_none());
        m.answers.push(path);
        click(&mut h, "File");
        click(&mut h, "Open map…");
        h.run_steps(3);
        assert_eq!(h.state().session().map().map(|m| m.meta().id), Some(x_id), "{}", said(&h));
        assert!(h.query_by_label("Start").is_none());

        // 3. Over the start screen (Ctrl N), File › Open map… for the same file returns to it.
        press(&mut h, CMD, Key::N);
        assert!(h.query_by_label("Start").is_some());
        m.answers.push(path);
        click(&mut h, "File");
        click(&mut h, "Open map…");
        assert!(h.query_by_label("Start").is_none(), "returned to the open map: {}", said(&h));
        assert!(h.state_mut().request_quit());
    }

    // 4. "Open a map…" button on the start screen with no map open.
    {
        let mut h = m.editor();
        m.answers.push(path);
        click(&mut h, "Open a map…");
        h.run_steps(3);
        assert_eq!(h.state().session().map().map(|m| m.meta().id), Some(x_id), "{}", said(&h));
        assert!(h.query_by_label("Start").is_none());
        assert!(h.state_mut().request_quit());
    }

    // 5. "Your maps" row on the start screen with no map open.
    {
        let mut h = m.editor();
        click(&mut h, "saved");
        assert!(h.state().session().map().is_none(), "selection previews before opening");
        click(&mut h, "Open map");
        h.run_steps(3);
        assert_eq!(h.state().session().map().map(|m| m.meta().id), Some(x_id), "{}", said(&h));
        assert!(h.query_by_label("Start").is_none());
        assert!(h.state_mut().request_quit());
    }
}

/// D170: Don't save discards the recovery folder and leaves no recovery offer, without modifying
/// any saved file — on Close, New, Open, and Quit.
#[test]
fn dont_save_leaves_no_recovery_offer() {
    // 1. Brand-new unsaved map closed with Don't save.
    {
        let m = Machine::new();
        let mut h = m.editor();
        new_world(&mut h);
        fill_triangle_by_clicks(&mut h);
        h.run_steps(3);
        click(&mut h, "File");
        click(&mut h, "Close");
        click(&mut h, "Don't save");
        assert!(h.state().session().map().is_none());
        assert!(m.disk.maps().is_empty(), "no file written");
        drop(h);
        m.fs.reboot();
        let next = m.editor();
        assert!(!asked(&next, "Recover a map?"), "Don't save on Close left no recovery offer");
    }

    // 2. Saved map edited, then replaced via New (Start) with Don't save: file untouched, no recovery.
    {
        let m = Machine::new();
        let mut h = m.editor();
        new_world(&mut h);
        save_as_in_maps(&m, &mut h, "replaced.fmap");
        let first_id = map_id(&h);
        let replaced_bytes = m.disk.read("replaced.fmap").unwrap();
        fill_triangle_by_clicks(&mut h);
        h.run_steps(3);
        start_empty(&mut h);
        assert!(asked(&h, "Save changes?"), "New asks before discarding edits");
        click(&mut h, "Don't save");
        super::set_up(&mut h);
        assert_ne!(map_id(&h), first_id);
        assert_eq!(m.disk.read("replaced.fmap").as_ref(), Some(&replaced_bytes), "replaced.fmap untouched");
        // Discard the second map too, then reboot and verify neither map is offered for recovery.
        click(&mut h, "File");
        click(&mut h, "Close");
        click(&mut h, "Don't save");
        drop(h);
        m.fs.reboot();
        let next = m.editor();
        assert!(!asked(&next, "Recover a map?"), "Don't save on New left no recovery offer");
    }

    // 2. Saved map edited, then replaced via Open with Don't save: file untouched, no recovery.
    {
        let m = Machine::new();
        let other_id = closed_map(&m, "other.fmap");
        let mut h = m.editor();
        new_world(&mut h);
        save_as_in_maps(&m, &mut h, "base.fmap");
        let base_bytes = m.disk.read("base.fmap").unwrap();
        fill_triangle_by_clicks(&mut h);
        h.run_steps(3);
        open(&m, &mut h, "maps/other.fmap");
        assert!(asked(&h, "Save changes?"), "Open asks before discarding edits");
        click(&mut h, "Don't save");
        h.run_steps(2);
        assert_eq!(map_id(&h), other_id, "{}", said(&h));
        assert_eq!(m.disk.read("base.fmap").as_ref(), Some(&base_bytes), "base.fmap untouched");
        assert!(h.state_mut().request_quit());
        drop(h);
        m.fs.reboot();
        let next = m.editor();
        assert!(!asked(&next, "Recover a map?"), "Don't save on Open left no recovery offer");
    }

    // 3. Saved map edited, then Quit with Don't save: file untouched, no recovery.
    {
        let m = Machine::new();
        let mut h = m.editor();
        new_world(&mut h);
        save_as_in_maps(&m, &mut h, "quit.fmap");
        let quit_bytes = m.disk.read("quit.fmap").unwrap();
        fill_triangle_by_clicks(&mut h);
        h.run_steps(3);
        assert!(!h.state_mut().request_quit(), "Quit asks first");
        h.run_steps(2);
        click(&mut h, "Don't save");
        assert!(h.state().is_closed());
        assert_eq!(m.disk.read("quit.fmap").as_ref(), Some(&quit_bytes), "quit.fmap untouched");
        drop(h);
        m.fs.reboot();
        let next = m.editor();
        assert!(!asked(&next, "Recover a map?"), "Don't save on Quit left no recovery offer");
    }
}

/// Paint, save with Ctrl S, close cleanly (no prompt), reboot, and reopen from the maps folder:
/// no recovery prompt and the map is unchanged.
#[test]
fn a_map_painted_saved_closed_and_reopened_is_unchanged() {
    let m = Machine::new();
    let painted_hash = {
        let mut h = m.editor();
        new_world(&mut h);
        fill_triangle_by_clicks(&mut h);
        h.run_steps(3);
        save_as_in_maps(&m, &mut h, "painted.fmap");
        let painted_hash = hash(&h);
        assert!(h.state_mut().request_quit(), "a saved map closes without a question");
        h.run_steps(2);
        assert!(h.state().is_closed());
        painted_hash
    };
    m.fs.reboot();
    let mut h = m.editor();
    assert!(!asked(&h, "Recover a map?"), "the map was closed, not lost");
    open(&m, &mut h, "maps/painted.fmap");
    assert_eq!(land_objects(h.state()), 1, "{}", said(&h));
    assert_eq!(hash(&h), painted_hash);
    assert_eq!(h.state().save_text(), ("Saved".to_owned(), false));
}

/// Fix round 1 (Codex 1): Save in the close prompt, while a sealed stroke's stored result is out on
/// the engine's bulk lane, waits for the batch: the file holds the stroke, and nothing is computed
/// twice (the close's settle never evaluates inline what a lane has out).
#[test]
fn a_save_at_close_while_a_stored_result_is_out_waits_for_it_and_computes_nothing_inline() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    save_as_in_maps(&m, &mut h, "held.fmap");
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    let before = hash(&h);
    let hold = h.state().engine_lane_hold();
    let taken = h.state().engine_lane_counts().taken[1];
    super::paint_land(&mut h, &wave([200.0, 250.0], [420.0, 300.0], 12, 20.0), |h| {
        // The tail's revisions computed and finished, then the threads held before the pen is
        // lifted: the stored result is taken after it, and held on its thread.
        for _ in 0..8 {
            h.step();
            assert!(h.state_mut().wait_for_engine(super::DRAWN_WITHIN));
        }
        hold.store(true, Ordering::SeqCst);
    });
    for _ in 0..50 {
        if h.state().engine_lane_counts().taken[1] > taken {
            break;
        }
        h.step();
    }
    assert!(h.state().engine_lane_counts().taken[1] > taken && h.state().engine_busy(), "no stored result was out");
    // The frame's thread computes nothing: a stored result computed inline is counted there.
    let ran = fantasymapcraft_engine::jobs_run_here();
    assert!(!h.state_mut().request_quit(), "asks Save / Don't save / Cancel");
    h.run_steps(2);
    click(&mut h, "Save");
    // Said first, on a frame of its own (fix round 2); the close goes on after it, and waits.
    assert!(said(&h).contains("Finishing the map's work"), "the wait was not said first: {}", said(&h));
    assert!(h.state().engine_busy(), "the stored result came back before the close waited for it");
    // The held batch is let go once the frame is seen waiting for it (fix round 3: no timing).
    let waited = h.state().engine_waited();
    let slices = waited.load(Ordering::SeqCst);
    let release = {
        let hold = std::sync::Arc::clone(&hold);
        std::thread::spawn(move || {
            for _ in 0..600_000 {
                if waited.load(Ordering::SeqCst) > slices {
                    break;
                }
                std::thread::sleep(Duration::from_micros(100));
            }
            hold.store(false, Ordering::SeqCst);
        })
    };
    for _ in 0..10 {
        if h.state().is_closed() {
            break;
        }
        h.step();
    }
    release.join().unwrap();
    assert!(h.state().is_closed(), "the map was not saved and closed: {}", said(&h));
    assert_eq!(fantasymapcraft_engine::jobs_run_here(), ran, "the close computed a stored result inline");
    let saved = file_hash(&m, "held.fmap");
    assert!(saved != before, "the file does not hold the stroke");
}

/// A write of the file that fails on Save during close (a folder sync the disk cannot confirm) is
/// the same failure as any write's: the map stays open, the title keeps the failure with Retry,
/// never "Saved", until a durable write succeeds.
#[test]
fn a_failed_write_at_close_keeps_the_title_on_the_failure_until_a_write_succeeds() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    save_as_in_maps(&m, &mut h, "close-fail.fmap");
    fill_triangle_by_clicks(&mut h);
    h.run_steps(3);
    m.disk.unsure.store(true, Ordering::SeqCst);
    assert!(!h.state_mut().request_quit(), "asks Save / Don't save / Cancel");
    h.run_steps(2);
    click(&mut h, "Save");
    assert!(!h.state().is_closed(), "the close was refused after the write failed");
    let (text, bad) = h.state().save_text();
    assert!(bad && text.starts_with("Not saved"), "{text}");
    assert!(h.state().save_actions().contains(&"Retry"), "{:?}", h.state().save_actions());
    h.run_steps(3);
    assert!(h.state().save_text().1, "it stays");
    m.disk.unsure.store(false, Ordering::SeqCst);
    click(&mut h, "Retry");
    written(&mut h);
    let (text, bad) = h.state().save_text();
    assert!(!bad && text == "Saved", "{text}");
    assert!(h.state_mut().request_quit());
}

/// Save as onto the map's own file is a write of that file: when its folder sync fails, the title
/// keeps the failure with Retry, never "Saved", until a durable write succeeds.
#[test]
fn save_as_onto_the_maps_own_file_that_fails_keeps_the_title_on_the_failure() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    save_as_in_maps(&m, &mut h, "own.fmap");
    let own = h.state().path().unwrap().to_owned();
    m.disk.unsure.store(true, Ordering::SeqCst);
    m.answers.push(&own);
    press(&mut h, CMD | Modifiers::SHIFT, Key::S);
    let (text, bad) = h.state().save_text();
    assert!(bad && text.starts_with("Not saved"), "{text}");
    assert!(h.state().save_actions().contains(&"Retry"), "{:?}", h.state().save_actions());
    m.disk.unsure.store(false, Ordering::SeqCst);
    click(&mut h, "Retry");
    written(&mut h);
    let (text, bad) = h.state().save_text();
    assert!(!bad && text == "Saved", "{text}");
}

/// A full disk: Ctrl S fails, the edits stay safe in the recovery folder, the title says why with
/// Retry, and Retry saves once there is room.
#[test]
fn a_full_disk_keeps_the_edits_for_recovery_says_why_and_retry_saves_once_there_is_room() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    save_as_in_maps(&m, &mut h, "full.fmap");
    m.disk.full.store(true, Ordering::SeqCst);
    fill_triangle_by_clicks(&mut h);
    h.run_steps(3);
    ctrl_s(&mut h);
    assert_eq!(h.state().session().save_state(), SaveState::Saved, "the edits are kept for recovery");
    let (text, bad) = h.state().save_text();
    assert!(bad && text.contains("full"), "{text}");
    let said_text = said(&h);
    assert!(said_text.contains("full") && said_text.contains("kept for recovery") && said_text.len() > text.len(), "the whole sentence is said: {said_text}");
    // In plain words: not the disk's own step name ("create: …", the test disk's refusal).
    assert!(!said_text.contains("create:") && !text.contains("create:"), "{said_text}");
    click(&mut h, "Retry");
    written(&mut h);
    assert!(h.state().save_text().1, "still full");
    m.disk.full.store(false, Ordering::SeqCst);
    click(&mut h, "Retry");
    written(&mut h);
    let (text, bad) = h.state().save_text();
    assert!(!bad && text == "Saved", "{text}");
    assert_eq!(file_hash(&m, "full.fmap"), hash(&h));
}

/// A commit, a refused Ctrl S write, another commit: the title keeps the failure and its two
/// actions, not "Edited, not saved", so a real error is never masked by later commits.
#[test]
fn after_a_failed_save_the_title_shows_the_reason_with_retry_and_save_elsewhere() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    save_as_in_maps(&m, &mut h, "err.fmap");
    m.disk.full.store(true, Ordering::SeqCst);
    fill_triangle_by_clicks(&mut h);
    h.run_steps(3);
    ctrl_s(&mut h);
    assert!(h.state().save_text().1, "{:?}", h.state().save_text());
    h.state_mut().undo();
    h.run_steps(3);
    let (text, bad) = h.state().save_text();
    assert!(bad && text.starts_with("Not saved"), "{text}");
    assert!(h.query_by_label("Retry").is_some() && h.query_by_label("Save elsewhere…").is_some(), "both actions are offered");
    assert!(h.query_by_label("Edited, not saved").is_none());
}

// ---- worker writes (R5 V3c2) ------------------------------------------------------------------

/// Ctrl S write of "A" held in flight on its worker; then a newer commit ("B") and Save as onto
/// the map's own file, on the frame. Save as waits for the write in flight (C4) and, while it is
/// held past the bound, is refused and writes nothing; once it has ended, Save as writes B after
/// it, so the file holds B and the title says "Saved" (`written` did not stay at A).
#[test]
fn an_older_snapshot_never_lands_after_a_newer_one() {
    let m = Machine::new();
    let mut h = m.editor();
    h.state_mut().set_write_wait(Duration::from_millis(200));
    new_world(&mut h);
    save_as_in_maps(&m, &mut h, "ordered.fmap");
    let own = h.state().path().unwrap().to_owned();
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    let a = hash(&h);
    let before = m.disk.read("ordered.fmap");
    m.disk.gate.arm();
    press(&mut h, CMD, Key::S);
    assert!(m.disk.gate.wait_held(), "the Ctrl S write of A is in flight");
    h.state_mut().undo();
    until_committed(&mut h);
    let b = hash(&h);
    assert_ne!(a, b, "B is a newer map");
    m.answers.push(&own);
    press(&mut h, CMD | Modifiers::SHIFT, Key::S);
    assert_eq!(m.disk.read("ordered.fmap"), before, "Save as wrote nothing while the write of A was held");
    assert!(said(&h).contains("not finished"), "{}", said(&h));
    m.disk.gate.release();
    m.answers.push(&own);
    press(&mut h, CMD | Modifiers::SHIFT, Key::S);
    written(&mut h);
    h.run_steps(2);
    assert_eq!(file_hash(&m, "ordered.fmap"), b, "B was written after A");
    assert_eq!(h.state().save_text(), ("Saved".to_owned(), false), "written is B's");
    assert!(!m.disk.gate.overran(), "the frame never waited on the held write past the bound");
}

/// A write of a map about to be replaced, refused by the disk, in both orders: ended before the
/// replace, and ended while the replace waits for it, the release made only once the frame is
/// seen waiting. Either way its result is taken before the map is closed, and the new map's title
/// and status say nothing of it.
#[test]
fn a_write_finishing_after_its_map_was_replaced_is_dropped() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    for waiting in [false, true] {
        save_as_in_maps(&m, &mut h, &format!("rep-{waiting}.fmap"));
        fill_triangle_by_clicks(&mut h);
        h.run_steps(3);
        m.disk.gate.arm();
        press(&mut h, CMD, Key::S);
        assert!(m.disk.gate.wait_held(), "the Ctrl S write is in flight");
        let first = map_id(&h);
        let releasing = if waiting {
            // Released only once the replace is seen waiting for the write.
            let (gate, waits) = (m.disk.gate.clone(), h.state().write_waits());
            let before = waits.load(Ordering::SeqCst);
            Some(std::thread::spawn(move || {
                for _ in 0..2000 {
                    if waits.load(Ordering::SeqCst) > before {
                        gate.release_refused();
                        return true;
                    }
                    std::thread::park_timeout(Duration::from_millis(10));
                }
                false
            }))
        } else {
            m.disk.gate.release_refused();
            written(&mut h);
            assert!(h.state().save_text().1, "the old map shows its failure: {:?}", h.state().save_text());
            None
        };
        start_empty(&mut h);
        if let Some(r) = releasing {
            assert!(r.join().unwrap(), "released while the replace waited");
        }
        // The write failed, so the map still has unsaved edits; discard it to proceed.
        click(&mut h, "Don't save");
        super::set_up(&mut h);
        h.run_steps(3);
        assert_ne!(map_id(&h), first, "the map was replaced");
        let (text, bad) = h.state().save_text();
        assert!(!bad && text == "Edited, not saved", "the new map's title says nothing of it: {text}");
        assert!(!said(&h).contains("full"), "{}", said(&h));
    }
    assert!(!m.disk.gate.overran());
}

/// A write that hangs inside its replace (the rename) holds the publication: the frame never waits
/// on it past the bound. The close (here for a new map) is refused, saying why, and the map stays
/// open; a quit then closes the map without writing its file, and every edit is offered again at
/// the next start from the recovery folder.
#[test]
fn a_hung_write_refuses_the_close_and_quit_keeps_the_edits_for_recovery() {
    let m = Machine::new();
    let mut h = m.editor();
    h.state_mut().set_write_wait(Duration::from_millis(200));
    new_world(&mut h);
    save_as_in_maps(&m, &mut h, "hung.fmap");
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    let painted = hash(&h);
    m.disk.gate.arm_replace();
    press(&mut h, CMD, Key::S);
    assert!(m.disk.gate.wait_held(), "the Ctrl S write hangs in its replace");
    start_empty(&mut h);
    assert_eq!(hash(&h), painted, "the map stays open");
    assert!(said(&h).contains("not closed"), "{}", said(&h));
    assert!(h.state_mut().request_quit(), "the quit goes on");
    assert!(said(&h).contains("recovery folder"), "{}", said(&h));
    assert!(!m.disk.gate.overran(), "no frame waited on the hung replace");
    m.disk.gate.release_refused();
    drop(h);
    m.fs.reboot();
    let mut h = m.editor();
    assert!(asked(&h, "Recover a map?"), "the next start offers the map");
    h.get_by_label_contains("Recover, map").click();
    h.run_steps(2);
    assert_eq!(hash(&h), painted, "with every edit");
}

/// Ctrl S twice with the file current: the second, asked while the first write is in flight, is
/// queued; the first write fails, and the queued one still runs once it has ended (not dropped
/// because the file looked current), so the failure is cleared by a durable write.
#[test]
fn a_ctrl_s_queued_behind_a_failed_write_still_runs() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    save_as_in_maps(&m, &mut h, "queued.fmap");
    fill_triangle_by_clicks(&mut h);
    h.run_steps(3);
    ctrl_s(&mut h);
    assert_eq!(h.state().save_text(), ("Saved".to_owned(), false), "the file is current");
    m.disk.gate.arm();
    press(&mut h, CMD, Key::S);
    assert!(m.disk.gate.wait_held(), "the first write is in flight");
    press(&mut h, CMD, Key::S);
    m.disk.gate.release_refused();
    written(&mut h);
    assert!(h.state().save_text().1, "the first write failed: {:?}", h.state().save_text());
    h.step();
    written(&mut h);
    let (text, bad) = h.state().save_text();
    assert!(!bad && text == "Saved", "the queued write ran: {text}");
    assert_eq!(file_hash(&m, "queued.fmap"), hash(&h));
}

/// A Ctrl S write held on its worker: frames go on, an edit commits meanwhile, and the title says
/// "Saving…" while the write is in flight. Released, the file holds the revision the write was
/// taken of, not the newer one, so the title says "Edited, not saved" until the next Ctrl S; then
/// "Saved".
#[test]
fn the_frame_does_not_wait_for_the_file_write() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    save_as_in_maps(&m, &mut h, "worker.fmap");
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    let a = hash(&h);
    m.disk.gate.arm();
    press(&mut h, CMD, Key::S);
    assert!(m.disk.gate.wait_held(), "the Ctrl S write is in flight");
    for _ in 0..5 {
        h.step();
        assert_eq!(h.state().save_text(), ("Saving…".to_owned(), false));
    }
    h.state_mut().undo();
    until_committed(&mut h);
    assert_ne!(hash(&h), a, "an edit committed while the write was held");
    assert!(!m.disk.gate.overran(), "no frame waited for the write");
    m.disk.gate.release();
    written(&mut h);
    assert_eq!(file_hash(&m, "worker.fmap"), a, "the write wrote the revision it was taken of");
    assert_eq!(h.state().save_text(), ("Edited, not saved".to_owned(), false), "the file is behind the newer commit");
    ctrl_s(&mut h);
    assert_eq!(file_hash(&m, "worker.fmap"), hash(&h));
    assert_eq!(h.state().save_text(), ("Saved".to_owned(), false));
}

/// A write on the worker that the disk refuses: once its result is taken, the title says why, in
/// plain words, with Retry and Save elsewhere…, and the whole sentence says the edits are kept
/// for recovery; Retry, also on the worker, saves once the disk has room.
#[test]
fn a_failed_worker_write_shows_the_reason_with_retry_and_save_elsewhere() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    save_as_in_maps(&m, &mut h, "fail-worker.fmap");
    fill_triangle_by_clicks(&mut h);
    h.run_steps(3);
    m.disk.gate.arm();
    press(&mut h, CMD, Key::S);
    assert!(m.disk.gate.wait_held(), "the Ctrl S write is in flight");
    m.disk.full.store(true, Ordering::SeqCst);
    assert_eq!(h.state().save_text(), ("Saving…".to_owned(), false), "nothing is known yet");
    m.disk.gate.release();
    written(&mut h);
    let (text, bad) = h.state().save_text();
    assert!(bad && text.starts_with("Not saved") && text.contains("full"), "{text}");
    assert!(h.query_by_label("Retry").is_some() && h.query_by_label("Save elsewhere…").is_some(), "both actions are offered");
    let said_text = said(&h);
    assert!(said_text.contains("full") && said_text.contains("kept for recovery"), "{said_text}");
    m.disk.full.store(false, Ordering::SeqCst);
    click(&mut h, "Retry");
    written(&mut h);
    let (text, bad) = h.state().save_text();
    assert!(!bad && text == "Saved", "{text}");
    assert_eq!(file_hash(&m, "fail-worker.fmap"), hash(&h));
}

// ---- ownership and failures (R5 V3d) ----------------------------------------------------------

/// Two windows open one map at once: A attaches it first, then B. A edits it; B is refused, says
/// why, keeps its own map open, and writes nothing, neither the map's file nor its own; so
/// exactly one window edits the map and its file holds A's edits when saved.
#[test]
fn two_windows_opening_one_map_at_once_leave_exactly_one_editing_it() {
    let m = Machine::new();
    let x = "shared.fmap";
    let x_id = closed_map(&m, x);
    let mut a = m.editor();
    let mut b = m.editor();
    new_world(&mut a);
    save_as_in_maps(&m, &mut a, "a-own.fmap");
    new_world(&mut b);
    save_as_in_maps(&m, &mut b, "b-own.fmap");
    let b_id = map_id(&b);
    let path = format!("maps/{x}");
    open(&m, &mut a, &path);
    assert_eq!(map_id(&a), x_id, "{}", said(&a));
    let (x_bytes, b_bytes, writes) = (m.disk.read(x), m.disk.read("b-own.fmap"), m.disk.replaced.load(Ordering::SeqCst));
    open(&m, &mut b, &path);
    assert_eq!(map_id(&b), b_id, "B keeps its own map open");
    assert!(said(&b).contains("open in another FantasyMapCraft window"), "{}", said(&b));
    assert_eq!(m.disk.replaced.load(Ordering::SeqCst), writes, "B wrote nothing");
    assert_eq!((m.disk.read(x), m.disk.read("b-own.fmap")), (x_bytes, b_bytes));
    for h in [&mut a, &mut b] {
        fill_triangle_by_clicks(h);
        h.run_steps(3);
        ctrl_s(h);
    }
    assert_eq!(file_hash(&m, x), hash(&a), "the map's file holds the edits of the one window editing it");
    assert_eq!(file_hash(&m, "b-own.fmap"), hash(&b));
    assert_eq!([&a, &b].iter().filter(|h| map_id(h) == x_id).count(), 1);
}

/// A failed open leaves the open map open and writes nothing. First, a refused attach: the map's
/// recovery folder holds a map an editor left when it was lost. Then a close of the open map that
/// fails after the map to open was attached (because a write in flight on the open map hung):
/// that map is closed with no file written, its folder kept (and offered at the next start), its
/// lock let go, and the editor says what was kept.
#[test]
fn a_failed_open_leaves_the_current_map_open_and_writes_nothing() {
    let m = Machine::new();
    let lost = {
        let mut h = m.editor();
        new_world(&mut h);
        save_as_in_maps(&m, &mut h, "lost.fmap");
        fill_triangle_by_clicks(&mut h);
        h.run_steps(3);
        ("lost.fmap".to_owned(), map_id(&h))
        // Dropped with the map open: its recovery folder holds it.
    };
    let y = {
        let mut h = m.editor();
        h.state_mut().skip_recovery(&lost.1.to_string());
        new_world(&mut h);
        m.answers.push("y.fmap");
        press(&mut h, CMD | Modifiers::SHIFT, Key::S);
        let id = map_id(&h);
        assert!(h.state_mut().request_quit());
        id
    };
    let mut h = m.editor();
    h.state_mut().set_write_wait(Duration::from_millis(200));
    h.state_mut().skip_recovery(&lost.1.to_string());
    new_world(&mut h);
    save_as_in_maps(&m, &mut h, "own.fmap");
    let own_id = map_id(&h);
    let (lost_bytes, own_bytes, y_bytes) = (m.disk.read(&lost.0), m.disk.read("own.fmap"), read(&m.fs, "y.fmap"));
    let writes = m.disk.replaced.load(Ordering::SeqCst);

    // A refused attach.
    open(&m, &mut h, &format!("maps/{}", lost.0));
    assert_eq!(map_id(&h), own_id, "the open map stays open");
    assert!(said(&h).contains("was not opened"), "{}", said(&h));
    h.state_mut().skip_recovery(&lost.1.to_string());
    assert_eq!(m.disk.replaced.load(Ordering::SeqCst), writes, "nothing was written");
    assert_eq!((m.disk.read(&lost.0), m.disk.read("own.fmap")), (lost_bytes, own_bytes));

    // A hung write in flight refuses closing the open map: the open map stays open, nothing
    // written.
    m.disk.gate.arm_replace();
    press(&mut h, CMD, Key::S);
    assert!(m.disk.gate.wait_held());
    open(&m, &mut h, "y.fmap");
    assert_eq!(map_id(&h), own_id, "the open map stays open");
    assert!(said(&h).contains("not closed"), "{}", said(&h));
    assert_eq!(read(&m.fs, "y.fmap"), y_bytes, "no file of the map read was written");
    m.disk.gate.release_refused();
    written(&mut h);
    // Clean up y's recovery folder check: y was never attached, so it's untouched and unlockable.
    let folder = m.fs.dir(&format!("recovery-{y}"));
    assert!(folder.try_lock(&Name::new(fantasymapcraft_engine::LOCK_NAME).unwrap()).is_ok(), "y's lock is free");
}

/// Window A checks the destination of its Save as, another map's file; window B opens that map
/// before A writes, and the other way round. Exactly one of them owns the file: in the first
/// order A, which held the map's lock from its check, and B is refused; in the second B, and A's
/// Save as is refused. Neither window's map is lost, and the loser says why.
#[test]
fn a_window_opening_the_save_as_destination_between_check_and_write_is_refused_or_refuses() {
    for b_first in [false, true] {
        let m = Machine::new();
        let x = "dest.fmap";
        let x_id = closed_map(&m, x);
        let path = format!("maps/{x}");
        let mut a = m.editor();
        new_world(&mut a);
        save_as_in_maps(&m, &mut a, "a-orig.fmap");
        let (a_id, a_path) = (map_id(&a), a.state().path().unwrap().to_owned());
        let b = Rc::new(RefCell::new(m.editor()));
        new_world(&mut b.borrow_mut());
        save_as_in_maps(&m, &mut b.borrow_mut(), "b-orig.fmap");
        let b_id = map_id(&b.borrow());
        if b_first {
            open(&m, &mut b.borrow_mut(), &path);
        } else {
            // B opens the map once A's write begins: after A's check, before its publication.
            let (b, path) = (b.clone(), path.clone());
            m.disk.gate.on_next_write(move || b.borrow_mut().state_mut().open_path(&path));
        }
        m.answers.push(&path);
        press(&mut a, CMD | Modifiers::SHIFT, Key::S);
        let mut b = Rc::try_unwrap(b).ok().unwrap().into_inner();
        let (a_owns, b_owns) = (a.state().path() == Some(path.as_str()), map_id(&b) == x_id);
        assert!(a_owns != b_owns, "exactly one owns the file (b first: {b_first}): {} / {}", said(&a), said(&b));
        assert_eq!(b_owns, b_first);
        let (loser, winner_id) = if a_owns { (said(&b), a_id) } else { (said(&a), x_id) };
        assert!(loser.contains("open in another FantasyMapCraft window"), "{loser}");
        if !a_owns {
            assert_eq!(a.state().path(), Some(a_path.as_str()), "A keeps its own file");
            assert_eq!(map_id(&b), x_id);
        } else {
            assert_eq!(map_id(&b), b_id, "B keeps its own map");
        }
        // Both go on; the file holds the owner's map, and each map is in its own file once saved.
        for h in [&mut a, &mut b] {
            fill_triangle_by_clicks(h);
            h.run_steps(3);
            ctrl_s(h);
        }
        assert_eq!(file_map(&m.disk.read(x).unwrap()).meta().id, winner_id);
        let owner = if a_owns { &a } else { &b };
        assert_eq!(file_hash(&m, x), hash(owner), "the owner's edits are in the file");
        for h in [&a, &b] {
            // The shown path joins with the platform's separator (`maps\…` on Windows).
            let file = h.state().path().unwrap().rsplit(['/', '\\']).next().unwrap().to_owned();
            assert_eq!(file_hash(&m, &file), hash(h), "no map's edits were lost (b first: {b_first})");
        }
    }
}

/// Another program puts a file at the destination while the map is written: at a new name, over the map Save as was told to
/// replace, and over the map's own file. What it put there stays each time, the reason is said, and the map keeps its file.
#[test]
fn a_file_put_there_while_the_map_is_written_is_left_as_it_is() {
    let theirs = b"another program's".to_vec();
    for there in [false, true] {
        let m = Machine::new();
        if there {
            closed_map(&m, "dest.fmap");
        }
        let mut h = m.editor();
        new_world(&mut h);
        save_as_in_maps(&m, &mut h, "own.fmap");
        let own = h.state().path().unwrap().to_owned();
        let (fs, bytes) = (m.fs.clone(), theirs.clone());
        m.disk.gate.on_next_write(move || fs.plant("maps", &Name::new("dest.fmap").unwrap(), &bytes));
        m.answers.push("maps/dest.fmap");
        press(&mut h, CMD | Modifiers::SHIFT, Key::S);
        assert_eq!(m.disk.read("dest.fmap").unwrap(), theirs, "there before: {there}: {}", said(&h));
        if there {
            assert!(said(&h).contains("Not saved") && said(&h).contains("left as it is"), "{}", said(&h));
        } else {
            // A question that leads to another name.
            assert!(asked(&h, NOT_SAVED), "{}", said(&h));
            press(&mut h, Modifiers::NONE, Key::Escape);
        }
        assert_eq!(h.state().path(), Some(own.as_str()));
        assert_eq!(m.fs.dir("maps").list().unwrap().len(), 2, "nothing is left beside them");
    }
}

/// Another map, or no map, found in the map's own file at the next Ctrl S is not written over: the failure says so and offers
/// another name. The map's own content is, whoever wrote it.
#[test]
fn the_maps_own_file_is_looked_at_before_it_is_written_over() {
    let m = Machine::new();
    closed_map(&m, "other.fmap");
    let mut h = m.editor();
    new_world(&mut h);
    save_as_in_maps(&m, &mut h, "own.fmap");
    let ours = m.disk.read("own.fmap").unwrap();
    for (theirs, why) in [(m.disk.read("other.fmap").unwrap(), "another map"), (b"no map".to_vec(), "not a map file")] {
        m.fs.plant("maps", &Name::new("own.fmap").unwrap(), &theirs);
        ctrl_s(&mut h);
        assert_eq!(m.disk.read("own.fmap").unwrap(), theirs);
        let (text, bad) = h.state().save_text();
        assert!(bad && said(&h).contains(why), "{text}: {}", said(&h));
        assert!(h.state().save_actions().iter().any(|a| a.contains("elsewhere")), "{:?}", h.state().save_actions());
    }
    m.fs.plant("maps", &Name::new("own.fmap").unwrap(), &ours);
    fill_triangle_by_clicks(&mut h);
    ctrl_s(&mut h);
    assert_eq!(h.state().save_text(), ("Saved".to_owned(), false));
    assert_eq!(file_hash(&m, "own.fmap"), hash(&h));
}

/// A window whose map has no recovery folder does not take its own file for its alone when the lock cannot be asked for: another
/// window may have the map open from it. The save stops, says why and offers another name.
#[test]
fn the_maps_own_file_is_left_while_its_lock_cannot_be_taken() {
    let m = Machine::new();
    m.shut.store(true, Ordering::SeqCst);
    let mut a = m.editor();
    new_world(&mut a);
    assert!(!a.state().session().is_durable());
    save_as_in_maps(&m, &mut a, "own.fmap");
    m.shut.store(false, Ordering::SeqCst);
    let mut b = m.editor();
    open(&m, &mut b, "maps/own.fmap");
    fill_triangle_by_clicks(&mut b);
    ctrl_s(&mut b);
    let theirs = m.disk.read("own.fmap").unwrap();
    m.shut.store(true, Ordering::SeqCst);

    a.state_mut().run("map.set_title", serde_json::json!({ "title": "Mine" }));
    until_committed(&mut a);
    ctrl_s(&mut a);
    assert!(said(&a).contains("could not be checked") && said(&a).contains("another name"), "{}", said(&a));
    m.answers.push("maps/own.fmap");
    press(&mut a, CMD | Modifiers::SHIFT, Key::S);
    assert!(said(&a).contains("could not be checked"), "{}", said(&a));
    assert_eq!(m.disk.read("own.fmap").unwrap(), theirs, "the other window's work stays");
    save_as_in_maps(&m, &mut a, "mine.fmap");
    assert_eq!(file_hash(&m, "mine.fmap"), hash(&a));
    // Once the lock can be asked for, it is taken for the write.
    m.shut.store(false, Ordering::SeqCst);
    drop(b);
    a.state_mut().run("map.set_title", serde_json::json!({ "title": "Still mine" }));
    until_committed(&mut a);
    ctrl_s(&mut a);
    assert_eq!(file_hash(&m, "mine.fmap"), hash(&a), "{}", said(&a));
}

/// With no data folder there is no lock to ask for: the map's own file is written over again and again while it is what this
/// editor last read or wrote there, and asked about once it is not, without the way that would write over it.
#[test]
fn an_editor_with_no_data_folder_writes_over_only_what_it_knows_of_its_file() {
    let m = Machine::new();
    let mut a = m.editor_with(false);
    new_world(&mut a);
    save_as_in_maps(&m, &mut a, "own.fmap");
    for title in ["Second", "Third"] {
        a.state_mut().run("map.set_title", serde_json::json!({ "title": title }));
        until_committed(&mut a);
        ctrl_s(&mut a);
        assert_eq!(file_hash(&m, "own.fmap"), hash(&a), "{}", said(&a));
    }
    // One that opened it knows it by reading.
    let mut b = m.editor_with(false);
    open(&m, &mut b, "maps/own.fmap");
    b.state_mut().run("map.set_title", serde_json::json!({ "title": "Theirs" }));
    until_committed(&mut b);
    ctrl_s(&mut b);
    assert_eq!(file_hash(&m, "own.fmap"), hash(&b), "{}", said(&b));

    let theirs = m.disk.read("own.fmap").unwrap();
    a.state_mut().run("map.set_title", serde_json::json!({ "title": "Mine" }));
    until_committed(&mut a);
    ctrl_s(&mut a);
    assert!(asked(&a, CHANGED) && a.query_by_label("Save mine here").is_none(), "no lock tells whether it is open elsewhere");
    press(&mut a, Modifiers::NONE, Key::Escape);
    m.answers.push("maps/own.fmap");
    press(&mut a, CMD | Modifiers::SHIFT, Key::S);
    assert!(asked(&a, CHANGED), "{}", said(&a));
    press(&mut a, Modifiers::NONE, Key::Escape);
    assert_eq!(m.disk.read("own.fmap").unwrap(), theirs);
    save_as_in_maps(&m, &mut a, "mine.fmap");
    assert_eq!(file_hash(&m, "mine.fmap"), hash(&a));
}

/// Another program's file that came there while the map was saved, and could not be put back, is said to be beside the map's
/// file and where, not that it was left as it is; it is not lost, and the map is not taken for saved.
#[test]
fn a_file_that_could_not_be_put_back_is_said_to_be_beside_the_maps() {
    let theirs = b"another program's".to_vec();
    let told = (0..32u64).any(|step| {
        let m = Machine::new();
        let mut h = m.editor();
        new_world(&mut h);
        save_as_in_maps(&m, &mut h, "own.fmap");
        let (fs, bytes) = (m.fs.clone(), theirs.clone());
        m.disk.gate.on_next_write(move || {
            fs.plant("maps", &Name::new("own.fmap").unwrap(), &bytes);
            fs.inject(fs.ops() + step, Fault::RenameFails);
        });
        m.answers.push("maps/own.fmap");
        press(&mut h, CMD | Modifiers::SHIFT, Key::S);
        let names: Vec<String> = m.fs.dir("maps").list().unwrap().iter().map(|e| e.name.to_string()).collect();
        assert!(names.iter().any(|n| m.disk.read(n).as_ref() == Some(&theirs)), "never lost: {names:?}");
        if m.disk.read("own.fmap").as_ref() == Some(&theirs) {
            return false;
        }
        let (text, bad) = h.state().save_text();
        assert!(said(&h).contains("own (kept).fmap") && !said(&h).contains("left as it is"), "{}", said(&h));
        assert!(bad && text.contains("look at the file"), "{text}");
        assert_eq!(m.disk.read("own (kept).fmap").as_ref(), Some(&theirs));
        assert_eq!(file_hash(&m, "own.fmap"), hash(&h));
        true
    });
    assert!(told, "no step failed the swap back");
}

/// Open paused after its first read (PR #364 ruling 1): window C saves its map over the file,
/// holding the old map's lock through its write and then letting it go. Open, whose lock is the
/// old map's, reads the file again once it holds it: never adopting the stale read, it starts
/// again from the file, now C's map, which C has open, and is refused. The open map stays open,
/// and C's file is never written over, not even after the open map's next save.
#[test]
fn an_open_paused_after_its_read_never_adopts_another_map_saved_over_the_file() {
    let m = Machine::new();
    let x = "raced.fmap";
    let x_id = closed_map(&m, x);
    let path = format!("maps/{x}");
    let mut a = m.editor();
    new_world(&mut a);
    save_as_in_maps(&m, &mut a, "a-raced.fmap");
    let a_id = map_id(&a);
    let c = Rc::new(RefCell::new(m.editor()));
    new_world(&mut c.borrow_mut());
    let c_id = map_id(&c.borrow());
    let (window, answers, at) = (c.clone(), m.answers.clone(), path.clone());
    super::after_next_read(move || {
        answers.push(&at);
        window.borrow_mut().state_mut().save(true);
    });
    open(&m, &mut a, &path);
    let theirs = m.disk.read(x).unwrap();
    assert_eq!(file_map(&theirs).meta().id, c_id, "C saved its map over the file while the open was paused: {}", said(&c.borrow()));
    assert_ne!(map_id(&a), x_id, "the stale read was not adopted");
    assert_eq!(map_id(&a), a_id, "the open map stays open");
    assert!(said(&a).contains("was not opened"), "{}", said(&a));
    fill_triangle_by_clicks(&mut a);
    a.run_steps(3);
    ctrl_s(&mut a);
    assert_eq!(m.disk.read(x), Some(theirs), "C's file is never written over");
}

/// Open paused after its first read (PR #364 ruling 1): window W, which has the map open, edits it,
/// saves it and closes it. Open, once it holds the map's lock, finds the file changed, lets the
/// stale read go and starts again: it adopts the newer edits, not the stale read.
#[test]
fn an_open_paused_after_its_read_adopts_the_newer_edits_of_its_map() {
    let m = Machine::new();
    let x = "updated.fmap";
    let x_id = closed_map(&m, x);
    let path = format!("maps/{x}");
    let mut a = m.editor();
    new_world(&mut a);
    save_as_in_maps(&m, &mut a, "a-holder.fmap");
    let w = Rc::new(RefCell::new(m.editor()));
    open(&m, &mut w.borrow_mut(), &path);
    assert_eq!(map_id(&w.borrow()), x_id);
    let stale = file_hash(&m, x);
    let window = w.clone();
    super::after_next_read(move || {
        let mut w = window.borrow_mut();
        fill_triangle_by_clicks(&mut w);
        w.run_steps(3);
        ctrl_s(&mut w);
        assert!(w.state_mut().request_quit(), "W closes the saved map");
    });
    open(&m, &mut a, &path);
    let newer = file_hash(&m, x);
    assert_ne!(newer, stale, "W wrote newer edits while the open was paused");
    assert_eq!(map_id(&a), x_id, "{}", said(&a));
    assert_eq!(hash(&a), newer, "the open adopted the newer edits, not the stale read");
    assert_eq!(land_objects(a.state()), 1);
}

/// Opening the open map's own file again does nothing and says so: the map is not closed (its
/// file is not written, its History kept) or opened again.
#[test]
fn opening_the_open_map_again_changes_nothing_and_says_so() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    save_as_in_maps(&m, &mut h, "same.fmap");
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    let (painted, writes) = (hash(&h), m.disk.replaced.load(Ordering::SeqCst));
    // Counted, not only present: the start's paper is an undo step of its own (R5 V8b).
    let steps = h.state().session().history().undo_steps().count();
    open(&m, &mut h, "maps/same.fmap");
    assert!(said(&h).contains("already open here"), "{}", said(&h));
    assert_eq!(m.disk.replaced.load(Ordering::SeqCst), writes, "the map was not closed: its file was not written");
    assert_eq!(hash(&h), painted);
    assert!(steps > 0 && h.state().session().history().undo_steps().count() == steps, "History is kept");
}

/// Save as onto the file another window has open (that map's lock is held) is refused and said;
/// the file is left as it was and the map keeps its own file.
#[test]
fn save_as_onto_another_windows_open_map_is_refused() {
    let m = Machine::new();
    let mut a = m.editor();
    new_world(&mut a);
    save_as_in_maps(&m, &mut a, "theirs.fmap");
    let mut b = m.editor();
    new_world(&mut b);
    save_as_in_maps(&m, &mut b, "mine.fmap");
    let own = b.state().path().unwrap().to_owned();
    let bytes = m.disk.read("theirs.fmap");
    m.answers.push("maps/theirs.fmap");
    press(&mut b, CMD | Modifiers::SHIFT, Key::S);
    assert!(said(&b).contains("open in another FantasyMapCraft window"), "{}", said(&b));
    assert_eq!(m.disk.read("theirs.fmap"), bytes, "the other window's file is left as it was");
    assert_eq!(b.state().path(), Some(own.as_str()), "the map keeps its own file");
    assert_eq!(file_map(&bytes.unwrap()).meta().id, map_id(&a));
}

/// The recovery prompt offers a map an editor left when it was lost, and leaves out a map open in
/// another window (its folder's lock is held).
#[test]
fn the_recovery_prompt_leaves_out_maps_open_in_another_window() {
    let m = Machine::new();
    let lost = {
        let mut h = m.editor();
        new_world(&mut h);
        map_id(&h)
    };
    let mut open_here = m.editor();
    open_here.state_mut().skip_recovery(&lost.to_string());
    new_world(&mut open_here);
    let open_id = map_id(&open_here);
    let mut next = m.editor();
    assert!(asked(&next, "Recover a map?"), "the lost map is offered");
    assert_eq!(next.query_all_by_label_contains("Recover, map").count(), 1, "the map open in another window is left out");
    next.get_by_label_contains("Recover, map").click();
    next.run_steps(2);
    assert_eq!((map_id(&next), map_id(&open_here)), (lost, open_id), "{}", said(&next));
}

/// A recovery folder that cannot be read is named with its reason, after the maps that can be recovered, which are offered as ever.
/// Its buttons work by keyboard: Recover says why not and leaves the question open, and recovers the map once the folder can be read.
#[test]
fn a_recovery_folder_that_cannot_be_read_stands_beside_the_maps_that_can() {
    let m = Machine::new();
    let lose = || {
        let mut h = m.editor();
        h.state_mut().skip_recovery(&m.made.borrow().iter().next().cloned().unwrap_or_default());
        new_world(&mut h);
        map_id(&h).to_string()
    };
    let (shut, healthy) = (lose(), lose());
    m.unread.borrow_mut().insert(shut.clone());
    let mut h = m.editor();
    assert!(asked(&h, "Recover a map?") && h.query_by_label(&shut).is_some(), "it is named");
    assert!(h.query_by_label_contains("Could not be recovered: its folder could not be read (list recovery-").is_some(), "with its reason");
    let recover = format!("Recover, map {shut}");
    let rows: Vec<String> = h.query_all_by_label_contains("Recover, map").filter_map(|n| n.accesskit_node().label()).collect();
    assert!(rows.len() == 2 && rows[1] == recover && rows[0] != recover, "the map that can be recovered comes first: {rows:?}");
    by_keyboard(&mut h, &recover);
    h.run_steps(2);
    assert!(asked(&h, "Recover a map?") && h.state().session().map().is_none(), "the question stays: {}", said(&h));
    assert!(said(&h).contains("permission denied"), "{}", said(&h));
    m.unread.borrow_mut().clear();
    by_keyboard(&mut h, &recover);
    h.run_steps(2);
    assert_eq!(map_id(&h).to_string(), shut, "{}", said(&h));
    assert_ne!(shut, healthy);

    // Nor does the program refuse to start where the folders cannot be listed: it says so, and maps are made and opened.
    m.unread.borrow_mut().insert("*".into());
    let mut h = m.editor();
    assert!(!asked(&h, "Recover a map?") && said(&h).contains("could not be read, so none is offered"), "{}", said(&h));
    new_world(&mut h);
    assert!(h.state().session().map().is_some());
}

/// Editors whose edit (a layer, "In doubt") is in doubt: a fresh machine for each try, a write or a
/// sync failing at each operation in turn from the edit on, as the engine's `in_doubt_outcome`
/// test does; the tries that left the edit in doubt, in order. Each shows row 1 with its actions.
fn in_doubt() -> impl Iterator<Item = (Machine, Harness<'static, Editor>, usize)> {
    (0..64u64).flat_map(|step| [Fault::SyncFails, Fault::PartialWrite { keep: 10 }].map(move |f| (step, f))).filter_map(|(step, fault)| {
        let m = Machine::new();
        let mut h = m.editor();
        new_world(&mut h);
        save_as_in_maps(&m, &mut h, "doubt.fmap");
        let nodes = land_nodes(&h);
        m.fs.inject(m.fs.ops() + step, fault);
        h.state_mut().run("layer.add", json!({ "core": "world.land", "name": "In doubt" }));
        // The commit is decided on the engine's lanes (#577): step, as `until_probed` polls,
        // until it has landed or been left in doubt, so a try still under way is never dropped
        // for timing alone. An edit in doubt stays pending, so this waits for either outcome
        // instead of `until_committed` alone.
        let clock = fantasymapcraft_platform::SystemClock::new();
        let start = fantasymapcraft_base::Clock::now(&clock);
        while h.state().session().in_doubt().is_none() && h.state().session().pending().next().is_some() {
            assert!(
                fantasymapcraft_base::Clock::now(&clock).saturating_sub(start) < super::DRAWN_WITHIN,
                "the edit was not decided within {:?}",
                super::DRAWN_WITHIN
            );
            assert!(h.state_mut().wait_for_engine(super::DRAWN_WITHIN), "the engine's work did not come back");
            h.step();
            std::thread::sleep(Duration::from_millis(1));
        }
        // One frame drawn after the outcome, so the title bar's actions are on screen to click.
        h.step();
        h.state().session().in_doubt()?;
        let (text, bad) = h.state().save_text();
        assert!(bad && text.contains("Editing is paused"), "{text}");
        assert_eq!(h.state().save_actions(), vec!["Retry", "Save elsewhere…"]);
        Some((m, h, nodes))
    })
}

/// The journal's Retry decides an edit in doubt that is found whole: it commits after all (said),
/// editing goes on, the title says "Edited, not saved", and Ctrl S writes it to the file.
#[test]
fn retry_commits_an_edit_in_doubt_found_whole_and_the_file_follows() {
    let (m, mut h, nodes) = in_doubt()
        .find_map(|(m, mut h, nodes)| {
            click(&mut h, "Retry");
            (land_nodes(&h) > nodes).then_some((m, h, nodes))
        })
        .expect("a write or sync failure left an edit in doubt that was found whole");
    assert!(said(&h).contains("after all"), "{}", said(&h));
    assert_eq!(h.state().save_text(), ("Edited, not saved".to_owned(), false), "editing goes on; the file is behind");
    ctrl_s(&mut h);
    assert_eq!(file_hash(&m, "doubt.fmap"), hash(&h), "Ctrl S writes the recovered commit");
    h.state_mut().run("layer.add", json!({ "core": "world.land", "name": "After" }));
    until_committed(&mut h);
    assert_eq!(land_nodes(&h), nodes + 2, "editing goes on");
}

/// The journal's Retry decides an edit in doubt that is not found: it fails, said as not saved,
/// the map is as it was before it, and editing goes on.
#[test]
fn retry_fails_an_edit_in_doubt_not_found_and_says_so() {
    let (_m, mut h, nodes) = in_doubt()
        .find_map(|(m, mut h, nodes)| {
            let before = hash(&h);
            click(&mut h, "Retry");
            (land_nodes(&h) == nodes && hash(&h) == before).then_some((m, h, nodes))
        })
        .expect("a write or sync failure left an edit in doubt that was not found");
    assert!(said(&h).to_lowercase().contains("not saved"), "{}", said(&h));
    let (text, bad) = h.state().save_text();
    assert!(!bad && !text.contains("paused"), "{text}");
    h.state_mut().run("layer.add", json!({ "core": "world.land", "name": "After" }));
    until_committed(&mut h);
    assert_eq!(land_nodes(&h), nodes + 1, "editing goes on");
}

/// Save elsewhere… while an edit is in doubt writes the committed map, says it is the map as it
/// was before that edit, and does not unpause editing: the title keeps row 1 with Retry, and an
/// edit is refused, until Retry decides it. Both actions by keyboard (rule 21).
#[test]
fn a_file_written_while_the_journal_still_fails_keeps_editing_paused() {
    let (m, mut h, nodes) = in_doubt().next().expect("a write or sync failure left an edit in doubt");
    let committed = hash(&h);
    m.answers.push("elsewhere.fmap");
    by_keyboard(&mut h, "Save elsewhere…");
    let file = read(&m.fs, "elsewhere.fmap").expect("the file was written");
    assert_eq!(file_map(&file).semantic_hash(), committed, "the committed map");
    assert!(said(&h).contains("before the edit in doubt"), "{}", said(&h));
    let (text, bad) = h.state().save_text();
    assert!(bad && text.contains("Editing is paused"), "{text}");
    assert!(h.state().save_actions().contains(&"Retry"));
    h.state_mut().run("layer.add", json!({ "core": "world.land", "name": "Late" }));
    h.run_steps(3);
    assert_eq!(land_nodes(&h), nodes, "an edit is refused while editing is paused");
    by_keyboard(&mut h, "Retry");
    assert!(!h.state().save_text().1, "Retry unpauses: {:?}", h.state().save_text());
}

/// Save as onto the map's own file by a second path to it (a link; #360) is a write of that file,
/// told by the file's identity, not by its spelling: when its folder sync fails the title keeps the
/// failure with Retry, never "Saved", until a durable write succeeds.
#[test]
fn save_as_onto_the_maps_own_file_by_another_path_keeps_the_title_on_its_failure() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    save_as_in_maps(&m, &mut h, "linked.fmap");
    m.disk.unsure.store(true, Ordering::SeqCst);
    m.answers.push("link/linked.fmap");
    press(&mut h, CMD | Modifiers::SHIFT, Key::S);
    let (text, bad) = h.state().save_text();
    assert!(bad && text.starts_with("Not saved"), "{text}");
    assert!(h.state().save_actions().contains(&"Retry"), "{:?}", h.state().save_actions());
    m.disk.unsure.store(false, Ordering::SeqCst);
    click(&mut h, "Retry");
    written(&mut h);
    let (text, bad) = h.state().save_text();
    assert!(!bad && text == "Saved", "{text}");
}

// ---- UT4 review fixes (R1, R2, R4, R7) --------------------------------------------------------

/// R1: Save-then-close drains every admitted edit (dependent deep edits past one scheduler pass
/// and later edits behind them) before writing the file and closing, so no pending edit is ever
/// lost; when an edit fails or is in doubt while settling, the close is refused and the map stays
/// open.
#[test]
fn save_before_close_settles_all_pending_edits_and_never_drops_them() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    press(&mut h, Modifiers::NONE, Key::B);
    drag(&mut h, &wave([-180.0, -20.0], [180.0, 20.0], 20, 30.0), |_| false);
    until_committed(&mut h);
    save_as_in_maps(&m, &mut h, "pending.fmap");
    let (before_map, obj_id, stroke_id) = {
        let map = h.state().session().map().unwrap();
        let obj = map.objects().iter().find(|o| matches!(o.payload(), fantasymapcraft_doc::Payload::Painted { .. })).expect("painted land object");
        let stroke = match obj.payload() {
            fantasymapcraft_doc::Payload::Painted { painted, .. } => painted.entries[0].id().raw(),
            _ => panic!("expected painted land"),
        };
        (map.clone(), obj.id().raw(), stroke)
    };
    let painted_of = |map: &fantasymapcraft_doc::Map| match map.objects().iter().find(|o| o.id().raw() == obj_id).expect("painted object").payload() {
        fantasymapcraft_doc::Payload::Painted { painted, .. } => painted.clone(),
        _ => panic!("expected painted land"),
    };
    let before_painted = painted_of(&before_map);
    let expected_painted = {
        let reg = fantasymapcraft_tools::registry().unwrap();
        let mut ref_s = Session::with_map(before_map, None).unwrap().with_packs(fantasymapcraft_tools::packs::host_packs().unwrap());
        let auth = fantasymapcraft_engine::Authority::without_files(fantasymapcraft_engine::Caller::Ui);
        let cancel = fantasymapcraft_derive::CancelToken::new();
        let call = fantasymapcraft_engine::Call { invocation: None, authority: &auth, cancel: &cancel, progress: &fantasymapcraft_derive::NoProgress };
        for _ in 0..10 {
            reg.admit(&mut ref_s, "stroke.reshape", json!({ "object": obj_id, "stroke": stroke_id, "offset": [2.0, 0.0] }), &call).unwrap();
        }
        let settled = ref_s.settle();
        assert!(settled.iter().all(|s| matches!(s, fantasymapcraft_engine::Settled::Committed(_))), "reference reshapes committed");
        painted_of(ref_s.map().unwrap())
    };
    assert_ne!(expected_painted, before_painted, "ten reshapes move the painted stroke");
    let nodes_before = land_nodes(&h);

    // Queue 10 dependent reshapes on the same painted coast (exceeding WorkBudget::default()'s 8
    // jobs and rebasing each other) plus a layer addition behind them, without stepping to commit.
    for _ in 0..10 {
        h.state_mut().run("stroke.reshape", json!({ "object": obj_id, "stroke": stroke_id, "offset": [2.0, 0.0] }));
    }
    h.state_mut().run("layer.add", json!({ "core": "world.land", "name": "Behind reshapes" }));
    assert!(h.state().session().pending().count() >= 11, "all edits are pending before close");

    // Close and choose Save: every pending edit must land in the saved file.
    h.state_mut().close();
    h.state_mut().answer_close(fantasymapcraft_ui_egui::CloseChoice::Save);
    assert!(h.state().session().map().is_none(), "map closed after saving all pending edits: {}", said(&h));
    let saved = file_map(&m.disk.read("pending.fmap").unwrap());
    let saved_painted = painted_of(&saved);
    assert_ne!(saved_painted, before_painted, "saved stroke differs from before the reshapes");
    assert_eq!(saved_painted, expected_painted, "all ten reshapes reached the saved file and match the in-memory result");
    let saved_nodes = saved.layer(CoreKind::WorldLand).unwrap().nodes.len();
    assert_eq!(saved_nodes, nodes_before + 1, "the edit behind the 10 reshapes was saved, not dropped");
    assert!(saved.layer(CoreKind::WorldLand).unwrap().nodes.iter().any(|n| n.name == "Behind reshapes"), "saved file holds the final edit");

    // N4: when a warning is already showing and a pending edit fails on rebase during
    // Save-then-close, the map stays open and the refusal explicitly says nothing was saved or
    // closed.
    {
        let m = Machine::new();
        let mut h = m.editor();
        new_world(&mut h);
        press(&mut h, Modifiers::NONE, Key::B);
        drag(&mut h, &wave([-180.0, -20.0], [180.0, 20.0], 20, 30.0), |_| false);
        until_committed(&mut h);
        save_as_in_maps(&m, &mut h, "fail-rebase.fmap");
        let (obj_id, stroke_id) = {
            let map = h.state().session().map().unwrap();
            let obj = map.objects().iter().find(|o| matches!(o.payload(), fantasymapcraft_doc::Payload::Painted { .. })).expect("painted land object");
            let stroke = match obj.payload() {
                fantasymapcraft_doc::Payload::Painted { painted, .. } => painted.entries[0].id().raw(),
                _ => panic!("expected painted land"),
            };
            (obj.id().raw(), stroke)
        };
        // Put a stale warning on screen first.
        h.state_mut().fill_polygon();
        assert!(said(&h).contains("at least 3 points"), "stale warning shown: {}", said(&h));
        // Queue a delete and a reshape of the same stroke: the reshape fails on rebase during settle.
        h.state_mut().run("stroke.delete", json!({ "object": obj_id, "stroke": stroke_id }));
        h.state_mut().run("stroke.reshape", json!({ "object": obj_id, "stroke": stroke_id, "offset": [2.0, 0.0] }));
        assert!(h.state().session().pending().count() >= 2, "delete and reshape are both pending before close");
        h.state_mut().close();
        h.state_mut().answer_close(fantasymapcraft_ui_egui::CloseChoice::Save);
        assert!(h.state().session().map().is_some(), "map stays open when a pending edit fails");
        assert!(said(&h).contains("The map was not saved or closed:"), "refusal shown despite prior warning: {}", said(&h));
        assert!(!said(&h).contains("at least 3 points"), "stale warning replaced by the refusal: {}", said(&h));
    }

    // If settling a pending edit hits a journal fault (in doubt), Save-then-close refuses to close
    // and keeps the map open instead of writing a partial file and deleting recovery.
    let mut refused = false;
    for step in 0..32u64 {
        let m = Machine::new();
        let mut h = m.editor();
        new_world(&mut h);
        save_as_in_maps(&m, &mut h, "doubt-close.fmap");
        h.state_mut().run("layer.add", json!({ "core": "world.land", "name": "Will fail" }));
        m.fs.inject(m.fs.ops() + step, Fault::SyncFails);
        h.state_mut().close();
        h.state_mut().answer_close(fantasymapcraft_ui_egui::CloseChoice::Save);
        if h.state().session().in_doubt().is_some() {
            assert!(h.state().session().map().is_some(), "map stays open when an edit is in doubt");
            assert!(said(&h).contains("The map was not saved or closed:"), "{}", said(&h));
            assert!(said(&h).contains("Not saved") || said(&h).contains("disk") || said(&h).contains("doubt"), "{}", said(&h));
            refused = true;
            break;
        }
    }
    assert!(refused, "an in-doubt edit during Save-then-close refused the close");
}

/// R2, N1, N5: Recovering a map with a sealed uncommitted stroke, saving the committed map, and
/// closing must still prompt, omit Save (focusing Cancel) while naming where to restore or discard
/// in All commands, never silently delete the waiting stroke, and say "The map was not closed:"
/// only once if a clean close is refused; only an explicit Don't save drops the waiting stroke.
#[test]
fn recover_save_and_close_keeps_waiting_recovered_strokes_until_discarded() {
    let m = Machine::new();
    {
        let mut h = m.editor();
        new_world(&mut h);
        save_as_in_maps(&m, &mut h, "base.fmap");
        press(&mut h, Modifiers::NONE, Key::B);
        drag(&mut h, &wave([-180.0, -20.0], [180.0, 20.0], 20, 30.0), |_| false);
        assert!(h.state().session().pending().next().is_some(), "stroke sealed and still pending at crash");
        assert!(h.state_mut().wait_for_disk(std::time::Duration::from_secs(10)), "the seal reached the disk");
        // Drop without settling: crash leaves a sealed uncommitted stroke in the recovery folder.
    }
    m.fs.reboot();

    let mut h = m.editor();
    assert!(asked(&h, "Recover a map?"), "recovery prompt shown");
    h.get_by_label_contains("Recover, map").click();
    h.run_steps(2);
    assert_eq!(h.state().session().recovered_strokes().len(), 1, "sealed stroke awaits Restore/Discard");

    // Save the committed map to a file, then click File › Close.
    m.answers.push("maps/recovered.fmap");
    press(&mut h, CMD, Key::S);
    written(&mut h);
    assert_ne!(h.state().save_text().0, "Saved", "map with waiting recovered strokes is not fully saved");
    click(&mut h, "File");
    click(&mut h, "Close");
    assert!(asked(&h, "Save changes?"), "closing with waiting recovered strokes prompts");
    // N5: Save is omitted (since it can never close while recovered strokes wait), Cancel is the
    // focused default, and the prompt tells the user where to act in All commands.
    assert!(h.query_by_label("Save").is_none(), "Save is not offered while recovered strokes wait");
    assert!(h.query_by_label_contains("All commands").is_some(), "prompt names All commands");
    assert!(h.query_by_label_contains("Restore stroke").is_some(), "prompt names Restore stroke");
    assert!(h.query_by_label_contains("Discard stroke").is_some(), "prompt names Discard stroke");
    assert!(h.query_by_label_contains("Recovered strokes").is_some(), "prompt names Recovered strokes");
    // Pressing Enter activates the default Cancel button without closing or dropping anything.
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(!asked(&h, "Save changes?"), "Enter cancelled the prompt");
    assert!(h.state().session().map().is_some(), "Cancel kept the map open");
    assert_eq!(h.state().session().recovered_strokes().len(), 1, "Cancel kept the waiting stroke");

    // Even if Save-then-close is invoked directly, it does not silently drop the waiting stroke,
    // keeps the map open, and says "The map was not closed:" only once (N1).
    click(&mut h, "File");
    click(&mut h, "Close");
    h.state_mut().answer_close(fantasymapcraft_ui_egui::CloseChoice::Save);
    assert!(h.state().session().map().is_some(), "map stays open while recovered strokes wait: {}", said(&h));
    assert_eq!(h.state().session().recovered_strokes().len(), 1, "waiting stroke was not deleted");
    assert_eq!(said(&h).matches("The map was not closed:").count(), 1, "refusal prefix appears once: {}", said(&h));

    // Rebooting still offers the map and its waiting stroke.
    drop(h);
    m.fs.reboot();
    let mut h = m.editor();
    assert!(asked(&h, "Recover a map?"), "recovery folder still holds the waiting stroke");
    h.get_by_label_contains("Recover, map").click();
    h.run_steps(2);
    assert_eq!(h.state().session().recovered_strokes().len(), 1);

    // Explicit Don't save drops it and clears the recovery folder.
    click(&mut h, "File");
    click(&mut h, "Close");
    click(&mut h, "Don't save");
    assert!(h.state().session().map().is_none(), "Don't save closed the map");
    drop(h);
    m.fs.reboot();
    let next = m.editor();
    assert!(!asked(&next, "Recover a map?"), "Don't save left nothing to recover");
}

/// R4: When reopening another file that shares the open map's MapId fails during attach after
/// closing the open map, the warning says plainly that the previously open map was closed and its
/// file is unchanged.
#[test]
fn same_map_id_open_attach_failure_says_the_previous_map_was_closed() {
    let mut checked = false;
    for step in 0..32u64 {
        let m = Machine::new();
        let mut h = m.editor();
        new_world(&mut h);
        save_as_in_maps(&m, &mut h, "a.fmap");
        fill_triangle_by_clicks(&mut h);
        h.run_steps(3);
        save_as_in_maps(&m, &mut h, "b.fmap");
        let b_bytes = m.disk.read("b.fmap").unwrap();

        m.fs.inject(m.fs.ops() + step, Fault::SyncFails);
        open(&m, &mut h, "maps/a.fmap");
        if h.state().session().map().is_none() {
            let msg = said(&h);
            assert!(msg.contains("was not opened"), "{msg}");
            assert!(msg.contains("closed") && msg.contains("maps/b.fmap") && msg.contains("unchanged"), "{msg}");
            assert_eq!(m.disk.read("b.fmap").as_deref(), Some(b_bytes.as_slice()), "B's file is unchanged");
            checked = true;
            break;
        }
    }
    assert!(checked, "injected an attach failure on same-MapId open after closing the open map");
}

/// R7: An untouched blank new map (no committed change since it was made) says "Not saved" rather
/// than "Edited, not saved" and closes without asking; once edited, or for a Start-made map with
/// generated land, it says "Edited, not saved" and asks on Close.
#[test]
fn untouched_blank_new_map_says_not_saved_and_closes_without_asking() {
    let m = Machine::new();
    let mut h = m.editor();

    // 1. Blank Battle map (no setup steps after map.new): untouched.
    let battle = h.state().start_recipe(fantasymapcraft_doc::MapKind::Battle);
    h.state_mut().start_map(battle);
    h.run_steps(2);
    assert_eq!(h.state().save_text(), ("Not saved".to_owned(), false));
    click(&mut h, "File");
    click(&mut h, "Close");
    assert!(!asked(&h, "Save changes?"), "untouched blank map closes without asking");
    assert!(h.state().session().map().is_none(), "returned to start screen");

    // 2. Blank World map via StartRecipe::empty: once edited, says "Edited, not saved" and prompts.
    h.state_mut().start_map(fantasymapcraft_ui_egui::StartRecipe::empty(fantasymapcraft_doc::MapKind::World, None));
    h.run_steps(2);
    assert_eq!(h.state().save_text(), ("Not saved".to_owned(), false));
    h.state_mut().run("layer.add", json!({ "core": "world.land", "name": "First edit" }));
    h.run_steps(3);
    assert_eq!(h.state().save_text(), ("Edited, not saved".to_owned(), false));
    click(&mut h, "File");
    click(&mut h, "Close");
    assert!(asked(&h, "Save changes?"), "edited map prompts on Close");
    click(&mut h, "Don't save");
    assert!(h.state().session().map().is_none());

    // 3. Start-made World map with generated land counts as edited: says "Edited, not saved" and prompts.
    let mut recipe = h.state().start_recipe(fantasymapcraft_doc::MapKind::World);
    if let fantasymapcraft_ui_egui::StartLand::Generated(g) = &mut recipe.land {
        g.detail = 2;
    }
    h.state_mut().start_map(recipe);
    super::set_up(&mut h);
    assert_eq!(h.state().save_text(), ("Edited, not saved".to_owned(), false));
    click(&mut h, "File");
    click(&mut h, "Close");
    assert!(asked(&h, "Save changes?"), "Start-made map with generated land prompts on Close");
    click(&mut h, "Don't save");
    assert!(h.state().session().map().is_none());
}

/// The packs the editor loads without the one a new World map has its symbols from, and with it.
fn packs_without_and_with(h: &Harness<'_, Editor>) -> [Vec<std::sync::Arc<fantasymapcraft_pack::Pack>>; 2] {
    let all = h.state().session().packs().to_vec();
    let less = all.iter().filter(|p| p.manifest().id.as_str() != "world-parchment").cloned().collect::<Vec<_>>();
    assert!(less.len() < all.len());
    [less, all]
}

/// Packs that come and go edit nothing (D328): an untouched new map stays untouched, a saved one saved, and one whose write ends after
/// they changed is saved too; each closes without a question. An edit after them counts as any.
#[test]
fn packs_that_come_and_go_leave_a_saved_map_saved() {
    let m = Machine::new();
    let mut h = m.editor();
    let come_and_go = |h: &mut Harness<'_, Editor>, state: &str| {
        for packs in packs_without_and_with(h) {
            let view = h.state().session().committed_view();
            h.state_mut().set_packs(packs).unwrap();
            assert_ne!(h.state().session().committed_view(), view, "drawn anew");
            h.run_steps(2);
            assert_eq!(h.state().save_text(), (state.to_owned(), false));
        }
    };
    h.state_mut().start_map(fantasymapcraft_ui_egui::StartRecipe::empty(fantasymapcraft_doc::MapKind::World, None));
    h.run_steps(2);
    come_and_go(&mut h, "Not saved");
    assert!(!h.state().has_unsaved_edits(), "untouched");
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    save_as_in_maps(&m, &mut h, "packs.fmap");
    let bytes = m.disk.read("packs.fmap").unwrap();
    come_and_go(&mut h, "Saved");
    assert!(!h.state().has_unsaved_edits());
    assert!(m.disk.read("packs.fmap").unwrap() == bytes, "nothing written");

    // A write that is out while they change.
    h.state_mut().run("layer.add", json!({ "core": "world.land", "name": "Later" }));
    until_committed(&mut h);
    m.disk.gate.arm();
    press(&mut h, CMD, Key::S);
    assert!(m.disk.gate.wait_held(), "the write is in flight");
    come_and_go(&mut h, "Saving…");
    m.disk.gate.release();
    written(&mut h);
    assert_eq!(h.state().save_text(), ("Saved".to_owned(), false), "it wrote the map as it is");
    h.state_mut().run("layer.add", json!({ "core": "world.land", "name": "Last" }));
    until_committed(&mut h);
    assert_eq!(h.state().save_text(), ("Edited, not saved".to_owned(), false));
    ctrl_s(&mut h);
    come_and_go(&mut h, "Saved");
    click(&mut h, "File");
    click(&mut h, "Close");
    assert!(!asked(&h, "Save changes?"), "a saved map closes without asking");
}

// ---- a map a later or an older version of the program made (D303, D304) -----------------------

/// Puts `bytes` in the maps folder as `name`.
fn plant(m: &Machine, name: &str, bytes: &[u8]) {
    m.fs.plant("maps", &Name::new(name).unwrap(), bytes);
}

/// A map that only a later program reads is not opened, which is said with what it uses and what to do; what was open stays, and
/// nothing goes over its file, by any way of saving.
#[test]
fn a_later_programs_map_is_not_opened_and_never_written_over() {
    use fantasymapcraft_testkit::newer;
    let next = "Update the program to open it. The file has not been changed.".to_owned();
    for (name, says) in [("uses.fmap", newer::says_of("uses")), ("next.fmap", next)] {
        let m = Machine::new();
        closed_map(&m, "mine.fmap");
        let mine = m.disk.read("mine.fmap").unwrap();
        let later = if name == "uses.fmap" { newer::file(&mine) } else { newer::next_version(&mine) }.unwrap();
        plant(&m, name, &later);
        let mut h = m.editor();
        open(&m, &mut h, &format!("maps/{name}"));
        assert!(h.state().session().map().is_none() && said(&h).contains(&says), "{}", said(&h));
        assert!(h.query_all_by_label_contains(&says).count() > 0, "in the main area too");
        new_world(&mut h);
        let shown = hash(&h);
        // Save as, with the name whole or completed and Replace answered.
        let stem = name.trim_end_matches(".fmap");
        for typed in [name, stem] {
            save_as_in_maps(&m, &mut h, typed);
            if typed == stem {
                click(&mut h, "Replace");
            }
            h.run_steps(2);
            let told = h.get_by(|n| n.role() == egui::accesskit::Role::AlertDialog).accesskit_node().description().unwrap_or_default().to_owned();
            assert!(asked(&h, NOT_SAVED) && told.contains(&format!("“{stem}” was made with a newer FantasyMapCraft (")), "{told}");
            assert!(told.contains("Your edits are safe.") && told.contains("It was left as it is."), "{told}");
            press(&mut h, Modifiers::NONE, Key::Escape);
            h.run_steps(2);
            assert_eq!((h.state().path(), m.disk.read(name).unwrap()), (None, later.clone()));
        }
        // Nor is the open map let go for it.
        open(&m, &mut h, &format!("maps/{name}"));
        click(&mut h, "Don't save");
        h.run_steps(2);
        assert_eq!((h.state().path(), hash(&h)), (None, shown), "{}", said(&h));
        assert_eq!(m.disk.read(name).unwrap(), later);
    }
}

/// The heading of the question about a newer program's file.
const NOT_SAVED: &str = "Your map is not saved yet";

/// A save that a newer program's file stops leads to another name at once, by Enter, and so does one a close asked for, which then
/// goes on; the map's own file, made anew by a newer program meanwhile, asks too.
#[test]
fn a_save_a_newer_programs_file_stops_goes_on_under_another_name() {
    use fantasymapcraft_testkit::newer;
    for (own, close) in [(false, false), (true, false), (false, true), (true, true)] {
        let m = Machine::new();
        closed_map(&m, "theirs.fmap");
        let later = newer::file(&m.disk.read("theirs.fmap").unwrap()).unwrap();
        let mut h = m.editor();
        if own {
            open(&m, &mut h, "maps/theirs.fmap");
        } else {
            new_world(&mut h);
        }
        plant(&m, "theirs.fmap", &later);
        fill_triangle_by_clicks(&mut h);
        until_committed(&mut h);
        let ours = hash(&h);
        if !own {
            m.answers.push("maps/theirs.fmap");
        }
        if close {
            h.state_mut().close();
            h.run_steps(2);
            click(&mut h, "Save");
        } else {
            press(&mut h, CMD, Key::S);
        }
        written(&mut h);
        h.run_steps(2);
        assert!(asked(&h, NOT_SAVED), "own {own}, close {close}: {}", said(&h));
        let way = h.get_by_label("Save under another name…");
        assert!(way.is_focused());
        assert_eq!(way.accesskit_node().description().unwrap_or_default().contains("Then the map closes."), close);
        m.answers.push("maps/mine.fmap");
        press(&mut h, Modifiers::NONE, Key::Enter);
        written(&mut h);
        h.run_steps(2);
        assert_eq!((file_hash(&m, "mine.fmap"), m.disk.read("theirs.fmap").unwrap()), (ours, later), "own {own}, close {close}: {}", said(&h));
        assert_eq!(h.state().session().map().is_none(), close, "{}", said(&h));
    }
}

/// A file that another program puts at the new name while the map is being written there stays, and the save asks for another.
#[test]
fn a_save_that_meets_a_file_put_there_meanwhile_asks_for_another_name() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let fs = m.fs.clone();
    m.disk.gate.on_next_write(move || fs.plant("maps", &Name::new("mine.fmap").unwrap(), b"theirs"));
    save_as_in_maps(&m, &mut h, "mine.fmap");
    h.run_steps(2);
    assert!(asked(&h, NOT_SAVED), "{}", said(&h));
    let told = h.get_by(|n| n.role() == egui::accesskit::Role::AlertDialog).accesskit_node().description().unwrap_or_default().to_owned();
    assert!(told.contains("Another program put a file at “mine” at the same moment."), "{told}");
    m.answers.push("maps/mine too.fmap");
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(2);
    assert_eq!((file_hash(&m, "mine too.fmap"), m.disk.read("mine.fmap").unwrap()), (hash(&h), b"theirs".to_vec()), "{}", said(&h));
}

/// On a drive with no safe step for a new name a map is saved all the same; a save that fails there says that it left an empty file,
/// and the next one goes over that.
#[test]
fn a_save_to_a_drive_with_no_safe_step_says_what_it_leaves_when_it_fails() {
    use fantasymapcraft_testkit::memfs::Fault;
    let m = Machine::new();
    m.disk.bare.store(true, Ordering::SeqCst);
    let mut h = m.editor();
    new_world(&mut h);
    m.fs.inject(m.fs.ops(), Fault::RenameFails);
    save_as_in_maps(&m, &mut h, "mine.fmap");
    assert!(said(&h).contains("an empty file of that name is left there"), "{}", said(&h));
    assert_eq!((m.disk.read("mine.fmap").unwrap(), m.fs.dir("maps").list().unwrap().len()), (Vec::new(), 1));
    for name in ["mine.fmap", "other.fmap"] {
        save_as_in_maps(&m, &mut h, name);
        assert_eq!(file_hash(&m, name), hash(&h), "{}", said(&h));
    }
}

/// What an interrupted save may leave under its name on some drives, an empty file, is told as that and not as a broken map, and
/// the map can be saved there after all.
#[test]
fn an_empty_map_file_is_told_as_an_interrupted_save_and_can_be_saved_to() {
    let m = Machine::new();
    plant(&m, "mine.fmap", b"");
    let mut h = m.editor();
    open(&m, &mut h, "maps/mine.fmap");
    assert_eq!(said(&h), "“mine” was not opened. The file is empty: there is no map in it. Try another copy of it.");
    new_world(&mut h);
    save_as_in_maps(&m, &mut h, "mine.fmap");
    h.run_steps(2);
    assert_eq!(file_hash(&m, "mine.fmap"), hash(&h), "{}", said(&h));
}

/// The heading of the question about a map made with an older version.
const OLDER: &str = "This map was made with an older version";

/// An editor with the map of `isles.fmap`, which an older version saved, open and edited; and that file's bytes.
fn older_edited(m: &Machine) -> (Harness<'static, Editor>, Vec<u8>) {
    closed_map(m, "isles.fmap");
    let older = fantasymapcraft_testkit::newer::older(&m.disk.read("isles.fmap").unwrap()).unwrap();
    edited_from(m, older)
}

/// [`older_edited`], of the bytes `older`.
fn edited_from(m: &Machine, older: Vec<u8>) -> (Harness<'static, Editor>, Vec<u8>) {
    plant(m, "isles.fmap", &older);
    let mut h = m.editor();
    open(m, &mut h, "maps/isles.fmap");
    assert_eq!((h.state().path(), m.disk.read("isles.fmap").unwrap()), (Some("maps/isles.fmap"), older.clone()), "{}", said(&h));
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    (h, older)
}

/// D304: an older version's map opens and is edited as any, and its file is as it was; Save asks once, and Enter saves to a new
/// file beside it, whose name is free. The map is that file from then on, in the title, the recent maps and later saves.
#[test]
fn an_older_versions_map_is_saved_to_a_new_file_and_its_own_stays() {
    let mut m = Machine::new();
    m.recent = true;
    let (mut h, older) = older_edited(&m);
    // A name that is taken is not offered.
    plant(&m, "isles (updated).fmap", b"somebody's");
    ctrl_s(&mut h);
    assert!(asked(&h, OLDER), "{}", said(&h));
    assert!(h.query_by_label_contains("“isles (updated 2)”").is_some());
    press(&mut h, Modifiers::NONE, Key::Escape);
    h.run_steps(2);
    assert_eq!((m.disk.read("isles.fmap").unwrap(), h.state().save_text().0.as_str()), (older.clone(), "Edited, not saved"));
    assert_eq!(h.state().path(), Some("maps/isles.fmap"));

    ctrl_s(&mut h);
    assert!(h.get_by_label("Save as a new file").is_focused(), "what Enter does");
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(2);
    // The new file's path is joined by the system's own separator.
    let path = h.state().path().map(|p| p.replace('\\', "/"));
    assert_eq!((path.as_deref(), h.state().save_text().0.as_str()), (Some("maps/isles (updated 2).fmap"), "Saved"), "{}", said(&h));
    assert_eq!(said(&h), "Saved as “isles (updated 2)”. Your old file “isles” is unchanged.");
    assert_eq!(file_hash(&m, "isles (updated 2).fmap"), hash(&h));
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    ctrl_s(&mut h);
    assert!(!asked(&h, OLDER), "asked once");
    assert_eq!(file_hash(&m, "isles (updated 2).fmap"), hash(&h));
    assert_eq!((m.disk.read("isles.fmap").unwrap(), m.disk.read("isles (updated).fmap").unwrap()), (older, b"somebody's".to_vec()));
    let newest = crate::start::recent_entries(&m)[0]["path"].as_str().unwrap().to_owned();
    assert!(newest.ends_with("isles (updated 2).fmap"), "{newest}");
}

/// What older versions cannot open comes with the first wood. A map that this version saved last takes it without a question; one that a version
/// without it did is asked about, and left as it was, byte for byte, when the answer is no.
#[test]
fn a_wood_is_asked_about_only_in_a_map_that_an_older_version_saved() {
    // What the drafts brought, the first release of the final version has: nothing of it is asked about any more then.
    let draft = fantasymapcraft_format::bundle::DRAFT;
    for (version, asks) in [("0.1.0", draft), ("0.1.1", draft), ("0.1.2", false)] {
        let m = Machine::new();
        closed_map(&m, "isles.fmap");
        let file = fantasymapcraft_testkit::newer::saved_by(&m.disk.read("isles.fmap").unwrap(), &format!("fantasymapcraft/{version}")).unwrap();
        plant(&m, "isles.fmap", &file);
        let mut h = m.editor();
        open(&m, &mut h, "maps/isles.fmap");
        let wood = serde_json::json!({"polygon": [[[-300, -300], [300, -300], [300, 300], [-300, 300]]], "mix": [{"slot": "tree.conifer"}], "avoid": []});
        h.state_mut().run("scatter.fill", wood);
        until_committed(&mut h);
        ctrl_s(&mut h);
        let question =
            |h: &Harness<'_, Editor>| h.query_by_label_contains("uses trees and mountains set close to roads and water, which older versions").is_some();
        assert_eq!(question(&h), asks, "{version}: {}", said(&h));
        if asks {
            press(&mut h, Modifiers::NONE, Key::Escape);
            h.run_steps(2);
            assert_eq!(m.disk.read("isles.fmap").unwrap(), file, "{version}: as it was");
        } else {
            assert_eq!(file_hash(&m, "isles.fmap"), hash(&h), "{}", said(&h));
        }
    }
}

/// A Battle map of before keeps its rocks as they are drawn there, so painting more on it brings nothing into it that is asked about on Save. One
/// made now has rocks with height, which only versions since open, and asks nothing either: it was never another's.
#[test]
fn rock_on_a_battle_map_of_before_keeps_it_open_to_older_versions() {
    for before in [true, false] {
        let m = Machine::new();
        let mut h = m.editor();
        h.state_mut().run("map.new", serde_json::json!({ "kind": "battle" }));
        until_committed(&mut h);
        let map = h.state().session().map().unwrap().clone();
        assert!(map.settings().raised_rocks);
        if before {
            let map = map.with_settings(fantasymapcraft_doc::MapSettings { raised_rocks: false, ..map.settings().clone() }).unwrap();
            crate::open_map(&m, &mut h, map, "cave.fmap");
            let file = fantasymapcraft_testkit::newer::saved_by(&m.disk.read("cave.fmap").unwrap(), "fantasymapcraft/0.1.2").unwrap();
            assert!(h.state_mut().request_quit(), "{}", said(&h));
            plant(&m, "cave.fmap", &file);
            h = m.editor();
            open(&m, &mut h, "maps/cave.fmap");
        } else {
            save_as_in_maps(&m, &mut h, "cave.fmap");
        }
        let samples = serde_json::json!([{ "t_ms": 0.0, "x": 0, "y": 0 }]);
        h.state_mut().run("surface.paint", serde_json::json!({ "kind": "rock", "radius": 90, "device": "synthetic", "samples": samples }));
        until_committed(&mut h);
        ctrl_s(&mut h);
        assert_eq!(file_hash(&m, "cave.fmap"), hash(&h), "before: {before}: {}", said(&h));
        let needs = fantasymapcraft_format::needed(h.state().session().map().unwrap()).map(|(names, _)| names);
        assert_eq!(needs.as_deref(), (!before && fantasymapcraft_format::bundle::DRAFT).then_some("rocks with tops"));
    }
}

/// #175: opening a draft's map in which a drawn layer lay between two of a group's says that they were put together.
#[test]
fn a_drafts_group_that_lay_apart_is_told_of_when_its_map_opens() {
    use fantasymapcraft_doc::{Bookkeeping, CoreKind::WorldLand};
    use fantasymapcraft_format::{BundleLimits, bundle};
    let m = Machine::new();
    closed_map(&m, "isles.fmap");
    let (limits, mut bk) = (BundleLimits::default(), Bookkeeping::default());
    let read = bundle::read(&m.disk.read("isles.fmap").unwrap(), &limits, fantasymapcraft_format::Build::CURRENT, &mut bk).unwrap();
    let (mut map, group) = read.map.with_new_node(WorldLand, None, "Isles", true, &mut bk).unwrap();
    for (name, parent) in [("North", Some(group)), ("South", Some(group)), ("Shoals", None)] {
        let (next, layer) = map.with_new_node(WorldLand, parent, name, false, &mut bk).unwrap();
        let mark = fantasymapcraft_brush_model::Painted { base: None, entries: Vec::new(), outline: Default::default() };
        let mark = fantasymapcraft_doc::Payload::Painted { kind: fantasymapcraft_doc::PaintedKind::MarkGroup, painted: mark };
        map = next.with_new_object(WorldLand, Some(layer), fantasymapcraft_doc::ObjectContent::new("Marks", mark), &mut bk).unwrap().0;
    }
    let whole = bundle::write(&map, &bk, read.floors.seq_high_water, &read.stamp, &limits, fantasymapcraft_format::Build::CURRENT).unwrap();
    plant(&m, "isles.fmap", &fantasymapcraft_testkit::newer::with_order(&whole, "world.land", &[0, 1, 2, 4, 3]).unwrap());
    let mut h = m.editor();
    open(&m, &mut h, "maps/isles.fmap");
    let words = said(&h);
    assert!(words.starts_with("Opened ") && words.contains("the group “Isles” lay apart"), "{words}");
}

/// A map of the same version but with the type maps had before is one such: it opens, and is replaced only when that is chosen.
#[test]
fn a_map_with_the_former_type_is_asked_about_as_any_older_one() {
    let m = Machine::new();
    closed_map(&m, "isles.fmap");
    let former = fantasymapcraft_testkit::newer::former_type(&m.disk.read("isles.fmap").unwrap()).unwrap();
    let (mut h, former) = edited_from(&m, former);
    ctrl_s(&mut h);
    assert!(asked(&h, OLDER), "{}", said(&h));
    click(&mut h, "Save as a new file");
    written(&mut h);
    h.run_steps(2);
    assert_eq!((m.disk.read("isles.fmap").unwrap(), file_hash(&m, "isles (updated).fmap")), (former, hash(&h)), "{}", said(&h));
}

/// Replaced only when that is chosen, and only what was asked about: a file that changed meanwhile is asked about anew. After
/// that it is this version's file, and saved to without a question.
#[test]
fn an_older_versions_file_is_replaced_only_when_that_is_chosen() {
    let m = Machine::new();
    let (mut h, _) = older_edited(&m);
    ctrl_s(&mut h);
    click(&mut h, "Replace the old file");
    written(&mut h);
    h.run_steps(2);
    assert_eq!((h.state().path(), h.state().save_text().0.as_str()), (Some("maps/isles.fmap"), "Saved"), "{}", said(&h));
    assert_eq!(file_hash(&m, "isles.fmap"), hash(&h));
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    ctrl_s(&mut h);
    assert!(!asked(&h, OLDER));
    assert_eq!(file_hash(&m, "isles.fmap"), hash(&h));

    // Save as to another map's older file: the same question, about that one.
    let m = Machine::new();
    closed_map(&m, "other.fmap");
    let other = fantasymapcraft_testkit::newer::older(&m.disk.read("other.fmap").unwrap()).unwrap();
    plant(&m, "other.fmap", &other);
    let mut h = m.editor();
    new_world(&mut h);
    save_as_in_maps(&m, &mut h, "other.fmap");
    h.run_steps(2);
    // By its name, that it is another map's; and no name that says the open map is an update of it.
    assert!(asked(&h, "“other” is another map"), "{}", said(&h));
    let does = |h: &Harness<'_, Editor>, way: &str| h.get_by_label(way).accesskit_node().description().unwrap_or_default().to_owned();
    assert!(does(&h, "Replace other").contains("“other” is gone then") && does(&h, "Save as a new file").contains("“other 2”"));
    assert_eq!(m.disk.read("other.fmap").unwrap(), other);
    // Another program's in its place meanwhile: still an older one, but not the one agreed to.
    let title = |bytes: &[u8]| file_map(bytes).meta().title.clone();
    let changed = {
        let mut s = Session::from_bundle(&other, None, &BundleLimits::default()).unwrap();
        let files = fantasymapcraft_engine::Authority::without_files(fantasymapcraft_engine::Caller::Cli);
        let (cancel, none) = (fantasymapcraft_derive::CancelToken::new(), fantasymapcraft_derive::NoProgress);
        fantasymapcraft_tools::registry().unwrap().invoke(&mut s, "map.set_title", json!({ "title": "Theirs" }), &files, &cancel, &none).unwrap();
        fantasymapcraft_testkit::newer::older(&fantasymapcraft_testkit::golden::saved(&mut s).unwrap()).unwrap()
    };
    plant(&m, "other.fmap", &changed);
    click(&mut h, "Replace other");
    h.run_steps(2);
    assert!(asked(&h, "“other” is another map"), "{}", said(&h));
    assert_eq!(title(&m.disk.read("other.fmap").unwrap()), "Theirs");
    click(&mut h, "Replace other");
    h.run_steps(2);
    assert_eq!((h.state().path(), file_hash(&m, "other.fmap")), (Some("maps/other.fmap"), hash(&h)), "{}", said(&h));
}

/// That an older file may be replaced is said of that file, for one save. Two copies of it, and a disk that is full: the save that
/// fails uses it up, so neither trying again nor saving over the other copy goes ahead unasked.
#[test]
fn an_agreement_to_replace_an_older_file_is_for_that_file_and_one_save() {
    const THAT: &str = "That file was made with an older version";
    let m = Machine::new();
    let (mut h, older) = older_edited(&m);
    plant(&m, "backup.fmap", &older);
    let both = |m: &Machine| (m.disk.read("isles.fmap").unwrap(), m.disk.read("backup.fmap").unwrap());
    let fail = |h: &mut Harness<'_, Editor>| {
        ctrl_s(h);
        assert!(asked(h, OLDER), "{}", said(h));
        m.fs.inject(m.fs.ops(), Fault::DiskFull);
        click(h, "Replace the old file");
        written(h);
        h.run_steps(2);
        assert!(said(h).contains("the disk is full"), "{}", said(h));
        assert_eq!(both(&m), (older.clone(), older.clone()));
    };
    fail(&mut h);
    save_as_in_maps(&m, &mut h, "backup.fmap");
    h.run_steps(2);
    assert!(asked(&h, THAT), "the other copy: {}", said(&h));
    press(&mut h, Modifiers::NONE, Key::Escape);
    h.run_steps(2);
    fail(&mut h);
    click(&mut h, "Retry");
    written(&mut h);
    h.run_steps(2);
    assert!(asked(&h, OLDER), "again: {}", said(&h));
    assert_eq!(both(&m), (older.clone(), older.clone()));
    click(&mut h, "Replace the old file");
    written(&mut h);
    h.run_steps(2);
    assert_eq!((file_hash(&m, "isles.fmap"), m.disk.read("backup.fmap").unwrap()), (hash(&h), older), "{}", said(&h));
}

/// Saving at a close, and so at a quit, asks as well; Escape goes back to the close's own question, and either way on closes.
#[test]
fn a_close_asks_about_an_older_versions_file_and_goes_on() {
    for (way, quit) in [("Save as a new file", false), ("Save as a new file", true), ("Replace the old file", true)] {
        let m = Machine::new();
        let (mut h, older) = older_edited(&m);
        let ours = hash(&h);
        if quit {
            assert!(!h.state_mut().request_quit())
        } else {
            h.state_mut().close()
        }
        h.run_steps(2);
        click(&mut h, "Save");
        assert!(asked(&h, OLDER), "{}", said(&h));
        press(&mut h, Modifiers::NONE, Key::Escape);
        h.run_steps(2);
        assert!(h.query_by_label("Don't save").is_some() && m.disk.read("isles.fmap").unwrap() == older);
        click(&mut h, "Save");
        click(&mut h, way);
        h.run_steps(2);
        assert!(h.state().session().map().is_none(), "{way}: {}", said(&h));
        let new = m.disk.read("isles (updated).fmap");
        if way == "Replace the old file" {
            assert_eq!((file_hash(&m, "isles.fmap"), new), (ours, None));
        } else {
            assert_eq!((m.disk.read("isles.fmap").unwrap(), file_map(&new.unwrap()).semantic_hash()), (older, ours));
        }
    }
}

/// A disk that fails while either is written, at whatever step: the older file is whole, or, replaced as was agreed, the new one
/// is, and the edits are open still.
#[test]
fn an_older_versions_file_is_whole_whatever_the_disk_does() {
    let mut failed = 0;
    for way in ["Save as a new file", "Replace the old file"] {
        for fault in [Fault::DiskFull, Fault::SyncFails, Fault::RenameFails] {
            for step in 0..14 {
                let m = Machine::new();
                let (mut h, older) = older_edited(&m);
                let ours = hash(&h);
                ctrl_s(&mut h);
                m.fs.inject(m.fs.ops() + step, fault.clone());
                click(&mut h, way);
                written(&mut h);
                h.run_steps(2);
                let own = m.disk.read("isles.fmap").unwrap();
                let case = format!("{way}, {fault:?} at {step}: {}", said(&h));
                assert_eq!(hash(&h), ours, "{case}");
                if way == "Save as a new file" {
                    assert_eq!(own, older, "{case}");
                } else {
                    assert!(own == older || file_map(&own).semantic_hash() == ours, "{case}");
                }
                failed += u32::from(h.state().save_text().0 != "Saved");
            }
        }
    }
    assert!(failed > 6, "{failed}");
}

/// Killed after an older version's map was edited, its file is as it was and the edits are recovered; saving them to the old file
/// asks as well.
#[test]
fn an_older_versions_map_recovered_after_a_crash_asks_before_it_goes_over_the_old_file() {
    let m = Machine::new();
    let (h, older) = older_edited(&m);
    let ours = hash(&h);
    drop(h);
    m.fs.reboot();
    assert_eq!(m.disk.read("isles.fmap").unwrap(), older);
    let mut h = m.editor();
    h.get_by_label_contains("Recover, map").click();
    h.run_steps(2);
    assert_eq!(hash(&h), ours, "{}", said(&h));
    save_as_in_maps(&m, &mut h, "isles.fmap");
    h.run_steps(2);
    assert!(asked(&h, "That file was made with an older version"), "{}", said(&h));
    click(&mut h, "Save as a new file");
    h.run_steps(2);
    assert_eq!((m.disk.read("isles.fmap").unwrap(), file_hash(&m, "isles (updated).fmap")), (older, ours), "{}", said(&h));
}

/// The question is an alert dialog with its title and text, each way on says what it does, and Tab stays in it.
#[test]
fn the_question_about_an_older_file_is_told_whole_and_keeps_the_keyboard() {
    let m = Machine::new();
    let (mut h, _) = older_edited(&m);
    ctrl_s(&mut h);
    {
        let dialog = h.get_by(|n| n.role() == egui::accesskit::Role::AlertDialog);
        let node = dialog.accesskit_node();
        assert_eq!(node.label().as_deref(), Some(OLDER));
        assert!(node.description().is_some_and(|d| d.contains("“isles” comes from an older") && d.contains("Your edits are safe.")));
    }
    let ways = ["Save as a new file", "Replace the old file", "Cancel"];
    for way in ways {
        let does = h.get_by_label(way).accesskit_node().description().unwrap_or_default().to_owned();
        assert!(!does.is_empty() && h.query_by_label(&does).is_some(), "{way} says what it does, to be read: {does}");
    }
    let mut met = std::collections::BTreeSet::new();
    for _ in 0..2 * ways.len() {
        let on = h.query_by(|n| n.is_focused()).and_then(|n| n.accesskit_node().label()).unwrap_or_default();
        assert!(ways.contains(&on.as_str()), "the keyboard left the question: {on}");
        met.insert(on);
        press(&mut h, Modifiers::NONE, Key::Tab);
        h.run_steps(2);
    }
    assert_eq!(met.len(), ways.len(), "{met:?}");
}

// ---- names typed without their ending (#667) --------------------------------------------------

/// #667: a map saved under a name without `.fmap` gets it, so Your maps lists it; when that names
/// a file already there (another map's or its own), the system's dialog asked about the other
/// name, so nothing is written until the editor has asked.
#[test]
fn a_map_name_without_its_ending_gets_it_and_a_taken_one_is_asked_about() {
    let m = Machine::new();
    closed_map(&m, "taken.fmap");
    let taken = m.disk.read("taken.fmap").unwrap();
    let mut h = m.editor();
    new_world(&mut h);
    save_as_in_maps(&m, &mut h, "harbour.v2");
    assert_eq!(h.state().path(), Some("maps/harbour.v2.fmap"), "{}", said(&h));
    assert_eq!(m.disk.maps().len(), 2, "one file was written, with the ending: {:?}", m.disk.maps());

    save_as_in_maps(&m, &mut h, "taken");
    click(&mut h, "Cancel");
    assert_eq!(m.disk.read("taken.fmap").unwrap(), taken, "left as it was");
    assert_eq!(h.state().path(), Some("maps/harbour.v2.fmap"), "and the map keeps its file");

    save_as_in_maps(&m, &mut h, "taken");
    click(&mut h, "Replace");
    assert_eq!(h.state().path(), Some("maps/taken.fmap"), "{}", said(&h));
    assert_eq!(file_hash(&m, "taken.fmap"), hash(&h));

    // Its own file now, changed since: asked as well.
    let own = m.disk.read("taken.fmap").unwrap();
    h.state_mut().run("layer.add", json!({ "core": "world.land", "name": "Extra" }));
    until_committed(&mut h);
    save_as_in_maps(&m, &mut h, "taken");
    assert!(h.query_by_label("Replace").is_some());
    assert_eq!(m.disk.read("taken.fmap").unwrap(), own);
}

/// #667: the same for the Save that closing asks for: Cancel goes back to what to do with the
/// edits, and Replace saves there and goes on closing.
#[test]
fn a_taken_name_at_a_close_is_asked_about_and_the_close_goes_on() {
    let m = Machine::new();
    closed_map(&m, "taken.fmap");
    let taken = m.disk.read("taken.fmap").unwrap();
    let mut h = m.editor();
    new_world(&mut h);
    let id = map_id(&h);
    click(&mut h, "File");
    click(&mut h, "Close");
    m.answers.push("maps/taken");
    click(&mut h, "Save");
    click(&mut h, "Cancel");
    assert!(asked(&h, "Save changes?"), "{}", said(&h));
    assert_eq!(m.disk.read("taken.fmap").unwrap(), taken);

    m.answers.push("maps/taken");
    click(&mut h, "Save");
    click(&mut h, "Replace");
    assert!(h.state().session().map().is_none(), "closed: {}", said(&h));
    assert_eq!(file_map(&m.disk.read("taken.fmap").unwrap()).meta().id, id);
}

/// A map's file opened while edits of an earlier session wait in its recovery folder, as after every page of a browser that
/// was closed with the map open: the editor offers those, and the file is left as it is.
#[test]
fn a_file_whose_map_has_edits_from_before_offers_them() {
    let m = Machine::new();
    let edited = {
        let mut h = m.editor();
        new_world(&mut h);
        save_as_in_maps(&m, &mut h, "world.fmap");
        fill_triangle_by_clicks(&mut h);
        until_committed(&mut h);
        hash(&h)
    };
    m.fs.reboot();
    let mut h = m.editor();
    click(&mut h, "Later");
    h.state_mut().open_path("maps/world.fmap");
    h.run_steps(2);
    assert!(h.state().session().map().is_none(), "{}", said(&h));
    h.get_by_label_contains("Recover, map").click();
    h.run_steps(2);
    assert_eq!(hash(&h), edited, "{}", said(&h));
}

/// A browser whose storage is full: the work goes on, and the editor says, and goes on showing, that edits are no longer kept.
#[test]
fn a_page_that_can_keep_no_more_goes_on_and_says_so() {
    let mut m = Machine::new();
    let page = fantasymapcraft_platform::kept::PageFolders::new(Vec::new(), Arc::new(|_: &[_]| {}));
    m.page = Some(page.clone());
    let mut h = m.editor();
    new_world(&mut h);
    assert!(!h.state().save_text().1, "{:?}", h.state().save_text());
    page.stop(IoRefusal::new(RefusalKind::StorageFull, "the browser's storage is full"));
    h.run_steps(2);
    assert!(said(&h).contains("no longer kept"), "{}", said(&h));
    let before = hash(&h);
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    assert_ne!(hash(&h), before, "{}", said(&h));
    assert!(h.state().save_text().1, "{:?}", h.state().save_text());
}

/// N-S-35: what was copied from a map is still there to paste when that map is opened again, beside where it was, and also when
/// the original has gone since.
#[test]
fn a_copy_is_pasted_after_its_map_was_opened_again() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let p = [-200.0, -400.0];
    let a = crate::place_at(&mut h, p[0], p[1], "Ash Fell");
    save_as_in_maps(&m, &mut h, "fells.fmap");
    let path = h.state().path().unwrap().to_owned();
    crate::until_index(&mut h);
    crate::click_map(&mut h, p, Modifiers::NONE);
    press(&mut h, CMD, Key::C);
    let was = crate::anchor(h.state(), a);
    h.state_mut().run("object.delete", serde_json::json!({"ids":[a.raw()]}));
    crate::until_committed(&mut h);
    ctrl_s(&mut h);
    click(&mut h, "File");
    click(&mut h, "Close");
    h.run_steps(2);
    assert!(h.state().session().map().is_none(), "{}", said(&h));
    open(&m, &mut h, &path);
    crate::until_index(&mut h);
    assert!(h.state().session().map().unwrap().object(a).is_none(), "{}", said(&h));
    press(&mut h, CMD, Key::V);
    crate::until_committed(&mut h);
    let [copy] = crate::selected(&h)[..] else { panic!("the copy is selected: {}", said(&h)) };
    let now = crate::anchor(h.state(), copy);
    assert!(now.0 > was.0 && now.1 > was.1, "beside where it was: {was:?}, {now:?}");
    assert!(said(&h).starts_with("Pasted “Ash Fell, symbol” beside where they were."), "{}", said(&h));
}

/// The heading of the question about a map file changed elsewhere.
const CHANGED: &str = "The file was changed elsewhere";

/// What the question says of every way on.
const KEPT: &str = "Both versions are kept, whatever you choose.";

/// The map in the file `name` of `m` opened, edited and saved on another computer, and brought back by a sync program: its bytes.
fn synced(m: &Machine, name: &str) -> Vec<u8> {
    synced_after(m, name, |there| {
        there.state_mut().run("map.set_title", serde_json::json!({ "title": "Edited there" }));
        until_committed(there);
    })
}

/// [`synced`], the other computer having made `edit`.
fn synced_after(m: &Machine, name: &str, edit: impl FnOnce(&mut Harness<'_, Editor>)) -> Vec<u8> {
    synced_at(m, name, m.now_ms, edit)
}

/// [`synced_after`], by the other computer's clock at `now_ms`.
fn synced_at(m: &Machine, name: &str, now_ms: i64, edit: impl FnOnce(&mut Harness<'_, Editor>)) -> Vec<u8> {
    let mut other = Machine::new();
    other.now_ms = now_ms;
    other.fs.plant("maps", &Name::new(name).unwrap(), &m.disk.read(name).unwrap());
    let mut there = other.editor();
    open(&other, &mut there, &format!("maps/{name}"));
    edit(&mut there);
    ctrl_s(&mut there);
    let bytes = other.disk.read(name).unwrap();
    assert_ne!(Some(&bytes), m.disk.read(name).as_ref());
    m.fs.plant("maps", &Name::new(name).unwrap(), &bytes);
    m.touched.fetch_add(1, Ordering::SeqCst);
    bytes
}

/// An editor with a map saved as `own.fmap`, edited since here and on another computer.
pub(crate) fn edited_in_both(m: &Machine) -> (Harness<'static, Editor>, Vec<u8>) {
    let mut h = m.editor();
    new_world(&mut h);
    save_as_in_maps(m, &mut h, "own.fmap");
    fill_triangle_by_clicks(&mut h);
    let theirs = synced(m, "own.fmap");
    (h, theirs)
}

/// #1001: Save does not write over what another computer saved in the map's own file, but asks. Escape changes nothing; another
/// name leaves it; saving here writes over it once it is kept beside, which is said, and asks no more.
#[test]
fn a_map_file_changed_elsewhere_is_asked_about_before_it_is_written_over() {
    let m = Machine::new();
    let (mut h, theirs) = edited_in_both(&m);
    let ours = hash(&h);
    let left = |h: &Harness<'_, Editor>| assert_eq!((m.disk.read("own.fmap").unwrap(), hash(h)), (theirs.clone(), ours));
    ctrl_s(&mut h);
    assert!(asked(&h, CHANGED), "{}", said(&h));
    left(&h);
    press(&mut h, Modifiers::NONE, Key::Escape);
    h.run_steps(3);
    assert!(!asked(&h, CHANGED) && h.state().save_text().0.contains("not saved"), "{:?}", h.state().save_text());
    left(&h);

    ctrl_s(&mut h);
    m.answers.push("maps/mine.fmap");
    click(&mut h, "Save as…");
    left(&h);
    assert_eq!((file_hash(&m, "mine.fmap"), h.state().path()), (ours, Some("maps/mine.fmap")));

    let m = Machine::new();
    let (mut h, theirs) = edited_in_both(&m);
    ctrl_s(&mut h);
    click(&mut h, "Save mine here");
    h.state_mut().wait_for_file(Duration::from_secs(60));
    h.run_steps(3);
    assert_eq!((file_hash(&m, "own.fmap"), h.state().save_text().0), (hash(&h), "Saved".to_owned()), "{}", said(&h));
    assert_eq!(m.disk.read("own (changed elsewhere).fmap").unwrap(), theirs, "as it was put there");
    assert!(said(&h).contains("own (changed elsewhere).fmap"), "{}", said(&h));
    assert!(h.query_by_label("Open the other version").is_some(), "{}", said(&h));
    // What this editor wrote itself is never asked about, nor a file written again with the same content.
    h.state_mut().run("map.set_title", serde_json::json!({ "title": "Once more" }));
    until_committed(&mut h);
    m.touched.fetch_add(1, Ordering::SeqCst);
    ctrl_s(&mut h);
    assert_eq!((file_hash(&m, "own.fmap"), !asked(&h, CHANGED)), (hash(&h), true));
    // Gone, it is written again.
    m.fs.dir("maps").remove(&Name::new("own.fmap").unwrap()).unwrap();
    h.state_mut().run("map.set_title", serde_json::json!({ "title": "And again" }));
    until_committed(&mut h);
    ctrl_s(&mut h);
    assert_eq!(file_hash(&m, "own.fmap"), hash(&h), "{}", said(&h));
}

/// Opening the changed file shows what the other computer saved and keeps this session's edits in a map file of their own, which
/// is said, so closing everything loses nothing; with nothing edited here, no such file is made.
#[test]
fn opening_a_map_file_changed_elsewhere_keeps_the_edits_made_here() {
    let m = Machine::new();
    let (mut h, theirs) = edited_in_both(&m);
    let ours = hash(&h);
    ctrl_s(&mut h);
    click(&mut h, "Open the changed file");
    h.run_steps(3);
    assert_eq!(hash(&h), file_map(&theirs).semantic_hash(), "{}", said(&h));
    assert_eq!((m.disk.read("own.fmap").unwrap(), file_hash(&m, "own (my edits).fmap")), (theirs, ours));
    assert!(said(&h).contains("maps/own (my edits).fmap") || said(&h).contains("maps\\own (my edits).fmap"), "{}", said(&h));
    assert_eq!(h.state().save_text().0, "Saved");
    assert!(said(&h).contains("now named “Edited there”"), "{}", said(&h));
    // The keyboard is on the map, and the edits kept are one press away, for as long as the line says where they are.
    assert!(super::canvas_focused(&h));
    assert!(h.query_by_label("Open my edits").is_some());
    click(&mut h, "Close this message");
    assert!(h.query_by_label("Open my edits").is_none() && said(&h).is_empty(), "{}", said(&h));
    // It goes on as any map: edited, saved and recoverable.
    fill_triangle_by_clicks(&mut h);
    ctrl_s(&mut h);
    assert_eq!(file_hash(&m, "own.fmap"), hash(&h), "{}", said(&h));

    let theirs = synced(&m, "own.fmap");
    ctrl_s(&mut h);
    click(&mut h, "Open the changed file");
    h.run_steps(3);
    assert_eq!(hash(&h), file_map(&theirs).semantic_hash());
    assert_eq!(m.fs.dir("maps").list().unwrap().len(), 2, "nothing was edited, so nothing is kept");
    assert!(h.query_by_label("Open my edits").is_none(), "{}", said(&h));

    let m = Machine::new();
    let (mut h, _) = edited_in_both(&m);
    let ours = hash(&h);
    ctrl_s(&mut h);
    click(&mut h, "Open the changed file");
    click(&mut h, "Open my edits");
    h.run_steps(3);
    assert_eq!(hash(&h), ours, "{}", said(&h));
    assert!(h.state().path().is_some_and(|p| p.contains("own (my edits)")), "{:?}", h.state().path());

    let m = Machine::new();
    let (mut h, theirs) = edited_in_both(&m);
    ctrl_s(&mut h);
    click(&mut h, "Save mine here");
    written(&mut h);
    h.run_steps(2);
    click(&mut h, "Open the other version");
    h.run_steps(3);
    assert_eq!(hash(&h), file_map(&theirs).semantic_hash(), "{}", said(&h));
}

/// Both versions are kept, as the question says, where a write fails at whatever step: the changed file is as it is, and this
/// session's edits are in the open map or in a file of their own.
#[test]
fn both_versions_are_kept_whatever_fails() {
    for (way, kept, fault) in [("Open the changed file", "own (my edits).fmap", Fault::DiskFull), ("Save as…", "other.fmap", Fault::RenameFails)] {
        for step in 0.. {
            let m = Machine::new();
            let (mut h, theirs) = edited_in_both(&m);
            let ours = hash(&h);
            ctrl_s(&mut h);
            m.answers.push("maps/other.fmap");
            m.fs.inject(m.fs.ops() + step, fault.clone());
            click(&mut h, way);
            h.run_steps(3);
            assert_eq!(m.disk.read("own.fmap").unwrap(), theirs, "{way} at {step}");
            let open = h.state().session().map().is_some_and(|map| map.semantic_hash() == ours);
            assert!(open || file_hash(&m, kept) == ours, "{way} at {step}: {}", said(&h));
            assert!(!said(&h).contains("read-only"), "{way} at {step}: {}", said(&h));
            if m.fs.fired().is_empty() {
                assert_eq!(file_hash(&m, kept), ours);
                break;
            }
        }
    }
}

/// The version another computer saved is on the disk under its own name before the map's file is written over: when it cannot be
/// put there for good, at whatever step, the file stays as it is, and it is said.
#[test]
fn the_other_version_is_kept_for_good_before_it_is_written_over() {
    let mut refused = 0;
    for fault in [Fault::DiskFull, Fault::SyncFails, Fault::RenameFails] {
        for step in 0.. {
            let m = Machine::new();
            let (mut h, theirs) = edited_in_both(&m);
            ctrl_s(&mut h);
            m.fs.inject(m.fs.ops() + step, fault.clone());
            click(&mut h, "Save mine here");
            h.state_mut().wait_for_file(Duration::from_secs(60));
            h.run_steps(3);
            if m.disk.read("own.fmap").unwrap() != theirs {
                assert_eq!(m.disk.read("own (changed elsewhere).fmap"), Some(theirs), "{fault:?} at {step}: {}", said(&h));
                break;
            }
            assert!(said(&h).contains("Nothing was saved") || h.state().save_text().1, "{fault:?} at {step}: {}", said(&h));
            refused += 1;
        }
    }
    assert!(refused > 3, "{refused}");
}

/// What this editor saved before its last save is not its own once it is there again: a sync program put it back.
#[test]
fn an_earlier_save_put_back_by_a_sync_program_is_asked_about() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    save_as_in_maps(&m, &mut h, "own.fmap");
    let first = m.disk.read("own.fmap").unwrap();
    for title in ["Second", "Third"] {
        h.state_mut().run("map.set_title", serde_json::json!({ "title": title }));
        until_committed(&mut h);
        ctrl_s(&mut h);
    }
    assert_eq!(h.state().save_text().0, "Saved");
    m.fs.plant("maps", &Name::new("own.fmap").unwrap(), &first);
    m.touched.fetch_add(1, Ordering::SeqCst);
    h.event(egui::Event::WindowFocused(true));
    h.step();
    assert!(h.state_mut().wait_for_look(Duration::from_secs(60)) && said(&h).contains("changed elsewhere"), "{}", said(&h));
    ctrl_s(&mut h);
    assert!(asked(&h, CHANGED), "{}", said(&h));
    assert_eq!(m.disk.read("own.fmap").unwrap(), first);
}

/// A second file of the map that is open is drawn as it is, not as the first was: a session numbers its views from one and both
/// have the map's id, so nothing kept by those may pass from one to the other. Until it is drawn, nothing is shown for it.
#[test]
fn a_second_file_of_the_same_map_is_drawn_and_listed_as_it_is() {
    const LAND: [f64; 2] = [0.0, -150.0];
    let drawn = |h: &mut Harness<'_, Editor>| {
        until_drawn(h);
        h.state().canvas_tile_at(LAND).expect("a tile is there").1
    };
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    save_as_in_maps(&m, &mut h, "own.fmap");
    // Opened, the map is at the number of view the other file's will be.
    let shut = |h: &mut Harness<'_, Editor>| {
        h.state_mut().close();
        h.run_steps(3);
    };
    shut(&mut h);
    open(&m, &mut h, "maps/own.fmap");
    h.state_mut().keep_canvas_tile_copies(true);
    let used = |h: &mut Harness<'_, Editor>| {
        tab(h, "Terrain");
        click(h, "Symbols, tool");
        h.get_all_by_label_contains("In this map").next().expect("the In this map chip").accesskit_node().label().unwrap_or_default().to_owned()
    };
    let (before, listed) = (drawn(&mut h), used(&mut h));

    synced_after(&m, "own.fmap", |there| {
        fill_triangle_by_clicks(there);
        there.state_mut().run("symbol.place", serde_json::json!({ "slot": "terrain.mountain", "x": 0, "y": -150 }));
        until_committed(there);
    });
    ctrl_s(&mut h);
    h.state_mut().hold_canvas_tiles(true);
    click(&mut h, "Open the changed file");
    assert!(h.state().canvas_tile_at(LAND).is_none(), "the other version's picture");
    h.state_mut().hold_canvas_tiles(false);
    let after = drawn(&mut h);
    assert!(after != before, "the land is there now");
    assert_ne!(used(&mut h), listed);

    // As an editor that never had the first draws it.
    let other = Machine::new();
    other.fs.plant("maps", &Name::new("own.fmap").unwrap(), &m.disk.read("own.fmap").unwrap());
    let mut fresh = other.editor();
    fresh.state_mut().keep_canvas_tile_copies(true);
    open(&other, &mut fresh, "maps/own.fmap");
    assert!(drawn(&mut fresh) == after);
}

/// The question is an alert dialog with its title and text, each way on says what it does, and Tab stays in it.
#[test]
fn the_question_about_a_changed_file_is_told_whole_and_keeps_the_keyboard() {
    let m = Machine::new();
    let (mut h, _) = edited_in_both(&m);
    ctrl_s(&mut h);
    {
        let dialog = h.get_by(|n| n.role() == egui::accesskit::Role::AlertDialog);
        let node = dialog.accesskit_node();
        assert_eq!(node.label().as_deref(), Some(CHANGED));
        let text = node.description().unwrap_or_default();
        let told = ["Your edits are safe.", "That version was saved just now, 09:00.", "Your last edit here was just now, 09:00.", KEPT];
        assert!(told.iter().all(|t| text.contains(t)), "{text}");
        assert!(h.query_by_label(KEPT).is_some());
    }
    let ways = ["Save as…", "Open the changed file", "Save mine here", "Cancel"];
    for way in ways {
        let does = h.get_by_label(way).accesskit_node().description().unwrap_or_default().to_owned();
        assert!(!does.is_empty() && h.query_by_label(&does).is_some(), "{way} says what it does, to be read: {does}");
    }
    let mut met = std::collections::BTreeSet::new();
    for _ in 0..2 * ways.len() {
        let on = h.query_by(|n| n.is_focused()).and_then(|n| n.accesskit_node().label()).unwrap_or_default();
        assert!(ways.contains(&on.as_str()), "the keyboard left the question: {on}");
        met.insert(on);
        press(&mut h, Modifiers::NONE, Key::Tab);
        h.run_steps(2);
    }
    assert_eq!(met.len(), ways.len(), "{met:?}");
}

/// A version saved by a clock that is ahead of this one is not said to be new: its time is told as that clock had it. A map
/// without edits is not said to be kept, as opening the changed file leaves only that one.
#[test]
fn a_version_saved_by_a_clock_that_is_ahead_is_told_with_its_time() {
    const DAY: i64 = 86_400_000;
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    save_as_in_maps(&m, &mut h, "own.fmap");
    for (ahead, when) in [(DAY + 600_000, "16 January 09:10"), (400 * DAY, "19 February 2028 09:00")] {
        synced_at(&m, "own.fmap", m.now_ms + ahead, |there| {
            there.state_mut().run("map.set_title", serde_json::json!({ "title": format!("Edited {ahead} ahead") }));
            until_committed(there);
        });
        ctrl_s(&mut h);
        let text = h.get_by(|n| n.role() == egui::accesskit::Role::AlertDialog).accesskit_node().description().unwrap_or_default();
        assert!(text.contains(when) && text.contains("by that computer's clock") && !text.contains("just now"), "{text}");
        assert!(!text.contains(KEPT) && h.query_by_label(KEPT).is_none());
        press(&mut h, Modifiers::NONE, Key::Escape);
        h.run_steps(2);
    }
}

/// The time zone is waited for nowhere: until it is found a time is told in UTC, and says so; once found, on the wall's clock.
#[test]
fn a_time_zone_that_is_not_found_yet_holds_nothing_up() {
    let m = Machine::new();
    let release_zone = super::ReleaseWorker(m.no_zone.clone());
    m.no_zone.store(true, Ordering::SeqCst);
    let (mut h, _) = edited_in_both(&m);
    let _release_zone = release_zone;
    let asks = |h: &mut Harness<'_, Editor>| {
        ctrl_s(h);
        let text = h.get_by(|n| n.role() == egui::accesskit::Role::AlertDialog).accesskit_node().description().unwrap_or_default();
        press(h, Modifiers::NONE, Key::Escape);
        h.run_steps(2);
        text
    };
    let text = asks(&mut h);
    assert!(text.contains("That version was saved just now, 08:00 UTC."), "{text}");
    // No second search beside the one that does not end.
    h.event(egui::Event::WindowFocused(true));
    h.step();
    assert!(!h.state_mut().wait_for_zone(Duration::ZERO));
    m.no_zone.store(false, Ordering::SeqCst);
    assert!(h.state_mut().wait_for_zone(Duration::from_secs(60)));
    let text = asks(&mut h);
    assert!(text.contains("That version was saved just now, 09:00."), "{text}");
}

/// The top bar says that the file was changed elsewhere, from when it is found until something was done about it; the message
/// line may have gone on meanwhile.
#[test]
fn the_top_bar_says_that_the_file_was_changed_until_that_is_settled() {
    let there = |h: &Harness<'_, Editor>| h.query_by_label("Changed elsewhere").is_some();
    let look = |h: &mut Harness<'_, Editor>| {
        h.event(egui::Event::WindowFocused(true));
        h.step();
        assert!(h.state_mut().wait_for_look(Duration::from_secs(60)));
        h.run_steps(2);
    };
    for way in ["Save mine here", "Open the changed file", "Save as…"] {
        let m = Machine::new();
        let (mut h, _) = edited_in_both(&m);
        assert!(!there(&h));
        look(&mut h);
        assert!(there(&h) && h.query_by_label("Edited, not saved").is_some());
        ctrl_s(&mut h);
        press(&mut h, Modifiers::NONE, Key::Escape);
        h.run_steps(2);
        assert!(there(&h), "asked, and left as it was: {}", said(&h));
        ctrl_s(&mut h);
        m.answers.push("maps/other.fmap");
        click(&mut h, way);
        written(&mut h);
        h.run_steps(2);
        assert!(!there(&h), "{way}: {}", said(&h));
        look(&mut h);
        assert!(!there(&h), "{way}: {}", said(&h));
    }

    // Put back as it was it is no change, and changed again it is one.
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    save_as_in_maps(&m, &mut h, "own.fmap");
    let ours = m.disk.read("own.fmap").unwrap();
    let theirs = synced(&m, "own.fmap");
    look(&mut h);
    for (bytes, changed) in [(&ours, false), (&theirs, true)] {
        assert!(there(&h) != changed);
        h.state_mut().run("map.describe", serde_json::json!({}));
        m.fs.plant("maps", &Name::new("own.fmap").unwrap(), bytes);
        m.touched.fetch_add(1, Ordering::SeqCst);
        look(&mut h);
        assert!(there(&h) == changed && said(&h).contains("changed elsewhere") == changed, "{}", said(&h));
    }
}

/// That the map was saved is not said any more once it is edited again; where another's version was kept still is.
#[test]
fn an_edit_ends_the_word_that_the_map_was_saved() {
    let m = Machine::new();
    let (mut h, _) = edited_in_both(&m);
    let edit = |h: &mut Harness<'_, Editor>, title: &str| {
        h.state_mut().run("map.set_title", serde_json::json!({ "title": title }));
        until_committed(h);
        h.run_steps(2);
    };
    ctrl_s(&mut h);
    click(&mut h, "Save mine here");
    written(&mut h);
    h.run_steps(2);
    assert!(said(&h).contains("Saved to"), "{}", said(&h));
    edit(&mut h, "One");
    assert!(!said(&h).contains("Saved") && said(&h).contains("own (changed elsewhere).fmap"), "{}", said(&h));
    assert!(h.query_by_label("Open the other version").is_some());
    ctrl_s(&mut h);
    h.run_steps(2);
    assert!(said(&h).contains("Saved to"), "{}", said(&h));
    edit(&mut h, "Two");
    assert!(!said(&h).contains("Saved"), "{}", said(&h));
}

/// The line that tells of a change leads to the question, which writes nothing by itself.
#[test]
fn the_word_of_a_changed_file_leads_to_the_question() {
    let m = Machine::new();
    let (mut h, theirs) = edited_in_both(&m);
    let ours = hash(&h);
    h.event(egui::Event::WindowFocused(true));
    h.step();
    assert!(h.state_mut().wait_for_look(Duration::from_secs(60)));
    h.run_steps(2);
    click(&mut h, "Choose…");
    assert!(asked(&h, CHANGED));
    assert_eq!((m.disk.read("own.fmap").unwrap(), hash(&h)), (theirs, ours));
    // Put back meanwhile as it was, or changed again: what is chosen is of the file as it is then.
    let again = synced(&m, "own.fmap");
    click(&mut h, "Save mine here");
    written(&mut h);
    h.step();
    assert!(asked(&h, CHANGED), "{}", said(&h));
    assert_eq!(m.disk.read("own.fmap").unwrap(), again);
}

/// Save before a close asks as well: Escape goes back to the close's own question, and saving anyway closes the map.
#[test]
fn a_close_asks_about_a_map_file_changed_elsewhere_and_goes_on() {
    let m = Machine::new();
    let (mut h, theirs) = edited_in_both(&m);
    let ours = hash(&h);
    h.state_mut().close();
    h.run_steps(2);
    click(&mut h, "Save");
    assert!(asked(&h, CHANGED));
    press(&mut h, Modifiers::NONE, Key::Escape);
    h.run_steps(2);
    assert!(h.query_by_label("Don't save").is_some() && m.disk.read("own.fmap").unwrap() == theirs);
    click(&mut h, "Save");
    click(&mut h, "Save mine here");
    h.run_steps(2);
    assert!(h.state().session().map().is_none(), "{}", said(&h));
    assert_eq!((file_hash(&m, "own.fmap"), m.disk.read("own (changed elsewhere).fmap").unwrap()), (ours, theirs));
    assert!(said(&h).contains("own (changed elsewhere).fmap"), "{}", said(&h));
}

/// A map file that cannot be read is not taken for changed: the save fails with its reason, and nothing is asked or written.
#[test]
fn a_map_file_that_cannot_be_read_is_a_failure_not_a_question() {
    let m = Machine::new();
    let (mut h, theirs) = edited_in_both(&m);
    m.fs.inject(m.fs.ops(), Fault::ReadFails);
    ctrl_s(&mut h);
    assert!(m.fs.fired().iter().any(|(_, f)| *f == Fault::ReadFails), "the file was read");
    assert!(!asked(&h, CHANGED) && said(&h).contains("Not saved"), "{}", said(&h));
    assert_eq!(m.disk.read("own.fmap").unwrap(), theirs);
}

/// Back in the window, a change of the map's file elsewhere is said, once; a file only written again, one this editor wrote and
/// one that cannot be read say nothing.
#[test]
fn a_change_of_the_map_file_is_noticed_when_the_window_gets_the_focus_back() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    save_as_in_maps(&m, &mut h, "own.fmap");
    let back = |h: &mut Harness<'_, Editor>| {
        h.state_mut().run("map.describe", serde_json::json!({}));
        let before = said(h);
        h.event(egui::Event::WindowFocused(true));
        h.step();
        assert!(h.state_mut().wait_for_look(Duration::from_secs(60)));
        h.run_steps(2);
        let now = said(h);
        (now != before).then_some(now)
    };
    assert_eq!(back(&mut h), None, "as it was written here");
    let reads = m.reads.load(Ordering::SeqCst);
    assert_eq!(back(&mut h), None);
    assert_eq!(m.reads.load(Ordering::SeqCst), reads + 1, "its time and length tell, so its content is not read again");
    m.touched.fetch_add(1, Ordering::SeqCst);
    assert_eq!(back(&mut h), None, "the same content at another time");
    synced(&m, "own.fmap");
    m.refuse_reads.store(true, Ordering::SeqCst);
    assert_eq!(back(&mut h), None, "a file that cannot be read is no change");
    m.refuse_reads.store(false, Ordering::SeqCst);
    assert!(back(&mut h).is_some_and(|s| s.contains("changed elsewhere") && s.contains("own.fmap")), "{}", said(&h));
    assert_eq!(back(&mut h), None, "once");
}

const GONE: &str = "The map's file is gone";

/// A map made and saved as `own.fmap`, open and without edits since.
fn saved_and_open(m: &Machine, recovery: bool) -> Harness<'static, Editor> {
    let mut h = m.editor_with(recovery);
    new_world(&mut h);
    save_as_in_maps(m, &mut h, "own.fmap");
    assert!(!h.state().has_unsaved_edits());
    h
}

/// The next editor of `m`, once it has looked at the files of the maps that were kept.
fn next_start(m: &Machine) -> Harness<'static, Editor> {
    let mut h = m.editor();
    assert!(h.state_mut().wait_for_left_files(Duration::from_secs(60)));
    h.run_steps(2);
    h
}

fn asks_nothing(h: &Harness<'_, Editor>) -> bool {
    h.query_all_by_role(egui::accesskit::Role::AlertDialog).count() == 0
}

pub(crate) fn remove_own(m: &Machine) {
    m.disk.dir.remove(&Name::new("own.fmap").unwrap()).unwrap();
}

/// A saved map whose file was deleted, or changed by somebody else, may be the only copy there is: closing it, and quitting, asks. Save
/// as leaves it in a file; closed without, it is not offered again, so a file deleted on purpose is asked about once.
#[test]
fn a_close_never_takes_the_only_copy_of_a_saved_map() {
    for (changed, quit) in [(false, false), (false, true), (true, false)] {
        let m = Machine::new();
        let mut h = saved_and_open(&m, true);
        let (ours, title) = (hash(&h), if changed { CHANGED } else { GONE });
        if changed {
            drop(synced(&m, "own.fmap"))
        } else {
            remove_own(&m)
        }
        let there = m.disk.read("own.fmap");
        let leave = |h: &mut Harness<'_, Editor>| {
            if quit {
                let _ = h.state_mut().request_quit();
            } else {
                h.state_mut().close()
            }
            h.run_steps(2);
        };
        leave(&mut h);
        assert!(asked(&h, title) && h.state().session().map().is_some(), "{}", said(&h));
        assert!(h.get_by_label("Save as…").is_focused(), "what loses nothing has the keyboard");
        // Escape goes back to the map; asked once more, Save as goes on with what was asked for.
        press(&mut h, Modifiers::NONE, Key::Escape);
        h.run_steps(2);
        assert!(asks_nothing(&h) && h.state().session().map().is_some());
        leave(&mut h);
        m.answers.push("maps/other.fmap");
        by_keyboard(&mut h, "Save as…");
        h.run_steps(2);
        assert!(h.state().session().map().is_none(), "{}", said(&h));
        assert_eq!((file_hash(&m, "other.fmap"), m.disk.read("own.fmap")), (ours, there));
        assert!(!asked(&next_start(&m), "Recover a map?"));
    }
    let m = Machine::new();
    let mut h = saved_and_open(&m, true);
    remove_own(&m);
    h.state_mut().close();
    h.run_steps(2);
    click(&mut h, "Close without saving");
    assert!(h.state().session().map().is_none());
    drop(h);
    assert!(!asked(&next_start(&m), "Recover a map?") && m.disk.maps().is_empty(), "it was agreed to");

    // Given another name elsewhere and opened under that, it is in a file: nothing is asked.
    let mut h = saved_and_open(&m, true);
    let bytes = m.disk.read("own.fmap").unwrap();
    m.fs.plant("maps", &Name::new("renamed.fmap").unwrap(), &bytes);
    remove_own(&m);
    open(&m, &mut h, "maps/renamed.fmap");
    assert!(asks_nothing(&h) && said(&h).contains("Opened maps/renamed.fmap"), "{}", said(&h));
}

/// A drive that is away at the close is no question: the map stays in its recovery folder, which is said. Once the file is seen again
/// that goes without a word, at the next start or when the file is opened; while it is not, the map is offered with the reason, and
/// skipped it is offered no more, but kept.
#[test]
fn a_map_whose_file_cannot_be_read_at_its_close_is_kept_until_the_file_is_seen_again() {
    let away = |m: &Machine, away: bool| m.refuse_reads.store(away, Ordering::SeqCst);
    let closed_away = || {
        let m = Machine::new();
        let mut h = saved_and_open(&m, true);
        away(&m, true);
        h.state_mut().close();
        h.run_steps(2);
        assert!(asks_nothing(&h) && h.state().session().map().is_none(), "nothing is asked: {}", said(&h));
        assert!(said(&h).contains("kept for recovery too"), "{}", said(&h));
        m
    };
    let kept = |m: &Machine| m.made.borrow().iter().any(|id| m.fs.dir(&format!("recovery-{id}")).list().unwrap().iter().any(|e| e.name.as_str() == "HEAD"));

    let m = closed_away();
    assert!(kept(&m));
    away(&m, false);
    assert!(!asked(&next_start(&m), "Recover a map?") && !kept(&m), "the file holds it");

    let m = closed_away();
    let mut h = next_start(&m);
    assert!(asked(&h, "Recover a map?") && h.query_by_label_contains("maps/own.fmap, which cannot be read now").is_some());
    h.get_by_label_contains("Skip, map").click();
    h.run_steps(2);
    drop(h);
    let mut h = next_start(&m);
    assert!(!asked(&h, "Recover a map?") && kept(&m), "offered once, and not lost");
    away(&m, false);
    open(&m, &mut h, "maps/own.fmap");
    assert!(h.state().session().map().is_some() && asks_nothing(&h), "{}", said(&h));

    // The file was deleted while its drive was away: the map can still be had.
    let m = closed_away();
    away(&m, false);
    remove_own(&m);
    let mut h = next_start(&m);
    assert!(h.query_by_label_contains("maps/own.fmap, which is not there any more").is_some());
    h.get_by_label_contains("Recover, map").click();
    h.run_steps(2);
    assert!(h.state().session().map().is_some() && h.state().has_unsaved_edits(), "{}", said(&h));

    // Without a recovery folder there is nothing to keep it in.
    let m = Machine::new();
    let mut h = saved_and_open(&m, false);
    away(&m, true);
    h.state_mut().close();
    h.run_steps(2);
    assert!(asked(&h, "The map's file cannot be read") && h.state().session().map().is_some());
}

/// A file whose length and time are as they were may hold something else: the close reads it. One whose content does not come in time is one
/// that cannot be read, and the map is kept.
#[test]
fn a_close_goes_by_what_the_file_holds() {
    let m = Machine::new();
    let mut h = saved_and_open(&m, true);
    h.event(egui::Event::WindowFocused(true));
    h.step();
    assert!(h.state_mut().wait_for_look(Duration::from_secs(60)), "its length and time are known now");
    let mut other = m.disk.read("own.fmap").unwrap();
    *other.last_mut().unwrap() ^= 1;
    m.fs.plant("maps", &Name::new("own.fmap").unwrap(), &other);
    h.state_mut().close();
    h.run_steps(2);
    assert!(asked(&h, CHANGED) && h.state().session().map().is_some(), "{}", said(&h));

    let m = Machine::new();
    let mut h = saved_and_open(&m, true);
    *m.on_read.hangs.write().unwrap() = Some("own.fmap".into());
    h.state_mut().set_write_wait(Duration::from_millis(20));
    h.state_mut().close();
    h.run_steps(2);
    *m.on_read.hangs.write().unwrap() = None;
    assert!(asks_nothing(&h) && h.state().session().map().is_none() && said(&h).contains("kept for recovery too"), "{}", said(&h));
}

/// The open map's file, given another name elsewhere and opened under that, is the map's file from then on. But only if what is opened then
/// holds the map: a version that a sync program puts there in between does not, and the close asks as about any file that is gone.
#[test]
fn a_file_under_its_new_name_is_judged_by_what_is_opened() {
    let renamed = Name::new("renamed.fmap").unwrap();
    for swapped in [false, true] {
        let m = Machine::new();
        let mut h = saved_and_open(&m, true);
        let (ours, map) = (m.disk.read("own.fmap").unwrap(), hash(&h));
        let theirs = synced(&m, "own.fmap");
        m.fs.plant("maps", &renamed, &ours);
        remove_own(&m);
        if swapped {
            // Once the close has read it.
            let (fs, name, theirs) = (m.fs.clone(), renamed.clone(), theirs.clone());
            *m.on_read.ended.write().unwrap() = Some(("renamed.fmap".into(), Box::new(move || fs.plant("maps", &name, &theirs))));
        }
        open(&m, &mut h, "maps/renamed.fmap");
        assert!(m.on_read.ended.read().unwrap().is_none(), "it was read");
        assert_eq!(hash(&h), map, "the open map is not let go: {}", said(&h));
        assert_eq!(asked(&h, GONE), swapped, "{}", said(&h));
        if swapped {
            m.answers.push("maps/saved.fmap");
            click(&mut h, "Save as…");
            h.run_steps(2);
            assert_eq!(file_hash(&m, "saved.fmap"), map);
            assert_eq!(m.disk.read("renamed.fmap").unwrap(), theirs);
        } else {
            h.state_mut().run("map.set_title", json!({ "title": "Under its new name" }));
            until_committed(&mut h);
            ctrl_s(&mut h);
            assert_eq!(file_hash(&m, "renamed.fmap"), hash(&h), "{}", said(&h));
            assert!(m.disk.read("own.fmap").is_none(), "and nothing is written under the old one");
        }
    }
}

/// Of the maps that were kept, one whose file does not answer holds up none of the others, and is offered itself after a while as one whose
/// file cannot be read.
#[test]
fn a_kept_map_whose_file_never_answers_hides_no_other() {
    let m = Machine::new();
    for file in ["one.fmap", "two.fmap"] {
        let mut h = m.editor();
        if asked(&h, "Recover a map?") {
            press(&mut h, Modifiers::NONE, Key::Escape);
        }
        new_world(&mut h);
        save_as_in_maps(&m, &mut h, file);
        m.refuse_reads.store(true, Ordering::SeqCst);
        h.state_mut().close();
        h.run_steps(2);
        assert!(said(&h).contains("kept for recovery too"), "{}", said(&h));
    }
    m.refuse_reads.store(false, Ordering::SeqCst);
    m.disk.dir.remove(&Name::new("two.fmap").unwrap()).unwrap();
    *m.on_read.hangs.write().unwrap() = Some("one.fmap".into());
    let mut h = m.editor();
    let comes = |h: &mut Harness<'_, Editor>, row: &str| {
        (0..2_000).any(|_| {
            h.step();
            std::thread::sleep(Duration::from_millis(5));
            h.query_by_label_contains(row).is_some()
        })
    };
    assert!(comes(&mut h, "maps/two.fmap, which is not there any more"));
    m.later.fetch_add(60_000_000, Ordering::SeqCst);
    assert!(comes(&mut h, "maps/one.fmap, which cannot be read now"));
    *m.on_read.hangs.write().unwrap() = None;
}

/// An open map is let go for one to recover only once that is read whole and held: a damaged one closes nothing; while the question about the
/// open map is asked, no other window can take the one to recover; and Cancel leaves its folder as it was, for anybody.
#[test]
fn an_open_map_is_let_go_only_for_one_that_is_recovered() {
    let m = Machine::new();
    let lost = {
        let mut h = m.editor();
        new_world(&mut h);
        for name in ["One", "Two", "Three"] {
            h.state_mut().run("map.set_title", json!({ "title": name }));
            until_committed(&mut h);
        }
        map_id(&h).to_string()
    };
    let folder = m.fs.dir(&format!("recovery-{lost}"));
    let files = || -> Vec<(String, Vec<u8>)> {
        let mut files: Vec<_> = folder.list().unwrap().into_iter().map(|e| e.name).collect();
        files.sort();
        files
            .into_iter()
            .map(|n| {
                let mut bytes = Vec::new();
                folder.open_read(&n).unwrap().read_to_end(&mut bytes).unwrap();
                (n.as_str().to_owned(), bytes)
            })
            .collect()
    };
    let other = || {
        let mut other = m.editor();
        other.state_mut().recover(&lost);
        other.run_steps(2);
        other
    };
    let mut h = m.editor();
    click(&mut h, "Later");
    new_world(&mut h);
    let here = map_id(&h);
    let before = files();

    h.state_mut().recover(&lost);
    h.run_steps(2);
    assert!(asked(&h, "Save changes?"));
    let window = other();
    assert!(window.state().session().map().is_none() && said(&window).contains("could not be recovered"), "it is held here: {}", said(&window));
    drop(window);
    press(&mut h, Modifiers::NONE, Key::Escape);
    h.run_steps(2);
    assert_eq!(map_id(&h), here);
    assert_eq!(files(), before, "its folder is as it was");

    // Held through the question, it is there once the open map is let go.
    h.state_mut().recover(&lost);
    h.run_steps(2);
    click(&mut h, "Don't save");
    assert_eq!(map_id(&h).to_string(), lost, "{}", said(&h));
    drop(h);
    m.fs.reboot();

    // Damaged before its end, it can still be named, and is not recovered.
    let segment = files().into_iter().filter(|(n, _)| n.starts_with("seg-")).max_by_key(|(_, bytes)| bytes.len()).unwrap();
    let mut bytes = segment.1;
    let at = bytes.len() / 3;
    bytes[at] ^= 0x40;
    m.fs.plant(&format!("recovery-{lost}"), &Name::new(&segment.0).unwrap(), &bytes);
    let mut h = m.editor();
    click(&mut h, "Later");
    new_world(&mut h);
    let here = map_id(&h);
    let before = files();
    h.state_mut().recover(&lost);
    h.run_steps(2);
    assert!(asks_nothing(&h) && said(&h).contains("could not be recovered"), "{}", said(&h));
    assert_eq!((map_id(&h), files()), (here, before));
}

/// The title bar says which file is open: in place of the title while the map has none, and beside one that says something else.
#[test]
fn the_title_bar_says_the_files_name() {
    let mut m = Machine::new();
    m.size = egui::Vec2::new(1600.0, 900.0);
    let mut h = m.editor();
    new_world(&mut h);
    let shows = |h: &Harness<'_, Editor>, text: &str| h.query_all_by_label(text).any(|n| n.rect().top() < 48.0);
    assert!(shows(&h, "Untitled"));
    save_as_in_maps(&m, &mut h, "hazelmere.fmap");
    h.run_steps(3);
    assert!(shows(&h, "hazelmere.fmap") && !shows(&h, "Untitled"));
    h.state_mut().run("map.set_title", serde_json::json!({ "title": "Hazelmere Vale" }));
    until_committed(&mut h);
    h.run_steps(3);
    assert!(shows(&h, "Hazelmere Vale") && shows(&h, "hazelmere.fmap"));
    // Said once where the two are the same.
    h.state_mut().run("map.set_title", serde_json::json!({ "title": "hazelmere" }));
    until_committed(&mut h);
    h.run_steps(3);
    assert!(shows(&h, "hazelmere") && !shows(&h, "hazelmere.fmap"));
}

// ---- What is typed for a title box and not applied yet, on every way out of the map --------------

/// The title box of the map `h` has open, made if there is none, with `title` and `size` typed for it in its panel and not applied.
fn typed_for_the_title(h: &mut Harness<'_, Editor>, title: &str, size: Option<&str>) {
    if fantasymapcraft_tools::finish::title(h.state().session().map().unwrap()).is_none() {
        h.state_mut().run("finish.title", json!({ "text": "The Vale" }));
        until_committed(h);
    }
    tab(h, "Finish");
    if h.query_by_label("Size of the title box").is_none() {
        click(h, "Title box, tool");
        h.run_steps(2);
    }
    for (field, words) in [("Title", Some(title)), ("Size of the title box", size)] {
        let Some(words) = words else { continue };
        h.get_by_role_and_label(egui::accesskit::Role::TextInput, field).focus();
        h.run_steps(2);
        press(h, CMD, Key::A);
        h.event(egui::Event::Text(words.into()));
        h.run_steps(2);
    }
}

fn title_of(map: &fantasymapcraft_doc::Map) -> String {
    fantasymapcraft_tools::finish::title(map).map(|(_, t)| t.text.clone()).unwrap_or_default()
}

/// The changed file opened from the notice about it, with nothing saved first: what is typed is in the file that keeps the edits made here;
/// what does not fit is not, and that is said.
#[test]
fn opening_the_changed_file_keeps_what_is_typed() {
    for size in [None, Some("vast")] {
        let m = Machine::new();
        let mut h = m.editor();
        new_world(&mut h);
        h.state_mut().run("finish.title", json!({ "text": "The Vale" }));
        until_committed(&mut h);
        save_as_in_maps(&m, &mut h, "own.fmap");
        typed_for_the_title(&mut h, "The Dale", size);
        let theirs = synced(&m, "own.fmap");
        h.event(egui::Event::WindowFocused(true));
        h.step();
        assert!(h.state_mut().wait_for_look(Duration::from_secs(60)));
        h.run_steps(2);
        click(&mut h, "Choose…");
        click(&mut h, "Open the changed file");
        h.run_steps(3);
        assert_eq!(hash(&h), file_map(&theirs).semantic_hash(), "{}", said(&h));
        let mine = m.disk.read("own (my edits).fmap").unwrap_or_else(|| panic!("nothing was kept: {}", said(&h)));
        assert_eq!(title_of(&file_map(&mine)), "The Dale");
        assert_eq!(said(&h).contains("Not kept") && said(&h).contains("vast"), size.is_some(), "{}", said(&h));
    }
}

/// A quit while the disk holds a write: what is typed is an edit of the map, offered with the others at the next start; what does not fit is
/// not, and that is said.
#[test]
fn a_quit_past_a_hung_write_keeps_what_is_typed_for_recovery() {
    let m = Machine::new();
    let mut h = m.editor();
    h.state_mut().set_write_wait(Duration::from_millis(200));
    new_world(&mut h);
    h.state_mut().run("finish.title", json!({ "text": "The Vale" }));
    until_committed(&mut h);
    save_as_in_maps(&m, &mut h, "hung.fmap");
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    m.disk.gate.arm_replace();
    press(&mut h, CMD, Key::S);
    assert!(m.disk.gate.wait_held());
    typed_for_the_title(&mut h, "The Dale", Some("vast"));
    assert!(h.state_mut().request_quit(), "{}", said(&h));
    assert!(said(&h).contains("recovery folder") && said(&h).contains("Not kept") && said(&h).contains("vast"), "{}", said(&h));
    m.disk.gate.release_refused();
    drop(h);
    m.fs.reboot();
    let mut h = m.editor();
    h.get_by_label_contains("Recover, map").click();
    h.run_steps(2);
    assert_eq!(title_of(h.state().session().map().unwrap()), "The Dale");
}

/// What does not fit keeps nobody from leaving, whichever way: the question names it, offers no Save, and goes back to its field or leaves.
#[test]
fn what_does_not_fit_is_asked_about_on_every_way_out() {
    use egui::accesskit::Role;
    type Leave = fn(&mut Harness<'_, Editor>);
    let ways: [(&str, Leave); 4] = [
        ("close", |h| h.state_mut().close()),
        ("quit", |h| {
            h.state_mut().request_quit();
        }),
        ("new", |h| h.state_mut().new_map()),
        ("open", |h| h.state_mut().open_path("maps/other.fmap")),
    ];
    for (way, leave) in ways {
        let m = Machine::new();
        let mut h = m.editor();
        new_world(&mut h);
        save_as_in_maps(&m, &mut h, "other.fmap");
        h.state_mut().run("finish.title", json!({ "text": "The Vale" }));
        until_committed(&mut h);
        save_as_in_maps(&m, &mut h, "own.fmap");
        let was = map_id(&h);
        typed_for_the_title(&mut h, "The Vale", Some("vast"));
        leave(&mut h);
        h.run_steps(2);
        assert!(h.query_by_label_contains("“vast” does not fit").is_some() && h.query_by_label("Save").is_none(), "{way}: {}", said(&h));
        click(&mut h, "Go back to it");
        h.run_steps(2);
        let field = h.get_by_role_and_label(Role::TextInput, "Size of the title box");
        assert!(field.accesskit_node().is_focused() && field.accesskit_node().value().as_deref() == Some("vast"), "{way}");
        leave(&mut h);
        h.run_steps(2);
        click(&mut h, "Don't save");
        h.run_steps(3);
        let left = h.state_mut().request_quit() || h.state().session().map().is_none_or(|map| map.meta().id != was) || way == "open";
        assert!(left, "{way}: {}", said(&h));
        assert!(!asked(&h, "Save changes?"), "{way}");
    }
}
