//! Point editing for roads and rivers (D166 J6, R5 V6b):
//! - dragging a road (or river) point moves it and only it, live in the overlay with no command per
//!   frame, and one undo restores the exact semantic hash;
//! - moving a junction moves the ends of every road meeting there and keeps them joined; undo
//!   restores all; junction handles are distinct in shape (`HandleKind::Junction`) and lock
//!   refusals leave the document unchanged;
//! - clicking a segment inserts a point between its ends; Delete removes it; deleting below 2
//!   points is refused, said assertively, and leaves the document unchanged;
//! - keyboard-only flow: select, enter point editing (`E`), move focus (`Tab`/`Shift+Tab`), nudge
//!   with arrows (one undo step on release), `Insert`, `Delete`, `Escape`, with real egui focus
//!   and AccessKit role/name/state each step;
//! - handle screen sizes stay constant across zoom while map scale changes;
//! - tab, tool or map switch (or deselect) mid-drag commits nothing and drops handles;
//! - changing a road's class in Properties runs `route.edit`; reshaping a small road network undoes
//!   step by step to the exact initial hash.

use egui::accesskit::{Live, Role};
use egui::{Event, Key, Modifiers, PointerButton, Pos2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use fantasymapcraft_base::ObjectId;
use fantasymapcraft_doc::{CoreKind, Line, LineShape, Payload, RouteClass};
use fantasymapcraft_geom::GridPoint;
use fantasymapcraft_tools::interact::overlay::HandleKind;
use fantasymapcraft_ui_egui::Editor;

use crate::{
    Announcements, CMD, Machine, canvas_focused, canvas_rect, click, click_at, drag_with, focused_label, new_world, press, tab, until_committed, until_index,
};

fn map_hash(h: &Harness<'_, Editor>) -> fantasymapcraft_doc::SemanticHash {
    h.state().session().map().expect("open map").semantic_hash()
}

fn line_of(h: &Harness<'_, Editor>, id: ObjectId) -> Line {
    match h.state().session().map().expect("open map").object(id).expect("object").payload() {
        Payload::Line(l) => l.clone(),
        other => panic!("expected line for {id:?}, got {other:?}"),
    }
}

fn routes(h: &Harness<'_, Editor>) -> Vec<(ObjectId, Line)> {
    let map = h.state().session().map().unwrap();
    let Some(layer) = map.layer(CoreKind::WorldPlaces) else { return Vec::new() };
    layer
        .nodes
        .iter()
        .flat_map(|n| n.objects().iter())
        .filter_map(|&id| match map.object(id)?.payload() {
            Payload::Line(l) if matches!(l.shape, LineShape::Route { .. }) => Some((id, l.clone())),
            _ => None,
        })
        .collect()
}

fn rivers(h: &Harness<'_, Editor>) -> Vec<(ObjectId, Line)> {
    let map = h.state().session().map().unwrap();
    let Some(layer) = map.layer(CoreKind::WorldWater) else { return Vec::new() };
    layer
        .nodes
        .iter()
        .flat_map(|n| n.objects().iter())
        .filter_map(|&id| match map.object(id)?.payload() {
            Payload::Line(l) if matches!(l.shape, LineShape::River { .. }) => Some((id, l.clone())),
            _ => None,
        })
        .collect()
}

fn junctions(h: &Harness<'_, Editor>) -> Vec<(ObjectId, GridPoint)> {
    let map = h.state().session().map().unwrap();
    map.objects()
        .iter()
        .filter_map(|o| match o.payload() {
            Payload::Junction(j) => Some((o.id(), j.at)),
            _ => None,
        })
        .collect()
}

fn drag_screen(h: &mut Harness<'_, Editor>, from: Pos2, to: Pos2, check_mid: impl Fn(&Harness<'_, Editor>)) {
    h.event(Event::PointerMoved(from));
    h.step();
    h.event(Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    for k in 1..=4 {
        let p = from + (to - from) * (k as f32 / 4.0);
        h.event(Event::PointerMoved(p));
        h.step();
        check_mid(h);
    }
    h.event(Event::PointerButton { pos: to, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.run_steps(2);
}

fn select_at(h: &mut Harness<'_, Editor>, map_pt: [f64; 2]) {
    until_index(h);
    let pos = h.state().screen_of(map_pt);
    click_at(h, pos);
    h.run_steps(2);
}

fn history_undo_count(h: &Harness<'_, Editor>) -> usize {
    h.state().session().history().undo_steps().count()
}

/// D166 J6: Dragging a road's point moves it and only it, sends no command during the live drag,
/// and one undo restores the road exactly (semantic hash equal). Same for a river via `river.edit`.
#[test]
fn dragging_a_roads_point_moves_only_it_and_one_undo_restores_exact_hash() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);

    h.state_mut().run("route.draw", serde_json::json!({ "class": "road", "steps": [[-200.0, 0.0], [0.0, 0.0], [200.0, 0.0]] }));
    until_committed(&mut h);
    let (road_id, before_line) = routes(&h).into_iter().next().expect("road");
    let before_hash = map_hash(&h);

    tab(&mut h, "Places");
    select_at(&mut h, [0.0, 0.0]);
    assert_eq!(h.state().selection(), vec![road_id]);
    assert_eq!(h.state().point_handles().len(), 3, "one handle per point");
    assert!(h.state().point_handles().iter().all(|hd| hd.kind == HandleKind::Point));

    let undo_before = history_undo_count(&h);
    let from = h.state().screen_of([0.0, 0.0]);
    let to = h.state().screen_of([0.0, 120.0]);
    drag_screen(&mut h, from, to, |h| {
        assert!(h.state().dragging_point(), "live drag active");
        assert!(h.state().pending().is_empty(), "live drag is overlay only, no command per frame");
        assert_eq!(map_hash(h), before_hash, "document unchanged while dragging");
    });
    until_committed(&mut h);
    h.run_steps(2);

    assert_eq!(history_undo_count(&h), undo_before + 1, "one undo step for the drag");
    let after_line = line_of(&h, road_id);
    assert_eq!(after_line.steps[0], before_line.steps[0], "first point unchanged");
    assert_eq!(after_line.steps[2], before_line.steps[2], "last point unchanged");
    assert!(after_line.steps[1].y > before_line.steps[1].y, "middle point moved down");
    assert_ne!(map_hash(&h), before_hash);

    // One undo restores the road and the map's semantic hash exactly.
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_eq!(map_hash(&h), before_hash, "one undo restores exact semantic hash");
    assert_eq!(line_of(&h, road_id).steps, before_line.steps);

    // River point dragging also works through `river.edit` and undoes cleanly.
    h.state_mut().run("river.draw", serde_json::json!({ "steps": [[-150.0, -150.0], [0.0, -150.0], [150.0, -150.0]] }));
    until_committed(&mut h);
    let (river_id, river_before) = rivers(&h).into_iter().next().expect("river");
    let river_hash_before = map_hash(&h);

    tab(&mut h, "Water");
    select_at(&mut h, [0.0, -150.0]);
    assert_eq!(h.state().selection(), vec![river_id]);
    // A river's points are shown once they are asked for.
    press(&mut h, Modifiers::NONE, Key::E);
    h.run_steps(2);
    assert_eq!(h.state().point_handles().len(), 3);

    let r_from = h.state().screen_of([0.0, -150.0]);
    let r_to = h.state().screen_of([0.0, -50.0]);
    drag_screen(&mut h, r_from, r_to, |h| {
        assert!(h.state().pending().is_empty(), "river drag is overlay only");
    });
    until_committed(&mut h);
    let river_after = line_of(&h, river_id);
    assert_eq!(river_after.steps[0], river_before.steps[0]);
    assert_eq!(river_after.steps[2], river_before.steps[2]);
    assert!(river_after.steps[1].y > river_before.steps[1].y, "river middle point moved");

    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_eq!(map_hash(&h), river_hash_before, "one undo restores river exactly");
}

/// D166 J6: Moving a junction drags every road meeting there (`junction.move`) and keeps them
/// joined; undo restores all. Junction handles use `HandleKind::Junction` (distinct shape from
/// `HandleKind::Point`) and expose `"Junction"` in AccessKit; locking a joined road refuses moving
/// the junction with an assertive announcement and leaves the document unchanged.
#[test]
fn moving_a_junction_moves_every_road_meeting_there_and_undo_restores_all() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);

    // Draw two roads that meet at a T junction at [0, 0].
    h.state_mut().run("route.draw", serde_json::json!({ "class": "road", "steps": [[-200.0, 0.0], [200.0, 0.0]] }));
    until_committed(&mut h);
    h.state_mut().run(
        "route.draw",
        serde_json::json!({
            "class": "trail",
            "steps": [[0.0, -180.0], [0.0, 0.0]],
            "ends": { "last": { "snap": { "reach": 20.0 } } }
        }),
    );
    until_committed(&mut h);

    let all = routes(&h);
    assert_eq!(all.len(), 2);
    let juncs = junctions(&h);
    assert_eq!(juncs.len(), 1, "one junction joins the two roads");
    let (jid, j_before) = juncs[0];
    let branch_id = all.iter().find(|(_, l)| matches!(l.shape, LineShape::Route { class: RouteClass::Trail, .. })).unwrap().0;
    let through_id = all.iter().find(|(_, l)| matches!(l.shape, LineShape::Route { class: RouteClass::Road, .. })).unwrap().0;
    let before_hash = map_hash(&h);

    tab(&mut h, "Places");
    select_at(&mut h, [0.0, -100.0]);
    assert_eq!(h.state().selection(), vec![branch_id]);

    let handles = h.state().point_handles().to_vec();
    assert_eq!(handles.len(), 2);
    let j_handle = handles.iter().find(|hd| hd.junction == Some(jid)).expect("junction handle");
    let p_handle = handles.iter().find(|hd| hd.junction.is_none()).expect("non-junction handle");
    assert_eq!(j_handle.kind, HandleKind::Junction, "junction handle has Junction kind");
    assert_eq!(p_handle.kind, HandleKind::Point, "ordinary handle has Point kind");
    assert_ne!(j_handle.drawn.size(), p_handle.drawn.size(), "junction handle differs in geometry, not only colour");

    // AccessKit names the junction handle with "Junction", as a plain button (not a toggle button).
    let j_node = h.query_by_role_and_label(Role::Button, "Junction, point 2 of 2").expect("accessible junction handle");
    assert_eq!(j_node.accesskit_node().toggled(), None, "junction handle is not a toggle button");
    assert!(!j_node.accesskit_node().is_disabled(), "unlocked junction handle is editable");
    assert!(j_node.accesskit_node().value().is_some(), "junction handle exposes coordinate state");

    let undo_before = history_undo_count(&h);
    let from = j_handle.drawn.center();
    let to = h.state().screen_of([60.0, 80.0]);
    drag_screen(&mut h, from, to, |h| {
        assert!(h.state().pending().is_empty(), "live junction drag commits nothing per frame");
    });
    until_committed(&mut h);
    h.run_steps(2);

    assert_eq!(history_undo_count(&h), undo_before + 1, "one undo step for junction move");
    let j_after = junctions(&h);
    assert_eq!(j_after.len(), 1);
    assert_eq!(j_after[0].0, jid);
    let j_pos = j_after[0].1;
    assert!(j_pos.x > j_before.x && j_pos.y > j_before.y, "junction moved to target");

    // Every road meeting at the junction moved its joined step to the exact same junction point and stayed joined.
    let branch_after = line_of(&h, branch_id);
    let through_after = line_of(&h, through_id);
    let b_step = branch_after.junctions.iter().find(|t| t.node == jid).expect("branch still joined").step as usize;
    let t_step = through_after.junctions.iter().find(|t| t.node == jid).expect("through road still joined").step as usize;
    assert_eq!(branch_after.steps[b_step], j_pos, "branch end follows junction");
    assert_eq!(through_after.steps[t_step], j_pos, "through road step follows junction");
    assert!(h.state().session().map().unwrap().check_network().is_ok());

    // One undo restores both roads and the junction to the exact starting hash.
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_eq!(map_hash(&h), before_hash, "one undo restores all roads and the junction");

    // Lock refusal: locking the through road marks the junction handle non-editable in AccessKit
    // (while the branch's other point stays editable) and refuses moving the junction assertively.
    h.state_mut().run("object.set_locked", serde_json::json!({ "ids": [through_id.raw()], "locked": true }));
    until_committed(&mut h);
    h.run_steps(2);
    let locked_j_node = h.query_by_role_and_label(Role::Button, "Junction, point 2 of 2").expect("locked junction handle");
    assert_eq!(locked_j_node.accesskit_node().toggled(), None, "locked junction handle is not a toggle button");
    assert!(locked_j_node.accesskit_node().is_disabled(), "junction locked by joined road is disabled in AccessKit");
    assert!(
        locked_j_node.accesskit_node().value().is_some_and(|v| v.contains("not editable")),
        "locked junction value says not editable: {:?}",
        locked_j_node.accesskit_node().value()
    );
    let unlocked_p_node = h.query_by_role_and_label(Role::Button, "Point 1 of 2").expect("unlocked point handle");
    assert!(!unlocked_p_node.accesskit_node().is_disabled(), "branch road's non-junction point stays editable");
    let locked_hash = map_hash(&h);
    let from = h.state().screen_of([0.0, 0.0]);
    let to = h.state().screen_of([40.0, 40.0]);
    drag_screen(&mut h, from, to, |_| {});
    until_committed(&mut h);
    h.run_steps(2);
    assert_eq!(map_hash(&h), locked_hash, "locked joined road leaves document unchanged");
    let said = h.state().said().unwrap_or_default().to_owned();
    assert!(said.to_lowercase().contains("lock"), "refusal names the lock: {said}");
    let live_node = h.query_by_label(&said).expect("live region shows refusal");
    assert_eq!(live_node.accesskit_node().live(), Live::Assertive, "refusal announced assertively");
}

/// D166 J6: Clicking a segment inserts a point between its ends; Delete removes the focused point;
/// deleting below the minimum (2 points) is refused assertively and leaves the document unchanged.
#[test]
fn insert_on_segment_and_delete_point_with_minimum_refusal() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);

    h.state_mut().run("route.draw", serde_json::json!({ "class": "road", "steps": [[-200.0, 0.0], [200.0, 0.0]] }));
    until_committed(&mut h);
    let (road_id, initial) = routes(&h).into_iter().next().expect("road");
    assert_eq!(initial.steps.len(), 2);

    tab(&mut h, "Places");
    select_at(&mut h, [-100.0, 0.0]);
    assert_eq!(h.state().selection(), vec![road_id]);
    assert_eq!(h.state().point_handles().len(), 2);

    // Click the middle of the segment between [-200, 0] and [200, 0] to insert a point.
    let mid = h.state().screen_of([0.0, 0.0]);
    click_at(&mut h, mid);
    until_committed(&mut h);
    h.run_steps(2);

    let after_insert = line_of(&h, road_id);
    assert_eq!(after_insert.steps.len(), 3, "segment click inserted a point: {:?}", h.state().said());
    assert!(
        after_insert.steps[1].x > after_insert.steps[0].x && after_insert.steps[1].x < after_insert.steps[2].x,
        "inserted point lies strictly between its ends: {:?}",
        after_insert.steps
    );
    assert_eq!(h.state().focused_point(), Some((road_id, 1)), "newly inserted point takes focus");

    // Delete removes the focused middle point.
    press(&mut h, Modifiers::NONE, Key::Delete);
    until_committed(&mut h);
    h.run_steps(2);
    let after_delete = line_of(&h, road_id);
    assert_eq!(after_delete.steps.len(), 2, "Delete removed the inserted point: {:?}", h.state().said());
    assert_eq!(after_delete.steps, initial.steps);

    // Deleting below the minimum (2 points) is refused, said assertively, document unchanged.
    let hash_at_min = map_hash(&h);
    assert!(h.state().focused_point().is_some(), "a point handle still holds keyboard focus");
    press(&mut h, Modifiers::NONE, Key::Delete);
    until_committed(&mut h);
    h.run_steps(2);
    assert_eq!(map_hash(&h), hash_at_min, "document unchanged on below-minimum delete");
    assert_eq!(line_of(&h, road_id).steps.len(), 2, "road keeps its 2 points");
    let refusal = h.state().said().unwrap_or_default().to_owned();
    assert!(refusal.contains("at least 2 points"), "refusal explains the minimum: {refusal}");
    let live_node = h.query_by_label(&refusal).expect("refusal in live region");
    assert_eq!(live_node.accesskit_node().live(), Live::Assertive, "below-minimum refusal is assertive");
}

/// #613: Insert whose new point would land outside the visible canvas is refused, said, and
/// changes nothing (no command, no undo step); the same key works once zoomed back out so the
/// midpoint is in view. The focused first point stays in view throughout (the view follows it),
/// so the unseen change refused here is the point no one can see land.
#[test]
fn off_view_insert_refused_and_said() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("route.draw", serde_json::json!({ "class": "road", "steps": [[-400.0, 0.0], [400.0, 0.0]] }));
    until_committed(&mut h);
    let (road_id, _before) = routes(&h).into_iter().next().expect("road");
    tab(&mut h, "Places");
    select_at(&mut h, [0.0, 0.0]);
    assert_eq!(h.state().selection(), vec![road_id]);
    press(&mut h, Modifiers::NONE, Key::E);
    h.run_steps(2);
    assert_eq!(h.state().focused_point(), Some((road_id, 0)));
    // Zoom in (state-based) until the midpoint Insert would add after Point 1 is off canvas,
    // while the focused point itself stays in view, centred by the follow.
    for _ in 0..60 {
        if !canvas_rect(&h).contains(h.state().screen_of([0.0, 0.0])) {
            break;
        }
        press(&mut h, CMD, Key::Equals);
    }
    assert!(!canvas_rect(&h).contains(h.state().screen_of([0.0, 0.0])), "the midpoint is out of view");
    assert!(canvas_rect(&h).contains(h.state().screen_of([-400.0, 0.0])), "the focused point is in view");
    assert_eq!(h.state().focused_point(), Some((road_id, 0)));
    let (hash0, undo0) = (map_hash(&h), history_undo_count(&h));
    press(&mut h, Modifiers::NONE, Key::Insert);
    until_committed(&mut h);
    h.run_steps(2);
    assert_eq!(line_of(&h, road_id).steps.len(), 2, "no point inserted");
    assert_eq!(map_hash(&h), hash0, "the document is unchanged");
    assert_eq!(history_undo_count(&h), undo0, "no new undo step");
    assert!(h.state().pending().is_empty(), "no command pending");
    assert_eq!(h.state().said().unwrap_or_default(), POINT_REFUSAL);
    assert_eq!(h.get_by_label(POINT_REFUSAL).accesskit_node().live(), Live::Polite);
    // Zoom back out (state-based) until the midpoint is in view: the same key works.
    for _ in 0..60 {
        if canvas_rect(&h).contains(h.state().screen_of([0.0, 0.0])) {
            break;
        }
        press(&mut h, CMD, Key::Minus);
    }
    assert!(canvas_rect(&h).contains(h.state().screen_of([0.0, 0.0])), "the midpoint is back in view");
    press(&mut h, Modifiers::NONE, Key::Insert);
    until_committed(&mut h);
    h.run_steps(2);
    assert_eq!(line_of(&h, road_id).steps.len(), 3, "Insert works back in view: {:?}", h.state().said());
    assert_eq!(history_undo_count(&h), undo0 + 1);
    assert!(h.state().said().unwrap_or_default().contains("Inserted point"), "{}", h.state().said().unwrap_or_default());
}

/// #613 (review round 2): Insert held down with its landing place outside is refused once for
/// the whole hold — idle frames between the OS repeats must not re-say it, and no repeat inserts.
#[test]
fn off_view_insert_held_says_once() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("route.draw", serde_json::json!({ "class": "road", "steps": [[-400.0, 0.0], [400.0, 0.0]] }));
    until_committed(&mut h);
    let (road_id, _) = routes(&h).into_iter().next().expect("road");
    tab(&mut h, "Places");
    select_at(&mut h, [0.0, 0.0]);
    assert_eq!(h.state().selection(), vec![road_id]);
    press(&mut h, Modifiers::NONE, Key::E);
    h.run_steps(2);
    assert_eq!(h.state().focused_point(), Some((road_id, 0)));
    for _ in 0..60 {
        if !canvas_rect(&h).contains(h.state().screen_of([0.0, 0.0])) {
            break;
        }
        press(&mut h, CMD, Key::Equals);
    }
    assert!(!canvas_rect(&h).contains(h.state().screen_of([0.0, 0.0])), "the midpoint is out of view");
    assert!(canvas_rect(&h).contains(h.state().screen_of([-400.0, 0.0])), "the focused point is in view");
    let (hash0, undo0) = (map_hash(&h), history_undo_count(&h));
    let mut said = Announcements::new(&h, POINT_REFUSAL);
    let key = |pressed: bool, repeat: bool| Event::Key { key: Key::Insert, physical_key: Some(Key::Insert), pressed, repeat, modifiers: Modifiers::NONE };
    h.input_mut().events.extend([key(true, false)]);
    h.step();
    said.poll(&h);
    for _ in 0..3 {
        h.step();
        said.poll(&h);
    }
    for _ in 0..3 {
        h.input_mut().events.extend([key(true, true)]);
        h.step();
        said.poll(&h);
        h.step();
        said.poll(&h);
    }
    // The place comes into view with the key still down: its repeats insert nothing.
    for _ in 0..60 {
        if canvas_rect(&h).contains(h.state().screen_of([0.0, 0.0])) {
            break;
        }
        press(&mut h, CMD, Key::Minus);
        said.poll(&h);
    }
    assert!(canvas_rect(&h).contains(h.state().screen_of([0.0, 0.0])), "the midpoint is back in view, Insert still down");
    for _ in 0..3 {
        h.input_mut().events.extend([key(true, true)]);
        h.step();
        said.poll(&h);
    }
    h.input_mut().events.extend([key(false, false)]);
    h.step();
    said.poll(&h);
    h.run_steps(2);
    until_committed(&mut h);
    assert_eq!(said.count(), 1, "the refusal was announced once for the whole hold: {:?}", h.state().said());
    assert_eq!(line_of(&h, road_id).steps.len(), 2, "nothing was inserted");
    assert_eq!(map_hash(&h), hash0, "the document is unchanged");
    assert_eq!(history_undo_count(&h), undo0, "no new undo step");
}

/// D166 J6: Pure keyboard flow — select via object node, enter point editing (`E`), move focus
/// with Tab / Shift+Tab, nudge with held arrow (one undo step on release), Insert a point after
/// the focused one, Delete it, and Escape back to the canvas — verifying real egui focus and
/// AccessKit role/name/state at every step.
#[test]
fn keyboard_only_select_edit_focus_nudge_insert_delete_and_escape() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);

    h.state_mut().run("route.draw", serde_json::json!({ "class": "road", "steps": [[-200.0, 0.0], [0.0, 0.0], [200.0, 0.0]] }));
    until_committed(&mut h);
    let (road_id, before) = routes(&h).into_iter().next().expect("road");

    // Enter Places via keyboard (Alt+5) and focus canvas with V.
    tab(&mut h, "Places");
    press(&mut h, Modifiers::NONE, Key::V);
    h.run_steps(2);

    // Tab from canvas to the road's object node, then Space to select it.
    let mut found_node = false;
    for _ in 0..20 {
        if focused_label(&h).is_some_and(|l| l.starts_with("Road,")) {
            found_node = true;
            break;
        }
        press(&mut h, Modifiers::NONE, Key::Tab);
    }
    assert!(found_node, "Tab reached road object node: {:?}", focused_label(&h));
    press(&mut h, Modifiers::NONE, Key::Space);
    assert_eq!(h.state().selection(), vec![road_id], "Space selected the road");

    // Enter point editing with E: real egui focus lands on Point 1 of 3.
    press(&mut h, Modifiers::NONE, Key::E);
    h.run_steps(2);
    assert_eq!(h.state().focused_point(), Some((road_id, 0)));
    let p1 = h.query_by_role_and_label(Role::Button, "Point 1 of 3").expect("Point 1 node");
    assert!(p1.accesskit_node().is_focused(), "Point 1 has real egui focus: {:?}", focused_label(&h));
    assert_eq!(p1.accesskit_node().toggled(), None, "focused point handle is not a toggle button");
    assert!(!p1.accesskit_node().is_disabled(), "unlocked point handle is editable");
    assert_eq!(p1.accesskit_node().position_in_set(), Some(1));
    assert_eq!(p1.accesskit_node().size_of_set(), Some(3));
    let p2_unfocused = h.query_by_role_and_label(Role::Button, "Point 2 of 3").expect("Point 2 node");
    assert_eq!(p2_unfocused.accesskit_node().toggled(), None, "unfocused point handle is not a toggle button");

    // Tab moves real focus to Point 2 of 3; Shift+Tab moves back to Point 1; Tab back to Point 2.
    press(&mut h, Modifiers::NONE, Key::Tab);
    assert_eq!(h.state().focused_point(), Some((road_id, 1)));
    assert!(h.query_by_role_and_label(Role::Button, "Point 2 of 3").expect("Point 2").accesskit_node().is_focused(), "Tab moved real focus to Point 2");
    press(&mut h, Modifiers::SHIFT, Key::Tab);
    assert_eq!(h.state().focused_point(), Some((road_id, 0)));
    assert!(h.query_by_role_and_label(Role::Button, "Point 1 of 3").expect("Point 1").accesskit_node().is_focused(), "Shift+Tab moved real focus back");
    press(&mut h, Modifiers::NONE, Key::Tab);
    assert_eq!(h.state().focused_point(), Some((road_id, 1)));

    // Held arrow nudge: live overlay while down (0 commands), 1 undo step committed on release.
    let undo_before = history_undo_count(&h);
    let hash_before = map_hash(&h);
    for _ in 0..3 {
        h.event(Event::Key { key: Key::ArrowDown, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE });
        h.step();
        assert!(h.state().pending().is_empty(), "held arrow nudge sends no command while held");
        assert_eq!(map_hash(&h), hash_before, "document unchanged while arrow is held");
    }
    h.event(Event::Key { key: Key::ArrowDown, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE });
    h.run_steps(2);
    until_committed(&mut h);
    h.run_steps(2);

    assert_eq!(history_undo_count(&h), undo_before + 1, "one undo step on arrow release");
    let nudged = line_of(&h, road_id);
    assert_eq!(nudged.steps[0], before.steps[0], "Point 1 stayed put");
    assert_eq!(nudged.steps[2], before.steps[2], "Point 3 stayed put");
    assert!(nudged.steps[1].y > before.steps[1].y, "Point 2 nudged downward");
    assert_eq!(h.state().focused_point(), Some((road_id, 1)), "focus stays on Point 2 after nudge");
    assert!(h.state().said().unwrap_or_default().contains("Moved point 2 of 3"), "move announced: {:?}", h.state().said());

    // Insert adds a point after Point 2 (becomes Point 3 of 4) and gives it real focus.
    press(&mut h, Modifiers::NONE, Key::Insert);
    until_committed(&mut h);
    h.run_steps(2);
    let inserted = line_of(&h, road_id);
    assert_eq!(inserted.steps.len(), 4, "Insert added a point: {:?}", h.state().said());
    assert!(inserted.steps[2].x > inserted.steps[1].x && inserted.steps[2].x < inserted.steps[3].x, "inserted between Point 2 and old Point 3");
    assert_eq!(h.state().focused_point(), Some((road_id, 2)));
    assert!(h.query_by_role_and_label(Role::Button, "Point 3 of 4").expect("Point 3 of 4").accesskit_node().is_focused(), "new point has real focus");
    assert!(h.state().said().unwrap_or_default().contains("Inserted point 3 of 4"), "insert announced: {:?}", h.state().said());

    // Delete removes the focused Point 3 of 4 -> 3 points remain, real focus stays on a point handle.
    press(&mut h, Modifiers::NONE, Key::Delete);
    until_committed(&mut h);
    h.run_steps(2);
    assert_eq!(line_of(&h, road_id).steps.len(), 3, "Delete removed focused point");
    assert_eq!(h.state().focused_point(), Some((road_id, 2)));
    assert!(h.query_by_role_and_label(Role::Button, "Point 3 of 3").expect("Point 3 of 3").accesskit_node().is_focused(), "focus stays on Point 3 of 3");
    assert!(h.state().said().unwrap_or_default().contains("Deleted point 3"), "delete announced: {:?}", h.state().said());

    // Escape leaves point editing and returns real focus to the canvas.
    press(&mut h, Modifiers::NONE, Key::Escape);
    h.run_steps(2);
    assert_eq!(h.state().focused_point(), None, "Escape left point editing");
    assert!(focused_label(&h).is_some_and(|l| l.starts_with("Map canvas:")), "focus returned to canvas: {:?}", focused_label(&h));
    assert!(h.state().said().unwrap_or_default().contains("Left point editing"), "leaving announced: {:?}", h.state().said());
}

/// D166 J6: Handles stay the same size on screen across zoom while the map scale changes.
#[test]
fn handles_keep_constant_screen_size_across_zoom() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);

    h.state_mut().run("route.draw", serde_json::json!({ "class": "road", "steps": [[-200.0, 0.0], [200.0, 0.0]] }));
    until_committed(&mut h);
    tab(&mut h, "Places");
    select_at(&mut h, [0.0, 0.0]);
    assert_eq!(h.state().point_handles().len(), 2);

    let measure = |h: &Harness<'_, Editor>| {
        let handles = h.state().point_handles();
        let dist = handles[0].drawn.center().distance(handles[1].drawn.center());
        let drawn_size = handles[0].drawn.size();
        let hit_size = handles[0].hit.size();
        let ak_rect = h.query_by_role_and_label(Role::Button, "Point 1 of 2").expect("Point 1 node").rect();
        (dist, drawn_size, hit_size, ak_rect.size())
    };

    let (dist_base, drawn_base, hit_base, ak_base) = measure(&h);

    // Zoom in twice.
    press(&mut h, CMD, Key::Equals);
    press(&mut h, CMD, Key::Equals);
    h.run_steps(2);
    let (dist_in, drawn_in, hit_in, ak_in) = measure(&h);
    assert!(dist_in > dist_base * 1.5, "map scale grew when zooming in: {dist_in} vs {dist_base}");
    assert_eq!(drawn_in, drawn_base, "handle drawn screen size unchanged when zooming in");
    assert_eq!(hit_in, hit_base, "handle hit screen size unchanged when zooming in");
    assert_eq!(ak_in, ak_base, "AccessKit handle rect size unchanged when zooming in");

    // Zoom out three times (smaller than initial scale).
    for _ in 0..3 {
        press(&mut h, CMD, Key::Minus);
    }
    h.run_steps(2);
    let (dist_out, drawn_out, hit_out, ak_out) = measure(&h);
    assert!(dist_out < dist_base * 0.8, "map scale shrank when zooming out: {dist_out} vs {dist_base}");
    assert_eq!(drawn_out, drawn_base, "handle drawn screen size unchanged when zooming out");
    assert_eq!(hit_out, hit_base, "handle hit screen size unchanged when zooming out");
    assert_eq!(ak_out, ak_base, "AccessKit handle rect size unchanged when zooming out");
}

/// D166 J6: A tab, tool or map switch (or deselect) mid-drag commits nothing and drops the handles.
#[test]
fn tab_tool_or_map_switch_mid_drag_commits_nothing_and_drops_handles() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);

    h.state_mut().run("route.draw", serde_json::json!({ "class": "road", "steps": [[-200.0, 0.0], [0.0, 0.0], [200.0, 0.0]] }));
    until_committed(&mut h);
    let (road_id, _) = routes(&h).into_iter().next().expect("road");
    let hash_before = map_hash(&h);

    let begin_mid_drag = |h: &mut Harness<'_, Editor>| -> Pos2 {
        tab(h, "Places");
        press(h, Modifiers::NONE, Key::V);
        select_at(h, [0.0, 0.0]);
        assert_eq!(h.state().selection(), vec![road_id]);
        assert_eq!(h.state().point_handles().len(), 3);
        let from = h.state().screen_of([0.0, 0.0]);
        let to = h.state().screen_of([0.0, 120.0]);
        h.event(Event::PointerMoved(from));
        h.step();
        h.event(Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
        h.step();
        h.event(Event::PointerMoved(to));
        h.step();
        assert!(h.state().dragging_point(), "mid-drag active");
        to
    };

    // 1. Tab switch mid-drag (Alt+2 → Land) drops drag and handles; pointer release commits nothing.
    let release_at = begin_mid_drag(&mut h);
    press(&mut h, Modifiers::ALT, Key::Num2);
    h.run_steps(2);
    assert!(!h.state().dragging_point(), "tab switch dropped drag");
    assert!(h.state().point_handles().is_empty(), "tab switch dropped handles");
    h.event(Event::PointerButton { pos: release_at, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.run_steps(2);
    until_committed(&mut h);
    assert_eq!(map_hash(&h), hash_before, "tab switch mid-drag committed nothing");

    // 2. Tool switch mid-drag (Pan) drops drag and handles; pointer release commits nothing.
    let release_at = begin_mid_drag(&mut h);
    click(&mut h, "Pan, moves the view");
    h.run_steps(2);
    assert!(!h.state().dragging_point(), "tool switch dropped drag");
    assert!(h.state().point_handles().is_empty(), "tool switch dropped handles");
    h.event(Event::PointerButton { pos: release_at, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.run_steps(2);
    until_committed(&mut h);
    assert_eq!(map_hash(&h), hash_before, "tool switch mid-drag committed nothing");

    // 3. Deselect drops handles (returning to Select restores handles for the still-selected road;
    // Escape on the canvas clears selection and drops handles).
    tab(&mut h, "Places");
    press(&mut h, Modifiers::NONE, Key::V);
    h.run_steps(2);
    assert_eq!(h.state().selection(), vec![road_id]);
    assert_eq!(h.state().point_handles().len(), 3);
    press(&mut h, Modifiers::NONE, Key::Escape);
    h.run_steps(2);
    assert!(h.state().selection().is_empty());
    assert!(h.state().point_handles().is_empty(), "deselect dropped handles");

    // 4. Map switch mid-drag (New map -> Empty sea -> Start) drops drag and handles and commits nothing.
    let first_id = h.state().session().map().unwrap().meta().id;
    let release_at = begin_mid_drag(&mut h);
    press(&mut h, CMD, Key::N);
    h.run_steps(2);
    assert!(!h.state().dragging_point(), "opening start screen dropped drag");
    click(&mut h, "Empty sea");
    click(&mut h, "Start");
    crate::set_up(&mut h);
    if h.query_by_label("Don't save").is_some() {
        click(&mut h, "Don't save");
        crate::set_up(&mut h);
    }
    assert_ne!(h.state().session().map().unwrap().meta().id, first_id, "switched to a new map");
    h.event(Event::PointerButton { pos: release_at, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.run_steps(2);
    assert!(h.state().point_handles().is_empty(), "map switch dropped handles");
    assert!(routes(&h).is_empty(), "new map has no routes from old drag");
}

/// D166 J6 acceptance: reshape a small road network (move a point, move a junction, insert a point,
/// change a road's class in Properties via `route.edit`), then undo every step back to the exact
/// starting semantic hash.
#[test]
fn changing_road_class_in_properties_and_reshaping_network_undo_step_by_step() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);

    // Build a small 2-road T network.
    h.state_mut().run("route.draw", serde_json::json!({ "class": "road", "steps": [[-200.0, 0.0], [200.0, 0.0]] }));
    until_committed(&mut h);
    h.state_mut().run(
        "route.draw",
        serde_json::json!({
            "class": "road",
            "steps": [[0.0, -180.0], [0.0, 0.0]],
            "ends": { "last": { "snap": { "reach": 20.0 } } }
        }),
    );
    until_committed(&mut h);
    let h0 = map_hash(&h);
    let all = routes(&h);
    let branch_id = all.iter().find(|(_, l)| l.steps.len() == 2).unwrap().0;

    // Step 1: Select branch road and change its class Road -> Trail -> Sea route in Properties.
    tab(&mut h, "Places");
    select_at(&mut h, [0.0, -100.0]);
    assert_eq!(h.state().selection(), vec![branch_id]);
    click(&mut h, "Properties ›");
    click(&mut h, "Trail, kind");
    until_committed(&mut h);
    let h1 = map_hash(&h);
    assert!(matches!(line_of(&h, branch_id).shape, LineShape::Route { class: RouteClass::Trail, .. }), "Properties changed class to Trail");

    click(&mut h, "Sea route, kind");
    until_committed(&mut h);
    let h2 = map_hash(&h);
    assert!(matches!(line_of(&h, branch_id).shape, LineShape::Route { class: RouteClass::SeaRoute, .. }), "Properties changed class to Sea route");
    click(&mut h, "Close");

    // Step 2: Insert a point on the branch road by clicking its segment.
    let mid = h.state().screen_of([0.0, -90.0]);
    click_at(&mut h, mid);
    until_committed(&mut h);
    let h3 = map_hash(&h);
    assert_eq!(line_of(&h, branch_id).steps.len(), 3);

    // Step 3: Drag the newly inserted point sideways.
    let from = h.state().screen_of([0.0, -90.0]);
    let to = h.state().screen_of([80.0, -90.0]);
    drag_screen(&mut h, from, to, |_| {});
    until_committed(&mut h);
    let h4 = map_hash(&h);
    assert_ne!(h4, h3);

    // Step 4: Drag the junction to reshape both roads together.
    let j_from = h.state().screen_of([0.0, 0.0]);
    let j_to = h.state().screen_of([40.0, 60.0]);
    drag_screen(&mut h, j_from, j_to, |_| {});
    until_committed(&mut h);
    let h5 = map_hash(&h);
    assert_ne!(h5, h4);
    assert!(h.state().session().map().unwrap().check_network().is_ok());

    // Undo step by step back through h4 -> h3 -> h2 -> h1 -> h0!
    for (step, expected) in [(5, h4), (4, h3), (3, h2), (2, h1), (1, h0)] {
        press(&mut h, CMD, Key::Z);
        until_committed(&mut h);
        assert_eq!(map_hash(&h), expected, "undo step {step} restored exact prior state");
    }
}

/// F1: Enter on a road's object node enters point editing only while Select is in hand; while
/// drawing a road with the Road steps tool, Tab to another road's node and Enter does nothing so
/// the placed points survive.
#[test]
fn enter_on_node_enters_points_only_with_select_and_keeps_drawn_road() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);

    h.state_mut().run("route.draw", serde_json::json!({ "class": "road", "steps": [[-200.0, 0.0], [0.0, 0.0], [200.0, 0.0]] }));
    until_committed(&mut h);
    let (road_id, _) = routes(&h).into_iter().next().expect("road");

    tab(&mut h, "Places");
    press(&mut h, Modifiers::NONE, Key::V);
    h.run_steps(2);

    // Part A: with Select in hand, Tab to the road's object node and press Enter -> enters point editing.
    let mut found = false;
    for _ in 0..20 {
        if focused_label(&h).is_some_and(|l| l.starts_with("Road,")) {
            found = true;
            break;
        }
        press(&mut h, Modifiers::NONE, Key::Tab);
    }
    assert!(found, "Tab reached road object node: {:?}", focused_label(&h));
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(2);
    assert_eq!(h.state().selection(), vec![road_id], "Enter on line node selected the road");
    assert_eq!(h.state().focused_point(), Some((road_id, 0)), "Enter on line node entered point editing");
    assert!(h.query_by_role_and_label(Role::Button, "Point 1 of 3").expect("Point 1").accesskit_node().is_focused());
    press(&mut h, Modifiers::NONE, Key::Escape);
    h.run_steps(2);

    // Part B: with the Road steps tool active and 2 points placed, Tab to the existing road's
    // object node and press Enter -> the placed points survive and point editing is NOT entered.
    click(&mut h, "Road, tool");
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Space);
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    press(&mut h, Modifiers::NONE, Key::Space);
    assert_eq!(h.state().steps_points().len(), 2, "two road points placed");

    let mut found = false;
    for _ in 0..20 {
        if focused_label(&h).is_some_and(|l| l.starts_with("Road,")) {
            found = true;
            break;
        }
        press(&mut h, Modifiers::NONE, Key::Tab);
    }
    assert!(found, "Tab reached existing road object node while drawing: {:?}", focused_label(&h));
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(2);
    assert_eq!(h.state().steps_points().len(), 2, "placed road points survive Enter on another road's node");
    assert_eq!(h.state().focused_point(), None, "Enter while drawing does not enter point editing");
}

/// F3: When an undo (or edit) removes the focused point, focus moves to the nearest remaining
/// point; when it removes the whole road, focus returns to the map canvas and says so.
#[test]
fn undo_removing_focused_point_or_road_keeps_keyboard_focus() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);

    h.state_mut().run("route.draw", serde_json::json!({ "class": "road", "steps": [[-200.0, 0.0], [0.0, 0.0], [200.0, 0.0]] }));
    until_committed(&mut h);
    let (road_id, _) = routes(&h).into_iter().next().expect("road");

    tab(&mut h, "Places");
    select_at(&mut h, [0.0, 0.0]);
    press(&mut h, Modifiers::NONE, Key::E);
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::End);
    h.run_steps(2);
    assert_eq!(h.state().focused_point(), Some((road_id, 2)));

    // Insert appends Point 4 of 4 and focuses it.
    press(&mut h, Modifiers::NONE, Key::Insert);
    until_committed(&mut h);
    h.run_steps(2);
    assert_eq!(line_of(&h, road_id).steps.len(), 4);
    assert_eq!(h.state().focused_point(), Some((road_id, 3)));
    assert!(h.query_by_role_and_label(Role::Button, "Point 4 of 4").expect("Point 4").accesskit_node().is_focused());

    // Undo removes Point 4: focus moves to nearest remaining point (Point 3 of 3), not nowhere.
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    h.run_steps(2);
    assert_eq!(line_of(&h, road_id).steps.len(), 3);
    assert_eq!(h.state().focused_point(), Some((road_id, 2)), "focus moved to nearest remaining point after undo");
    assert_eq!(focused_label(&h).as_deref(), Some("Point 3 of 3"), "AccessKit focus is on Point 3 of 3");
    assert!(h.query_by_role_and_label(Role::Button, "Point 3 of 3").expect("Point 3").accesskit_node().is_focused());

    // Undo again removes the whole road: focus returns to the map canvas and says so.
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    h.run_steps(2);
    assert!(routes(&h).is_empty(), "undo removed the road");
    assert_eq!(h.state().focused_point(), None);
    assert!(focused_label(&h).is_some_and(|l| l.starts_with("Map canvas:")), "focus returned to canvas: {:?}", focused_label(&h));
    assert!(h.state().said().unwrap_or_default().contains("focus returned to the map canvas"), "leaving announced: {:?}", h.state().said());
}

/// F4: Deleting a junction point via point editing disconnects the road from the junction through
/// `route.edit` (matching `tools`' settle invariant) and explicitly says so in the live region.
#[test]
fn deleting_a_junction_point_disconnects_road_and_announces_it() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);

    h.state_mut().run("route.draw", serde_json::json!({ "class": "road", "steps": [[-200.0, 0.0], [200.0, 0.0]] }));
    until_committed(&mut h);
    h.state_mut().run(
        "route.draw",
        serde_json::json!({
            "class": "trail",
            "steps": [[0.0, -200.0], [0.0, -100.0], [0.0, 0.0]],
            "ends": { "last": { "snap": { "reach": 20.0 } } }
        }),
    );
    until_committed(&mut h);
    let before_hash = map_hash(&h);
    assert_eq!(junctions(&h).len(), 1);
    let branch_id = routes(&h).into_iter().find(|(_, l)| matches!(l.shape, LineShape::Route { class: RouteClass::Trail, .. })).unwrap().0;

    tab(&mut h, "Places");
    select_at(&mut h, [0.0, -100.0]);
    press(&mut h, Modifiers::NONE, Key::E);
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::End);
    h.run_steps(2);
    assert_eq!(focused_label(&h).as_deref(), Some("Junction, point 3 of 3"));

    press(&mut h, Modifiers::NONE, Key::Delete);
    until_committed(&mut h);
    h.run_steps(2);
    assert_eq!(line_of(&h, branch_id).steps.len(), 2, "junction step deleted");
    assert!(junctions(&h).is_empty(), "two-road T junction dissolved when branch detached");
    assert!(h.state().session().map().unwrap().check_network().is_ok());
    let said = h.state().said().unwrap_or_default().to_owned();
    assert!(said.contains("The road left the junction."), "announcement explains disconnect: {said}");

    // Undo restores the junction and exact hash.
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_eq!(map_hash(&h), before_hash, "undo restored the junction");
}

/// F7: On a line with more than 200 points, the sliding widget window lets Tab and Shift+Tab reach
/// points past the 200th and still lets Tab leave after the last point without trapping focus.
#[test]
fn long_line_past_200_points_reaches_every_point_by_keyboard_and_leaves_after_last() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);

    let steps: Vec<[f64; 2]> = (0..210).map(|i| [-400.0 + f64::from(i) * 4.0, if i % 2 == 0 { 0.0 } else { 20.0 }]).collect();
    h.state_mut().run("route.draw", serde_json::json!({ "class": "road", "steps": steps }));
    until_committed(&mut h);
    let (road_id, line) = routes(&h).into_iter().next().expect("long road");
    assert_eq!(line.steps.len(), 210);

    tab(&mut h, "Places");
    select_at(&mut h, [-400.0, 0.0]);
    assert_eq!(h.state().selection(), vec![road_id]);

    // Enter at Point 1 of 210, jump to Point 210 of 210 with End.
    press(&mut h, Modifiers::NONE, Key::E);
    h.run_steps(2);
    assert_eq!(h.state().focused_point(), Some((road_id, 0)));
    press(&mut h, Modifiers::NONE, Key::End);
    h.run_steps(2);
    assert_eq!(h.state().focused_point(), Some((road_id, 209)));
    assert_eq!(focused_label(&h).as_deref(), Some("Point 210 of 210"));

    // Shift+Tab walks step by step across points 209..=195 (past the 200th).
    for step in 1..=15u32 {
        press(&mut h, Modifiers::SHIFT, Key::Tab);
        assert_eq!(h.state().focused_point(), Some((road_id, 209 - step)), "Shift+Tab reached point {}", 210 - step);
    }
    assert_eq!(focused_label(&h).as_deref(), Some("Point 195 of 210"));

    // Tab walks forward back through 201..=210.
    for step in 1..=10u32 {
        press(&mut h, Modifiers::NONE, Key::Tab);
        assert_eq!(h.state().focused_point(), Some((road_id, 194 + step)), "Tab reached point {}", 195 + step);
    }
    assert_eq!(focused_label(&h).as_deref(), Some("Point 205 of 210"));
    assert!(h.query_by_role_and_label(Role::Button, "Point 205 of 210").expect("Point 205").accesskit_node().is_focused());

    // Tab to the last point (210 of 210), then one more Tab leaves point handles cleanly (no trap).
    for _ in 0..5 {
        press(&mut h, Modifiers::NONE, Key::Tab);
    }
    assert_eq!(h.state().focused_point(), Some((road_id, 209)));
    press(&mut h, Modifiers::NONE, Key::Tab);
    assert_eq!(h.state().focused_point(), None, "Tab past the last point leaves point editing");
    assert!(focused_label(&h).is_some_and(|l| !l.starts_with("Point ")), "focus moved outside point handles: {:?}", focused_label(&h));

    // N1: Shift+Tab back into the points lands on the last point (210 of 210), not Point 200.
    press(&mut h, Modifiers::SHIFT, Key::Tab);
    assert_eq!(h.state().focused_point(), Some((road_id, 209)), "Shift+Tab back enters on the last point");
    assert_eq!(focused_label(&h).as_deref(), Some("Point 210 of 210"));
    press(&mut h, Modifiers::SHIFT, Key::Tab);
    assert_eq!(h.state().focused_point(), Some((road_id, 208)), "Shift+Tab continues backward from the last point");
}

/// F6: Home, End, Backspace, Insert after the last point (extrapolation), and committing a held
/// arrow nudge when Tab moves focus away.
#[test]
fn keyboard_home_end_backspace_insert_after_last_and_nudge_commit_on_tab() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);

    h.state_mut().run("route.draw", serde_json::json!({ "class": "road", "steps": [[-200.0, 0.0], [0.0, 0.0], [200.0, 0.0]] }));
    until_committed(&mut h);
    let (road_id, initial) = routes(&h).into_iter().next().expect("road");

    tab(&mut h, "Places");
    select_at(&mut h, [0.0, 0.0]);
    press(&mut h, Modifiers::NONE, Key::E);
    h.run_steps(2);
    assert_eq!(h.state().focused_point(), Some((road_id, 0)));

    // End jumps to Point 3 of 3; Home jumps back to Point 1 of 3.
    press(&mut h, Modifiers::NONE, Key::End);
    h.run_steps(2);
    assert_eq!(h.state().focused_point(), Some((road_id, 2)), "End jumped to last point");
    assert!(h.query_by_role_and_label(Role::Button, "Point 3 of 3").expect("Point 3").accesskit_node().is_focused());

    press(&mut h, Modifiers::NONE, Key::Home);
    h.run_steps(2);
    assert_eq!(h.state().focused_point(), Some((road_id, 0)), "Home jumped to first point");
    assert!(h.query_by_role_and_label(Role::Button, "Point 1 of 3").expect("Point 1").accesskit_node().is_focused());

    // Insert after the last point extrapolates past Point 3 and focuses Point 4 of 4.
    press(&mut h, Modifiers::NONE, Key::End);
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Insert);
    until_committed(&mut h);
    h.run_steps(2);
    let appended = line_of(&h, road_id);
    assert_eq!(appended.steps.len(), 4, "Insert after last point appended a 4th point");
    assert!(appended.steps[3].x > appended.steps[2].x, "extrapolated past last step: {:?}", appended.steps);
    assert_eq!(h.state().focused_point(), Some((road_id, 3)));

    // Backspace deletes the focused point (Point 4 of 4 -> 3 points left).
    press(&mut h, Modifiers::NONE, Key::Backspace);
    until_committed(&mut h);
    h.run_steps(2);
    assert_eq!(line_of(&h, road_id).steps.len(), 3, "Backspace removed the focused point");
    assert_eq!(line_of(&h, road_id).steps, initial.steps);

    // Move to Point 2, hold ArrowDown without releasing it, then press Tab: the held nudge must
    // commit when focus leaves Point 2.
    press(&mut h, Modifiers::SHIFT, Key::Tab);
    assert_eq!(h.state().focused_point(), Some((road_id, 1)));
    let undo_before = history_undo_count(&h);
    let hash_before = map_hash(&h);
    for _ in 0..2 {
        h.event(Event::Key { key: Key::ArrowDown, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE });
        h.step();
    }
    assert!(h.state().pending().is_empty(), "nudge held while arrow stays down");
    assert_eq!(map_hash(&h), hash_before, "document unchanged before Tab");

    // Tab away while ArrowDown is still held down.
    press(&mut h, Modifiers::NONE, Key::Tab);
    until_committed(&mut h);
    h.run_steps(2);
    assert_eq!(h.state().focused_point(), Some((road_id, 2)), "Tab moved focus to Point 3");
    assert_eq!(history_undo_count(&h), undo_before + 1, "held nudge committed on Tab away");
    let moved = line_of(&h, road_id);
    assert!(moved.steps[1].y > initial.steps[1].y, "Point 2 moved downward when Tabbing away");
    assert_eq!(moved.steps[2], initial.steps[2], "Point 3 stayed put");

    // Release ArrowDown cleanly afterwards; no second command is sent.
    h.event(Event::Key { key: Key::ArrowDown, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE });
    h.run_steps(2);
    until_committed(&mut h);
    assert_eq!(history_undo_count(&h), undo_before + 1, "releasing arrow later commits no extra step");
}

/// F6: Escape cancels a pointer drag mid-flight (announcing cancellation and committing nothing on
/// release), and the Properties sheet's "Edit points" button enters point editing on Point 1.
#[test]
fn escape_cancels_pointer_drag_and_properties_edit_points_button_enters_editing() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);

    h.state_mut().run("route.draw", serde_json::json!({ "class": "road", "steps": [[-200.0, 0.0], [0.0, 0.0], [200.0, 0.0]] }));
    until_committed(&mut h);
    let (road_id, before) = routes(&h).into_iter().next().expect("road");
    let hash_before = map_hash(&h);
    let undo_before = history_undo_count(&h);

    tab(&mut h, "Places");
    select_at(&mut h, [0.0, 0.0]);
    assert_eq!(h.state().selection(), vec![road_id]);

    // Begin dragging Point 2, then press Escape mid-drag.
    let from = h.state().screen_of([0.0, 0.0]);
    let to = h.state().screen_of([0.0, 120.0]);
    h.event(Event::PointerMoved(from));
    h.step();
    h.event(Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    h.event(Event::PointerMoved(to));
    h.step();
    assert!(h.state().dragging_point(), "pointer drag active");

    press(&mut h, Modifiers::NONE, Key::Escape);
    assert!(!h.state().dragging_point(), "Escape cancelled pointer drag");
    assert!(h.state().said().unwrap_or_default().contains("Point move cancelled."), "cancellation announced: {:?}", h.state().said());

    h.event(Event::PointerButton { pos: to, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.run_steps(2);
    until_committed(&mut h);
    assert_eq!(map_hash(&h), hash_before, "cancelled drag leaves document unchanged");
    assert_eq!(line_of(&h, road_id).steps, before.steps);
    assert_eq!(history_undo_count(&h), undo_before, "cancelled drag adds no undo step");

    // Open Properties and click "Edit points" -> enters point editing with focus on Point 1 of 3.
    click(&mut h, "Properties ›");
    h.run_steps(2);
    assert_eq!(h.state().focused_point(), None);
    h.get_by_label("Edit points").scroll_to_me();
    h.run_steps(3);
    let on = |h: &Harness<'_, Editor>| h.get_by_label("Edit points").accesskit_node().toggled() == Some(egui::accesskit::Toggled::True);
    assert!(!on(&h));
    click(&mut h, "Edit points");
    h.run_steps(2);
    assert_eq!(h.state().focused_point(), Some((road_id, 0)), "Properties Edit points button focused Point 1");
    assert!(on(&h), "and says that they are being edited");
    assert!(h.query_by_role_and_label(Role::Button, "Point 1 of 3").expect("Point 1").accesskit_node().is_focused());
    assert!(h.state().said().unwrap_or_default().contains("Editing points of"), "entering announced: {:?}", h.state().said());
    // Pressed again it leaves them.
    click(&mut h, "Edit points");
    h.run_steps(2);
    assert!(!on(&h) && h.state().focused_point().is_none(), "{:?}", h.state().said());
}

#[test]
fn dragging_a_selected_route_moves_every_point_once_and_announces_it() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("route.draw", serde_json::json!({"class":"road","steps":[[-200,0],[0,0],[200,0]]}));
    until_committed(&mut h);
    let (id, before) = routes(&h)[0].clone();
    tab(&mut h, "Places");
    select_at(&mut h, [-100.0, 0.0]);
    let hash = map_hash(&h);
    let undos = history_undo_count(&h);
    let from = h.state().screen_of([-100.0, 0.0]);
    let to = h.state().screen_of([-60.0, 80.0]);
    drag_screen(&mut h, from, to, |h| {
        assert_eq!(map_hash(h), hash, "preview does not edit the document");
        assert!(h.state().pending().is_empty());
        assert!(!h.state().dragging_point());
    });
    until_committed(&mut h);
    let after = line_of(&h, id);
    let delta = GridPoint::new(after.steps[0].x - before.steps[0].x, after.steps[0].y - before.steps[0].y);
    assert!(delta.x > 0 && delta.y > 0);
    for (a, b) in after.steps.iter().zip(&before.steps) {
        assert_eq!(GridPoint::new(a.x - b.x, a.y - b.y), delta, "all points move together");
    }
    let (dx, dy) = delta.to_mu();
    assert!((dx.0 - 40.0).abs() < 1.0 && (dy.0 - 80.0).abs() < 1.0);
    assert_eq!(history_undo_count(&h), undos + 1);
    let announcement = h.query_by_label("Moved 1 object.").expect("move live region");
    assert_eq!(announcement.accesskit_node().live(), Live::Polite);
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_eq!(map_hash(&h), hash);
}

#[test]
fn a_drag_selects_an_unselected_route_and_escape_cancels_the_move() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("route.draw", serde_json::json!({"class":"road","steps":[[-200,0],[200,0]]}));
    until_committed(&mut h);
    let (id, before) = routes(&h)[0].clone();
    tab(&mut h, "Places");
    until_index(&mut h);
    let from = h.state().screen_of([0.0, 0.0]);
    let to = h.state().screen_of([40.0, 80.0]);
    let hash = map_hash(&h);
    let undos = history_undo_count(&h);
    h.event(Event::PointerMoved(from));
    h.step();
    h.event(Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    h.event(Event::PointerMoved(to));
    h.step();
    assert_eq!(h.state().selection(), vec![id]);
    assert_eq!(map_hash(&h), hash);
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert!(h.state().said().unwrap_or_default().contains("Move cancelled:"));
    assert_eq!(h.state().selection(), vec![id], "cancelling keeps the selection");
    h.event(Event::PointerButton { pos: to, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.run_steps(2);
    until_committed(&mut h);
    assert_eq!(map_hash(&h), hash);
    assert_eq!(history_undo_count(&h), undos);
    drag_screen(&mut h, from, to, |_| {});
    until_committed(&mut h);
    assert!(line_of(&h, id).steps.iter().zip(&before.steps).all(|(a, b)| a.x > b.x && a.y > b.y));
}

#[test]
fn canvas_arrows_nudge_the_selection_and_shift_moves_farther() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("route.draw", serde_json::json!({"class":"road","steps":[[-200,0],[200,0]]}));
    until_committed(&mut h);
    let (id, before) = routes(&h)[0].clone();
    tab(&mut h, "Places");
    select_at(&mut h, [0.0, 0.0]);
    press(&mut h, Modifiers::ALT, Key::ArrowDown);
    until_committed(&mut h);
    let small = line_of(&h, id);
    assert!(small.steps.iter().zip(&before.steps).all(|(a, b)| a.x == b.x && a.y > b.y));
    assert!(h.state().said().unwrap_or_default().contains("Moved 1 object."));
    press(&mut h, Modifiers { alt: true, shift: true, ..Modifiers::NONE }, Key::ArrowDown);
    until_committed(&mut h);
    let large = line_of(&h, id);
    assert!(large.steps[0].y - small.steps[0].y > small.steps[0].y - before.steps[0].y);
}

/// E2.7 (R5 CO2b): a drag on land draws a box until the land is selected; then it moves the land,
/// as Alt with an arrow does, each one undo step. A symbol standing on it stays.
#[test]
fn land_moves_by_drag_and_by_key_once_it_is_selected() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("land.fill_polygon", serde_json::json!({"rings": [[[-300, -300], [300, -300], [300, 300], [-300, 300]]]}));
    until_committed(&mut h);
    h.state_mut().run("symbol.place", serde_json::json!({"slot":"terrain.mountain","x":200,"y":200}));
    until_committed(&mut h);
    let of = |h: &Harness<'_, Editor>, land: bool| {
        let map = h.state().session().map().unwrap();
        map.objects()
            .iter()
            .find(|o| matches!(o.payload(), Payload::Painted { .. }) == land && matches!(o.payload(), Payload::Painted { .. } | Payload::Instance { .. }))
            .unwrap()
            .clone()
    };
    let corner = |h: &Harness<'_, Editor>| match of(h, true).payload() {
        Payload::Painted { painted, .. } => painted.extent().unwrap().min(),
        _ => unreachable!(),
    };
    let (land, symbol, first) = (of(&h, true).id(), of(&h, false), corner(&h));
    until_index(&mut h);
    let (from, to) = (h.state().screen_of([-200.0, -200.0]), h.state().screen_of([-120.0, -160.0]));
    let hash = map_hash(&h);
    drag_screen(&mut h, from, to, |_| {});
    until_committed(&mut h);
    assert_eq!(map_hash(&h), hash, "unselected land is the ground a box starts on");

    select_at(&mut h, [-200.0, -200.0]);
    assert_eq!(h.state().selection(), vec![land]);
    let undos = history_undo_count(&h);
    drag_screen(&mut h, from, to, |h| assert_eq!(map_hash(h), hash));
    until_committed(&mut h);
    let dragged = corner(&h);
    assert!(dragged.x > first.x && dragged.y > first.y, "{:?}", h.state().said());
    assert!(of(&h, false) == symbol, "what stands on it stays");
    press(&mut h, Modifiers::ALT, Key::ArrowDown);
    until_committed(&mut h);
    let nudged = corner(&h);
    assert!(nudged.x == dragged.x && nudged.y > dragged.y);
    assert_eq!((history_undo_count(&h), h.state().selection()), (undos + 2, vec![land]));
    for _ in 0..2 {
        press(&mut h, CMD, Key::Z);
        until_committed(&mut h);
    }
    assert_eq!(map_hash(&h), hash);
}

/// A road selected on a new map, for the arrows: its id.
fn road_to_nudge(h: &mut Harness<'_, Editor>) -> ObjectId {
    new_world(h);
    h.state_mut().run("route.draw", serde_json::json!({"class":"road","steps":[[-200,0],[200,0]]}));
    until_committed(h);
    let (id, _) = routes(h)[0].clone();
    tab(h, "Places");
    select_at(h, [0.0, 0.0]);
    id
}

/// One press of Alt with the down arrow.
fn tap_down(h: &mut Harness<'_, Editor>) {
    for pressed in [true, false] {
        h.event(Event::Key { key: Key::ArrowDown, physical_key: None, pressed, repeat: false, modifiers: Modifiers::ALT });
    }
    h.step();
}

/// R5 CO2b: arrow presses soon after one another on one selection are one step: undone and redone
/// as one, named by what they did and listed once. One after a pause is a step of its own.
#[test]
fn arrow_presses_close_together_are_one_step() {
    let m = Machine::new();
    let mut h = m.editor();
    let id = road_to_nudge(&mut h);
    let at = |h: &Harness<'_, Editor>| line_of(h, id).steps[0].y;
    let start = at(&h);
    for _ in 0..3 {
        tap_down(&mut h);
    }
    until_committed(&mut h);
    let together = at(&h);
    h.run_steps(8);
    tap_down(&mut h);
    until_committed(&mut h);
    assert!(at(&h) > together && together > start);
    click(&mut h, "History");
    let rows: Vec<String> = h.query_all_by_label_contains("Move Road").filter_map(|n| n.accesskit_node().label()).collect();
    assert!(rows.len() == 1 && rows[0].contains("2 times"), "the three presses are one, the later one another: {rows:?}");
    for (key, want) in [(Modifiers::NONE, together), (Modifiers::NONE, start), (Modifiers::SHIFT, together)] {
        press(&mut h, CMD | key, Key::Z);
        until_committed(&mut h);
        assert_eq!(at(&h), want);
        assert!(h.state().said().unwrap_or_default().contains("Move Road"), "{:?}", h.state().said());
    }
}

#[test]
fn a_run_of_arrow_presses_is_undone_whole_and_ends_at_an_undo() {
    let m = Machine::new();
    let mut h = m.editor();
    let id = road_to_nudge(&mut h);
    let at = |h: &Harness<'_, Editor>| line_of(h, id).steps[0].y;
    let start = at(&h);
    // Undone while the last press is not committed yet, the run goes whole too.
    for _ in 0..3 {
        tap_down(&mut h);
    }
    assert!(!h.state().pending().is_empty() && at(&h) > start);
    h.state_mut().undo();
    until_committed(&mut h);
    assert_eq!(at(&h), start);
    // A press after part of a run was undone starts another.
    h.run_steps(8);
    tap_down(&mut h);
    tap_down(&mut h);
    h.state_mut().run("history.undo", serde_json::Value::Null);
    tap_down(&mut h);
    until_committed(&mut h);
    h.state_mut().undo();
    until_committed(&mut h);
    assert!(at(&h) > start, "what the first undo kept stays");
}

const SELECTION_REFUSAL: &str = "The selection is outside the visible canvas. Pan back to the map or use Fit before editing it.";
const POINT_REFUSAL: &str = "The point is outside the visible canvas. Pan back to the map or use Fit before editing it.";

/// #613: an Alt+arrow nudge starting with the selection wholly out of view is refused, said
/// once however it repeats (counted announcements), and the held key stays refused even panned
/// back in until let go; the same key works back in view. A held nudge that began in view ends
/// normally, though the pan being dragged while it is held takes the selection out of view. A
/// refusal whose key is let go while the map has no focus does not swallow the next press: it is
/// refused aloud again out of view, and acts back in view.
#[test]
fn off_view_nudge_refused_and_said() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("route.draw", serde_json::json!({"class":"road","steps":[[-200,0],[200,0]]}));
    until_committed(&mut h);
    let (id, before) = routes(&h)[0].clone();
    tab(&mut h, "Places");
    select_at(&mut h, [0.0, 0.0]);
    assert_eq!(h.state().selection(), vec![id]);
    until_index(&mut h);
    let (hash0, undo0) = (map_hash(&h), history_undo_count(&h));
    let key = |key: Key, pressed: bool, repeat: bool| Event::Key { key, physical_key: Some(key), pressed, repeat, modifiers: Modifiers::ALT };

    // Held in view, panned out while held: the release still commits the move it began.
    h.input_mut().events.extend([key(Key::ArrowDown, true, false)]);
    h.step();
    assert_eq!(map_hash(&h), hash0, "held nudge previews without a commit");
    let centre = canvas_rect(&h).center();
    drag_with(&mut h, PointerButton::Middle, centre, egui::Vec2::new(-1000.0, 0.0));
    assert_eq!(map_hash(&h), hash0, "panning out mid-nudge commits nothing");
    h.event(key(Key::ArrowDown, false, false));
    h.run_steps(2);
    until_committed(&mut h);
    assert!(line_of(&h, id).steps[0].y > before.steps[0].y, "the held nudge ended normally");
    assert_eq!(history_undo_count(&h), undo0 + 1);
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_eq!(map_hash(&h), hash0);
    assert!(canvas_focused(&h), "the canvas kept the keyboard: {:?}", focused_label(&h));

    // Out of view (the pan above is still in force), with an index serving the view: refused,
    // said once over repeats, and the held key does not start when the map is dragged back.
    // Pans are state-based and stop where the road is out but an index still serves the view,
    // which the refusal needs to know the road draws nothing in view.
    let pan_road_out = |h: &mut Harness<'_, Editor>| {
        for _ in 0..60 {
            let rect = canvas_rect(h);
            let right = h.state().screen_of([200.0, 0.0]).x;
            if right < rect.min.x && h.state().canvas_index_area().is_some() {
                break;
            }
            let by = if right < rect.min.x && h.state().canvas_index_area().is_none() && h.state().selecting_status().is_none() { 120.0 } else { -120.0 };
            drag_with(h, PointerButton::Middle, rect.center(), egui::Vec2::new(by, 0.0));
            until_index(h);
        }
        let rect = canvas_rect(h);
        assert!(h.state().screen_of([200.0, 0.0]).x < rect.min.x, "the road is out of view");
        assert!(h.state().canvas_index_area().is_some(), "an index serves the view");
    };
    pan_road_out(&mut h);
    let mut said = Announcements::new(&h, SELECTION_REFUSAL);
    h.input_mut().events.extend([key(Key::ArrowDown, true, false)]);
    h.step();
    said.poll(&h);
    for _ in 0..2 {
        h.input_mut().events.extend([key(Key::ArrowDown, true, true)]);
        h.step();
        said.poll(&h);
    }
    assert_eq!(said.count(), 1, "announced once over the repeats");
    assert_eq!(h.state().said().unwrap_or_default(), SELECTION_REFUSAL);
    assert_eq!(h.get_by_label(SELECTION_REFUSAL).accesskit_node().live(), Live::Polite);
    let centre = canvas_rect(&h).center();
    drag_with(&mut h, PointerButton::Middle, centre, egui::Vec2::new(1000.0, 0.0));
    h.input_mut().events.extend([key(Key::ArrowDown, true, true)]);
    h.step();
    said.poll(&h);
    h.event(key(Key::ArrowDown, false, false));
    h.run_steps(2);
    said.poll(&h);
    until_committed(&mut h);
    assert_eq!(said.count(), 1, "still announced once");
    assert_eq!(map_hash(&h), hash0, "the refused held nudge changed nothing");
    assert_eq!(history_undo_count(&h), undo0, "no new undo step");

    // Back in view, the same key works.
    until_index(&mut h);
    press(&mut h, Modifiers::ALT, Key::ArrowDown);
    until_committed(&mut h);
    said.poll(&h);
    assert!(line_of(&h, id).steps[0].y > before.steps[0].y, "the nudge works back in view");
    assert_eq!(history_undo_count(&h), undo0 + 1);
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_eq!(map_hash(&h), hash0);
    said.poll(&h);

    // The key let go while the map has no focus: the refusal latch clears there, so coming back
    // and pressing again is refused aloud (focus and the press in one burst, then a repeat),
    // and the same key acts once panned back in view.
    pan_road_out(&mut h);
    assert!(canvas_focused(&h), "the canvas kept the keyboard: {:?}", focused_label(&h));
    h.input_mut().events.extend([key(Key::ArrowDown, true, false)]);
    h.step();
    said.poll(&h);
    assert_eq!(said.count(), 2, "a fresh press out of view is refused aloud again");
    press(&mut h, Modifiers::NONE, Key::Tab);
    assert!(!canvas_focused(&h), "Tab took the focus off the map");
    h.input_mut().events.extend([key(Key::ArrowDown, false, false)]);
    h.run_steps(2);
    said.poll(&h);
    // Back to the map and pressed again in one burst, with repeats until it lands.
    let tab = |pressed: bool| Event::Key { key: Key::Tab, physical_key: Some(Key::Tab), pressed, repeat: false, modifiers: Modifiers::SHIFT };
    h.input_mut().events.extend([
        Event::ModifiersChanged(Modifiers::SHIFT),
        tab(true),
        tab(false),
        Event::ModifiersChanged(Modifiers::ALT),
        key(Key::ArrowDown, true, false),
    ]);
    h.step();
    said.poll(&h);
    for _ in 0..6 {
        if said.count() >= 3 {
            break;
        }
        h.input_mut().events.extend([
            Event::ModifiersChanged(Modifiers::SHIFT),
            tab(true),
            tab(false),
            Event::ModifiersChanged(Modifiers::ALT),
            key(Key::ArrowDown, true, true),
        ]);
        h.step();
        said.poll(&h);
    }
    assert_eq!(said.count(), 3, "the press after the focus loss was refused aloud, not swallowed");
    assert_eq!(h.state().said().unwrap_or_default(), SELECTION_REFUSAL);
    h.input_mut().events.extend([key(Key::ArrowDown, false, false)]);
    h.run_steps(2);
    until_committed(&mut h);
    assert_eq!(map_hash(&h), hash0, "the refused presses changed nothing");
    assert_eq!(history_undo_count(&h), undo0, "no new undo step");
    // Back in view, the same key acts.
    let centre = canvas_rect(&h).center();
    drag_with(&mut h, PointerButton::Middle, centre, egui::Vec2::new(1000.0, 0.0));
    until_index(&mut h);
    for _ in 0..40 {
        if canvas_focused(&h) {
            break;
        }
        press(&mut h, Modifiers::SHIFT, Key::Tab);
    }
    assert!(canvas_focused(&h), "the canvas has the keyboard again: {:?}", focused_label(&h));
    press(&mut h, Modifiers::ALT, Key::ArrowDown);
    until_committed(&mut h);
    assert!(line_of(&h, id).steps[0].y > before.steps[0].y, "the nudge acts after the focus loss, back in view");
    assert_eq!(history_undo_count(&h), undo0 + 1);
}

/// #447 item 1: an Alt+arrow nudge held while the selection is emptied (a click on empty map) or
/// another tool is taken is dropped, said once with the reason, and never sent: the object stays
/// where it was, no undo step is added, and letting the key go afterwards sends nothing either.
#[test]
fn a_nudge_interrupted_by_an_empty_selection_or_another_tool_is_dropped_and_said() {
    // The click that empties the selection says so in the same frame, and a frame's messages
    // are joined into one announcement: both are in the text counted here.
    const SELECTION_CHANGED: &str = "Selection cleared. Move cancelled: the selection or the map changed.";
    const TOOL_CHANGED: &str = "Move cancelled: another tool was taken.";
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("route.draw", serde_json::json!({"class":"road","steps":[[-200,0],[200,0]]}));
    until_committed(&mut h);
    let (id, before) = routes(&h)[0].clone();
    tab(&mut h, "Places");
    select_at(&mut h, [0.0, 0.0]);
    assert_eq!(h.state().selection(), vec![id]);
    until_index(&mut h);
    let (hash0, undo0) = (map_hash(&h), history_undo_count(&h));
    let key = |pressed: bool| Event::Key { key: Key::ArrowDown, physical_key: Some(Key::ArrowDown), pressed, repeat: false, modifiers: Modifiers::ALT };

    // Held, then the selection emptied by a click on empty map.
    let mut said = Announcements::new(&h, SELECTION_CHANGED);
    h.input_mut().events.extend([key(true)]);
    h.step();
    said.poll(&h);
    assert_eq!(map_hash(&h), hash0, "the held nudge previews without a commit");
    let empty = h.state().screen_of([600.0, 600.0]);
    click_at(&mut h, empty);
    said.poll(&h);
    assert!(h.state().selection().is_empty(), "the click emptied the selection");
    h.event(key(false));
    h.run_steps(2);
    said.poll(&h);
    until_committed(&mut h);
    assert_eq!(said.count(), 1, "the dropped nudge was said once");
    assert_eq!(h.state().said().unwrap_or_default(), SELECTION_CHANGED);
    assert_eq!(map_hash(&h), hash0, "the dropped nudge moved nothing");
    assert_eq!(history_undo_count(&h), undo0, "no undo step was added");
    assert_eq!(line_of(&h, id).steps, before.steps);

    // The same with another tool taken while held.
    select_at(&mut h, [0.0, 0.0]);
    assert_eq!(h.state().selection(), vec![id]);
    let mut said = Announcements::new(&h, TOOL_CHANGED);
    h.input_mut().events.extend([key(true)]);
    h.step();
    said.poll(&h);
    assert_eq!(map_hash(&h), hash0, "the held nudge previews without a commit");
    click(&mut h, "Pan, moves the view");
    said.poll(&h);
    h.event(key(false));
    h.run_steps(2);
    said.poll(&h);
    until_committed(&mut h);
    assert_eq!(said.count(), 1, "the nudge dropped for another tool was said once");
    assert_eq!(h.state().said().unwrap_or_default(), TOOL_CHANGED);
    assert_eq!(map_hash(&h), hash0, "the dropped nudge moved nothing");
    assert_eq!(history_undo_count(&h), undo0, "no undo step was added");
    assert_eq!(line_of(&h, id).steps, before.steps);
}

/// #447 item 2: while a polygon's points are being placed, a click still adds a point (and says
/// so, as it always did), but a drag — a press where a move would have started — does nothing and
/// says so once; the drag adds no point.
#[test]
fn a_drag_while_a_polygon_is_placed_is_said_once_and_a_click_still_places_a_point() {
    const DRAG_SAID: &str = "A drag does nothing while a polygon is placed: click to add points; Escape cancels it.";
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("route.draw", serde_json::json!({"class":"road","steps":[[-200,0],[200,0]]}));
    until_committed(&mut h);
    let (id, _) = routes(&h)[0].clone();
    tab(&mut h, "Places");
    select_at(&mut h, [0.0, 0.0]);
    assert_eq!(h.state().selection(), vec![id]);
    click(&mut h, "Polygon, selection shape");
    let first = h.state().screen_of([400.0, 400.0]);
    click_at(&mut h, first);
    assert_eq!(h.state().canvas_selection_polygon().len(), 1, "{}", h.state().said().unwrap_or_default());
    until_index(&mut h);
    let mut said = Announcements::new(&h, DRAG_SAID);
    let from = h.state().screen_of([0.0, 0.0]);
    let to = h.state().screen_of([120.0, 120.0]);
    drag_screen(&mut h, from, to, |_| {});
    said.poll(&h);
    assert_eq!(said.count(), 1, "the drag that does nothing was said once");
    assert_eq!(h.state().said().unwrap_or_default(), DRAG_SAID);
    assert_eq!(h.state().canvas_selection_polygon().len(), 1, "the drag added no point");
    // A click still adds a point, saying what it always said.
    let second = h.state().screen_of([500.0, 400.0]);
    click_at(&mut h, second);
    assert_eq!(h.state().canvas_selection_polygon().len(), 2);
    assert_eq!(h.state().said().unwrap_or_default(), "Point 2 placed.");
}

/// #447 item 3: a press and drag on an unselected compass selects and moves it in one gesture,
/// one undo step; undo puts it back.
#[test]
fn a_drag_on_an_unselected_compass_selects_and_moves_it_in_one_gesture() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("symbol.place", serde_json::json!({"slot":"ornament.compass.plain","x":0,"y":0}));
    until_committed(&mut h);
    let compass = h.state().session().map().unwrap().max_id().unwrap();
    let at = |h: &Harness<'_, Editor>| match h.state().session().map().unwrap().object(compass).unwrap().payload() {
        Payload::Instance { xform, .. } => *xform,
        other => panic!("the compass is {other:?}, not a placed symbol"),
    };
    let before = at(&h);
    until_index(&mut h);
    let (hash0, undo0) = (map_hash(&h), history_undo_count(&h));
    assert!(h.state().selection().is_empty(), "the compass starts unselected");
    let from = h.state().screen_of([0.0, 0.0]);
    let to = h.state().screen_of([150.0, 100.0]);
    drag_screen(&mut h, from, to, |_| {});
    until_committed(&mut h);
    assert_eq!(h.state().selection(), vec![compass], "the drag selected the compass");
    let moved = at(&h);
    assert!(moved.x > before.x && moved.y > before.y, "the drag moved the compass");
    assert_eq!(history_undo_count(&h), undo0 + 1, "one undo step");
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_eq!(map_hash(&h), hash0, "undo puts the compass back");
    assert_eq!(at(&h), before);
}

#[test]
fn a_whole_route_move_refused_at_a_junction_returns_and_announces_the_reason() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("route.draw", serde_json::json!({"class":"road","steps":[[-200,0],[200,0]]}));
    until_committed(&mut h);
    h.state_mut().run("route.draw", serde_json::json!({"class":"trail","steps":[[0,-180],[0,0]],"ends":{"last":{"snap":{"reach":20}}}}));
    until_committed(&mut h);
    tab(&mut h, "Places");
    select_at(&mut h, [0.0, -100.0]);
    let hash = map_hash(&h);
    let undos = history_undo_count(&h);
    let from = h.state().screen_of([0.0, -100.0]);
    let to = h.state().screen_of([40.0, -80.0]);
    drag_screen(&mut h, from, to, |_| {});
    until_committed(&mut h);
    assert_eq!(map_hash(&h), hash);
    assert_eq!(history_undo_count(&h), undos);
    let said = h.state().said().unwrap_or_default();
    assert!(said.contains("junction") && said.contains("move a point"), "{said}");
    assert_eq!(h.query_by_label(said).expect("refusal live region").accesskit_node().live(), Live::Assertive);
}

#[test]
fn plain_arrows_keep_the_cursor_and_held_alt_arrows_commit_once_or_cancel() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("route.draw", serde_json::json!({"class":"road","steps":[[-200,0],[200,0]]}));
    until_committed(&mut h);
    let (id, before) = routes(&h)[0].clone();
    tab(&mut h, "Places");
    select_at(&mut h, [0.0, 0.0]);
    let hash = map_hash(&h);
    let undos = history_undo_count(&h);
    press(&mut h, Modifiers::NONE, Key::ArrowDown);
    until_committed(&mut h);
    assert_eq!(map_hash(&h), hash);
    press(&mut h, Modifiers::NONE, Key::Space);
    assert!(h.state().selection().is_empty(), "Space selects at the cursor moved off the road");
    select_at(&mut h, [0.0, 0.0]);
    press(&mut h, Modifiers::ALT, Key::ArrowDown);
    until_committed(&mut h);
    let one_step = line_of(&h, id).steps[0].y - before.steps[0].y;
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_eq!(map_hash(&h), hash);
    let key = |key, pressed, repeat| Event::Key { key, physical_key: Some(key), pressed, repeat, modifiers: Modifiers::ALT };
    h.input_mut().events.extend([key(Key::ArrowDown, true, false), key(Key::ArrowRight, true, false)]);
    h.step();
    for _ in 0..3 {
        h.input_mut().events.extend([key(Key::ArrowDown, true, true), key(Key::ArrowRight, true, true)]);
        h.step();
        assert_eq!(map_hash(&h), hash, "held nudge previews without a commit");
    }
    h.event(key(Key::ArrowRight, false, false));
    h.step();
    assert_eq!(map_hash(&h), hash, "the other key is still held");
    h.event(key(Key::ArrowDown, false, false));
    h.run_steps(2);
    until_committed(&mut h);
    let moved = line_of(&h, id);
    assert!(moved.steps.iter().zip(&before.steps).all(|(a, b)| a.x > b.x && a.y > b.y));
    assert!(moved.steps[0].y - before.steps[0].y > one_step, "repeats accumulate");
    assert_eq!(history_undo_count(&h), undos + 1);
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_eq!(map_hash(&h), hash);
    h.event(key(Key::ArrowDown, true, false));
    h.step();
    press(&mut h, Modifiers::NONE, Key::Escape);
    h.event(key(Key::ArrowDown, true, true));
    h.step();
    h.event(key(Key::ArrowDown, false, false));
    h.run_steps(2);
    until_committed(&mut h);
    assert_eq!(map_hash(&h), hash);
    assert_eq!(h.state().selection(), vec![id]);
}

#[test]
fn area_interiors_box_select_until_selected() {
    for (command, params, layer) in [
        ("realm.draw", serde_json::json!({"name":"West","colour":"realm_1","rings":[[[-200,-150],[200,-150],[200,150],[-200,150]]]}), "Realms"),
        (
            "scatter.fill",
            serde_json::json!({"polygon":[[[-200,-150],[200,-150],[200,150],[-200,150]]],"mix":[{"slot":"terrain.mountain","weight":1}],"spacing":500,"seed":3,"keep_on_land":false}),
            "Terrain",
        ),
        ("land.fill_polygon", serde_json::json!({"rings":[[[-200,-150],[200,-150],[200,150],[-200,150]]]}), "Land"),
    ] {
        let m = Machine::new();
        let mut h = m.editor();
        new_world(&mut h);
        if command == "realm.draw" {
            h.state_mut().run("land.fill_polygon", serde_json::json!({"rings":[[[-400,-300],[400,-300],[400,300],[-400,300]]]}));
            until_committed(&mut h);
        }
        h.state_mut().run(command, params);
        until_committed(&mut h);
        tab(&mut h, layer);
        press(&mut h, Modifiers::NONE, Key::V);
        until_index(&mut h);
        let hash = map_hash(&h);
        let from = h.state().screen_of([0.0, 0.0]);
        let to = h.state().screen_of([70.0, 60.0]);
        drag_screen(&mut h, from, to, |h| assert!(h.state().selection().is_empty(), "{command}: no selection at drag start"));
        until_committed(&mut h);
        assert_eq!(map_hash(&h), hash, "{command}: unselected interior boxes");
        if command == "scatter.fill" {
            press(&mut h, CMD, Key::A);
        } else {
            select_at(&mut h, [0.0, 0.0]);
        }
        assert!(!h.state().selection().is_empty(), "{command}: area selected: {:?}", h.state().said());
        drag_screen(&mut h, from, to, |h| assert_eq!(map_hash(h), hash));
        until_committed(&mut h);
        assert_ne!(map_hash(&h), hash, "{command}: selected drag");
    }
}

#[test]
fn a_polygon_press_over_a_route_keeps_selection_and_adds_points() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("route.draw", serde_json::json!({"class":"road","steps":[[-200,0],[200,0]]}));
    until_committed(&mut h);
    tab(&mut h, "Places");
    until_index(&mut h);
    select_at(&mut h, [0.0, 0.0]);
    click(&mut h, "Polygon, selection shape");
    select_at(&mut h, [-100.0, -100.0]);
    let selection = h.state().selection();
    let hash = map_hash(&h);
    let before = h.state().canvas_selection_polygon().to_vec();
    let from = h.state().screen_of([-200.0, 0.0]);
    let to = h.state().screen_of([50.0, 60.0]);
    drag_screen(&mut h, from, to, |h| assert_eq!(h.state().selection(), selection));
    until_committed(&mut h);
    assert_eq!(map_hash(&h), hash);
    assert_eq!(h.state().selection(), selection);
    assert_eq!(h.state().canvas_selection_polygon(), before);
    select_at(&mut h, [0.0, 0.0]);
    assert!(h.state().canvas_selection_polygon().len() > before.len());
    assert_eq!(h.state().selection(), selection);
}

#[test]
fn properties_curve_choice_is_accessible_changes_drawing_and_undoes_once() {
    use fantasymapcraft_doc::RouteCurve;
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("route.draw", serde_json::json!({"class":"road","steps":[[-200,0],[0,120],[200,0]]}));
    until_committed(&mut h);
    let (id, l) = routes(&h).into_iter().next().unwrap();
    let curve = |h: &Harness<'_, Editor>| {
        let map = h.state().session().map().unwrap();
        fantasymapcraft_derive::build::route_spans(&line_of(h, id), &map.meta().limits, &fantasymapcraft_derive::build::lines_budget()).unwrap()
    };
    let smooth = curve(&h);
    tab(&mut h, "Places");
    select_at(&mut h, [0.0, 120.0]);
    click(&mut h, "Properties ›");
    h.state_mut().keep_canvas_tile_copies(true);
    crate::until_drawn(&mut h);
    let (area_before, pixels_before) = h.state().canvas_tile_at([-100.0, 60.0]).expect("tile contains the route bend");
    let before = map_hash(&h);
    let count = history_undo_count(&h);
    let smooth_node = h.get_by_label("Smooth, curve");
    assert_eq!(smooth_node.accesskit_node().role(), Role::RadioButton);
    assert!(smooth_node.accesskit_node().toggled() == Some(egui::accesskit::Toggled::True));
    h.get_by_label("Straight, curve").focus();
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Space);
    until_committed(&mut h);
    assert!(matches!(line_of(&h, id).shape, LineShape::Route { curve: Some(RouteCurve::Straight), .. }));
    assert_ne!(curve(&h), smooth);
    crate::until_drawn(&mut h);
    let (area_after, pixels_after) = h.state().canvas_tile_at([-100.0, 60.0]).expect("changed route tile");
    assert_eq!(area_after, area_before);
    assert_ne!(pixels_after.rgba(), pixels_before.rgba(), "Properties must redraw the canvas curve");
    assert_eq!(line_of(&h, id).steps, l.steps);
    assert_eq!(history_undo_count(&h), count + 1);
    assert_eq!(focused_label(&h).as_deref(), Some("Straight, curve"));
    press(&mut h, Modifiers::NONE, Key::ArrowLeft);
    until_committed(&mut h);
    assert_eq!(focused_label(&h).as_deref(), Some("Smooth, curve"));
    assert_eq!(curve(&h), smooth);
    assert_eq!(h.get_by_label("Curve changed to Smooth.").accesskit_node().live(), Live::Polite);
    // Undo each choice, then undo the first choice to the original hash.
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_ne!(map_hash(&h), before);
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_eq!(map_hash(&h), before);
}

/// A river chosen shows its line alone; its points, which hide one drawn with the brush, come with Edit points and go when they are
/// left or something else is chosen. A road shows its few as it is chosen.
#[test]
fn a_rivers_points_are_shown_only_to_edit_them() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let steps: Vec<[f64; 2]> = (0..60).map(|i| [-300.0 + 10.0 * f64::from(i), -200.0]).collect();
    h.state_mut().run("river.draw", serde_json::json!({ "steps": steps, "preset": { "amplitude": 0, "irregularity": 0, "taper": -1 } }));
    until_committed(&mut h);
    h.state_mut().run("route.draw", serde_json::json!({ "class": "road", "steps": [[-300, 100], [300, 100]] }));
    until_committed(&mut h);
    let river = rivers(&h)[0].0;
    crate::until_index(&mut h);
    select_at(&mut h, [0.0, -200.0]);
    assert_eq!(h.state().selection(), vec![river]);
    assert!(h.state().point_handles().is_empty(), "its line alone");
    let points = history_undo_count(&h);
    // A click on it adds no point either.
    select_at(&mut h, [55.0, -200.0]);
    assert_eq!(history_undo_count(&h), points);
    press(&mut h, Modifiers::NONE, Key::E);
    h.run_steps(2);
    assert_eq!(h.state().point_handles().len(), steps.len(), "{:?}", h.state().said());
    press(&mut h, Modifiers::NONE, Key::Escape);
    h.run_steps(2);
    assert!(h.state().point_handles().is_empty() && h.state().selection() == vec![river], "left, the river is still chosen");

    press(&mut h, Modifiers::NONE, Key::E);
    select_at(&mut h, [100.0, 100.0]);
    assert_eq!(h.state().point_handles().len(), 2, "the road's");
    select_at(&mut h, [0.0, -200.0]);
    assert!(h.state().point_handles().is_empty(), "chosen anew, its line alone again");
}
