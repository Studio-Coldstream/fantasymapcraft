//! Whole City and Battle maps made by keyboard alone (rule 21, R8 A1): nothing here clicks or sets the focus. `main.rs`
//! has the World map's.

use egui::{Event, Key, Modifiers};
use egui_kittest::Harness;
use fantasymapcraft_doc::{MapKind, OpeningKind, Payload};
use fantasymapcraft_ui_egui::Editor;

use crate::battle::plan;
use crate::{CMD, Machine, canvas_focused, focused_label, png_width, press, read, set_up, tab_to, until_committed, wait_for_job};

const PLAIN: Modifiers = Modifiers::NONE;

/// A new map of the kind `right` places after World, from the start screen's defaults.
fn start(h: &mut Harness<'_, Editor>, right: usize) {
    press(h, CMD, Key::N);
    tab_to(h, "World");
    for _ in 0..right {
        press(h, PLAIN, Key::ArrowRight);
    }
    tab_to(h, "Start");
    press(h, PLAIN, Key::Enter);
    set_up(h);
}

/// Enters the layer `digit` names and takes its tool from the tray, which gives the canvas the keyboard.
fn take(h: &mut Harness<'_, Editor>, digit: Key, tool: &str) {
    press(h, Modifiers::ALT, digit);
    h.run_steps(2);
    tab_to(h, tool);
    press(h, PLAIN, Key::Enter);
    h.run_steps(2);
}

/// Moves the map's cursor `n` steps of `key`, longer ones with Shift.
fn go(h: &mut Harness<'_, Editor>, modifiers: Modifiers, key: Key, n: usize) {
    for _ in 0..n {
        press(h, modifiers, key);
    }
    assert!(canvas_focused(h), "the canvas keeps the keyboard: {:?}", focused_label(h));
}

fn put(h: &mut Harness<'_, Editor>) {
    press(h, PLAIN, Key::Space);
}

fn done(h: &mut Harness<'_, Editor>) {
    press(h, PLAIN, Key::Enter);
    until_committed(h);
}

fn many(h: &Harness<'_, Editor>, what: impl Fn(&Payload) -> bool) -> usize {
    h.state().session().map().unwrap().objects().iter().filter(|o| what(o.payload())).count()
}

/// Writes a name at the cursor, with the Label tool in hand.
fn write(h: &mut Harness<'_, Editor>, text: &str) {
    put(h);
    h.event(Event::Text(text.into()));
    done(h);
    let named = many(h, |p| matches!(p, Payload::Label(l) if l.text == text));
    assert_eq!(named, 1, "{text}: {:?}", h.state().said());
}

fn export(m: &Machine, h: &mut Harness<'_, Editor>, name: &'static str) {
    press(h, CMD, Key::E);
    tab_to(h, "Export to a file…");
    m.answers.push(name);
    press(h, PLAIN, Key::Enter);
    wait_for_job(h);
    assert!(read(&m.fs, name).is_some_and(|b| png_width(&b) > 0), "{:?}", h.state().said());
}

/// Streets, houses, a wall, a pond and a name.
#[test]
fn a_city_map_is_made_and_exported_by_keyboard_alone() {
    let m = Machine::new();
    let mut h = m.editor();
    start(&mut h, 1);
    assert_eq!(h.state().session().map().unwrap().kind(), MapKind::City);

    // Two streets that cross at the middle.
    take(&mut h, Key::Num4, "Street, tool");
    go(&mut h, Modifiers::SHIFT, Key::ArrowLeft, 3);
    put(&mut h);
    go(&mut h, Modifiers::SHIFT, Key::ArrowRight, 6);
    put(&mut h);
    done(&mut h);
    go(&mut h, Modifiers::SHIFT, Key::ArrowLeft, 3);
    go(&mut h, Modifiers::SHIFT, Key::ArrowUp, 2);
    put(&mut h);
    go(&mut h, Modifiers::SHIFT, Key::ArrowDown, 4);
    put(&mut h);
    done(&mut h);
    assert_eq!(many(&h, |p| matches!(p, Payload::Line(_))), 2);

    // Houses along the street the cursor is on.
    take(&mut h, Key::Num6, "Houses, tool");
    put(&mut h);
    until_committed(&mut h);
    assert!(many(&h, |p| matches!(p, Payload::Instance { .. })) > 4, "{:?}", h.state().said());

    // A wall round it all.
    take(&mut h, Key::Num5, "Wall, tool");
    go(&mut h, Modifiers::SHIFT, Key::ArrowLeft, 2);
    put(&mut h);
    go(&mut h, Modifiers::SHIFT, Key::ArrowRight, 4);
    put(&mut h);
    go(&mut h, Modifiers::SHIFT, Key::ArrowUp, 4);
    put(&mut h);
    go(&mut h, Modifiers::SHIFT, Key::ArrowLeft, 4);
    put(&mut h);
    done(&mut h);
    assert_eq!(many(&h, |p| matches!(p, Payload::Wall(w) if w.closed)), 1, "{:?}", h.state().said());

    // A pond outside it. Points on one line enclose nothing: that is said, and one more makes a pond of them.
    take(&mut h, Key::Num3, "Area, tool");
    if h.state().draws_rect() {
        // Corner by corner.
        press(&mut h, Modifiers::SHIFT, Key::F6);
        press(&mut h, PLAIN, Key::ArrowRight);
        press(&mut h, PLAIN, Key::F6);
    }
    go(&mut h, Modifiers::SHIFT, Key::ArrowUp, 1);
    put(&mut h);
    for _ in 0..2 {
        go(&mut h, PLAIN, Key::ArrowRight, 5);
        put(&mut h);
    }
    press(&mut h, PLAIN, Key::Enter);
    assert!(h.state().said().unwrap_or_default().contains("on one line"), "{:?}", h.state().said());
    go(&mut h, PLAIN, Key::ArrowDown, 5);
    put(&mut h);
    done(&mut h);
    assert_eq!(many(&h, |p| matches!(p, Payload::Surface(_))), 1, "{:?}", h.state().said());

    take(&mut h, Key::Num7, "Name, tool");
    write(&mut h, "Harrowmere");
    press(&mut h, PLAIN, Key::Escape);
    export(&m, &mut h, "town.png");
}

/// A room with a door, a table, its number and a note.
#[test]
fn a_battle_map_is_made_and_exported_by_keyboard_alone() {
    let m = Machine::new();
    let mut h = m.editor();
    start(&mut h, 2);
    assert_eq!(h.state().session().map().unwrap().kind(), MapKind::Battle);
    let key = crate::tab_key(&h, "Floors");
    take(&mut h, key, "Room, tool");
    if h.state().draws_rect() {
        // Corner by corner.
        press(&mut h, Modifiers::SHIFT, Key::F6);
        press(&mut h, PLAIN, Key::ArrowRight);
        press(&mut h, PLAIN, Key::F6);
    }
    put(&mut h);
    for key in [Key::ArrowRight, Key::ArrowDown, Key::ArrowLeft] {
        go(&mut h, PLAIN, key, 8);
        put(&mut h);
    }
    done(&mut h);
    let key = crate::tab_key(&h, "Walls");
    take(&mut h, key, "Door or window, tool");
    go(&mut h, PLAIN, Key::ArrowUp, 4);
    put(&mut h);
    until_committed(&mut h);
    assert!(plan(&h).is_some_and(|p| matches!(&p.openings[..], [o] if o.kind == OpeningKind::Door)), "{:?}", h.state().said());
    let key = crate::tab_key(&h, "Props");
    take(&mut h, key, "Table, tool");
    go(&mut h, PLAIN, Key::ArrowRight, 4);
    put(&mut h);
    until_committed(&mut h);
    assert!(many(&h, |p| matches!(p, Payload::Instance { .. })) > 1, "a table and its chairs: {:?}", h.state().said());
    let key = crate::tab_key(&h, "Notes");
    take(&mut h, key, "Number rooms, tool");
    until_committed(&mut h);
    assert_eq!(many(&h, |p| matches!(p, Payload::Label(_))), 1, "{:?}", h.state().said());
    let key = crate::tab_key(&h, "Notes");
    take(&mut h, key, "Note, tool");
    go(&mut h, PLAIN, Key::ArrowDown, 2);
    write(&mut h, "Trapdoor");
    press(&mut h, PLAIN, Key::Escape);
    export(&m, &mut h, "room.png");
}
