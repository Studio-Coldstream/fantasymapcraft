//! A Battle map's room, wall, door, delete, join, cut and split tools (R7 B0, B8): by keyboard alone, through their
//! commands.

use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use fantasymapcraft_doc::{Payload, WallPlan};
use fantasymapcraft_ui_egui::Editor;

use crate::{CMD, canvas_focused, click, click_map, focused_label, press, set_up, tab, tab_to, until_committed, until_index};

/// The map's wall plan, if it has one.
pub(crate) fn plan(h: &Harness<'_, Editor>) -> Option<WallPlan> {
    let map = h.state().session().map()?;
    map.objects().iter().find_map(|o| if let Payload::WallPlan(p) = o.payload() { Some(p.clone()) } else { None })
}

/// What was said last, and that the live region holds it.
fn said_live(h: &Harness<'_, Editor>) -> String {
    let said = h.state().said().unwrap_or_default().to_owned();
    // Polite for a result, assertive for a warning.
    // A font's name is said without its version's digits.
    let live = match said.split_once(" sha256.") {
        Some((before, _)) => h.get_by_label_contains(before),
        None => h.get_by_label(&said),
    };
    assert_ne!(live.accesskit_node().live(), egui::accesskit::Live::Off, "the live region says {said:?}");
    said
}

fn presses(h: &mut Harness<'_, Editor>, key: Key, n: usize) {
    for _ in 0..n {
        press(h, Modifiers::NONE, key);
    }
}

/// Takes the tool that Search finds by `name`, by keyboard.
fn by_search(h: &mut Harness<'_, Editor>, name: &str) {
    press(h, CMD, Key::K);
    h.event(egui::Event::Text(name.to_owned()));
    h.run_steps(3);
    press(h, Modifiers::NONE, Key::Enter);
    h.run_steps(2);
}

/// Takes `tool`, and Corners on the bar where it draws a rectangle, by keyboard.
pub(crate) fn by_corners(h: &mut Harness<'_, Editor>, tool: &str) {
    click(h, tool);
    if h.state().draws_rect() {
        press(h, Modifiers::SHIFT, Key::F6);
        assert_eq!(focused_label(h).as_deref(), Some("Rectangle, shape"));
        press(h, Modifiers::NONE, Key::ArrowRight);
        assert!(!h.state().draws_rect(), "{:?}", h.state().said());
        press(h, Modifiers::NONE, Key::F6);
        assert!(canvas_focused(h), "{:?}", focused_label(h));
    }
}

/// By keyboard alone: the Walls tab's Room tool takes four corners from the arrows and Space on half cells and Enter
/// draws the room; the Openings tab's Door or window tool puts a door on the wall under the cursor with Space, Alt
/// and an arrow along the wall slide it, two undos take the slide and the door back, the room staying, and Delete takes the room. Each step
/// is said in the live region, and the canvas keeps egui's focus throughout.
#[test]
fn a_room_and_its_door_are_drawn_slid_and_undone_by_keyboard() {
    let m = crate::Machine::new();
    let mut h = m.editor();
    press(&mut h, CMD, Key::N);
    click(&mut h, "Battle");
    click(&mut h, "Start");
    set_up(&mut h);
    tab(&mut h, "Walls");
    assert!(h.state().tray_tools().contains(&"battle.room"), "{:?}", h.state().tray_tools());
    by_corners(&mut h, "Room, tool");
    assert!(canvas_focused(&h), "the Room tool gives the canvas the keyboard");
    // Four corners, six half cells apart: a room three cells square.
    press(&mut h, Modifiers::NONE, Key::Space);
    for key in [Key::ArrowRight, Key::ArrowDown, Key::ArrowLeft] {
        presses(&mut h, key, 6);
        press(&mut h, Modifiers::NONE, Key::Space);
    }
    let corners = h.state().steps_points().to_vec();
    assert_eq!(corners.len(), 4);
    let cell = h.state().session().map().unwrap().cell_side() as f64 / 1024.0;
    let half = cell / 2.0;
    assert!(corners.iter().all(|p| p.iter().all(|v| ((v / half).round() * half - v).abs() < 1e-6)), "every corner on a half cell: {corners:?}");
    assert!(((corners[1][0] - corners[0][0]) - 3.0 * cell).abs() < 1e-6, "six steps of the arrows are three cells: {corners:?}");
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    let drawn = plan(&h).expect("the room is stored");
    assert_eq!((drawn.rooms.len(), drawn.walls.len(), drawn.openings.len()), (1, 4, 0));
    assert!(said_live(&h).contains("Drew a room"));
    let with_room = h.state().session().map().unwrap().semantic_hash();

    // The door: the cursor is on the room's last corner; three steps up stand it on the middle of the west wall.
    click(&mut h, "Door or window, tool");
    assert!(canvas_focused(&h), "the tool gives the canvas the keyboard");
    presses(&mut h, Key::ArrowUp, 3);
    press(&mut h, Modifiers::NONE, Key::Space);
    until_committed(&mut h);
    let placed = plan(&h).unwrap();
    assert!(matches!(&placed.openings[..], [o] if o.kind == fantasymapcraft_doc::OpeningKind::Door), "{:?}", h.state().said());
    assert!(said_live(&h).contains("Put a door"));
    let with_door = h.state().session().map().unwrap().semantic_hash();

    // Alt and Down slide it along its wall, which runs up or down the page.
    press(&mut h, Modifiers::ALT, Key::ArrowDown);
    until_committed(&mut h);
    let slid = plan(&h).unwrap();
    assert_ne!(slid.openings[0].at, placed.openings[0].at, "the door moved along its wall");
    assert_eq!(slid.openings[0].host, placed.openings[0].host, "on the same wall");
    assert!(said_live(&h).contains("Slid it"));
    assert!(canvas_focused(&h), "the canvas keeps the keyboard");

    // Across the wall they turn it to face that way: out of the room, as the cursor was on the wall and it faced in. Again, it is said so.
    let toward =
        |h: &Harness<'_, Editor>| fantasymapcraft_tools::rooms::seen(h.state().session().map().unwrap()).unwrap().before(slid.openings[0].id, false).unwrap();
    let wall_x = corners[0][0];
    assert!(toward(&h)[0] > wall_x, "a door put from the keyboard on an outer wall faces the room");
    press(&mut h, Modifiers::ALT, Key::ArrowLeft);
    until_committed(&mut h);
    assert!(toward(&h)[0] < wall_x && said_live(&h).contains("Turned it"), "{:?}", h.state().said());
    press(&mut h, Modifiers::ALT, Key::ArrowLeft);
    until_committed(&mut h);
    assert!(toward(&h)[0] < wall_x && said_live(&h).contains("faces that way already"), "{:?}", h.state().said());
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);

    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_eq!(h.state().session().map().unwrap().semantic_hash(), with_door, "one undo takes the slide back");
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_eq!(h.state().session().map().unwrap().semantic_hash(), with_room, "the next takes the door back, the room staying");
    assert!(plan(&h).unwrap().openings.is_empty());

    // Delete: Space inside the room deletes it, said; a Space where there is nothing is a warning that changes nothing.
    tab(&mut h, "Walls");
    by_search(&mut h, "Delete rooms, walls");
    assert!(canvas_focused(&h), "the tool gives the canvas the keyboard");
    presses(&mut h, Key::ArrowRight, 2);
    press(&mut h, Modifiers::NONE, Key::Space);
    until_committed(&mut h);
    assert!(plan(&h).is_none_or(|p| p.rooms.is_empty()), "the room is deleted");
    assert!(said_live(&h).contains("Deleted room"));
    let empty = h.state().session().map().unwrap().semantic_hash();
    press(&mut h, Modifiers::NONE, Key::Space);
    until_committed(&mut h);
    assert_eq!(h.state().session().map().unwrap().semantic_hash(), empty, "nothing there, nothing deleted");
    assert!(said_live(&h).contains("Nothing to delete there"));
}

/// Zoomed in far, an arrow still moves a focused corner of a room being drawn one lattice step (review of #885): the
/// handle steps by the plan's lattice, as the cursor does, so the snap to it does not round the move back.
#[test]
fn zoomed_in_an_arrow_moves_a_focused_corner_one_lattice_step() {
    let m = crate::Machine::new();
    let mut h = m.editor();
    press(&mut h, CMD, Key::N);
    click(&mut h, "Battle");
    click(&mut h, "Start");
    set_up(&mut h);
    tab(&mut h, "Walls");
    by_corners(&mut h, "Room, tool");
    press(&mut h, Modifiers::NONE, Key::Space);
    presses(&mut h, Key::ArrowRight, 4);
    press(&mut h, Modifiers::NONE, Key::Space);
    let cell = h.state().session().map().unwrap().cell_side() as f64 / 1024.0;
    // Zoomed in until a cell spans many times the arrows' plain step of 16 points.
    for _ in 0..16 {
        let (a, b) = (h.state().screen_of([0.0, 0.0]), h.state().screen_of([cell, 0.0]));
        if b.x - a.x >= 320.0 {
            break;
        }
        click(&mut h, "+, zoom in");
    }
    let (a, b) = (h.state().screen_of([0.0, 0.0]), h.state().screen_of([cell, 0.0]));
    assert!(b.x - a.x >= 320.0, "zoomed in: a cell is {} points", b.x - a.x);
    let before = h.state().steps_points().to_vec();
    // The second corner, where the cursor is, on screen.
    h.get_by_label("Point 2 of 2").focus();
    h.run_steps(16);
    press(&mut h, Modifiers::NONE, Key::ArrowDown);
    let after = h.state().steps_points().to_vec();
    assert_eq!(after.len(), 2);
    assert!(after[1][1] > before[1][1] && after[1][0] == before[1][0], "the corner moved down: {before:?} to {after:?}");
    assert!(after[1][1] - before[1][1] <= cell / 2.0 + 1e-6, "by one lattice step: {before:?} to {after:?}");
}

/// Draws a room by keyboard with the Room tool in hand: Space at the cursor, then `side` half cells right, down and left,
/// Space at each, and Enter. The cursor ends on its last corner, its south-west.
fn room_by_keys(h: &mut Harness<'_, Editor>, side: usize) {
    press(h, Modifiers::NONE, Key::Space);
    for key in [Key::ArrowRight, Key::ArrowDown, Key::ArrowLeft] {
        presses(h, key, side);
        press(h, Modifiers::NONE, Key::Space);
    }
    press(h, Modifiers::NONE, Key::Enter);
    until_committed(h);
}

/// By keyboard alone (R7 B8): two rooms side by side with a door in the wall they share; the Walls tab's Join tool
/// reaches each room's node on the canvas by Tab, Enter chooses the first and joins the second, the shared wall and
/// its door going, said in the live region; one undo gives back both rooms and the door, bit for bit. A room's node
/// has egui's focus while it is chosen, and the canvas has it once the join takes the second node away.
#[test]
fn rooms_joined_by_keyboard_and_undone() {
    let m = crate::Machine::new();
    let mut h = m.editor();
    press(&mut h, CMD, Key::N);
    click(&mut h, "Battle");
    click(&mut h, "Start");
    set_up(&mut h);
    tab(&mut h, "Walls");
    by_corners(&mut h, "Room, tool");
    room_by_keys(&mut h, 6);
    // From the first room's south-west corner to its north-east, which is the second room's north-west.
    presses(&mut h, Key::ArrowUp, 6);
    presses(&mut h, Key::ArrowRight, 6);
    room_by_keys(&mut h, 6);
    assert_eq!(plan(&h).unwrap().rooms.len(), 2, "{:?}", h.state().said());
    // A door on the wall they share: the cursor is on the second room's south-west corner, three steps below its middle.
    click(&mut h, "Door or window, tool");
    presses(&mut h, Key::ArrowUp, 3);
    press(&mut h, Modifiers::NONE, Key::Space);
    until_committed(&mut h);
    let before = plan(&h).unwrap();
    let shared = before.walls.iter().find(|w| w.left.is_some() && w.right.is_some()).unwrap().id;
    assert!(matches!(&before.openings[..], [o] if o.host == shared), "the door is on the shared wall: {:?}", h.state().said());
    let with_door = h.state().session().map().unwrap().semantic_hash();

    tab(&mut h, "Walls");
    by_search(&mut h, "Join rooms");
    assert!(canvas_focused(&h), "the Join tool gives the canvas the keyboard");
    tab_to(&mut h, "Room 1");
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(4);
    assert!(said_live(&h).contains("Room 1 chosen"), "{:?}", h.state().said());
    assert_eq!(focused_label(&h).as_deref(), Some("Room 1"), "the chosen room keeps the keyboard");
    assert_eq!(h.get_by_label("Room 1").accesskit_node().toggled(), Some(egui::accesskit::Toggled::True), "the chosen room says so");
    press(&mut h, Modifiers::NONE, Key::Tab);
    assert_eq!(focused_label(&h).as_deref(), Some("Room 2"), "Tab goes to the next room");
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    let joined = plan(&h).unwrap();
    assert_eq!(joined.rooms.len(), 1, "{:?}", h.state().said());
    assert!(joined.openings.is_empty() && joined.walls.iter().all(|w| w.id != shared), "the shared wall goes with its door");
    let said = said_live(&h);
    assert!(said.contains("Joined rooms 1 and 2") && said.contains("went with its wall"), "{said}");
    h.run_steps(4);
    assert!(canvas_focused(&h), "the joined room's node is gone: the canvas has the keyboard");

    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_eq!(h.state().session().map().unwrap().semantic_hash(), with_door, "one undo parts them, the door back");
    assert_eq!(plan(&h).unwrap(), before);
}

/// By keyboard alone (R7 B8): Cut takes a corner out of a room drawn with Room, its corners placed as Room's are;
/// Split divides it along a line of two points; each is said, and a cut that reaches into no room is said as a warning
/// and changes nothing.
#[test]
fn a_room_cut_and_split_by_keyboard() {
    let m = crate::Machine::new();
    let mut h = m.editor();
    press(&mut h, CMD, Key::N);
    click(&mut h, "Battle");
    click(&mut h, "Start");
    set_up(&mut h);
    tab(&mut h, "Floors");
    by_corners(&mut h, "Room, tool");
    room_by_keys(&mut h, 8);
    let room = plan(&h).unwrap().rooms[0].id;
    // The cursor is on the south-west corner: a square of two half cells over it, half inside the room.
    by_search(&mut h, "Cut a room");
    assert!(canvas_focused(&h), "the Cut tool gives the canvas the keyboard");
    presses(&mut h, Key::ArrowLeft, 2);
    presses(&mut h, Key::ArrowUp, 2);
    room_by_keys(&mut h, 4);
    let cut = plan(&h).unwrap();
    assert_eq!(cut.rooms.len(), 1, "{:?}", h.state().said());
    assert!(cut.walls.len() > 4, "the cut corner has walls of its own: {}", cut.walls.len());
    assert!(said_live(&h).contains("Cut a shape out of room"), "{:?}", h.state().said());
    // Far from any room, a cut is a warning that changes nothing.
    let now = h.state().session().map().unwrap().semantic_hash();
    presses(&mut h, Key::ArrowLeft, 12);
    room_by_keys(&mut h, 2);
    assert_eq!(h.state().session().map().unwrap().semantic_hash(), now, "nothing cut");
    assert!(said_live(&h).contains("reaches into no room"), "{:?}", h.state().said());
    press(&mut h, Modifiers::NONE, Key::Escape);
    // Split from above the room's top-left quarter straight down past its bottom.
    by_search(&mut h, "Split a room");
    presses(&mut h, Key::ArrowRight, 18);
    presses(&mut h, Key::ArrowUp, 14);
    press(&mut h, Modifiers::NONE, Key::Space);
    presses(&mut h, Key::ArrowDown, 12);
    press(&mut h, Modifiers::NONE, Key::Space);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    let split = plan(&h).unwrap();
    assert_eq!(split.rooms.len(), 2, "{:?}", h.state().said());
    assert!(split.rooms.iter().any(|r| r.id == room), "the larger part keeps the room's id");
    assert!(said_live(&h).contains("Split room"), "{:?}", h.state().said());
}

/// A drag from a corner of a room or a wall being drawn moves that corner, to the lattice, and adds no point (review
/// of #885: the handles were focusable but not draggable); Escape during a drag puts the corner back.
#[test]
fn a_drag_from_a_corner_of_a_room_or_a_wall_being_drawn_moves_it() {
    let m = crate::Machine::new();
    let mut h = m.editor();
    press(&mut h, CMD, Key::N);
    click(&mut h, "Battle");
    click(&mut h, "Start");
    set_up(&mut h);
    tab(&mut h, "Walls");
    let cell = h.state().session().map().unwrap().cell_side() as f64 / 1024.0;
    for tool in ["Room, tool", "Wall, tool"] {
        by_corners(&mut h, tool);
        press(&mut h, Modifiers::NONE, Key::Space);
        presses(&mut h, Key::ArrowRight, 4);
        press(&mut h, Modifiers::NONE, Key::Space);
        presses(&mut h, Key::ArrowDown, 4);
        press(&mut h, Modifiers::NONE, Key::Space);
        let before = h.state().steps_points().to_vec();
        let from = before[1];
        let to = [from[0] + 1.6 * cell, from[1] - 0.9 * cell];
        crate::drag_map(&mut h, &[from, [from[0] + 0.5 * cell, from[1]], to], Modifiers::NONE);
        let after = h.state().steps_points().to_vec();
        assert_eq!(after.len(), before.len(), "{tool}: a drag adds no point");
        assert!(after[1] != from && after[0] == before[0] && after[2] == before[2], "{tool}: the corner dragged moved alone: {before:?} to {after:?}");
        let half = cell / 2.0;
        assert!(after[1].iter().all(|v| ((v / half).round() * half - v).abs() < 1e-6), "{tool}: on the lattice: {after:?}");
        assert!((after[1][0] - to[0]).abs() <= half && (after[1][1] - to[1]).abs() <= half, "{tool}: where it was dropped: {after:?}");
        // Escape mid-drag puts it back.
        let moved = after[1];
        let at = [h.state().screen_of(moved), h.state().screen_of([moved[0] + cell, moved[1] + cell])];
        h.event(egui::Event::PointerMoved(at[0]));
        h.step();
        h.event(egui::Event::PointerButton { pos: at[0], button: egui::PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
        h.step();
        h.event(egui::Event::PointerMoved(at[1]));
        h.step();
        press(&mut h, Modifiers::NONE, Key::Escape);
        h.event(egui::Event::PointerButton { pos: at[1], button: egui::PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
        h.run_steps(2);
        assert_eq!(h.state().steps_points().get(1), Some(&moved), "{tool}: Escape puts the corner back");
        assert_eq!(h.state().steps_points().len(), before.len(), "{tool}: nothing placed");
        press(&mut h, Modifiers::NONE, Key::Escape);
        press(&mut h, Modifiers::NONE, Key::Escape);
    }
}

/// A new Battle map with one room, a door in the middle of its south wall.
fn a_room_with_a_door(h: &mut Harness<'_, Editor>) {
    press(h, CMD, Key::N);
    click(h, "Battle");
    click(h, "Start");
    set_up(h);
    tab(h, "Walls");
    by_corners(h, "Room, tool");
    room_by_keys(h, 6);
    // The cursor is on the room's south-west corner.
    click(h, "Door or window, tool");
    presses(h, Key::ArrowRight, 3);
    press(h, Modifiers::NONE, Key::Space);
    until_committed(h);
}

/// A door's Shape folded away in Properties stays so when Properties is come back to, by F6 or opened again, the keyboard at what
/// is seen; F2 asks for the kind, and shows it.
#[test]
fn a_doors_folded_settings_open_only_for_f2() {
    use egui::accesskit::Role;
    let m = crate::Machine::new();
    let mut h = m.editor();
    a_room_with_a_door(&mut h);
    press(&mut h, Modifiers::NONE, Key::V);
    until_index(&mut h);
    tab_to(&mut h, "Door, shut, on room 1's south wall");
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(4);
    assert!(h.state().selected_opening().is_some());
    let open = |h: &Harness<'_, Editor>| h.get_by_role_and_label(Role::Button, "Door").accesskit_node().data().is_expanded();
    click(&mut h, "Properties ›");
    h.run_steps(2);
    assert_eq!((open(&h), focused_label(&h).as_deref()), (Some(true), Some("Door, kind")), "an ordinary way in goes to the kind");
    h.get_by_role_and_label(Role::Button, "Door").focus();
    h.run_steps(1);
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(open(&h), Some(false));
    // Round by F6, back into the sheet.
    let mut came = false;
    for _ in 0..6 {
        press(&mut h, Modifiers::NONE, Key::F6);
        came |= focused_label(&h).as_deref() == Some("Close");
        assert_eq!(open(&h), Some(false));
    }
    assert!(came, "F6 comes to the sheet");
    click(&mut h, "Close");
    click(&mut h, "Properties ›");
    h.run_steps(2);
    assert_eq!((open(&h), focused_label(&h).as_deref()), (Some(false), Some("Close")));
    press(&mut h, Modifiers::NONE, Key::F2);
    h.run_steps(4);
    assert_eq!((open(&h), focused_label(&h).as_deref()), (Some(true), Some("Door, kind")));
}

/// A door selected alone is not deleted unseen while another tool is in hand: Delete shows it again first, and then takes it.
#[test]
fn a_door_selected_before_a_tool_is_shown_before_it_is_deleted() {
    let m = crate::Machine::new();
    let mut h = m.editor();
    a_room_with_a_door(&mut h);
    press(&mut h, Modifiers::NONE, Key::V);
    until_index(&mut h);
    tab_to(&mut h, "Door, shut, on room 1's south wall");
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(4);
    let door = h.state().selected_opening();
    assert!(door.is_some());
    click(&mut h, "Door or window, tool");
    assert_eq!(h.state().selected_opening(), door, "it stays selected");
    let doors = |h: &Harness<'_, Editor>| plan(h).unwrap().openings.len();
    press(&mut h, Modifiers::NONE, Key::Delete);
    until_committed(&mut h);
    assert_eq!((doors(&h), h.state().selected_opening()), (1, door), "{:?}", h.state().said());
    press(&mut h, Modifiers::NONE, Key::Delete);
    until_committed(&mut h);
    assert_eq!(doors(&h), 0, "{:?}", h.state().said());
}

/// One door picked out of its plan (R7): with Select in hand a click on the door selects it alone, not the plan, and
/// Escape clears it; by keyboard, Tab reaches the door's node on the canvas, named for what and where it is, and
/// Enter selects it, said in the live region and shown in its node's state. The arrows slide it along its wall;
/// Properties (F2) gives its kind and state, each changed through `battle.set_opening`; Delete takes it alone, the
/// room and its walls staying; each was one undo step, and undoing them all gives back the plan bit for bit.
#[test]
fn one_door_picked_slid_changed_deleted() {
    use fantasymapcraft_doc::{OpeningKind, OpeningState};
    let m = crate::Machine::new();
    let mut h = m.editor();
    a_room_with_a_door(&mut h);
    let before = plan(&h).unwrap();
    let door = before.openings[0];
    let name = "Door, shut, on room 1's south wall";

    // A click on it selects it alone.
    press(&mut h, Modifiers::NONE, Key::V);
    until_index(&mut h);
    let wall = before.walls.iter().find(|w| w.id == door.host).unwrap();
    let sub = before.sub_quanta() as f64 / 1024.0;
    let t = (door.at as f64 + door.width as f64 / 2.0) / ((wall.b.x - wall.a.x).abs().max((wall.b.y - wall.a.y).abs()) as f64);
    let middle = [(wall.a.x as f64 + (wall.b.x - wall.a.x) as f64 * t) * sub, (wall.a.y as f64 + (wall.b.y - wall.a.y) as f64 * t) * sub];
    click_map(&mut h, middle, Modifiers::NONE);
    assert!(h.state().selected_opening().is_some_and(|(_, id)| id == door.id), "{:?}", h.state().said());
    assert!(h.state().selection().is_empty(), "the plan itself is not selected");
    assert!(said_live(&h).contains(&format!("Selected {name}")), "{:?}", h.state().said());
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert!(h.state().selected_opening().is_none());

    // By keyboard: its node, then Enter.
    tab_to(&mut h, name);
    // Its node (the context bar names the selection too).
    let node = |h: &Harness<'_, Editor>| {
        let n = h.query_by(|n| n.label().as_deref() == Some(name) && n.role() == egui::accesskit::Role::Button).expect("the door's node");
        (n.value(), n.accesskit_node().toggled())
    };
    assert_eq!(node(&h).0.as_deref(), Some("shut"), "its state");
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(4);
    assert!(h.state().selected_opening().is_some_and(|(_, id)| id == door.id));
    assert!(said_live(&h).contains(&format!("Selected {name}")), "{:?}", h.state().said());
    assert_eq!(node(&h).1, Some(egui::accesskit::Toggled::True), "its node says it is selected");
    // An arrow along the wall slides it a step, the keyboard staying on its node.
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    until_committed(&mut h);
    let slid = plan(&h).unwrap().openings[0];
    // Its middle's x on the map: the right arrow moved it east, whichever way its wall runs.
    let east = |o: &fantasymapcraft_doc::PlanOpening| {
        let len = (wall.b.x - wall.a.x).abs().max((wall.b.y - wall.a.y).abs()) as f64;
        wall.a.x as f64 + (wall.b.x - wall.a.x) as f64 * (o.at as f64 + o.width as f64 / 2.0) / len
    };
    assert!(slid.id == door.id && slid.host == door.host && east(&slid) > east(&door), "{slid:?} from {door:?}");
    assert!(said_live(&h).contains("Slid it"), "{:?}", h.state().said());
    assert_eq!(focused_label(&h).as_deref(), Some(name));

    // Properties: the kind chosen has the keyboard; the right arrow makes it the next kind, a double door.
    press(&mut h, Modifiers::NONE, Key::F2);
    h.run_steps(4);
    assert_eq!(focused_label(&h).as_deref(), Some("Door, kind"));
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    until_committed(&mut h);
    assert_eq!(plan(&h).unwrap().openings[0].kind, OpeningKind::DoubleDoor);
    assert!(said_live(&h).contains("Now Double door, shut"), "{:?}", h.state().said());
    click(&mut h, "Open, state");
    until_committed(&mut h);
    let changed = plan(&h).unwrap().openings[0];
    assert_eq!((changed.id, changed.at, changed.state), (door.id, slid.at, OpeningState::Open));

    // Delete takes it alone.
    tab_to(&mut h, "Double door, open");
    press(&mut h, Modifiers::NONE, Key::Delete);
    until_committed(&mut h);
    let after = plan(&h).unwrap();
    assert!(after.openings.is_empty() && after.walls == before.walls && after.rooms == before.rooms, "only the door goes");
    assert!(said_live(&h).contains("Deleted Double door, open"), "{:?}", h.state().said());
    h.run_steps(4);
    assert!(h.state().selected_opening().is_none(), "it left the selection");
    assert!(canvas_focused(&h), "its node is gone: the canvas has the keyboard");

    for _ in 0..4 {
        press(&mut h, CMD, Key::Z);
        until_committed(&mut h);
    }
    assert_eq!(plan(&h).unwrap(), before, "four steps, four undos");
}

/// A Split line from one corner of a room to the opposite one splits it (review of #889): the line meets the room only
/// at its ends' corners and inside, so what it reaches is found by its stretch inside the room, not by a crossing; a
/// line along a wall alone reaches into no room, said, and changes nothing.
#[test]
fn a_room_split_corner_to_corner_by_keyboard() {
    let m = crate::Machine::new();
    let mut h = m.editor();
    press(&mut h, CMD, Key::N);
    click(&mut h, "Battle");
    click(&mut h, "Start");
    set_up(&mut h);
    tab(&mut h, "Floors");
    by_corners(&mut h, "Room, tool");
    room_by_keys(&mut h, 8);
    // The cursor is on the south-west corner. Along the south wall alone first: no room.
    by_search(&mut h, "Split a room");
    let now = h.state().session().map().unwrap().semantic_hash();
    press(&mut h, Modifiers::NONE, Key::Space);
    presses(&mut h, Key::ArrowRight, 8);
    press(&mut h, Modifiers::NONE, Key::Space);
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(4);
    assert_eq!(h.state().session().map().unwrap().semantic_hash(), now, "nothing split");
    assert!(said_live(&h).contains("crosses no room"), "{:?}", h.state().said());
    press(&mut h, Modifiers::NONE, Key::Escape);
    // From the south-west corner to the north-east one.
    by_search(&mut h, "Split a room");
    presses(&mut h, Key::ArrowLeft, 8);
    press(&mut h, Modifiers::NONE, Key::Space);
    presses(&mut h, Key::ArrowRight, 8);
    presses(&mut h, Key::ArrowUp, 8);
    press(&mut h, Modifiers::NONE, Key::Space);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert_eq!(plan(&h).unwrap().rooms.len(), 2, "{:?}", h.state().said());
    assert!(said_live(&h).contains("Split room"), "{:?}", h.state().said());
}

/// A Cut outline drawn by keyboard on a room's own corners reaches into it and cuts it away (review of #889): its edges
/// lie along the room's walls, so what it reaches is found by the insides they share, not by a crossing.
#[test]
fn a_room_cut_on_its_own_corners_by_keyboard() {
    let m = crate::Machine::new();
    let mut h = m.editor();
    press(&mut h, CMD, Key::N);
    click(&mut h, "Battle");
    click(&mut h, "Start");
    set_up(&mut h);
    tab(&mut h, "Floors");
    by_corners(&mut h, "Room, tool");
    room_by_keys(&mut h, 8);
    // The cursor is on the south-west corner: back to the north-west one, and round the room again.
    by_search(&mut h, "Cut a room");
    presses(&mut h, Key::ArrowUp, 8);
    room_by_keys(&mut h, 8);
    assert!(plan(&h).is_none_or(|p| p.rooms.is_empty()), "{:?}", h.state().said());
    assert!(said_live(&h).contains("Cut away all of room"), "{:?}", h.state().said());
}

/// A door selected alone belongs to its plan object (review of #891): when that plan is replaced by another whose
/// first door has the same id, the selection is dropped, said, and Delete takes nothing of the new plan; a door of a
/// plan object that is locked is reached by no node and cannot be selected, said; one selected leaves the selection
/// when its plan is locked.
#[test]
fn a_selected_door_follows_its_own_plan_and_its_locks() {
    let m = crate::Machine::new();
    let mut h = m.editor();
    press(&mut h, CMD, Key::N);
    click(&mut h, "Battle");
    click(&mut h, "Start");
    set_up(&mut h);
    let door_on = |h: &mut Harness<'_, Editor>, x0: f64| {
        h.state_mut().run("battle.room", serde_json::json!({ "corners": [[x0, 0.0], [x0 + 384.0, 0.0], [x0 + 384.0, 384.0], [x0, 384.0]] }));
        until_committed(h);
        let wall = plan(h).unwrap().walls.iter().find(|w| w.a.y == 0 && w.b.y == 0).unwrap().id;
        h.state_mut().run("battle.opening", serde_json::json!({ "wall": wall, "at": 96.0 }));
        until_committed(h);
    };
    door_on(&mut h, 0.0);
    let object = |h: &Harness<'_, Editor>| {
        let map = h.state().session().map().unwrap();
        map.objects().iter().find(|o| matches!(o.payload(), Payload::WallPlan(_))).unwrap().id()
    };
    let first = object(&h);
    let door = plan(&h).unwrap().openings[0].id;
    let name = "Door, shut, on room 1's north wall";
    press(&mut h, Modifiers::NONE, Key::V);
    tab_to(&mut h, name);
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(h.state().selected_opening(), Some((first, door)), "{:?}", h.state().said());
    // The plan replaced by another, whose door has the same id, between two frames (as an agent's edits can be).
    h.state_mut().run("object.delete", serde_json::json!({ "ids": [first.raw()] }));
    h.state_mut().run("battle.wall", serde_json::json!({ "steps": [[1024.0, 0.0], [1408.0, 0.0]] }));
    h.state_mut().run("battle.opening", serde_json::json!({ "wall": 1, "at": 96.0 }));
    until_committed(&mut h);
    let second = object(&h);
    assert_ne!(second, first);
    assert_eq!(plan(&h).unwrap().openings[0].id, door, "the new plan's door has the same id");
    press(&mut h, Modifiers::NONE, Key::Delete);
    h.run_steps(4);
    assert_eq!(plan(&h).unwrap().openings.len(), 1, "the new plan's door stays");
    assert!(h.state().selected_opening().is_none(), "the old door left the selection");
    // The new plan locked: its door has no node, and the door selected first leaves the selection.
    let name = "Door, shut, on wall 1";
    tab_to(&mut h, name);
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(h.state().selected_opening(), Some((second, door)), "{:?}", h.state().said());
    h.state_mut().run("object.set_locked", serde_json::json!({ "ids": [second.raw()], "locked": true }));
    until_committed(&mut h);
    h.run_steps(2);
    assert!(h.state().selected_opening().is_none(), "a door of a locked plan leaves the selection");
    assert!(h.state().said().is_some_and(|s| s.contains("left the selection")), "{:?}", h.state().said());
    assert!(h.query_by(|n| n.label().as_deref() == Some(name) && n.role() == egui::accesskit::Role::Button).is_none(), "no node for a locked plan's door");
}

/// By keyboard alone (R7 B1): with a room drawn, the Ground tab's Area tool draws water inside it on its floor and,
/// a half cell out of it, under it, in the layer of water (D338), each said with where; on the Floors tab an area lies on the floors wherever it is. Its
/// points stand on the bar's lattice. Properties (F2) bares the ground round the rooms and gives its stone back.
#[test]
fn ground_drawn_by_keyboard_lies_on_the_floor_inside_a_room_and_under_it_outside() {
    use fantasymapcraft_doc::{CoreKind, Surface, SurfaceKind};
    let m = crate::Machine::new();
    let mut h = m.editor();
    press(&mut h, CMD, Key::N);
    click(&mut h, "Battle");
    click(&mut h, "Start");
    set_up(&mut h);
    tab(&mut h, "Walls");
    by_corners(&mut h, "Room, tool");
    room_by_keys(&mut h, 6);
    let areas = |h: &Harness<'_, Editor>, core: CoreKind| -> Vec<Surface> {
        let map = h.state().session().map().unwrap();
        let ids = map.layer(core).unwrap().nodes.iter().flat_map(|n| n.objects().to_vec());
        ids.filter_map(|id| if let Payload::Surface(s) = map.object(id)?.payload() { Some(s.clone()) } else { None }).collect()
    };
    // The cursor is on the room's south-west corner: one step in from it, then two steps square.
    tab(&mut h, "Ground");
    by_corners(&mut h, "Area, tool");
    press(&mut h, Modifiers::SHIFT, Key::F6);
    tab_to(&mut h, "Grass, kind of area");
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    assert_eq!(focused_label(&h).as_deref(), Some("Water, kind of area"));
    press(&mut h, Modifiers::NONE, Key::F6);
    assert!(canvas_focused(&h), "{:?}", focused_label(&h));
    press(&mut h, Modifiers::NONE, Key::ArrowUp);
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    let square = |h: &mut Harness<'_, Editor>| {
        press(h, Modifiers::NONE, Key::Space);
        for key in [Key::ArrowRight, Key::ArrowUp, Key::ArrowLeft] {
            presses(h, key, 2);
            press(h, Modifiers::NONE, Key::Space);
        }
        press(h, Modifiers::NONE, Key::Enter);
        until_committed(h);
        presses(h, Key::ArrowDown, 2);
    };
    square(&mut h);
    let pool = areas(&h, CoreKind::BattleFloors);
    assert!(matches!(&pool[..], [Surface { kind: SurfaceKind::Water, .. }]), "{:?}", h.state().said());
    let half = h.state().session().map().unwrap().cell_side() / 2;
    assert!(pool[0].area.rings().flat_map(|r| r.points()).all(|p| p.x % half == 0 && p.y % half == 0), "on half cells: {pool:?}");
    assert!(said_live(&h).contains("Drew Water, on the floors."));
    // Two steps left, half of it is out of the room.
    presses(&mut h, Key::ArrowLeft, 2);
    square(&mut h);
    // Water outside a room has a layer of its own.
    assert_eq!((areas(&h, CoreKind::BattleFloors).len(), areas(&h, CoreKind::BattleWater).len()), (1, 1));
    assert!(said_live(&h).contains("It lies under 1 room"));
    press(&mut h, Modifiers::NONE, Key::Escape);
    tab(&mut h, "Floors");
    by_corners(&mut h, "Area, tool");
    square(&mut h);
    assert_eq!((areas(&h, CoreKind::BattleFloors).len(), areas(&h, CoreKind::BattleWater).len()), (2, 1));
    press(&mut h, Modifiers::NONE, Key::Escape);

    tab(&mut h, "Ground");
    press(&mut h, Modifiers::NONE, Key::F2);
    h.run_steps(4);
    let lies = |h: &Harness<'_, Editor>| h.state().session().map().unwrap().settings().ground;
    use fantasymapcraft_doc::GroundCover::{Grass, Stone};
    assert_eq!(lies(&h), Some(Stone));
    assert_eq!(focused_label(&h).as_deref(), Some("Rock, lies on"));
    for (on, said) in [(Some(Grass), "The map lies on grass."), (None, "The map lies on nothing."), (Some(Stone), "The map lies on rock.")] {
        press(&mut h, Modifiers::NONE, Key::ArrowRight);
        until_committed(&mut h);
        assert_eq!(lies(&h), on);
        assert!(said_live(&h).contains(said));
    }
}

/// By keyboard alone (R7 B10): the Ground tab's Cave tool digs round four points, the bar's Tunnel digs along two and
/// joins the cave, and Fill in puts rock back; each said, one undo step each.
#[test]
fn a_cave_is_dug_joined_by_a_tunnel_and_filled_in_by_keyboard() {
    use fantasymapcraft_doc::SurfaceKind;
    let m = crate::Machine::new();
    let mut h = m.editor();
    press(&mut h, CMD, Key::N);
    click(&mut h, "Battle");
    click(&mut h, "Start");
    set_up(&mut h);
    let caves = |h: &Harness<'_, Editor>| -> Vec<fantasymapcraft_geom::MultiPolygon> {
        let of = |p: &Payload| if let Payload::Surface(s) = p { (s.kind == SurfaceKind::Cave).then(|| s.area.clone()) } else { None };
        h.state().session().map().unwrap().objects().iter().filter_map(|o| of(o.payload())).collect()
    };
    let wide = |m: &fantasymapcraft_geom::MultiPolygon| m.bounds().map_or(0, |b| b.max().x - b.min().x);
    tab(&mut h, "Ground");
    tab_to(&mut h, "Cave, tool");
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(2);
    assert!(canvas_focused(&h), "{:?}", focused_label(&h));
    press(&mut h, Modifiers::NONE, Key::Space);
    for key in [Key::ArrowRight, Key::ArrowUp, Key::ArrowLeft] {
        presses(&mut h, key, 6);
        press(&mut h, Modifiers::NONE, Key::Space);
    }
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    let dug = caves(&h);
    assert_eq!(dug.len(), 1, "{:?}", h.state().said());
    assert!(said_live(&h).contains("Dug a cave."));

    // Into the bar, whose first choice is the shape; the canvas has the keyboard again after.
    press(&mut h, Modifiers::SHIFT, Key::F6);
    assert_eq!(focused_label(&h).as_deref(), Some("Outline, shape"));
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    assert_eq!(focused_label(&h).as_deref(), Some("Tunnel, shape"));
    assert!(said_live(&h).contains("Digs along a line."));
    press(&mut h, Modifiers::NONE, Key::F6);
    assert!(canvas_focused(&h), "{:?}", focused_label(&h));
    presses(&mut h, Key::ArrowDown, 3);
    press(&mut h, Modifiers::NONE, Key::Space);
    presses(&mut h, Key::ArrowLeft, 8);
    press(&mut h, Modifiers::NONE, Key::Space);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    let joined = caves(&h);
    assert!(joined.len() == 1 && wide(&joined[0]) > wide(&dug[0]), "{:?}", h.state().said());
    assert!(said_live(&h).contains("Dug into the cave there."));

    tab_to(&mut h, "Fill in, rock");
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(said_live(&h).contains("Puts rock back into caves."));
    press(&mut h, Modifiers::NONE, Key::F6);
    assert!(canvas_focused(&h), "{:?}", focused_label(&h));
    press(&mut h, Modifiers::NONE, Key::Space);
    presses(&mut h, Key::ArrowRight, 4);
    press(&mut h, Modifiers::NONE, Key::Space);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert!(said_live(&h).contains("Filled in with rock."));
    assert_ne!(caves(&h), joined);
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_eq!(caves(&h), joined, "one undo step");
}

/// By keyboard alone (R7 B2): Restyle turns the wall under the cursor timber and leaves the others, gives a room it is
/// inside another floor, and with the bar's choice the material all round; each said, one undo step each.
#[test]
fn a_wall_and_a_rooms_floor_are_restyled_by_keyboard() {
    use fantasymapcraft_doc::{FloorKind, WallMaterial};
    let m = crate::Machine::new();
    let mut h = m.editor();
    press(&mut h, CMD, Key::N);
    click(&mut h, "Battle");
    click(&mut h, "Start");
    set_up(&mut h);
    tab(&mut h, "Walls");
    by_corners(&mut h, "Room, tool");
    room_by_keys(&mut h, 6);
    let timber = |h: &Harness<'_, Editor>| plan(h).unwrap().walls.iter().filter(|w| w.material == WallMaterial::Timber).count();
    let floor = |h: &Harness<'_, Editor>| plan(h).unwrap().rooms[0].floor;
    let was = floor(&h);

    by_search(&mut h, "Restyle rooms");
    press(&mut h, Modifiers::SHIFT, Key::F6);
    assert_eq!(focused_label(&h).as_deref(), Some("Flagstone, floor"));
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    tab_to(&mut h, "Stone, walls of");
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    assert_eq!(focused_label(&h).as_deref(), Some("Timber, walls of"));
    press(&mut h, Modifiers::NONE, Key::F6);
    assert!(canvas_focused(&h), "{:?}", focused_label(&h));
    // From the room's south-west corner to the middle of its west wall.
    presses(&mut h, Key::ArrowUp, 3);
    press(&mut h, Modifiers::NONE, Key::Space);
    until_committed(&mut h);
    assert_eq!((timber(&h), floor(&h)), (1, was), "{:?}", h.state().said());
    assert!(said_live(&h).contains("is Timber now."));
    presses(&mut h, Key::ArrowRight, 3);
    press(&mut h, Modifiers::NONE, Key::Space);
    until_committed(&mut h);
    assert_eq!((timber(&h), floor(&h)), (1, FloorKind::Planks));
    assert!(said_live(&h).contains("now: Planks floor."));
    press(&mut h, Modifiers::SHIFT, Key::F6);
    tab_to(&mut h, "All walls of a room with its floor");
    press(&mut h, Modifiers::NONE, Key::Space);
    press(&mut h, Modifiers::NONE, Key::F6);
    press(&mut h, Modifiers::NONE, Key::Space);
    until_committed(&mut h);
    assert_eq!(timber(&h), plan(&h).unwrap().walls.len(), "{:?}", h.state().said());
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_eq!(timber(&h), 1);
}

/// A wall restyled like the one in line with it becomes one with it, under the lower id: what is said names the wall
/// there is (review of #903).
#[test]
fn a_restyled_wall_that_joins_another_is_said_by_the_wall_there_is() {
    let m = crate::Machine::new();
    let mut h = m.editor();
    press(&mut h, CMD, Key::N);
    click(&mut h, "Battle");
    click(&mut h, "Start");
    set_up(&mut h);
    tab(&mut h, "Walls");
    for timber in [false, true] {
        click(&mut h, "Wall, tool");
        if timber {
            click(&mut h, "Timber, walls of");
            press(&mut h, Modifiers::SHIFT, Key::F6);
            press(&mut h, Modifiers::NONE, Key::F6);
        }
        assert!(canvas_focused(&h), "{:?}", focused_label(&h));
        press(&mut h, Modifiers::NONE, Key::Space);
        presses(&mut h, Key::ArrowRight, 4);
        press(&mut h, Modifiers::NONE, Key::Space);
        press(&mut h, Modifiers::NONE, Key::Enter);
        until_committed(&mut h);
    }
    let walls: Vec<u64> = plan(&h).unwrap().walls.iter().map(|w| w.id).collect();
    assert_eq!(walls.len(), 2);
    by_search(&mut h, "Restyle rooms");
    click(&mut h, "Stone, walls of");
    press(&mut h, Modifiers::SHIFT, Key::F6);
    press(&mut h, Modifiers::NONE, Key::F6);
    presses(&mut h, Key::ArrowLeft, 2);
    press(&mut h, Modifiers::NONE, Key::Space);
    until_committed(&mut h);
    let left = plan(&h).unwrap().walls;
    assert_eq!(left.len(), 1, "{:?}", h.state().said());
    assert!(said_live(&h).contains(&format!("wall {}.", left[0].id)), "{}", said_live(&h));
}

/// By keyboard alone (R7 B5): the Props tab's Table tool puts a table with six chairs, up and down the page, at the
/// cursor on the bar's lattice, in one undo step.
#[test]
fn a_table_with_chairs_is_put_by_keyboard() {
    let m = crate::Machine::new();
    let mut h = m.editor();
    press(&mut h, CMD, Key::N);
    click(&mut h, "Battle");
    click(&mut h, "Start");
    set_up(&mut h);
    let placed = |h: &Harness<'_, Editor>| -> Vec<(String, fantasymapcraft_doc::Xform)> {
        let of = |o: &fantasymapcraft_doc::Object| match o.payload() {
            Payload::Instance { xform, .. } => Some((o.content().name.clone(), *xform)),
            _ => None,
        };
        h.state().session().map().unwrap().objects().iter().filter_map(|o| of(o)).collect()
    };
    let before = placed(&h).len();
    tab(&mut h, "Props");
    click(&mut h, "Table, tool");
    press(&mut h, Modifiers::SHIFT, Key::F6);
    assert_eq!(focused_label(&h).as_deref(), Some("By chance, chairs"));
    presses(&mut h, Key::ArrowRight, 2);
    tab_to(&mut h, "Across, table stands");
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    press(&mut h, Modifiers::NONE, Key::F6);
    assert!(canvas_focused(&h), "{:?}", focused_label(&h));
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    press(&mut h, Modifiers::NONE, Key::Space);
    until_committed(&mut h);
    let now = placed(&h);
    assert_eq!(now.iter().filter(|(n, _)| n == "Chair").count(), 6, "{:?}", h.state().said());
    assert!(said_live(&h).contains("Put a table with 6 chairs."));
    let table = now.iter().find(|(n, _)| n == "Table").unwrap().1;
    let half = h.state().session().map().unwrap().cell_side() / 2;
    assert_eq!((table.x % half, table.y % half), (0, 0));
    // Up and down the page: its chairs stand to its left and right, not above and below.
    let wide = |axis: fn(&fantasymapcraft_doc::Xform) -> i64| now.iter().filter(|(n, _)| n == "Chair").all(|(_, c)| (axis(c) - axis(&table)).abs() > half / 2);
    assert!(wide(|c| c.x));
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_eq!(placed(&h).len(), before);
}

/// By keyboard alone (R7 B6): Number rooms on Notes numbers the rooms that have no number, and says it; Label writes a
/// note there, and, with Room number chosen on its bar, a number.
#[test]
fn rooms_are_numbered_and_notes_written_by_keyboard() {
    let m = crate::Machine::new();
    let mut h = m.editor();
    press(&mut h, CMD, Key::N);
    click(&mut h, "Battle");
    click(&mut h, "Start");
    set_up(&mut h);
    tab(&mut h, "Walls");
    by_corners(&mut h, "Room, tool");
    room_by_keys(&mut h, 6);
    press(&mut h, Modifiers::NONE, Key::Escape);
    let labels = |h: &Harness<'_, Editor>| -> Vec<(String, String)> {
        let map = h.state().session().map().unwrap();
        let of =
            map.objects().iter().filter_map(|o| if let Payload::Label(l) = o.payload() { Some((l.style.as_str().to_owned(), l.text.clone())) } else { None });
        of.collect()
    };
    let notes = crate::tab_key(&h, "Notes");
    press(&mut h, Modifiers::ALT, notes);
    tab_to(&mut h, "Number rooms, tool");
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    let number = |n: &str| ("rooms.number".to_owned(), n.to_owned());
    assert_eq!(labels(&h), [number("1")], "{:?}", h.state().said());
    assert!(said_live(&h).contains("Numbered 1 room."));

    tab_to(&mut h, "Note, tool");
    press(&mut h, Modifiers::NONE, Key::Enter);
    let write = |h: &mut Harness<'_, Editor>, text: &str| {
        assert!(canvas_focused(h), "{:?}", focused_label(h));
        press(h, Modifiers::NONE, Key::Space);
        assert!(said_live(h).contains("Type the note") && h.query_by_label("Name").is_none(), "{:?}", h.state().said());
        h.event(egui::Event::Text(text.to_owned()));
        h.run_steps(2);
        press(h, Modifiers::NONE, Key::Enter);
        until_committed(h);
    };
    write(&mut h, "Trapdoor");
    press(&mut h, Modifiers::SHIFT, Key::F6);
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    assert!(said_live(&h).contains("The next note's style: Room number."), "{:?}", h.state().said());
    press(&mut h, Modifiers::NONE, Key::F6);
    write(&mut h, "12");
    assert_eq!(labels(&h), [number("1"), ("rooms.note".to_owned(), "Trapdoor".to_owned()), number("12")]);
}

/// R7's exit, a small dungeon made in the editor as a person does, with the pointer: three rooms and two passages, the
/// doors between them, a table with chairs, furniture, scattered rubble and the rooms' numbers, and a picture of whole
/// cells, the size the sheet starts at. The tabs say what is on each layer, though one wall plan holds it all; the
/// Symbols sheet offers no door and no piece of a table set, which have tools of their own.
#[test]
fn a_small_dungeon_is_made_by_pointer_and_exported_on_its_cells() {
    let m = crate::Machine::new();
    let mut h = m.editor();
    press(&mut h, CMD, Key::N);
    click(&mut h, "Battle");
    click(&mut h, "Start");
    set_up(&mut h);
    let says = |h: &Harness<'_, Editor>, layer: &str, what: &str| {
        let tab = h.get_by_label_contains(&format!("{layer}, layer ")).accesskit_node().label().unwrap_or_default();
        assert!(tab.ends_with(&format!(", {what}")), "{tab}");
    };
    says(&h, "Ground", "rock");
    says(&h, "Floors", "empty");
    // The grid is a switch, which says how large the map is.
    let grid = h.get_by_role_and_label(egui::accesskit::Role::CheckBox, "Grid").accesskit_node();
    assert!(grid.description().is_some_and(|d| d.contains("30 × 20 cells")) && grid.toggled() == Some(egui::accesskit::Toggled::True));
    let put = |h: &mut Harness<'_, Editor>, at: [f64; 2]| {
        click_map(h, at, Modifiers::NONE);
        until_committed(h);
    };
    tab(&mut h, "Walls");
    by_corners(&mut h, "Room, tool");
    for [x0, y0, x1, y1] in
        [[-640.0, -384.0, -256.0, 0.0], [-64.0, -384.0, 448.0, 0.0], [-64.0, 192.0, 448.0, 448.0], [-256.0, -256.0, -64.0, -128.0], [128.0, 0.0, 256.0, 192.0]]
    {
        for at in [[x0, y0], [x1, y0], [x1, y1], [x0, y1]] {
            put(&mut h, at);
        }
        press(&mut h, Modifiers::NONE, Key::Enter);
        until_committed(&mut h);
    }
    click(&mut h, "Door or window, tool");
    for at in [[-256.0, -192.0], [-64.0, -192.0], [192.0, 0.0], [192.0, 192.0]] {
        put(&mut h, at);
    }
    let made = plan(&h).unwrap();
    assert_eq!((made.rooms.len(), made.openings.len()), (5, 4), "{:?}", h.state().said());
    says(&h, "Floors", "5 rooms");
    says(&h, "Walls", "5 rooms, with 4 doors and windows");

    tab(&mut h, "Props");
    click(&mut h, "Table, tool");
    put(&mut h, [-448.0, -256.0]);
    click(&mut h, "Symbols, tool");
    let offered = |h: &Harness<'_, Editor>, slot: &str| h.query_by_label_contains(slot).is_some();
    assert!(offered(&h, "Bed, Furniture") && !offered(&h, "Door, ") && !offered(&h, "Set chair, "));
    let choose = |h: &mut Harness<'_, Editor>, slot: &str| {
        h.get_by_label_contains(slot).scroll_to_me();
        h.run_steps(2);
        h.get_by_label_contains(slot).hover();
        h.step();
        h.get_by_label_contains(slot).click();
        h.run_steps(2);
    };
    for (slot, at) in [("Bed, ", [-560.0, -96.0]), ("Altar, ", [192.0, -320.0])] {
        choose(&mut h, slot);
        put(&mut h, at);
        assert!(said_live(&h).contains("in Props"), "{:?}", h.state().said());
    }
    click(&mut h, "Fill with symbols, tool");
    choose(&mut h, "Rubble, ");
    crate::drag_map(&mut h, &[[-40.0, 210.0], [430.0, 210.0], [430.0, 430.0], [-40.0, 430.0]], Modifiers::NONE);
    until_committed(&mut h);
    assert!(said_live(&h).contains("Filled area with"));
    tab(&mut h, "Notes");
    click(&mut h, "Number rooms, tool");
    until_committed(&mut h);
    assert!(said_live(&h).contains("Numbered 5 rooms."));

    click(&mut h, "Export");
    m.answers.push("dungeon.png");
    click(&mut h, "Export to a file…");
    crate::wait_for_job(&mut h);
    let png = crate::read(&m.fs, "dungeon.png").expect("the picture is written");
    let info = png::Decoder::new(std::io::Cursor::new(png)).read_info().unwrap();
    assert_eq!((info.info().width % 30, info.info().height % 20, info.info().width / 30), (0, 0, info.info().height / 20), "whole cells");
}

/// The points of `p`'s rooms, from the least to the greatest, in cells.
pub(crate) fn boxes(h: &Harness<'_, Editor>) -> Vec<[f64; 4]> {
    let cell = h.state().session().map().unwrap().cell_side() as f64;
    let Some(plan) = plan(h) else { return Vec::new() };
    let drawn = fantasymapcraft_battle::stored::drawn(&plan).unwrap();
    let floors = drawn.floors.iter().filter_map(|(_, _, g)| g.bounds());
    floors.map(|b| [b.min().x, b.min().y, b.max().x, b.max().y].map(|v| v as f64 / cell)).collect()
}

pub(crate) fn battle(m: &crate::Machine, layer: &str) -> Harness<'static, Editor> {
    let mut h = m.editor();
    press(&mut h, CMD, Key::N);
    click(&mut h, "Battle");
    click(&mut h, "Start");
    set_up(&mut h);
    tab(&mut h, layer);
    h
}

/// Press, drag, release: a room from corner to corner, on the grid, its size said, in one undo step; with Shift it is square. A click
/// places one corner and says what is next, and a drag of no width draws nothing.
#[test]
fn a_room_is_dragged_from_corner_to_corner() {
    let m = crate::Machine::new();
    let mut h = battle(&m, "Walls");
    click(&mut h, "Room, tool");
    let cell = h.state().session().map().unwrap().cell_side() as f64 / 1024.0;
    let at = |x: f64, y: f64| [x * cell, y * cell];
    // A little off the grid at either end.
    crate::drag_map(&mut h, &[at(-5.1, -4.1), at(-3.0, -3.0), at(-0.9, -0.9)], Modifiers::NONE);
    until_committed(&mut h);
    assert_eq!(boxes(&h), [[-5.0, -4.0, -1.0, -1.0]], "{:?}", h.state().said());
    assert!(said_live(&h).contains("4 by 3 cells"), "{:?}", h.state().said());

    crate::drag_map(&mut h, &[at(1.0, 1.0), at(3.0, 2.0), at(4.0, 3.0)], Modifiers::SHIFT);
    until_committed(&mut h);
    let square = boxes(&h)[1];
    assert_eq!(square[2] - square[0], square[3] - square[1], "{square:?}");
    assert_eq!(h.state().session().history().undo_steps().count(), 2);

    // Flat: nothing drawn, said, and the tool stays.
    crate::drag_map(&mut h, &[at(6.0, 0.0), at(8.0, 0.1)], Modifiers::NONE);
    assert!(boxes(&h).len() == 2 && said_live(&h).contains("on one line") && h.state().draws_rect());
    // Two clicks do what a drag does.
    click_map(&mut h, at(6.0, 0.0), Modifiers::NONE);
    assert!(said_live(&h).starts_with("One corner placed."), "{:?}", h.state().said());
    click_map(&mut h, at(8.0, 3.0), Modifiers::NONE);
    until_committed(&mut h);
    assert_eq!(boxes(&h)[2], [6.0, 0.0, 8.0, 3.0]);
}

/// Escape in a drag drops it, whoever has the keyboard, and keeps the tool.
#[test]
fn escape_drops_a_rectangle_and_keeps_the_tool() {
    let m = crate::Machine::new();
    let mut h = battle(&m, "Walls");
    click(&mut h, "Room, tool");
    let [from, to] = [[-128.0, -128.0], [128.0, 128.0]].map(|p| h.state().screen_of(p));
    h.event(egui::Event::PointerMoved(from));
    h.step();
    let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    h.event(button(from, true));
    h.step();
    h.event(egui::Event::PointerMoved(to));
    h.step();
    press(&mut h, Modifiers::NONE, Key::Escape);
    h.event(button(to, false));
    h.run_steps(3);
    assert!(plan(&h).is_none() && h.state().draws_rect(), "{:?}", h.state().said());
    assert_eq!(said_live(&h), "Drag cancelled.");
}

/// By keyboard: Space at one corner, the arrows say how large it gets, Space or Enter at the other. An area on the Ground tab the same.
#[test]
fn a_rectangle_is_drawn_by_keyboard() {
    let m = crate::Machine::new();
    let mut h = battle(&m, "Walls");
    for (layer, tool, end) in [("Walls", "Room, tool", Key::Space), ("Ground", "Area, tool", Key::Enter)] {
        tab(&mut h, layer);
        click(&mut h, tool);
        assert!(canvas_focused(&h));
        press(&mut h, Modifiers::NONE, Key::Space);
        presses(&mut h, Key::ArrowRight, 6);
        presses(&mut h, Key::ArrowDown, 4);
        assert_eq!(said_live(&h), "3 by 2 cells");
        press(&mut h, Modifiers::NONE, end);
        until_committed(&mut h);
        assert!(said_live(&h).contains("3 by 2 cells"), "{tool}: {:?}", h.state().said());
        presses(&mut h, Key::ArrowDown, 8);
    }
    assert_eq!(boxes(&h).len(), 1);
    let map = h.state().session().map().unwrap();
    let grass = map.objects().iter().find_map(|o| if let Payload::Surface(s) = o.payload() { s.area.bounds() } else { None }).unwrap();
    assert_eq!((grass.max().x - grass.min().x) * 2, (grass.max().y - grass.min().y) * 3);
}

/// One switch, in sight whatever is in hand: off, a room and a prop go where they are put, and that stands in the status line; the
/// key held turns it round for one drag, and to choose a step turns it on again. A door stays on its wall.
#[test]
fn snap_to_grid_is_one_switch_for_rooms_and_props() {
    let m = crate::Machine::new();
    let mut h = battle(&m, "Walls");
    let cell = h.state().session().map().unwrap().cell_side() as f64 / 1024.0;
    let at = |x: f64, y: f64| [x * cell, y * cell];
    let on_halves = |b: [f64; 4]| b.iter().all(|v| (v * 2.0).fract() == 0.0);
    let off = |h: &Harness<'_, Editor>| h.query_by_label("Snap to grid is off").is_some();
    click(&mut h, "Room, tool");
    assert!(h.state().snap_to_grid() && !off(&h));
    let draw = |h: &mut Harness<'_, Editor>, x: f64, modifiers| {
        crate::drag_map(h, &[at(x + 0.2, -3.2), at(x + 1.7, -1.3)], modifiers);
        until_committed(h);
        *boxes(h).last().unwrap()
    };
    assert!(on_halves(draw(&mut h, -8.0, Modifiers::NONE)));
    assert!(!on_halves(draw(&mut h, -5.0, CMD)), "turned round for one drag");
    press(&mut h, Modifiers::SHIFT, Key::G);
    assert!(!h.state().snap_to_grid() && off(&h), "{:?}", h.state().said());
    assert!(!on_halves(draw(&mut h, -2.0, Modifiers::NONE)));
    assert!(on_halves(draw(&mut h, 1.0, CMD)));

    let places = |h: &Harness<'_, Editor>| -> Vec<f64> {
        let map = h.state().session().map().unwrap();
        map.objects()
            .iter()
            .filter_map(|o| if let Payload::Instance { xform, .. } = o.payload() { Some(xform.point().to_mu().0.0 / cell) } else { None })
            .collect()
    };
    tab(&mut h, "Props");
    click(&mut h, "Table, tool");
    click_map(&mut h, at(3.3, 3.3), Modifiers::NONE);
    until_committed(&mut h);
    let table = |h: &Harness<'_, Editor>| places(h)[0];
    assert!((table(&h) - 3.3).abs() < 0.05, "{:?}", places(&h));
    // A step chosen is snapping to it.
    click(&mut h, "Snap to");
    click(&mut h, "Cells");
    assert!(h.state().snap_to_grid() && !off(&h), "{:?}", h.state().said());
    press(&mut h, Modifiers::NONE, Key::V);
    until_index(&mut h);
    crate::drag_map(&mut h, &[at(3.3, 3.3), at(5.0, 3.3), at(6.2, 3.3)], Modifiers::NONE);
    until_committed(&mut h);
    assert!(places(&h).contains(&6.0), "what is held goes to the grid: {:?}", places(&h));
    // An arrow moves it by the step, too.
    until_index(&mut h);
    press(&mut h, Modifiers::ALT, Key::ArrowRight);
    until_committed(&mut h);
    assert!(places(&h).contains(&7.0) && !places(&h).contains(&6.0), "{:?}", places(&h));
}

/// What is shown between two corners is what the second one draws: with Shift a square, and by the step chosen last.
#[test]
fn two_corners_draw_what_is_shown_between_them() {
    let m = crate::Machine::new();
    let mut h = battle(&m, "Walls");
    click(&mut h, "Room, tool");
    let cell = h.state().session().map().unwrap().cell_side() as f64 / 1024.0;
    let at = |x: f64, y: f64| [x * cell, y * cell];
    click_map(&mut h, at(-6.0, -4.0), Modifiers::SHIFT);
    click_map(&mut h, at(-2.0, -3.0), Modifiers::SHIFT);
    until_committed(&mut h);
    assert_eq!(boxes(&h), [[-6.0, -4.0, -2.0, 0.0]], "as wide as high: {:?}", h.state().said());
    // The first corner on halves, then whole cells chosen.
    click_map(&mut h, at(1.5, 1.5), Modifiers::NONE);
    click(&mut h, "Snap to");
    click(&mut h, "Cells");
    click_map(&mut h, at(5.0, 4.0), Modifiers::NONE);
    until_committed(&mut h);
    let last = *boxes(&h).last().unwrap();
    assert!(boxes(&h).len() == 2 && last.iter().all(|v| v.fract() == 0.0), "both corners by whole cells: {last:?}");
}

/// Each press of an arrow is a step of the grid, however many come at once, and the first takes what stands off the grid onto it.
#[test]
fn arrows_move_a_prop_by_steps_of_the_grid() {
    let m = crate::Machine::new();
    let mut h = battle(&m, "Props");
    let cell = h.state().session().map().unwrap().cell_side() as f64 / 1024.0;
    h.state_mut().run("symbol.place", serde_json::json!({"slot":"prop.barrel","x":3.3 * cell,"y":-0.2 * cell,"snap":"off"}));
    until_committed(&mut h);
    click(&mut h, "Snap to");
    click(&mut h, "Cells");
    let place = |h: &Harness<'_, Editor>| {
        let map = h.state().session().map().unwrap();
        let (x, y) =
            map.objects().iter().find_map(|o| if let Payload::Instance { xform, .. } = o.payload() { Some(xform.point().to_mu()) } else { None }).unwrap();
        [x.0 / cell, y.0 / cell]
    };
    press(&mut h, Modifiers::NONE, Key::V);
    until_index(&mut h);
    let stands = place(&h).map(|v| v * cell);
    click_map(&mut h, stands, Modifiers::NONE);
    until_index(&mut h);
    press(&mut h, Modifiers::ALT, Key::ArrowRight);
    until_committed(&mut h);
    assert_eq!(place(&h), [4.0, 0.0], "to the next line that way, and onto the grid across it");
    // Six at once are six, and two of the farther ones twice as far as one.
    let mut run = |modifiers: Modifiers, key, n: usize| {
        until_index(&mut h);
        let before = place(&h);
        let one = |pressed, repeat| egui::Event::Key { key, physical_key: None, pressed, repeat, modifiers };
        h.input_mut().events.push(egui::Event::ModifiersChanged(modifiers));
        h.input_mut().events.extend((0..n).map(|i| one(true, i > 0)));
        h.step();
        h.input_mut().events.push(one(false, false));
        h.step();
        h.input_mut().events.push(egui::Event::ModifiersChanged(Modifiers::NONE));
        h.run_steps(2);
        until_committed(&mut h);
        (place(&h)[0] - before[0]).abs()
    };
    assert_eq!(run(Modifiers::ALT, Key::ArrowLeft, 6), 6.0);
    let far = run(Modifiers::ALT | Modifiers::SHIFT, Key::ArrowRight, 1);
    assert!(far > 1.0 && run(Modifiers::ALT | Modifiers::SHIFT, Key::ArrowRight, 2) == 2.0 * far, "{far}");
}
