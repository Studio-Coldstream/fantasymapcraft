//! Rooms of a Battle map selected, moved, resized, copied and deleted as things of their own (D334), by pointer and by keyboard.

use egui::{Event, Key, Modifiers, PointerButton};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use fantasymapcraft_doc::Payload;
use fantasymapcraft_ui_egui::Editor;
use serde_json::json;

use crate::battle::{battle, boxes, plan};
use crate::{CMD, box_map, canvas_focused, click_map, drag_map, focused_label, press, said, until_committed, until_idle, until_index};

/// A map unit's cell, so points are said in cells.
fn cell(h: &Harness<'_, Editor>) -> f64 {
    h.state().session().map().unwrap().cell_side() as f64 / 1024.0
}

/// Rooms with their corners at `rooms` (cells), Select in hand, in the Walls tab; their ids.
fn with_rooms(m: &crate::Machine, rooms: &[[f64; 4]]) -> (Harness<'static, Editor>, Vec<u64>) {
    let mut h = battle(m, "Walls");
    let c = cell(&h);
    for [x0, y0, x1, y1] in rooms.iter().map(|r| r.map(|v| v * c)) {
        h.state_mut().run("battle.room", json!({ "corners": [[x0, y0], [x1, y0], [x1, y1], [x0, y1]] }));
        until_committed(&mut h);
    }
    press(&mut h, Modifiers::NONE, Key::V);
    until_index(&mut h);
    let ids = plan(&h).unwrap().rooms.iter().map(|r| r.id).collect();
    (h, ids)
}

fn at(h: &Harness<'_, Editor>, x: f64, y: f64) -> [f64; 2] {
    [x * cell(h), y * cell(h)]
}

fn go(h: &mut Harness<'_, Editor>, path: &[[f64; 2]], modifiers: Modifiers) {
    let path: Vec<[f64; 2]> = path.iter().map(|p| at(h, p[0], p[1])).collect();
    drag_map(h, &path, modifiers);
    until_committed(h);
    until_index(h);
}

fn click_cell(h: &mut Harness<'_, Editor>, x: f64, y: f64, modifiers: Modifiers) {
    let p = at(h, x, y);
    click_map(h, p, modifiers);
}

/// Where the barrel stands, in cells.
fn barrel(h: &Harness<'_, Editor>) -> [f64; 2] {
    let map = h.state().session().map().unwrap();
    let place = map.objects().iter().find_map(|o| if let Payload::Instance { xform, .. } = o.payload() { Some(xform.point().to_mu()) } else { None });
    let (x, y) = place.unwrap();
    [x.0 / cell(h), y.0 / cell(h)]
}

/// A click takes the room and a click on a wall of it then takes that wall; Escape goes back, and then lets go. With Shift rooms are added
/// and taken away, a box takes those wholly inside it, and Select all takes them all. The plan as a whole is never what is taken.
#[test]
fn a_click_takes_a_room_and_then_a_wall_of_it() {
    let m = crate::Machine::new();
    let (mut h, ids) = with_rooms(&m, &[[-6.0, -3.0, -2.0, 1.0], [-2.0, -3.0, 2.0, 1.0], [4.0, -3.0, 6.0, 3.0]]);
    click_cell(&mut h, -5.0, -1.0, Modifiers::NONE);
    assert_eq!(h.state().selected_rooms(), (vec![ids[0]], None), "{}", said(&h));
    assert!(said(&h).contains("Room, flagstone, 4 by 4 cells"), "{}", said(&h));
    assert!(h.state().selection().is_empty());
    // What is seen is taken, whatever tab is open: from Ground the room, not the cave under it.
    let round = [[-7.0, -5.0], [3.0, -5.0], [3.0, 3.0], [-7.0, 3.0]].map(|p| at(&h, p[0], p[1]));
    h.state_mut().run("battle.cave", json!({ "outline": round, "seed": 3 }));
    until_committed(&mut h);
    crate::tab(&mut h, "Ground");
    until_index(&mut h);
    click_cell(&mut h, -5.0, -1.0, Modifiers::NONE);
    assert_eq!(h.state().selected_rooms().0, [ids[0]], "{}", said(&h));
    // On the wall it shares: by it the room first, for another was selected; then the wall.
    click_cell(&mut h, -4.0, -3.0, Modifiers::NONE);
    let (rooms, wall) = h.state().selected_rooms();
    assert!(rooms.is_empty() && wall.is_some(), "{}", said(&h));
    assert!(plan(&h).unwrap().walls.iter().any(|w| Some(w.id) == wall && w.a.y == w.b.y), "the wall under the pointer");
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert_eq!(h.state().selected_rooms(), (vec![ids[0]], None), "{}", said(&h));
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert_eq!(h.state().selected_rooms(), (vec![], None));

    // A wall two rooms share is the one's as much as the other's, on whichever half of it the click is.
    let shared = plan(&h).unwrap().walls.iter().find(|w| w.left.is_some() && w.right.is_some()).unwrap().id;
    for x in [-2.08, -1.92] {
        click_cell(&mut h, -5.0, -1.0, Modifiers::NONE);
        click_cell(&mut h, x, -1.0, Modifiers::NONE);
        assert_eq!(h.state().selected_rooms(), (vec![], Some(shared)), "{x}: {}", said(&h));
    }

    click_cell(&mut h, 0.0, -1.0, Modifiers::NONE);
    click_cell(&mut h, 5.0, 0.0, Modifiers::SHIFT);
    assert_eq!(h.state().selected_rooms().0, [ids[1], ids[2]], "{}", said(&h));
    click_cell(&mut h, 0.0, -1.0, Modifiers::SHIFT);
    assert_eq!(h.state().selected_rooms().0, [ids[2]], "{}", said(&h));
    let (a, b) = (at(&h, -7.0, -4.0), at(&h, 3.0, 2.0));
    box_map(&mut h, a, b);
    until_idle(&mut h);
    assert_eq!(h.state().selected_rooms().0, [ids[0], ids[1]], "{}", said(&h));
    press(&mut h, CMD, Key::A);
    assert_eq!(h.state().selected_rooms().0, ids, "{}", said(&h));
}

/// A drag takes a selected room along the grid with what stands in it, in one undo step, a shared door staying in both rooms, said; onto
/// another room it is refused as it is dragged and stays. An arrow does as a drag does.
#[test]
fn a_room_is_dragged_with_what_stands_in_it() {
    let m = crate::Machine::new();
    let (mut h, ids) = with_rooms(&m, &[[-6.0, -3.0, -2.0, 1.0], [-2.0, -3.0, 2.0, 1.0]]);
    let c = cell(&h);
    let over = at(&h, -4.0, -1.0);
    crate::hover_map(&mut h, over);
    assert!(h.query_all_by_label_contains("click it, then drag").next().is_some(), "a drag alone draws a box, and it says so");
    let shared = plan(&h).unwrap().walls.iter().find(|w| w.left.is_some() && w.right.is_some()).unwrap().id;
    h.state_mut().run("battle.opening", json!({ "wall": shared, "at": 1.5 * c }));
    until_committed(&mut h);
    h.state_mut().run("symbol.place", json!({ "slot": "prop.barrel", "x": -5.0 * c, "y": 0.0, "snap": "off" }));
    until_committed(&mut h);
    until_index(&mut h);
    let steps = h.state().session().history().undo_steps().count();
    click_cell(&mut h, -4.0, -1.0, Modifiers::NONE);
    assert_eq!(h.state().selected_rooms().0, [ids[0]], "{}", said(&h));
    assert!(h.query_all_by_label_contains("click it, then drag").next().is_none(), "it is selected now");
    go(&mut h, &[[-4.0, -1.0], [-4.5, 0.0], [-5.1, 2.1]], Modifiers::NONE);
    assert_eq!(boxes(&h)[0], [-7.0, 0.0, -3.0, 4.0], "{}", said(&h));
    assert_eq!(barrel(&h), [-6.0, 3.0], "it stands where it stood in the room");
    assert_eq!(plan(&h).unwrap().openings.len(), 2, "a door each");
    assert!(said(&h).contains("is two now"), "{}", said(&h));
    assert_eq!(h.state().selected_rooms().0, [ids[0]], "still selected");
    assert_eq!(h.state().session().history().undo_steps().count(), steps + 1);

    crate::until_tiles_settled(&mut h);
    h.run_steps(2);
    assert!(h.state().rooms_lifted().is_none(), "the map shows it now");
    // An arrow: a step of the grid.
    let at_first = boxes(&h)[0];
    press(&mut h, Modifiers::ALT, Key::ArrowDown);
    until_committed(&mut h);
    let moved = boxes(&h)[0];
    assert!(moved[1] > at_first[1] && moved[0] == at_first[0] && barrel(&h)[1] > 3.0, "{}", said(&h));
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    until_index(&mut h);

    // Onto the other room: it says so before it is let go, and nothing is done.
    let before = h.state().session().map().unwrap().semantic_hash();
    let path = [[-5.0, 2.0], [-3.0, 1.0], [-1.0, 0.0]].map(|p| h.state().screen_of(at(&h, p[0], p[1])));
    let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    h.event(Event::PointerMoved(path[0]));
    h.step();
    h.event(button(path[0], true));
    h.step();
    for p in &path[1..] {
        h.event(Event::PointerMoved(*p));
        h.step();
    }
    let by = h.state().rooms_lifted().expect("the room is seen where it is dragged, also where it cannot go");
    assert_eq!(by.map(|v| (v / c).round()), [4.0, -2.0]);
    assert!(h.state().room_refused().is_some_and(|why| why.contains("cannot overlap")), "{:?}", h.state().room_refused());
    h.event(button(path[2], false));
    h.run_steps(2);
    until_committed(&mut h);
    assert_eq!(h.state().session().map().unwrap().semantic_hash(), before, "{}", said(&h));
    assert!(h.state().rooms_lifted().is_none(), "back where it was");
    assert!(said(&h).contains("cannot overlap"), "{}", said(&h));

    // Deleted, what stood in it stays, said.
    press(&mut h, Modifiers::NONE, Key::Delete);
    until_committed(&mut h);
    assert!(boxes(&h).len() == 1 && barrel(&h) == [-6.0, 3.0], "{}", said(&h));
    assert!(said(&h).contains("1 thing that stood in it stays"), "{}", said(&h));
}

/// The handle on a side moves the walls on that side, on the grid, its size shown as it goes; what stands in the room stays.
#[test]
fn a_handle_moves_the_walls_on_its_side() {
    let m = crate::Machine::new();
    let (mut h, _) = with_rooms(&m, &[[-3.0, -3.0, 2.0, 2.0]]);
    click_cell(&mut h, 0.0, 0.0, Modifiers::NONE);
    h.run_steps(2);
    let (handles, _) = h.state().room_handles();
    assert_eq!(handles.len(), 8);
    let (scale, right) = (h.state().screen_of([1.0, 0.0]).x - h.state().screen_of([0.0, 0.0]).x, handles[3]);
    let to = right + egui::vec2(scale * (2.1 * cell(&h)) as f32, 30.0);
    h.event(Event::PointerMoved(right));
    h.step();
    let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    h.event(button(right, true));
    h.step();
    h.event(Event::PointerMoved(right + (to - right) / 2.0));
    h.step();
    h.event(Event::PointerMoved(to));
    h.run_steps(2);
    assert_eq!(h.state().room_handles().1, Some("7 by 5 cells"));
    h.event(button(to, false));
    h.run_steps(2);
    until_committed(&mut h);
    assert_eq!(boxes(&h), [[-3.0, -3.0, 4.0, 2.0]], "{}", said(&h));
    assert!(said(&h).contains("7 by 5 cells"), "{}", said(&h));
}

/// By keyboard alone: Tab reaches each room, Space selects it, Ctrl D makes another beside it, selected, and Delete takes that away.
#[test]
fn rooms_are_reached_copied_and_deleted_by_keyboard() {
    let m = crate::Machine::new();
    let (mut h, ids) = with_rooms(&m, &[[-6.0, -3.0, -2.0, 1.0], [2.0, -3.0, 4.0, 1.0]]);
    h.run_steps(3);
    while !canvas_focused(&h) {
        press(&mut h, Modifiers::NONE, Key::F6);
    }
    crate::tab_to(&mut h, "Room, flagstone, 2 by 4 cells");
    press(&mut h, Modifiers::NONE, Key::Space);
    assert_eq!(h.state().selected_rooms().0, [ids[1]], "{:?} {}", focused_label(&h), said(&h));
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert!(canvas_focused(&h));
    press(&mut h, CMD, Key::D);
    until_committed(&mut h);
    assert_eq!(boxes(&h).len(), 3, "{}", said(&h));
    let copy = h.state().selected_rooms().0;
    assert!(copy.len() == 1 && !ids.contains(&copy[0]), "{copy:?}");
    press(&mut h, Modifiers::NONE, Key::Delete);
    until_committed(&mut h);
    assert_eq!(plan(&h).unwrap().rooms.iter().map(|r| r.id).collect::<Vec<_>>(), ids, "{}", said(&h));
    assert!(h.state().selected_rooms().0.is_empty());

    // Copied and pasted twice, each in a place of its own.
    click_cell(&mut h, 3.0, -1.0, Modifiers::NONE);
    until_index(&mut h);
    press(&mut h, CMD, Key::C);
    for n in 3..5 {
        press(&mut h, CMD, Key::V);
        until_committed(&mut h);
        assert_eq!(boxes(&h).len(), n, "{}", said(&h));
    }
    // What was copied is pasted, whatever became of the room.
    h.state_mut().run("battle.delete", json!({ "room": ids[1] }));
    until_committed(&mut h);
    press(&mut h, CMD, Key::V);
    until_committed(&mut h);
    let last = *boxes(&h).last().unwrap();
    assert_eq!((boxes(&h).len(), last[2] - last[0], last[3] - last[1]), (4, 2.0, 4.0), "{}", said(&h));
}

/// A right-click, once what lies there is known: until then the menu waits.
fn right_click(h: &mut Harness<'_, Editor>, x: f64, y: f64) -> Vec<String> {
    until_index(h);
    let pos = h.state().screen_of(at(h, x, y));
    h.event(Event::PointerMoved(pos));
    h.step();
    for pressed in [true, false] {
        h.event(Event::PointerButton { pos, button: PointerButton::Secondary, pressed, modifiers: Modifiers::NONE });
        h.step();
    }
    h.run_steps(3);
    h.query_all_by_role(egui::accesskit::Role::MenuItem).filter_map(|n| n.accesskit_node().label()).collect()
}

/// Properties of a room: its floor and its walls are changed by a choice each, its width by a number, and it is joined to another from
/// there; the menu of a right-click has the same. Of a wall of it Properties has what it is built of, and no Delete.
#[test]
fn a_rooms_properties_and_menu_change_it() {
    use fantasymapcraft_doc::{FloorKind, WallMaterial};
    let m = crate::Machine::new();
    let (mut h, ids) = with_rooms(&m, &[[-6.0, -3.0, -2.0, 1.0], [2.0, -3.0, 4.0, 1.0]]);
    click_cell(&mut h, -4.0, -1.0, Modifiers::NONE);
    press(&mut h, Modifiers::NONE, Key::F2);
    h.run_steps(3);
    crate::click(&mut h, "Planks, floor");
    until_committed(&mut h);
    crate::click(&mut h, "Timber, walls");
    until_committed(&mut h);
    let p = plan(&h).unwrap();
    assert_eq!(p.rooms.iter().map(|r| r.floor).collect::<Vec<_>>(), [FloorKind::Planks, FloorKind::Flagstone], "{}", said(&h));
    assert_eq!(p.walls.iter().filter(|w| w.material == WallMaterial::Timber).count(), 4);
    let width = h.query_all_by_label("Width").find(|n| n.accesskit_node().role() == egui::accesskit::Role::SpinButton).unwrap();
    width.click();
    h.run_steps(2);
    h.event(Event::Text("8".to_owned()));
    h.step();
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert_eq!(boxes(&h), [[-6.0, -3.0, 2.0, 1.0], [2.0, -3.0, 4.0, 1.0]], "{}", said(&h));

    until_index(&mut h);
    let menu = right_click(&mut h, 3.0, -1.0);
    assert_eq!(h.state().selected_rooms().0, [ids[1]], "{menu:?}");
    let join = menu.iter().find(|e| e.starts_with("Join")).unwrap_or_else(|| panic!("{menu:?}")).clone();
    assert!(["Properties", "Duplicate", "Delete", "Cut a shape", "Split in two"].iter().all(|w| menu.iter().any(|e| e.starts_with(w))), "{menu:?}");
    // Properties, which is open, calls it the same.
    h.query_all_by_label(&join).find(|n| n.accesskit_node().role() == egui::accesskit::Role::MenuItem).unwrap().click();
    h.run_steps(2);
    click_cell(&mut h, -4.0, -1.0, Modifiers::NONE);
    until_committed(&mut h);
    assert_eq!(boxes(&h), [[-6.0, -3.0, 4.0, 1.0]], "{}", said(&h));

    press(&mut h, Modifiers::NONE, Key::V);
    until_index(&mut h);
    let walls = plan(&h).unwrap().walls.len();
    click_cell(&mut h, 0.0, -1.0, Modifiers::NONE);
    click_cell(&mut h, 0.0, 1.0, Modifiers::NONE);
    assert!(h.state().selected_rooms().1.is_some(), "{}", said(&h));
    press(&mut h, Modifiers::NONE, Key::Delete);
    assert!(said(&h).contains("holds up a room"), "{}", said(&h));
    assert_eq!(plan(&h).unwrap().walls.len(), walls);
}

/// A room copied with a thing beside it is pasted with it, both selected; also into another map, once the first is closed.
#[test]
fn a_room_and_what_was_chosen_with_it_are_pasted_into_another_map() {
    let m = crate::Machine::new();
    let (mut h, _) = with_rooms(&m, &[[-6.0, -3.0, -2.0, 1.0]]);
    let c = cell(&h);
    h.state_mut().run("symbol.place", json!({ "slot": "prop.barrel", "x": 1.5 * c, "y": 0.5 * c, "snap": "off" }));
    until_committed(&mut h);
    until_index(&mut h);
    click_cell(&mut h, -4.0, -1.0, Modifiers::NONE);
    click_cell(&mut h, 1.5, 0.5, Modifiers::SHIFT);
    assert_eq!((h.state().selected_rooms().0.len(), h.state().selection().len()), (1, 1), "{}", said(&h));
    let old = h.state().selection();
    press(&mut h, CMD, Key::C);
    press(&mut h, CMD, Key::V);
    until_committed(&mut h);
    assert_eq!((h.state().selected_rooms().0.len(), h.state().selection().len()), (1, 1), "{}", said(&h));
    assert_ne!(h.state().selection(), old, "the copy");

    crate::click(&mut h, "File");
    crate::click(&mut h, "Close");
    if h.query_by_label("Don't save").is_some() {
        crate::click(&mut h, "Don't save");
    }
    h.run_steps(2);
    assert!(h.state().session().map().is_none(), "{}", said(&h));
    press(&mut h, CMD, Key::N);
    crate::click(&mut h, "Battle");
    crate::click(&mut h, "Start");
    crate::set_up(&mut h);
    assert!(plan(&h).is_none_or(|p| p.rooms.is_empty()), "a new map");
    press(&mut h, CMD, Key::V);
    until_committed(&mut h);
    let [x0, y0, x1, y1] = boxes(&h)[0];
    assert_eq!((boxes(&h).len(), x1 - x0, y1 - y0), (1, 4.0, 4.0), "{}", said(&h));
    let [x, y] = barrel(&h);
    assert_eq!([x - x0, y - y0].map(|v| (v * 16.0).round() / 16.0), [7.5, 3.5], "as far from it as it was");
    assert_eq!((h.state().selected_rooms().0.len(), h.state().selection().len()), (1, 1), "{}", said(&h));
}

/// A room moved wholly off the map is told to be kept and not exported, as anything else is.
#[test]
fn a_room_moved_off_the_map_is_told_of() {
    let m = crate::Machine::new();
    let (mut h, ids) = with_rooms(&m, &[[-6.0, -3.0, -2.0, 1.0]]);
    let c = cell(&h);
    for (dx, told) in [(2.0, false), (200.0, true)] {
        h.state_mut().run("battle.move_rooms", json!({ "rooms": ids, "offset": [dx * c, 0.0] }));
        until_committed(&mut h);
        assert_eq!(said(&h).contains("Outside the map"), told, "{}", said(&h));
    }
}

/// A menu's room changed or gone under it is not acted on, and it says so; another room's change is nothing to it.
#[test]
fn a_rooms_menu_closes_when_the_room_changes() {
    let m = crate::Machine::new();
    let (mut h, ids) = with_rooms(&m, &[[-6.0, -3.0, -2.0, 1.0], [2.0, -3.0, 4.0, 1.0]]);
    let c = cell(&h);
    let resized = |h: &mut Harness<'_, Editor>, room: u64, x: f64| {
        h.state_mut().run("battle.resize_room", json!({ "room": room, "box": [[x * c, -3.0 * c], [(x + 3.0) * c, 1.0 * c]] }));
        until_committed(h);
        h.run_steps(3);
        h.query_all_by_role(egui::accesskit::Role::MenuItem).count()
    };
    assert!(!right_click(&mut h, -4.0, -1.0).is_empty());
    assert!(resized(&mut h, ids[1], 2.0) > 0, "{}", said(&h));
    assert_eq!(resized(&mut h, ids[0], -6.0), 0, "{}", said(&h));
    assert!(said(&h).contains("was changed, so it closed"), "{}", said(&h));
}

/// Without what stands in it a room is moved alone.
#[test]
fn what_stands_in_a_room_stays_where_it_is_told_to() {
    let m = crate::Machine::new();
    let (mut h, _) = with_rooms(&m, &[[-6.0, -3.0, -2.0, 1.0]]);
    let c = cell(&h);
    h.state_mut().run("symbol.place", json!({ "slot": "prop.barrel", "x": -5.0 * c, "y": 0.0, "snap": "off" }));
    until_committed(&mut h);
    until_index(&mut h);
    click_cell(&mut h, -4.0, -1.0, Modifiers::NONE);
    press(&mut h, Modifiers::NONE, Key::F2);
    h.run_steps(3);
    crate::click(&mut h, "Goes along when it is moved or copied");
    go(&mut h, &[[-4.0, -1.0], [-3.0, -1.0], [2.0, -1.0]], Modifiers::NONE);
    assert_eq!((boxes(&h)[0], barrel(&h)), ([0.0, -3.0, 4.0, 1.0], [-5.0, 0.0]), "{}", said(&h));
}

/// The tabs and All layers count the same things, and what a person counts; the rooms are rows there, their doors under them, and a
/// row selects its room. A prop placed from the Walls tab is among the Props.
#[test]
fn the_tabs_and_all_layers_count_the_same_rooms_and_doors() {
    let m = crate::Machine::new();
    let (mut h, ids) = with_rooms(&m, &[[-6.0, -3.0, -2.0, 1.0], [2.0, -3.0, 4.0, 1.0]]);
    let c = cell(&h);
    for k in 0..2 {
        let wall = plan(&h).unwrap().walls[k].id;
        h.state_mut().run("battle.opening", json!({ "wall": wall, "at": c }));
        until_committed(&mut h);
    }
    crate::click(&mut h, "Symbols, tool");
    // It lies below the trees and the rest, out of sight at first: a click before the list has come to rest there would miss it.
    h.get_by_label("Bed, Furniture").scroll_to_me();
    h.run_steps(4);
    crate::click(&mut h, "Bed, Furniture");
    click_cell(&mut h, -4.0, -1.0, Modifiers::NONE);
    until_committed(&mut h);
    let map = h.state().session().map().unwrap();
    let there = |core| map.layer(core).unwrap().nodes.iter().map(|n| n.objects().len()).sum::<usize>();
    assert_eq!((there(fantasymapcraft_doc::CoreKind::BattleWalls), there(fantasymapcraft_doc::CoreKind::BattleProps)), (1, 1), "{}", said(&h));
    let walls = h.get_by_label_contains("Walls, layer ").accesskit_node().label().unwrap_or_default();
    assert!(walls.ends_with(", 2 rooms, with 2 doors and windows"), "{walls}");

    press(&mut h, Modifiers::NONE, Key::V);
    crate::click(&mut h, "Layers ›");
    let row = |h: &Harness<'_, Editor>, starts: &str| {
        let rows = h.query_all_by_role(egui::accesskit::Role::TreeItem).filter_map(|n| n.accesskit_node().label());
        rows.filter(|l| l.starts_with(starts)).collect::<Vec<_>>()
    };
    assert_eq!(row(&h, "Walls, main layer")[0], "Walls, main layer, 2 rooms, with 2 doors and windows, visible, unlocked");
    assert_eq!(row(&h, "Floors, main layer")[0], "Floors, main layer, 2 rooms, visible, unlocked");
    // From the Walls row, which is open, to its layer, and open that.
    crate::tab_to(&mut h, "Walls, main layer");
    press(&mut h, Modifiers::NONE, Key::ArrowDown);
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    let rooms = row(&h, "Room, ");
    assert_eq!(rooms.len(), 2, "{rooms:?}");
    press(&mut h, Modifiers::NONE, Key::ArrowDown);
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    assert_eq!(row(&h, "Door, shut").len(), 2, "{:?}", focused_label(&h));
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(h.state().selected_rooms().0, [ids[0]], "{}", said(&h));
}

/// In Layers the row of a layer worked on from another's tab stays the lit one when it is clicked, and a layer is added there; one of a layer
/// with a tab enters that.
#[test]
fn a_layer_without_a_tab_is_lit_and_added_to() {
    let m = crate::Machine::new();
    let mut h = battle(&m, "Ground");
    h.state_mut().run("symbol.place", json!({ "slot": "prop.rubble", "core": "battle.trees", "x": 0.0, "y": 0.0 }));
    until_committed(&mut h);
    crate::click(&mut h, "Layers ›");
    let row = |h: &mut Harness<'_, Editor>, starts: &str| {
        let rows = h.query_all_by_role(egui::accesskit::Role::TreeItem);
        rows.into_iter().find(|n| n.accesskit_node().label().is_some_and(|l| l.starts_with(starts))).unwrap().click();
        h.run_steps(3);
    };
    row(&mut h, "Trees, main layer");
    let entered = |h: &Harness<'_, Editor>, layer: &str| {
        let named = format!("{layer}, layer ");
        let tab = h.query_by_label_contains(&named).unwrap().accesskit_node();
        assert!(tab.is_selected() == Some(true) || tab.toggled() == Some(egui::accesskit::Toggled::True), "{layer}: {}", said(h));
    };
    entered(&h, "Trees");
    assert!(h.query_by_label("+ Layer in Trees").is_some(), "{}", said(&h));
    row(&mut h, "Openings, main layer");
    entered(&h, "Walls");
    crate::click(&mut h, "+ Layer in Openings");
    until_committed(&mut h);
    let map = h.state().session().map().unwrap();
    assert_eq!(map.layer(fantasymapcraft_doc::CoreKind::BattleOpenings).unwrap().nodes.len(), 2, "{}", said(&h));
}

/// The switch beside Snap to grid hides the grid and shows it.
#[test]
fn the_grid_is_a_switch() {
    let m = crate::Machine::new();
    let mut h = battle(&m, "Walls");
    let seen = |h: &Harness<'_, Editor>| h.state().session().map().unwrap().layer(fantasymapcraft_doc::CoreKind::BattleGrid).unwrap().visible;
    assert!(seen(&h));
    for now in [false, true] {
        crate::click(&mut h, "Grid");
        until_committed(&mut h);
        assert_eq!(seen(&h), now, "{}", said(&h));
    }
}

/// A door faces the side of the wall that is clicked; on the body of an outer wall, the room. What the canvas shows before the click is that
/// too, for it asks the same. Turn round in Properties faces it the other way.
#[test]
fn a_door_faces_the_side_of_the_wall_that_is_clicked() {
    let m = crate::Machine::new();
    let (mut h, _) = with_rooms(&m, &[[-6.0, -3.0, -2.0, 1.0], [-2.0, -3.0, 2.0, 1.0]]);
    // Beside the wall between the rooms, on either side; then past the outer wall in the west, and on it, a hair outside its middle.
    for (x, faces_east) in [(-2.3, false), (-1.7, true), (-6.4, false), (-6.05, true)] {
        crate::click(&mut h, "Door or window, tool");
        click_cell(&mut h, x, -1.0, Modifiers::NONE);
        until_committed(&mut h);
        let seen = |h: &Harness<'_, Editor>| fantasymapcraft_tools::rooms::seen(h.state().session().map().unwrap()).unwrap();
        let id = seen(&h).openings.last().unwrap().id;
        let east = |h: &Harness<'_, Editor>| seen(h).before(id, false).unwrap()[0] > seen(h).before(id, true).unwrap()[0];
        assert_eq!(east(&h), faces_east, "at {x}: {}", said(&h));
        assert!(said(&h).contains(if faces_east { "faces east" } else { "faces west" }), "{}", said(&h));
        press(&mut h, Modifiers::NONE, Key::V);
        until_index(&mut h);
        click_cell(&mut h, x.round(), -1.0, Modifiers::NONE);
        assert_eq!(h.state().selected_opening().map(|(_, id)| id), Some(id), "{}", said(&h));
        if h.query_by_label("Turn round").is_none() {
            crate::click(&mut h, "Properties ›");
        }
        let way = if faces_east { "east" } else { "west" };
        let told = h.query_all_by_label_contains(way).any(|n| n.accesskit_node().label().or(n.accesskit_node().value()).is_some_and(|l| l.starts_with(way)));
        assert!(told, "Properties says which way");
        crate::click(&mut h, "Turn round");
        until_committed(&mut h);
        assert_eq!(east(&h), !faces_east, "at {x}: {}", said(&h));
        press(&mut h, Modifiers::NONE, Key::Delete);
        until_committed(&mut h);
    }
}

/// On a wall that slants, whatever its angle, an arrow that points more across it than along it turns the door and the others slide it.
#[test]
fn a_door_in_a_slanted_wall_is_turned_and_slid_by_arrows() {
    for (to, turns, slides) in [
        ([4.0, 2.0], [Key::ArrowUp, Key::ArrowDown], Key::ArrowRight),
        ([4.0, 4.0], [Key::ArrowUp, Key::ArrowDown], Key::ArrowRight),
        ([2.0, 4.0], [Key::ArrowRight, Key::ArrowLeft], Key::ArrowDown),
    ] {
        let m = crate::Machine::new();
        let mut h = battle(&m, "Walls");
        let c = cell(&h);
        h.state_mut().run("battle.wall", json!({ "steps": [[0.0, 0.0], [to[0] * c, to[1] * c]] }));
        until_committed(&mut h);
        press(&mut h, Modifiers::NONE, Key::V);
        crate::click(&mut h, "Door or window, tool");
        click_cell(&mut h, to[0] / 2.0, to[1] / 2.0, Modifiers::NONE);
        until_committed(&mut h);
        let door = |h: &Harness<'_, Editor>| plan(h).unwrap().openings[0];
        let faced: Vec<_> = turns
            .into_iter()
            .map(|key| {
                press(&mut h, Modifiers::ALT, key);
                until_committed(&mut h);
                door(&h).faces
            })
            .collect();
        assert!(faced[0].is_some() && faced[1].is_some() && faced[0] != faced[1], "{to:?}: {faced:?}, {}", said(&h));
        let before = door(&h);
        press(&mut h, Modifiers::ALT, slides);
        until_committed(&mut h);
        assert!(door(&h).at != before.at && door(&h).faces == before.faces, "{to:?}: {}", said(&h));
    }
}
