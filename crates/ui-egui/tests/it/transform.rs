//! The transform box (R5 V5b2, N-S-08, E3.1): handles to turn and resize selected placed symbols,
//! each change one `object.transform`, so one undo step; the same by keyboard (R, Shift R, + and
//! −); no handles, and why, for a locked symbol or a selection holding other objects; handles the
//! same size on screen at any zoom. Names (#659): the same box round a name's letters, alone or
//! with symbols.

use egui::accesskit::Role;
use egui::{Event, Key, Modifiers, PointerButton, Pos2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use fantasymapcraft_base::{Clock, ObjectId};
use fantasymapcraft_doc::{Label, LabelAnchor, Payload, Xform};
use fantasymapcraft_geom::GridPoint;
use fantasymapcraft_ui_egui::Editor;
use fantasymapcraft_ui_egui::canvas::transform::{Grab, HandleInfo, turns_of};

use crate::{Announcements, CMD, DRAWN_WITHIN, Machine, canvas_rect, drag_with, new_world, press, until_committed, until_index};

/// Places a development mountain at `at` (map units) by command; its id.
fn symbol(h: &mut Harness<'_, Editor>, at: [f64; 2]) -> ObjectId {
    h.state_mut().run("symbol.place", serde_json::json!({"slot":"terrain.mountain","x":at[0],"y":at[1]}));
    until_committed(h);
    h.state().session().map().unwrap().max_id().unwrap()
}

fn xform(h: &Harness<'_, Editor>, id: ObjectId) -> Xform {
    match h.state().session().map().unwrap().object(id).unwrap().payload() {
        Payload::Instance { xform, .. } => *xform,
        other => panic!("not a symbol: {other:?}"),
    }
}

fn hash(h: &Harness<'_, Editor>) -> fantasymapcraft_doc::SemanticHash {
    h.state().session().map().unwrap().semantic_hash()
}

fn undo_steps(h: &Harness<'_, Editor>) -> usize {
    h.state().session().history().undo_steps().count()
}

fn said(h: &Harness<'_, Editor>) -> String {
    h.state().said().unwrap_or_default().to_owned()
}

/// A primary click at the map point `p` with `modifiers` held.
fn click_map(h: &mut Harness<'_, Editor>, p: [f64; 2], modifiers: Modifiers) {
    let pos = h.state().screen_of(p);
    h.event(Event::ModifiersChanged(modifiers));
    h.event(Event::PointerMoved(pos));
    h.step();
    h.event(Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, modifiers });
    h.step();
    h.event(Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, modifiers });
    h.step();
    h.event(Event::ModifiersChanged(Modifiers::NONE));
    h.run_steps(2);
}

/// Selects the symbols at `points`, the first by a click and the rest by Shift-clicks.
fn select(h: &mut Harness<'_, Editor>, points: &[[f64; 2]]) {
    until_index(h);
    for (i, p) in points.iter().enumerate() {
        click_map(h, *p, if i == 0 { Modifiers::NONE } else { Modifiers::SHIFT });
    }
    until_index(h);
}

fn handle(h: &Harness<'_, Editor>, grab: Grab) -> HandleInfo {
    *h.state().transform_handles().iter().find(|x| x.grab == grab).unwrap_or_else(|| panic!("no {grab:?} handle: {:?}", h.state().transform_handles()))
}

/// The box's centre on screen: the middle of its diagonal.
fn box_centre(h: &Harness<'_, Editor>) -> Pos2 {
    let (a, b) = (handle(h, Grab::Corner(0)).drawn.center(), handle(h, Grab::Corner(2)).drawn.center());
    a + (b - a) / 2.0
}

/// A primary drag on screen from `from` through `path` with `modifiers` held, `mid` checked at the
/// path's end before the release.
fn drag(h: &mut Harness<'_, Editor>, from: Pos2, path: &[Pos2], modifiers: Modifiers, mid: impl Fn(&Harness<'_, Editor>)) {
    h.event(Event::ModifiersChanged(modifiers));
    h.event(Event::PointerMoved(from));
    h.step();
    h.event(Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers });
    h.step();
    for p in path {
        h.event(Event::PointerMoved(*p));
        h.step();
    }
    mid(h);
    let to = path.last().copied().unwrap_or(from);
    h.event(Event::PointerButton { pos: to, button: PointerButton::Primary, pressed: false, modifiers });
    h.step();
    h.event(Event::ModifiersChanged(Modifiers::NONE));
    h.run_steps(2);
}

/// Points from `from` to `to` in `n` steps.
fn line(from: Pos2, to: Pos2, n: usize) -> Vec<Pos2> {
    (1..=n).map(|k| from + (to - from) * (k as f32 / n as f32)).collect()
}

/// `p` turned by `degrees` (clockwise on screen) about `c`.
fn turned(p: Pos2, c: Pos2, degrees: f32) -> Pos2 {
    let (s, k) = fantasymapcraft_base::canon::canon_sin_cos(f64::from(degrees) / 360.0);
    let (s, k) = (s as f32, k as f32);
    let d = p - c;
    c + egui::vec2(d.x * k - d.y * s, d.x * s + d.y * k)
}

/// A drag of the turning handle round the box's centre by `degrees`, in steps, Shift held when
/// `snap`.
fn turn_by(h: &mut Harness<'_, Editor>, degrees: f32, snap: bool, mid: impl Fn(&Harness<'_, Editor>)) {
    let (from, c) = (handle(h, Grab::Turn).drawn.center(), box_centre(h));
    let path: Vec<Pos2> = (1..=6).map(|k| turned(from, c, degrees * k as f32 / 6.0)).collect();
    drag(h, from, &path, if snap { Modifiers::SHIFT } else { Modifiers::NONE }, mid);
}

/// One symbol: dragging a corner handle away from its anchor makes it bigger about its anchor,
/// previewed with a size readout and no command until release, then one undo step that undo takes
/// back; the handles are AccessKit nodes in a group named for the symbol (rule 21).
#[test]
fn dragging_a_corner_makes_one_symbol_larger_about_its_anchor_in_one_undo_step() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let id = symbol(&mut h, [0.0, 0.0]);
    select(&mut h, &[[0.0, 0.0]]);
    assert_eq!(h.state().selection(), vec![id]);
    assert_eq!(h.state().transform_handles().len(), 5, "four corners and the turning handle");
    let group = h.get_by_label_contains("Turn and resize handles of");
    assert!(group.query_by_role_and_label(Role::GraphicsObject, "Turn").is_some(), "the turning handle is a node of the group");
    let corner = h.get_by_role_and_label(Role::GraphicsObject, "Resize from the bottom right corner");
    assert!(corner.accesskit_node().description().is_some_and(|d| d.contains("+ and −")), "the keys are named");

    let (before, hash_before, steps) = (xform(&h, id), hash(&h), undo_steps(&h));
    let anchor = h.state().screen_of([before.x as f64 / 1024.0, before.y as f64 / 1024.0]);
    let from = handle(&h, Grab::Corner(2)).drawn.center();
    let to = anchor + (from - anchor) * 2.0;
    drag(&mut h, from, &line(from, to, 4), Modifiers::NONE, |h| {
        assert!(h.state().transform_readout().is_some_and(|r| r.contains("%")), "the size is read out while dragging");
        assert_eq!(undo_steps(h), steps, "no command while dragging");
    });
    let after = xform(&h, id);
    assert!(after.scale > before.scale, "the symbol grew: {} to {}", before.scale, after.scale);
    assert_eq!((after.x, after.y, after.rotation), (before.x, before.y, before.rotation), "it grew about its anchor");
    assert_eq!(undo_steps(&h), steps + 1, "one undo step");
    assert!(said(&h).starts_with("Resized"), "{}", said(&h));
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_eq!(hash(&h), hash_before, "undo restores the map");
}

/// #570: Properties' Mirror flips the selected symbol across its upright axis by one
/// `object.transform`, keeping where it stands, how it turns and its size, in one undo step that
/// puts it back.
#[test]
fn mirror_flips_the_selected_symbol_in_one_undo_step() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let id = symbol(&mut h, [0.0, 0.0]);
    select(&mut h, &[[0.0, 0.0]]);
    assert_eq!(h.state().selection(), vec![id]);
    crate::click(&mut h, "Properties ›");
    let (before, hash_before, steps) = (xform(&h, id), hash(&h), undo_steps(&h));
    crate::click(&mut h, "Mirror");
    until_committed(&mut h);
    let after = xform(&h, id);
    assert_ne!(after.flip, before.flip, "the symbol is mirrored");
    assert_eq!((after.x, after.y, after.rotation, after.scale), (before.x, before.y, before.rotation, before.scale), "and nothing else changed");
    assert_eq!(undo_steps(&h), steps + 1, "one undo step");
    assert!(said(&h).starts_with("Mirrored"), "{}", said(&h));
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_eq!(hash(&h), hash_before, "undo restores the map");
}

/// Several symbols: the turning handle turns them as one, each symbol turned and the line between
/// their anchors turned by as much, in one undo step; Shift turns in 15° steps, without it in whole
/// degrees; a corner drag spreads them and keeps the box's centre.
#[test]
fn the_turning_handle_turns_several_symbols_about_their_centre_and_shift_snaps() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let (pa, pb) = ([-150.0, 0.0], [150.0, 0.0]);
    let (a, b) = (symbol(&mut h, pa), symbol(&mut h, pb));
    select(&mut h, &[pa, pb]);
    assert_eq!(h.state().selection().len(), 2);
    // The direction from a's anchor to b's, in degrees clockwise.
    let bearing = |h: &Harness<'_, Editor>| {
        let (xa, xb) = (xform(h, a), xform(h, b));
        turns_of((xb.x - xa.x) as f64, (xb.y - xa.y) as f64) * 360.0
    };
    let gap = |h: &Harness<'_, Editor>| {
        let (xa, xb) = (xform(h, a), xform(h, b));
        let (dx, dy) = ((xb.x - xa.x) as f64, (xb.y - xa.y) as f64);
        (dx * dx + dy * dy).sqrt()
    };
    let (start, steps, gap0) = ((xform(&h, a), xform(&h, b)), undo_steps(&h), gap(&h));

    turn_by(&mut h, 37.0, true, |h| assert!(h.state().transform_readout().is_some_and(|r| r.contains('°')), "the turn is read out"));
    let (na, nb) = (xform(&h, a), xform(&h, b));
    let turn = |from: u16, to: u16| (i64::from(to) - i64::from(from)).rem_euclid(65536) as f64 * 360.0 / 65536.0;
    let degrees = turn(start.0.rotation, na.rotation);
    assert!(degrees > 1.0 && ((degrees / 15.0).round() * 15.0 - degrees).abs() < 0.01, "Shift snaps to 15° steps: {degrees}");
    assert_eq!(turn(start.1.rotation, nb.rotation), degrees, "both turned alike");
    // The pair turned as one: the line between their anchors turned by as much, its length kept.
    assert!((bearing(&h) - degrees).abs() < 0.1, "the anchors were carried round: {} for {degrees}", bearing(&h));
    assert!((gap(&h) - gap0).abs() <= 2.0, "the pair kept its spacing");
    assert_eq!(undo_steps(&h), steps + 1, "one undo step");

    // Without Shift the turn is whole degrees, not 15° steps.
    until_index(&mut h);
    let before = xform(&h, a).rotation;
    turn_by(&mut h, 20.0, false, |_| {});
    let free = turn(before, xform(&h, a).rotation);
    assert!(free > 1.0 && ((free / 15.0).round() * 15.0 - free).abs() > 0.5, "an unsnapped turn: {free}");

    // A corner drag spreads them about the same centre.
    until_index(&mut h);
    let (gap1, mid_screen) = (gap(&h), box_centre(&h));
    let from = handle(&h, Grab::Corner(1)).drawn.center();
    let to = mid_screen + (from - mid_screen) * 1.5;
    drag(&mut h, from, &line(from, to, 4), Modifiers::NONE, |_| {});
    until_index(&mut h);
    assert!(gap(&h) > gap1 * 1.2, "the symbols spread apart");
    assert!(box_centre(&h).distance(mid_screen) < 2.0, "the box's centre is kept: {mid_screen:?} to {:?}", box_centre(&h));
}

/// R, Shift R, + and − with the map focused change the symbol as the handles do (R as a 15° Shift
/// turn of the handle, + as a corner drag to ×1.25), one undo step each, said politely.
#[test]
fn the_keyboard_turns_and_resizes_as_the_handles_do() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let id = symbol(&mut h, [0.0, 0.0]);
    select(&mut h, &[[0.0, 0.0]]);
    let (start, steps) = (hash(&h), undo_steps(&h));

    press(&mut h, Modifiers::NONE, Key::R);
    until_committed(&mut h);
    let by_key = hash(&h);
    assert!(by_key != start && undo_steps(&h) == steps + 1, "R turned the symbol in one undo step");
    assert!(said(&h).starts_with("Turned") && said(&h).contains("clockwise"), "{}", said(&h));
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    until_index(&mut h);
    turn_by(&mut h, 16.0, true, |_| {});
    until_committed(&mut h);
    assert_eq!(hash(&h), by_key, "R turns as a 15° turn of the handle does");

    // The box is the hit index's, rebuilt after the edit (frames no longer wait for tiles).
    until_index(&mut h);
    press(&mut h, Modifiers::SHIFT, Key::R);
    until_committed(&mut h);
    assert_eq!(xform(&h, id).rotation, 0, "Shift R turns it back");
    assert!(said(&h).contains("anticlockwise"), "{}", said(&h));

    until_index(&mut h);
    let before = xform(&h, id);
    press(&mut h, Modifiers::NONE, Key::Plus);
    until_committed(&mut h);
    let bigger = (hash(&h), xform(&h, id));
    assert!(bigger.1.scale > before.scale, "+ made it bigger");
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    until_index(&mut h);
    let anchor = h.state().screen_of([before.x as f64 / 1024.0, before.y as f64 / 1024.0]);
    let from = handle(&h, Grab::Corner(2)).drawn.center();
    drag(&mut h, from, &line(from, anchor + (from - anchor) * 1.25, 4), Modifiers::NONE, |_| {});
    until_committed(&mut h);
    assert_eq!(hash(&h), bigger.0, "+ resizes as a corner drag to ×1.25 does");
    until_index(&mut h);
    press(&mut h, Modifiers::NONE, Key::Minus);
    until_committed(&mut h);
    assert!(xform(&h, id).scale < bigger.1.scale, "− made it smaller");
}

const SELECTION_REFUSAL: &str = "The selection is outside the visible canvas. Pan back to the map or use Fit before editing it.";

/// Runs frames until the text is announced once more, or too long: a key held while the index is
/// made again for the panned view is answered "Getting the selection ready…" until it is there.
fn until_announced(h: &mut Harness<'_, Editor>, announced: &mut Announcements) {
    let before = announced.count();
    let clock = fantasymapcraft_platform::SystemClock::new();
    let start = fantasymapcraft_base::Clock::now(&clock);
    while announced.poll(h) == before {
        assert!(fantasymapcraft_base::Clock::now(&clock).saturating_sub(start) < DRAWN_WITHIN, "not announced; said {:?}", said(h));
        std::thread::sleep(std::time::Duration::from_millis(1));
        h.step();
    }
}

/// #613: R with the selected symbol wholly out of view is refused, said, and changes nothing
/// (no preview, no command, no undo step); the same key works back in view. A refusal whose key
/// is let go while the map has no focus does not swallow the next press: it is refused aloud
/// again out of view, and acts back in view.
#[test]
fn off_view_turn_refused_and_said() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let id = symbol(&mut h, [0.0, 0.0]);
    select(&mut h, &[[0.0, 0.0]]);
    assert_eq!(h.state().selection(), vec![id]);
    assert_eq!(h.state().transform_handles().len(), 5);
    assert!(canvas_focused(&h));
    let (hash0, steps0) = (hash(&h), undo_steps(&h));
    let centre = canvas_rect(&h).center();
    drag_with(&mut h, PointerButton::Middle, centre, egui::Vec2::new(-10000.0, -10000.0));
    assert!(canvas_focused(&h));
    until_index(&mut h);
    let mut announced = Announcements::new(&h, SELECTION_REFUSAL);
    key(&mut h, Key::R, true, false);
    until_announced(&mut h, &mut announced);
    key(&mut h, Key::R, false, false);
    until_committed(&mut h);
    h.run_steps(2);
    assert_eq!(announced.poll(&h), 1, "announced once for the press");
    assert_eq!(hash(&h), hash0, "the document is unchanged");
    assert_eq!(undo_steps(&h), steps0, "no new undo step");
    assert!(h.state().transform_preview().is_empty(), "no preview left over");
    assert!(h.state().transform_readout().is_none(), "no readout left over");
    assert_eq!(said(&h), SELECTION_REFUSAL);
    assert_eq!(h.get_by_label(SELECTION_REFUSAL).accesskit_node().live(), egui::accesskit::Live::Polite);
    // Back in view, the same key works.
    let centre = canvas_rect(&h).center();
    drag_with(&mut h, PointerButton::Middle, centre, egui::Vec2::new(10000.0, 10000.0));
    until_index(&mut h);
    press(&mut h, Modifiers::NONE, Key::R);
    until_committed(&mut h);
    announced.poll(&h);
    assert_ne!(hash(&h), hash0, "R works back in view");
    assert_eq!(undo_steps(&h), steps0 + 1);
    assert!(said(&h).starts_with("Turned"), "{}", said(&h));

    // The key let go while the map has no focus: the refusal latch clears there, so coming back
    // and pressing again is refused aloud (focus and the press in one burst, then repeats),
    // and the same key acts once panned back in view.
    let turned = hash(&h);
    let steps = undo_steps(&h);
    let centre = canvas_rect(&h).center();
    drag_with(&mut h, PointerButton::Middle, centre, egui::Vec2::new(-10000.0, -10000.0));
    until_index(&mut h);
    assert!(canvas_focused(&h));
    key(&mut h, Key::R, true, false);
    until_announced(&mut h, &mut announced);
    assert_eq!(announced.count(), 2, "a fresh press out of view is refused aloud again");
    assert!(h.state().transform_readout().is_none(), "no preview from the refused press");
    press(&mut h, Modifiers::NONE, Key::Tab);
    assert!(!canvas_focused(&h), "Tab took the focus off the map");
    key(&mut h, Key::R, false, false);
    h.run_steps(2);
    announced.poll(&h);
    // Back to the map and pressed again in one burst, with repeats until it lands.
    let burst = |h: &mut Harness<'_, Editor>, repeat: bool| {
        h.input_mut().events.extend([
            Event::ModifiersChanged(Modifiers::SHIFT),
            Event::Key { key: Key::Tab, physical_key: Some(Key::Tab), pressed: true, repeat: false, modifiers: Modifiers::SHIFT },
            Event::Key { key: Key::Tab, physical_key: Some(Key::Tab), pressed: false, repeat: false, modifiers: Modifiers::SHIFT },
            Event::ModifiersChanged(Modifiers::NONE),
            Event::Key { key: Key::R, physical_key: Some(Key::R), pressed: true, repeat, modifiers: Modifiers::NONE },
        ]);
        h.step();
    };
    burst(&mut h, false);
    announced.poll(&h);
    for _ in 0..6 {
        if announced.count() >= 3 {
            break;
        }
        burst(&mut h, true);
        announced.poll(&h);
    }
    assert_eq!(announced.count(), 3, "the press after the focus loss was refused aloud, not swallowed");
    assert_eq!(said(&h), SELECTION_REFUSAL);
    key(&mut h, Key::R, false, false);
    refocus(&mut h);
    until_committed(&mut h);
    h.run_steps(2);
    assert_eq!(hash(&h), turned, "the refused presses changed nothing");
    assert_eq!(undo_steps(&h), steps, "no new undo step");
    // Back in view, the same key acts. Panning is state-based: refocusing above passed through
    // the symbol's object node, which the view follows, so a blind pan back would overshoot.
    for _ in 0..8 {
        let rect = canvas_rect(&h);
        let by = rect.center() - h.state().screen_of([0.0, 0.0]);
        if by.length() < 40.0 {
            break;
        }
        drag_with(&mut h, PointerButton::Middle, rect.center(), by);
    }
    until_index(&mut h);
    assert!(canvas_rect(&h).contains(h.state().screen_of([0.0, 0.0])), "the symbol is back in view");
    assert!(canvas_focused(&h), "focused: {:?}", crate::focused_label(&h));
    press(&mut h, Modifiers::NONE, Key::R);
    until_committed(&mut h);
    assert_ne!(hash(&h), turned, "R acts after the focus loss, back in view");
    assert_eq!(undo_steps(&h), steps + 1);
    assert!(said(&h).starts_with("Turned"), "{}", said(&h));
}

/// #613 (review round 2): a scaled symbol whose anchor is outside the canvas but whose drawing
/// overlaps it is not refused while the hit index is being built: Alt+arrow nudges it, and R is
/// held as #533 holds it and turns it once the index serves the view — the payload's anchor point
/// alone must not refuse a visible drawing.
#[test]
fn a_scaled_symbol_whose_anchor_is_out_of_view_is_nudged_and_turned_once_the_index_is_ready() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let id = symbol(&mut h, [0.0, 0.0]);
    h.state_mut().run("object.transform", serde_json::json!({ "ids": [id.raw()], "scale_by": 6.0 }));
    until_committed(&mut h);
    select(&mut h, &[[0.0, 0.0]]);
    assert_eq!(h.state().selection(), vec![id]);
    assert_eq!(h.state().transform_handles().len(), 5);
    // Pan (state-based) until the anchor is past the right edge but the drawing still overlaps:
    // the box's leftmost handle is still on the canvas.
    for _ in 0..80 {
        let rect = canvas_rect(&h);
        let anchor = h.state().screen_of([0.0, 0.0]);
        let left = h.state().transform_handles().iter().map(|g| g.drawn.min.x).fold(f32::INFINITY, f32::min);
        if anchor.x > rect.max.x && left < rect.max.x {
            break;
        }
        let centre = rect.center();
        drag_with(&mut h, PointerButton::Middle, centre, egui::Vec2::new(30.0, 0.0));
    }
    let rect = canvas_rect(&h);
    assert!(h.state().screen_of([0.0, 0.0]).x > rect.max.x, "the anchor is out of view");
    let left = h.state().transform_handles().iter().map(|g| g.drawn.min.x).fold(f32::INFINITY, f32::min);
    assert!(left < rect.max.x, "the drawing still overlaps the canvas (left edge {left}, canvas right {})", rect.max.x);
    assert!(canvas_focused(&h));

    // Hold the index build (as #533's tests do) and edit, so no index serves the view.
    h.state_mut().hold_index_builds(true);
    symbol(&mut h, [600.0, 600.0]);
    assert_eq!(h.state().selection(), vec![id], "the edit keeps the selection: {}", said(&h));
    assert!(h.state().selecting_status().is_some(), "the index is still being built");
    let before = xform(&h, id);

    // Alt+arrow without full bounds is allowed: it nudges the symbol.
    press(&mut h, Modifiers::ALT, Key::ArrowDown);
    until_committed(&mut h);
    assert!(xform(&h, id).y > before.y, "the nudge took effect while the index builds: {}", said(&h));
    assert!(!said(&h).contains("outside the visible canvas"), "not refused: {}", said(&h));

    // R while the index builds is held (#533), not refused, and turns once it is ready.
    press(&mut h, Modifiers::NONE, Key::R);
    assert_eq!(h.state().transform_note(), Some("Getting the selection ready…"), "held, said while held");
    assert!(!said(&h).contains("outside the visible canvas"), "not refused: {}", said(&h));
    assert_eq!(xform(&h, id).rotation, before.rotation, "not applied while the index builds");
    h.state_mut().hold_index_builds(false);
    until_index(&mut h);
    until_committed(&mut h);
    assert_ne!(xform(&h, id).rotation, before.rotation, "the held press turned the symbol once ready");
    assert!(said(&h).starts_with("Turned"), "{}", said(&h));
}

/// No handles, and why, for a selection holding other objects beside symbols (R says the same and
/// changes nothing), and none for a locked symbol: locking it while selected takes it out of the
/// selection, said, and a click on it says it is locked.
#[test]
fn a_locked_symbol_shows_no_handles_and_says_why() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let id = symbol(&mut h, [0.0, 0.0]);
    select(&mut h, &[[0.0, 0.0]]);
    assert_eq!(h.state().transform_handles().len(), 5);
    h.state_mut().run("object.set_locked", serde_json::json!({"ids":[id.raw()],"locked":true}));
    until_committed(&mut h);
    until_index(&mut h);
    assert!(h.state().selection().is_empty() && h.state().transform_handles().is_empty(), "a locked symbol has no handles");
    assert!(said(&h).contains("locked"), "{}", said(&h));
    click_map(&mut h, [0.0, 0.0], Modifiers::NONE);
    assert!(h.state().transform_handles().is_empty());
    assert!(said(&h).contains("is locked"), "{}", said(&h));
}

/// Zooming in makes the box bigger on screen and leaves every handle's drawn and hit size as it
/// was.
#[test]
fn transform_handles_keep_their_screen_size_at_two_zooms() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    symbol(&mut h, [0.0, 0.0]);
    select(&mut h, &[[0.0, 0.0]]);
    let measure = |h: &Harness<'_, Editor>| {
        let (a, c) = (handle(h, Grab::Corner(0)), handle(h, Grab::Corner(2)));
        (a.drawn.center().distance(c.drawn.center()), a.drawn.size(), a.hit.size(), handle(h, Grab::Turn).hit.size())
    };
    let base = measure(&h);
    press(&mut h, CMD, Key::Equals);
    press(&mut h, CMD, Key::Equals);
    until_index(&mut h);
    let zoomed = measure(&h);
    assert!(zoomed.0 > base.0 * 1.2, "the box grew on screen: {} to {}", base.0, zoomed.0);
    assert_eq!((zoomed.1, zoomed.2, zoomed.3), (base.1, base.2, base.3), "handles keep their size on screen");
}

/// A key's press (`repeat` for the platform's repeats) or release, with nothing else held.
fn key(h: &mut Harness<'_, Editor>, key: Key, pressed: bool, repeat: bool) {
    h.event(Event::Key { key, physical_key: None, pressed, repeat, modifiers: Modifiers::NONE });
    h.run_steps(2);
}

fn canvas_focused(h: &Harness<'_, Editor>) -> bool {
    h.get_all_by_role(Role::Canvas).any(|n| n.accesskit_node().is_focused())
}

/// Shift Tab until the map has the keyboard focus again.
fn refocus(h: &mut Harness<'_, Editor>) {
    for _ in 0..80 {
        if canvas_focused(h) {
            return;
        }
        press(h, Modifiers::SHIFT, Key::Tab);
    }
    panic!("Shift Tab did not reach the map");
}

/// R held while the map loses the keyboard focus is dropped, said, and focus coming back cannot
/// send it: neither when R was let go elsewhere nor when it is still held as focus returns.
#[test]
fn held_keys_are_dropped_when_the_map_loses_focus_and_do_not_come_back_with_it() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    symbol(&mut h, [0.0, 0.0]);
    select(&mut h, &[[0.0, 0.0]]);
    assert!(canvas_focused(&h));
    let (start, steps) = (hash(&h), undo_steps(&h));
    for let_go_away in [true, false] {
        key(&mut h, Key::R, true, false);
        assert!(h.state().transform_readout().is_some(), "R held previews the turn");
        press(&mut h, Modifiers::NONE, Key::Tab);
        assert!(!canvas_focused(&h), "Tab took the focus off the map");
        assert!(said(&h).contains("cancelled") && said(&h).contains("focus"), "{}", said(&h));
        if let_go_away {
            key(&mut h, Key::R, false, false);
            refocus(&mut h);
        } else {
            refocus(&mut h);
            key(&mut h, Key::R, true, true);
            key(&mut h, Key::R, false, false);
        }
        until_committed(&mut h);
        h.run_steps(4);
        assert!(hash(&h) == start && undo_steps(&h) == steps, "focus back on the map sent the old turn (let go away: {let_go_away})");
    }
    // A press after that turns as usual.
    press(&mut h, Modifiers::NONE, Key::R);
    until_committed(&mut h);
    assert_eq!(undo_steps(&h), steps + 1, "a new press turns");
}

/// Escape while R repeats cancels the turn for as long as R stays down: the repeats after it start
/// nothing, and letting go sends nothing; the next press turns. Taking another tool while R is held
/// drops the turn too, and says so.
#[test]
fn escape_cancels_held_keys_until_they_are_let_go() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    symbol(&mut h, [0.0, 0.0]);
    select(&mut h, &[[0.0, 0.0]]);
    let (start, steps) = (hash(&h), undo_steps(&h));
    key(&mut h, Key::R, true, false);
    key(&mut h, Key::R, true, true);
    assert!(h.state().transform_readout().is_some_and(|r| r.contains("30")), "repeats add up: {:?}", h.state().transform_readout());
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert!(said(&h).contains("cancelled"), "{}", said(&h));
    for _ in 0..3 {
        key(&mut h, Key::R, true, true);
        assert!(h.state().transform_readout().is_none(), "a repeat after Escape started another turn");
    }
    key(&mut h, Key::R, false, false);
    until_committed(&mut h);
    h.run_steps(4);
    assert!(hash(&h) == start && undo_steps(&h) == steps, "letting go after Escape sent a turn");
    press(&mut h, Modifiers::NONE, Key::R);
    until_committed(&mut h);
    assert_eq!(undo_steps(&h), steps + 1, "the next press turns");

    // Another tool taken while R is held drops the turn, said.
    let turned = hash(&h);
    until_index(&mut h);
    key(&mut h, Key::R, true, false);
    crate::click(&mut h, "Pan, moves the view");
    assert!(said(&h).contains("Turn or resize cancelled"), "{}", said(&h));
    key(&mut h, Key::R, false, false);
    until_committed(&mut h);
    assert_eq!(hash(&h), turned, "a turn dropped for another tool was sent");
}

/// For symbols far from the box's centre, a turn that is not a quarter turn and a resize are
/// previewed as exactly what `object.transform` stores: places, rotation steps and fixed-point
/// scales (the preview uses the command's own rounding, about the grid-rounded centre).
#[test]
fn the_preview_is_what_the_command_stores() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let points = [[-420.0, -130.0], [390.0, -170.0], [35.0, 260.0]];
    let ids: Vec<ObjectId> = points.iter().map(|p| symbol(&mut h, *p)).collect();
    select(&mut h, &points);
    assert_eq!(h.state().selection().len(), 3);
    let previewed = std::cell::RefCell::new(Vec::new());
    let keep = |h: &Harness<'_, Editor>| *previewed.borrow_mut() = h.state().transform_preview().to_vec();
    let check = |h: &Harness<'_, Editor>, what: &str| {
        let seen = previewed.borrow();
        assert_eq!(seen.len(), ids.len(), "{what}: every symbol previewed");
        for (id, x) in seen.iter() {
            assert_eq!(xform(h, *id), *x, "{what}: the preview of {id:?} is not what was stored");
        }
    };
    let before: Vec<Xform> = ids.iter().map(|id| xform(&h, *id)).collect();
    turn_by(&mut h, 37.0, false, keep);
    until_committed(&mut h);
    check(&h, "a turn");
    let turned = xform(&h, ids[0]);
    assert!(!turned.rotation.is_multiple_of(16384) && turned.point() != before[0].point(), "a non-quarter turn that carried the anchors");

    until_index(&mut h);
    let c = box_centre(&h);
    let from = handle(&h, Grab::Corner(2)).drawn.center();
    drag(&mut h, from, &line(from, c + (from - c) * 1.37, 4), Modifiers::NONE, keep);
    until_committed(&mut h);
    check(&h, "a resize");
    assert!(xform(&h, ids[0]).scale > turned.scale, "a resize");
}

/// #533: R pressed right after an edit, while the hit index the transform box reads is still
/// being built (held on its worker here, never waited for with `until_index`), is held, says
/// the selection is being got ready and turns the symbol once the index is ready, never that
/// nothing is selected. Escape while it is held drops it, said, and sends nothing.
#[test]
fn r_pressed_while_the_index_rebuilds_is_held_and_then_turns_the_selection() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let id = symbol(&mut h, [0.0, 0.0]);
    select(&mut h, &[[0.0, 0.0]]);
    assert_eq!(h.state().selection(), vec![id]);
    let before = xform(&h, id).rotation;

    // Held, then dropped by Escape: nothing is sent once the index is let go.
    h.state_mut().hold_index_builds(true);
    symbol(&mut h, [600.0, 600.0]);
    assert_eq!(h.state().selection(), vec![id], "the edit keeps the selection: {}", said(&h));
    assert!(h.state().selecting_status().is_some(), "the index is still being built");
    let after_edit = hash(&h);
    key(&mut h, Key::R, true, false);
    assert_eq!(h.state().transform_note(), Some("Getting the selection ready…"), "said while held");
    assert!(h.get_all_by_label("Getting the selection ready…").next().is_some(), "said in the status line");
    assert!(!said(&h).contains("Select placed symbols"), "{}", said(&h));
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert!(said(&h).contains("cancelled"), "Escape drops the held press: {}", said(&h));
    key(&mut h, Key::R, false, false);
    h.state_mut().hold_index_builds(false);
    until_index(&mut h);
    until_committed(&mut h);
    assert_eq!(hash(&h), after_edit, "the dropped press sent nothing");
    assert_eq!(xform(&h, id).rotation, before);

    // Held through the key's release, then applied once the index is ready.
    h.state_mut().hold_index_builds(true);
    symbol(&mut h, [-600.0, 600.0]);
    assert_eq!(h.state().selection(), vec![id]);
    let steps = undo_steps(&h);
    press(&mut h, Modifiers::NONE, Key::R);
    assert!(!said(&h).contains("Select placed symbols"), "{}", said(&h));
    assert_eq!(h.state().transform_note(), Some("Getting the selection ready…"));
    assert_eq!(xform(&h, id).rotation, before, "not applied while the index builds");
    h.state_mut().hold_index_builds(false);
    until_index(&mut h);
    until_committed(&mut h);
    assert_ne!(xform(&h, id).rotation, before, "the held press turned the symbol");
    assert_eq!(undo_steps(&h), steps + 1, "one undo step");
    assert!(said(&h).starts_with("Turned") && said(&h).contains("clockwise"), "{}", said(&h));
}

/// #533: a drag of the selection started right after an edit, while the index it resolves
/// against is still being built, is held and moves the selection once the index is ready,
/// never reported as nothing selected.
#[test]
fn a_selection_drag_started_while_the_index_rebuilds_moves_it_once_ready() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let id = symbol(&mut h, [0.0, 0.0]);
    select(&mut h, &[[0.0, 0.0]]);
    assert_eq!(h.state().selection(), vec![id]);
    let before = xform(&h, id);

    h.state_mut().hold_index_builds(true);
    symbol(&mut h, [600.0, 600.0]);
    assert_eq!(h.state().selection(), vec![id]);
    let steps = undo_steps(&h);
    let from = h.state().screen_of([0.0, 0.0]);
    let to = from + egui::vec2(48.0, 24.0);
    drag(&mut h, from, &line(from, to, 3), Modifiers::NONE, |h| {
        assert_eq!(xform(h, id), before, "no move while the press is held");
    });
    assert!(!said(&h).contains("Select placed symbols"), "{}", said(&h));
    assert_eq!(h.state().selecting_status().as_deref(), Some("Getting the selection ready…"), "said while held");
    assert_eq!(xform(&h, id), before, "still held after the release");
    h.state_mut().hold_index_builds(false);
    until_index(&mut h);
    until_committed(&mut h);
    let after = xform(&h, id);
    assert_ne!((after.x, after.y), (before.x, before.y), "the held drag moved the symbol");
    assert_eq!(h.state().selection(), vec![id]);
    assert_eq!(undo_steps(&h), steps + 1, "one undo step for the move");
    assert!(said(&h).contains("Moved 1 object"), "{}", said(&h));
}

/// Start a released move while the worker is held, without relying on elapsed frames.
fn held_move(h: &mut Harness<'_, Editor>) -> ObjectId {
    new_world(h);
    let id = symbol(h, [0.0, 0.0]);
    select(h, &[[0.0, 0.0]]);
    h.state_mut().hold_index_builds(true);
    symbol(h, [600.0, 600.0]);
    let from = h.state().screen_of([0.0, 0.0]);
    drag(h, from, &[from + egui::vec2(48.0, 24.0)], Modifiers::NONE, |_| {});
    assert_eq!(h.state().selecting_status().as_deref(), Some("Getting the selection ready…"));
    id
}

/// Take the worker result without running a frame that could replay the held input.
fn completed_index(h: &mut Harness<'_, Editor>) {
    h.state_mut().hold_index_builds(false);
    let clock = fantasymapcraft_platform::SystemClock::new();
    let start = clock.now();
    while !h.state_mut().poll_selection_index() {
        assert!(clock.now().saturating_sub(start) < std::time::Duration::from_secs(10), "index worker did not finish");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

#[test]
fn a_held_drag_is_cancelled_when_tab_leaves_the_canvas() {
    let m = Machine::new();
    let mut h = m.editor();
    let id = held_move(&mut h);
    let before = xform(&h, id);
    press(&mut h, Modifiers::NONE, Key::Tab);
    assert!(!canvas_focused(&h));
    assert!(said(&h).contains("cancelled") && said(&h).contains("focus"), "{}", said(&h));
    h.state_mut().hold_index_builds(false);
    until_index(&mut h);
    until_committed(&mut h);
    assert_eq!(xform(&h, id), before);
}

#[test]
fn escape_in_the_frame_that_starts_a_held_drag_clears_the_waiting_notice() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let id = symbol(&mut h, [0.0, 0.0]);
    select(&mut h, &[[0.0, 0.0]]);
    h.state_mut().hold_index_builds(true);
    symbol(&mut h, [600.0, 600.0]);
    assert_eq!(h.state().selection(), vec![id]);
    let before = xform(&h, id);
    let from = h.state().screen_of([0.0, 0.0]);
    // The press starts a held drag, queuing its waiting notice for the next frame. Escape is
    // called before that frame runs, as it is when Escape arrives in the same frame batch as
    // the press (the harness spreads queued events over frames, so the hook calls Escape
    // between them, as `poll_selection_index` does for a completion). The queued notice must
    // not be said after the cancellation.
    h.event(Event::PointerMoved(from));
    h.step();
    h.event(Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    h.event(Event::PointerMoved(from + egui::vec2(48.0, 24.0)));
    h.step();
    assert_eq!(h.state().selecting_status().as_deref(), Some("Getting the selection ready…"), "the press is held, its notice queued");
    assert_eq!(h.state_mut().escape_selection().as_deref(), Some("Drag cancelled."));
    h.step();
    assert!(!said(&h).contains("Getting the selection ready"), "the queued waiting notice must not follow cancellation: {}", said(&h));
    assert!(h.query_by_label("Getting the selection ready…").is_none());
    assert_eq!(xform(&h, id), before);
    assert_eq!(h.state().selection(), vec![id]);
}

#[test]
fn grabbing_a_transform_handle_cancels_held_keys_once() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    symbol(&mut h, [0.0, 0.0]);
    select(&mut h, &[[0.0, 0.0]]);
    let (before, steps) = (hash(&h), undo_steps(&h));
    // The handle as drawn without the keys' preview (the grab hit-tests that box).
    let from = handle(&h, Grab::Turn).drawn.center();
    key(&mut h, Key::R, true, false);
    assert!(h.state().transform_readout().is_some(), "R held previews the turn");
    drag(&mut h, from, &[from + egui::vec2(12.0, 0.0), from], Modifiers::NONE, |h| {
        assert!(said(h).contains("cancelled") && said(h).contains("changed"), "{}", said(h));
    });
    assert_eq!(hash(&h), before, "the handle drag went there and back, and the held key sent nothing");
    // Replace the last announcement, then repeat R without letting it go.
    h.state_mut().run("not.a.command", serde_json::json!({}));
    h.step();
    let other = said(&h);
    key(&mut h, Key::R, true, true);
    assert!(h.state().transform_readout().is_none(), "a repeat after the grab started another turn");
    key(&mut h, Key::R, false, false);
    until_committed(&mut h);
    assert_eq!(hash(&h), before);
    assert_eq!(undo_steps(&h), steps);
    assert_eq!(said(&h), other, "the cancellation must not be repeated");
    // A new press after release works.
    press(&mut h, Modifiers::NONE, Key::R);
    until_committed(&mut h);
    assert_ne!(hash(&h), before, "a new press after release turns");
    assert_eq!(undo_steps(&h), steps + 1);
    assert!(said(&h).starts_with("Turned"), "{}", said(&h));
}

#[test]
fn grabbing_a_turn_handle_when_the_index_is_ready_cancels_a_key_held_for_it() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let id = symbol(&mut h, [0.0, 0.0]);
    select(&mut h, &[[0.0, 0.0]]);
    let from = handle(&h, Grab::Turn).drawn.center();
    h.state_mut().hold_index_builds(true);
    symbol(&mut h, [600.0, 600.0]);
    assert_eq!(h.state().selection(), vec![id]);
    assert!(h.state().selecting_status().is_some(), "the index is still being built");
    let before = hash(&h);
    key(&mut h, Key::R, true, false);
    assert_eq!(h.state().transform_note(), Some("Getting the selection ready…"), "held for the index");
    assert_eq!(hash(&h), before);
    completed_index(&mut h);
    // Grab the turn handle (where it was drawn before the edit) as the index becomes ready,
    // while R is still held: the held press is dropped, said once, never sent.
    h.event(Event::PointerMoved(from));
    h.step();
    h.event(Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    h.event(Event::PointerMoved(from + egui::vec2(12.0, 0.0)));
    h.step();
    assert!(said(&h).contains("cancelled") && said(&h).contains("changed"), "{}", said(&h));
    h.event(Event::PointerMoved(from));
    h.step();
    h.event(Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.step();
    assert_eq!(hash(&h), before, "the grab went there and back, and the held key sent nothing");
    h.state_mut().run("not.a.command", serde_json::json!({}));
    h.step();
    let other = said(&h);
    key(&mut h, Key::R, true, true);
    assert!(h.state().transform_readout().is_none(), "a repeat after the grab started another turn");
    key(&mut h, Key::R, false, false);
    until_committed(&mut h);
    assert_eq!(hash(&h), before);
    assert_eq!(said(&h), other, "the cancellation must not be repeated");
    press(&mut h, Modifiers::NONE, Key::R);
    until_committed(&mut h);
    assert_ne!(hash(&h), before, "a new press after release turns");
    assert!(said(&h).starts_with("Turned"), "{}", said(&h));
}

#[test]
fn escape_on_the_index_completion_frame_cancels_the_held_drag() {
    let m = Machine::new();
    let mut h = m.editor();
    let id = held_move(&mut h);
    let before = xform(&h, id);
    completed_index(&mut h);
    // Queue Escape directly: press() first draws a modifiers-only frame.
    key(&mut h, Key::Escape, true, false);
    key(&mut h, Key::Escape, false, false);
    until_committed(&mut h);
    assert_eq!(xform(&h, id), before, "completion must not precede cancellation");
    assert!(said(&h).contains("cancelled"), "{}", said(&h));
    assert_eq!(h.state().selection(), vec![id], "one Escape cancels only the drag");
}

/// Escape in the frame the index is ready drops the click that waited for it, and only that: the
/// selection and the active layer stay.
#[test]
fn escape_on_the_index_completion_frame_cancels_the_held_click() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let id = symbol(&mut h, [0.0, 0.0]);
    symbol(&mut h, [300.0, 0.0]);
    select(&mut h, &[[0.0, 0.0]]);
    h.state_mut().hold_index_builds(true);
    symbol(&mut h, [600.0, 600.0]);
    click_map(&mut h, [300.0, 0.0], Modifiers::NONE);
    completed_index(&mut h);
    key(&mut h, Key::Escape, true, false);
    key(&mut h, Key::Escape, false, false);
    h.run_steps(3);
    assert_eq!(h.state().selection(), vec![id], "one Escape cancels only the click: {}", said(&h));
    assert_eq!(said(&h), "Click cancelled.");
}

#[test]
fn a_held_drag_dropped_for_a_changed_context_says_so_once() {
    for tool in [false, true] {
        let m = Machine::new();
        let mut h = m.editor();
        let id = held_move(&mut h);
        let before = xform(&h, id);
        if tool {
            press(&mut h, Modifiers::NONE, Key::B);
        } else {
            symbol(&mut h, [-600.0, 600.0]);
        }
        assert!(said(&h).contains("cancelled") && said(&h).contains("changed"), "{}", said(&h));
        h.state_mut().hold_index_builds(false);
        if tool {
            press(&mut h, Modifiers::NONE, Key::V);
        }
        until_index(&mut h);
        until_committed(&mut h);
        assert_eq!(xform(&h, id), before);
        press(&mut h, Modifiers::NONE, Key::Escape);
        assert!(!said(&h).contains("Drag cancelled"), "cancellation was repeated");
    }
}

#[test]
fn a_lasso_while_the_index_builds_is_refused_and_never_replayed() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let id = symbol(&mut h, [0.0, 0.0]);
    select(&mut h, &[[0.0, 0.0]]);
    h.get_by_label("Lasso, selection shape").click();
    h.step();
    h.state_mut().hold_index_builds(true);
    symbol(&mut h, [600.0, 600.0]);
    let from = h.state().screen_of([-100.0, -100.0]);
    drag(&mut h, from, &[from + egui::vec2(80.0, 0.0), from + egui::vec2(80.0, 80.0), from], Modifiers::NONE, |_| {});
    assert!(said(&h).contains("Lasso unavailable"), "{}", said(&h));
    h.state_mut().hold_index_builds(false);
    until_index(&mut h);
    assert_eq!(h.state().selection(), vec![id]);
}

#[test]
fn waiting_for_selection_is_announced_politely_once_for_keys_and_pointer() {
    for pointer in [false, true] {
        let m = Machine::new();
        let mut h = m.editor();
        if pointer {
            held_move(&mut h);
        } else {
            new_world(&mut h);
            symbol(&mut h, [0.0, 0.0]);
            select(&mut h, &[[0.0, 0.0]]);
            h.state_mut().hold_index_builds(true);
            symbol(&mut h, [600.0, 600.0]);
            press(&mut h, Modifiers::NONE, Key::R);
        }
        assert_eq!(said(&h), "Getting the selection ready…");
        assert!(h.get_all_by_label("Getting the selection ready…").any(|n| n.accesskit_node().live() == egui::accesskit::Live::Polite));
        // Another announcement must survive waiting/repeats rather than being overwritten.
        h.state_mut().run("not.a.command", serde_json::json!({}));
        let other = said(&h);
        assert_ne!(other, "Getting the selection ready…");
        if !pointer {
            key(&mut h, Key::R, true, true);
        }
        h.step();
        assert_eq!(said(&h), other, "waiting was announced again");
        h.state_mut().hold_index_builds(false);
    }
}

#[test]
fn a_held_drag_dropped_after_an_unsuccessful_build_says_so_once() {
    let m = Machine::new();
    let mut h = m.editor();
    let id = held_move(&mut h);
    let before = xform(&h, id);
    // Reject the completed index for lack of room before the replay frame.
    completed_index(&mut h);
    h.state_mut().set_selection_index_room(0);
    h.step();
    assert!(said(&h).contains("cancelled") && said(&h).contains("could not be built"), "{}", said(&h));
    h.state_mut().run("not.a.command", serde_json::json!({}));
    let other = said(&h);
    h.state_mut().set_selection_index_room(u64::MAX);
    until_index(&mut h);
    until_committed(&mut h);
    assert_eq!(said(&h), other, "failure cancellation was repeated");
    assert_eq!(xform(&h, id), before);
}

// Names (#659): the box round a name's letters, turned with it, by the same handles and keys.

fn label_of(h: &Harness<'_, Editor>, id: ObjectId) -> Label {
    match h.state().session().map().unwrap().object(id).unwrap().payload() {
        Payload::Label(l) => l.clone(),
        other => panic!("not a name: {other:?}"),
    }
}

/// A name `text` added through `label.add` at `anchor` (given the map's centre) on a World map,
/// as the labels tests add one, in the whole map's view; its id and the centre.
fn with_name(m: &Machine, text: &str, anchor: impl Fn([f64; 2]) -> serde_json::Value) -> (Harness<'static, Editor>, ObjectId, [f64; 2]) {
    let mut h = m.editor();
    new_world(&mut h);
    let c = crate::labels::centre(&h);
    h.state_mut().run("label.add", serde_json::json!({ "text": text, "style": "names.default", "anchor": anchor(c) }));
    until_committed(&mut h);
    let id = h.state().session().map().unwrap().max_id().unwrap();
    crate::until_drawn(&mut h);
    (h, id, c)
}

/// A click on the middle of the name's letters (Shift held to add it), once the index is ready.
fn click_name(h: &mut Harness<'_, Editor>, id: ObjectId, modifiers: Modifiers) {
    until_index(h);
    let b = crate::labels::ink_box(h, id);
    click_map(h, [(b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0], modifiers);
    until_index(h);
}

/// A drag from `from` along `path` with Escape pressed before the release.
fn drag_then_escape(h: &mut Harness<'_, Editor>, from: Pos2, path: &[Pos2]) {
    h.event(Event::PointerMoved(from));
    h.step();
    h.event(Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    for p in path {
        h.event(Event::PointerMoved(*p));
        h.step();
    }
    press(h, Modifiers::NONE, Key::Escape);
    let to = path.last().copied().unwrap_or(from);
    h.event(Event::PointerButton { pos: to, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.run_steps(3);
}

fn mean(points: &[GridPoint]) -> [f64; 2] {
    let n = points.len() as f64;
    [points.iter().map(|p| p.x as f64).sum::<f64>() / n, points.iter().map(|p| p.y as f64).sum::<f64>() / n]
}

fn turned_degrees(from: u16, to: u16) -> f64 {
    (i64::from(to) - i64::from(from)).rem_euclid(65536) as f64 * 360.0 / 65536.0
}

/// One point name: the box is round its letters (its halo left out), with a symbol's handles as
/// AccessKit nodes; a turn of the stem and a corner drag are previewed as exactly what
/// `object.transform` stores (turned about its anchor, grown where it stands), nothing is sent
/// while dragging, each release is one undo step and one undo restores the map exactly; Escape
/// during a drag leaves the map as it was.
#[test]
fn a_point_name_turns_and_resizes_by_its_handles_as_previewed() {
    let m = Machine::new();
    let (mut h, id, _) = with_name(&m, "Harrowmere", |c| serde_json::json!({ "point": c }));
    click_name(&mut h, id, Modifiers::NONE);
    assert_eq!(h.state().selection(), vec![id], "{}", said(&h));
    assert_eq!(h.state().transform_handles().len(), 5, "four corners and the turning handle: {:?}", h.state().transform_note());
    let group = h.get_by_label_contains("Turn and resize handles of");
    assert!(group.query_by_role_and_label(Role::GraphicsObject, "Turn").is_some(), "the turning handle is a node of the group");
    assert!(h.query_by_role_and_label(Role::GraphicsObject, "Resize from the bottom right corner").is_some());
    // The box is the letters' own, with a little room round them and their outline: no line crosses them.
    let ink = crate::labels::ink_box(&h, id);
    let (lo, hi) = (h.state().screen_of([ink[0], ink[1]]), h.state().screen_of([ink[2], ink[3]]));
    let (c0, c2) = (handle(&h, Grab::Corner(0)).drawn.center(), handle(&h, Grab::Corner(2)).drawn.center());
    let room = [lo.x - c0.x, lo.y - c0.y, c2.x - hi.x, c2.y - hi.y];
    assert!(room.iter().all(|r| *r > 2.0 && *r < 20.0), "the box {c0:?} to {c2:?} is round the letters {lo:?} to {hi:?}");

    let (start, steps, before) = (hash(&h), undo_steps(&h), label_of(&h, id));
    let previewed = std::cell::RefCell::new(Vec::new());
    turn_by(&mut h, 37.0, false, |h| {
        assert!(h.state().transform_readout().is_some_and(|r| r.contains('°')), "the turn is read out");
        assert_eq!(undo_steps(h), steps, "no command while dragging");
        *previewed.borrow_mut() = h.state().transform_name_preview().to_vec();
    });
    until_committed(&mut h);
    let turned = label_of(&h, id);
    assert!(turned.overrides.rotation != 0 && turned.anchor == before.anchor, "turned about its anchor: {turned:?}");
    assert_eq!(previewed.borrow().as_slice(), [(id, turned.clone())], "the preview is what was stored");
    assert_eq!(undo_steps(&h), steps + 1, "one undo step");
    assert!(said(&h).starts_with("Turned"), "{}", said(&h));
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_eq!(hash(&h), start, "one undo restores the map exactly");

    until_index(&mut h);
    let anchor = match before.anchor {
        LabelAnchor::Point(p) => h.state().screen_of([p.x as f64 / 1024.0, p.y as f64 / 1024.0]),
        LabelAnchor::Curve(_) => panic!("a point name"),
    };
    let from = handle(&h, Grab::Corner(2)).drawn.center();
    drag(&mut h, from, &line(from, anchor + (from - anchor) * 1.3, 4), Modifiers::NONE, |h| {
        *previewed.borrow_mut() = h.state().transform_name_preview().to_vec();
    });
    until_committed(&mut h);
    let grown = label_of(&h, id);
    assert!(grown.overrides.size_scale.is_some_and(|s| s > 1.0) && grown.anchor == before.anchor, "grown where it stands: {grown:?}");
    assert_eq!(previewed.borrow().as_slice(), [(id, grown)], "the preview is what was stored");

    until_index(&mut h);
    let (kept, steps) = (hash(&h), undo_steps(&h));
    let from = handle(&h, Grab::Turn).drawn.center();
    drag_then_escape(&mut h, from, &line(from, from + egui::vec2(80.0, 40.0), 4));
    until_committed(&mut h);
    assert!(said(&h).contains("cancelled"), "{}", said(&h));
    assert!(hash(&h) == kept && undo_steps(&h) == steps, "Escape left the map unchanged");
}

/// One curve name: its upright box turns about the mean of its points (`curve_pivot`), which the
/// curve keeps; a corner drag grows the curve with its letters; both are previewed as exactly
/// what is stored, each one undo step, said as one name's change.
#[test]
fn a_curve_name_turns_about_its_points_mean_and_grows_with_its_curve_as_previewed() {
    let m = Machine::new();
    let (mut h, id, _) = with_name(&m, "Wendle Water", |c| serde_json::json!({ "curve": [[c[0] - 400.0, c[1]], [c[0] - 300.0, c[1]], [c[0] + 400.0, c[1]]] }));
    click_name(&mut h, id, Modifiers::NONE);
    assert_eq!(h.state().selection(), vec![id], "{}", said(&h));
    assert_eq!(h.state().transform_handles().len(), 5, "{:?}", h.state().transform_note());
    let points = |h: &Harness<'_, Editor>| label_of(h, id).anchor.points().to_vec();
    let (start, steps, before) = (hash(&h), undo_steps(&h), points(&h));
    let previewed = std::cell::RefCell::new(Vec::new());
    let keep = |h: &Harness<'_, Editor>| *previewed.borrow_mut() = h.state().transform_name_preview().to_vec();
    turn_by(&mut h, 37.0, false, keep);
    until_committed(&mut h);
    let turned = points(&h);
    assert!(turned != before && label_of(&h, id).overrides.rotation == 0, "the curve's points turned, not a stored angle");
    let (m0, m1) = (mean(&before), mean(&turned));
    assert!((m0[0] - m1[0]).abs() <= 2.0 && (m0[1] - m1[1]).abs() <= 2.0, "turned about its points' mean: {m0:?} to {m1:?}");
    assert_eq!(previewed.borrow().as_slice(), [(id, label_of(&h, id))], "the preview is what was stored");
    assert_eq!(undo_steps(&h), steps + 1);
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_eq!(hash(&h), start, "one undo restores the map exactly");

    until_index(&mut h);
    let c = box_centre(&h);
    let from = handle(&h, Grab::Corner(1)).drawn.center();
    drag(&mut h, from, &line(from, c + (from - c) * 1.4, 4), Modifiers::NONE, keep);
    until_committed(&mut h);
    let grown = label_of(&h, id);
    let span = |p: &[GridPoint]| (p[p.len() - 1].x - p[0].x).abs();
    assert!(grown.overrides.size_scale.is_some_and(|s| s > 1.0) && span(grown.anchor.points()) > span(&before), "the curve grew with its letters");
    assert_eq!(previewed.borrow().as_slice(), [(id, grown)], "the preview is what was stored");
    assert!(said(&h).starts_with("Resized") && !said(&h).contains("as one"), "{}", said(&h));
}

/// R, Shift R, + and − turn and resize a selected name with the map focused, and with its row in
/// the tree of Layers holding the keyboard, one undo step each.
#[test]
fn the_keys_turn_and_resize_a_name_from_the_map_and_the_layers_list() {
    let m = Machine::new();
    let (mut h, id, _) = with_name(&m, "Harrowmere", |c| serde_json::json!({ "point": c }));
    click_name(&mut h, id, Modifiers::NONE);
    let steps = undo_steps(&h);
    press(&mut h, Modifiers::NONE, Key::R);
    until_committed(&mut h);
    assert!((turned_degrees(0, label_of(&h, id).overrides.rotation) - 15.0).abs() < 0.01, "R turned the name 15°: {}", said(&h));
    until_index(&mut h);
    press(&mut h, Modifiers::NONE, Key::Plus);
    until_committed(&mut h);
    let bigger = label_of(&h, id).overrides.size_scale.unwrap_or(1.0);
    assert!(bigger > 1.0, "+ made it bigger: {}", said(&h));
    assert_eq!(undo_steps(&h), steps + 2, "one undo step each");

    crate::tab(&mut h, "Names");
    crate::click(&mut h, "Layers ›");
    for _ in 0..3 {
        press(&mut h, Modifiers::NONE, Key::ArrowRight);
    }
    let row =
        h.get_all_by_role(Role::TreeItem).find(|n| n.accesskit_node().label().is_some_and(|s| s.starts_with("Harrowmere, name"))).expect("the name's row");
    row.click();
    h.run_steps(3);
    assert_eq!(h.state().selection(), vec![id]);
    assert!(crate::focused_label(&h).is_some_and(|l| l.starts_with("Harrowmere, name")), "the row has the keyboard: {:?}", crate::focused_label(&h));
    until_index(&mut h);
    press(&mut h, Modifiers::SHIFT, Key::R);
    until_committed(&mut h);
    assert_eq!(label_of(&h, id).overrides.rotation, 0, "Shift R turned it back from the list: {}", said(&h));
    until_index(&mut h);
    press(&mut h, Modifiers::NONE, Key::Minus);
    until_committed(&mut h);
    assert!(label_of(&h, id).overrides.size_scale.unwrap_or(1.0) < bigger, "− made it smaller from the list: {}", said(&h));
    assert_eq!(undo_steps(&h), steps + 4, "one undo step each");
    assert!(crate::focused_label(&h).is_some_and(|l| l.starts_with("Harrowmere, name")), "the focus stays in the list: {:?}", crate::focused_label(&h));
}

/// A name and a symbol selected together turn about their common centre as several symbols do:
/// each is turned alike, the line between their anchors turns by as much and keeps its length,
/// all previewed as stored, in one undo step.
#[test]
fn a_name_and_a_symbol_turn_together_keeping_their_places_relative_to_each_other() {
    let m = Machine::new();
    let (mut h, name, c) = with_name(&m, "Harrowmere", |c| serde_json::json!({ "point": c }));
    let at = [c[0], c[1] + 120.0];
    let sym = symbol(&mut h, at);
    click_name(&mut h, name, Modifiers::NONE);
    click_map(&mut h, at, Modifiers::SHIFT);
    until_index(&mut h);
    assert_eq!(h.state().selection().len(), 2, "{}", said(&h));
    assert_eq!(h.state().transform_handles().len(), 5, "one box for both: {:?}", h.state().transform_note());
    let anchor = |h: &Harness<'_, Editor>| match label_of(h, name).anchor {
        LabelAnchor::Point(p) => [p.x as f64, p.y as f64],
        LabelAnchor::Curve(_) => panic!("a point name"),
    };
    let offset = |h: &Harness<'_, Editor>| {
        let (a, x) = (anchor(h), xform(h, sym));
        [x.x as f64 - a[0], x.y as f64 - a[1]]
    };
    let (d0, steps, rotation) = (offset(&h), undo_steps(&h), xform(&h, sym).rotation);
    let previewed = std::cell::RefCell::new((Vec::new(), Vec::new()));
    turn_by(&mut h, 90.0, true, |h| *previewed.borrow_mut() = (h.state().transform_preview().to_vec(), h.state().transform_name_preview().to_vec()));
    until_committed(&mut h);
    let degrees = turned_degrees(rotation, xform(&h, sym).rotation);
    assert!(degrees > 1.0, "the symbol turned: {}", said(&h));
    assert_eq!(turned_degrees(0, label_of(&h, name).overrides.rotation), degrees, "both turned alike");
    let d1 = offset(&h);
    let bearing = (turns_of(d1[0], d1[1]) - turns_of(d0[0], d0[1])) * 360.0;
    let bearing = if bearing < 0.0 { bearing + 360.0 } else { bearing };
    assert!((bearing - degrees).abs() < 0.1, "the line between them turned by as much: {bearing} for {degrees}");
    let length = |d: [f64; 2]| (d[0] * d[0] + d[1] * d[1]).sqrt();
    assert!((length(d1) - length(d0)).abs() <= 2.0, "they kept their spacing");
    let (symbols, names) = previewed.into_inner();
    assert_eq!(symbols, [(sym, xform(&h, sym))], "the symbol's preview is what was stored");
    assert_eq!(names, [(name, label_of(&h, name))], "the name's preview is what was stored");
    assert_eq!(undo_steps(&h), steps + 1, "one undo step");
    assert!(said(&h).contains("as one"), "{}", said(&h));
}

/// A name with a road beside it has one box round both, turned as one; a locked name gets no handles, and why is said.
#[test]
fn a_name_turns_with_a_road_beside_it_and_a_locked_one_says_why_not() {
    let m = Machine::new();
    let (mut h, id, c) = with_name(&m, "Harrowmere", |c| serde_json::json!({ "point": c }));
    h.state_mut().run("route.draw", serde_json::json!({ "class": "road", "steps": [[c[0] - 300.0, c[1] + 120.0], [c[0] + 300.0, c[1] + 120.0]] }));
    until_committed(&mut h);
    click_name(&mut h, id, Modifiers::NONE);
    click_map(&mut h, [c[0], c[1] + 120.0], Modifiers::SHIFT);
    until_index(&mut h);
    assert_eq!(h.state().selection().len(), 2, "the name and the road: {}", said(&h));
    assert_eq!((h.state().transform_handles().len(), h.state().transform_note()), (5, None));
    let steps = undo_steps(&h);
    press(&mut h, Modifiers::NONE, Key::R);
    until_committed(&mut h);
    assert!(said(&h).contains("Turned 2 objects") && undo_steps(&h) == steps + 1, "{}", said(&h));
    assert_ne!(label_of(&h, id).overrides.rotation, 0);
    h.state_mut().undo();
    until_committed(&mut h);

    click_name(&mut h, id, Modifiers::NONE);
    assert_eq!(h.state().transform_handles().len(), 5);
    h.state_mut().run("object.set_locked", serde_json::json!({ "ids": [id.raw()], "locked": true }));
    until_committed(&mut h);
    until_index(&mut h);
    assert!(h.state().selection().is_empty() && h.state().transform_handles().is_empty(), "a locked name has no handles");
    assert!(said(&h).contains("locked"), "{}", said(&h));
    click_name(&mut h, id, Modifiers::NONE);
    assert!(h.state().transform_handles().is_empty());
    assert!(said(&h).contains("is locked"), "{}", said(&h));
}

/// The bounds (map units) of the closed shapes the preview drew moved last frame: the names'
/// letters or boxes.
fn preview_bounds(h: &Harness<'_, Editor>) -> [f64; 4] {
    let q = fantasymapcraft_base::QUANTA_PER_MU as f64;
    let mut b = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
    for p in h.state().transform_preview_shapes().iter().filter(|s| s.closed).flat_map(|s| s.ring.iter()) {
        let (x, y) = (p.x as f64 / q, p.y as f64 / q);
        b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
    }
    b
}

/// The box's top left and bottom right handles, on screen.
fn handle_box(h: &Harness<'_, Editor>) -> [Pos2; 2] {
    [handle(h, Grab::Corner(0)).drawn.center(), handle(h, Grab::Corner(2)).drawn.center()]
}

/// Whether two boxes (map units) are within `tolerance` of each other on every side.
fn near(a: [f64; 4], b: [f64; 4], tolerance: f64) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() <= tolerance)
}

/// A name `text` added with `overrides` at the map's centre on a new World map, in `layer` when
/// given; its id and the centre.
fn add_name(h: &mut Harness<'_, Editor>, text: &str, layer: Option<u64>, overrides: serde_json::Value) -> (ObjectId, [f64; 2]) {
    let c = crate::labels::centre(h);
    let mut add = serde_json::json!({ "text": text, "style": "names.default", "anchor": { "point": c }, "overrides": overrides });
    if let Some(layer) = layer {
        add["layer"] = layer.into();
    }
    h.state_mut().run("label.add", add);
    until_committed(h);
    let id = h.state().session().map().unwrap().max_id().unwrap();
    crate::until_drawn(h);
    click_name(h, id, Modifiers::NONE);
    assert_eq!(h.state().selection(), vec![id], "{}", said(h));
    (id, c)
}

/// A name at the largest size its letters are drawn at (#659 fix round): grown further by +, its
/// letters are previewed as the release draws them, held at that size, not grown by the factor
/// asked; the handles' box during the change is the box after it.
#[test]
fn a_name_at_its_size_limit_previews_its_drawn_letters() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("map.set_content_scale", serde_json::json!({ "scale": 64.0 }));
    until_committed(&mut h);
    h.state_mut().run("layer.add", serde_json::json!({ "core": "world.names", "name": "Large names" }));
    until_committed(&mut h);
    let map = h.state().session().map().unwrap().clone();
    let core = map.layer(fantasymapcraft_doc::CoreKind::WorldNames).unwrap();
    let layer = core.nodes.iter().find(|n| n.name == "Large names").unwrap().id.0.raw();
    h.state_mut().run("layer.set_size_multiplier", serde_json::json!({ "layer": layer, "multiplier": 10.0 }));
    until_committed(&mut h);
    // Its size: the style's 56 map units, times 64/24 for the map, 10 for the layer and 6 its own,
    // is 8,960; × 1.25 is past `text`'s 10,000, where it is held.
    let (id, _) = add_name(&mut h, "I", Some(layer), serde_json::json!({ "size_scale": 6.0 }));
    let before = crate::labels::ink_box(&h, id);

    key(&mut h, Key::Plus, true, false);
    let (previewed, handles) = (preview_bounds(&h), handle_box(&h));
    key(&mut h, Key::Plus, false, false);
    until_committed(&mut h);
    assert!(label_of(&h, id).overrides.size_scale.is_some_and(|s| s > 7.0), "+ grew it: {}", said(&h));
    until_index(&mut h);
    let after = crate::labels::ink_box(&h, id);
    let height = after[3] - after[1];
    assert!(height < (before[3] - before[1]) * 1.2, "held: drawn less than 1.25 times larger: {before:?} to {after:?}");
    assert!(near(previewed, after, height / 200.0), "the letters previewed {previewed:?} are those drawn after {after:?}");
    let now = handle_box(&h);
    assert!(handles[0].distance(now[0]) < 2.0 && handles[1].distance(now[1]) < 2.0, "the handles' box {handles:?} is the one after {now:?}");
}

/// The map scale and the transform box together (#659 with #660): a turned name grows about its
/// anchor by the map scale and keeps its turn, the symbol scale leaves it, and at those scales
/// its resize is still previewed as the release draws it.
#[test]
fn a_turned_name_follows_the_map_scale_and_previews_its_resize_at_it() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let (id, c) = add_name(&mut h, "Harrowmere", None, serde_json::json!({}));
    h.state_mut().run("object.transform", serde_json::json!({ "ids": [id.raw()], "rotate_by": 30.0 }));
    until_committed(&mut h);
    let (turned, small) = (label_of(&h, id), crate::labels::ink_box(&h, id));
    assert!(turned.overrides.rotation != 0);

    h.state_mut().run("map.set_scale", serde_json::json!({ "map_scale": 2.0, "symbol_scale": 5.0 }));
    until_committed(&mut h);
    let large = crate::labels::ink_box(&h, id);
    assert_eq!(label_of(&h, id), turned, "the name itself is as it was");
    for (k, (a, b)) in small.iter().zip(large).enumerate() {
        let (a, b) = (a - c[k % 2], b - c[k % 2]);
        assert!((b - 2.0 * a).abs() < (large[3] - large[1]) / 50.0, "side {k}: {a} from the anchor, twice that after: {b}");
    }

    until_index(&mut h);
    let anchor = h.state().screen_of(c);
    let from = handle(&h, Grab::Corner(2)).drawn.center();
    let mid = std::cell::Cell::new([0.0; 4]);
    drag(&mut h, from, &line(from, anchor + (from - anchor) * 1.3, 4), Modifiers::NONE, |h| mid.set(preview_bounds(h)));
    until_committed(&mut h);
    assert!(label_of(&h, id).overrides.size_scale.is_some_and(|s| s > 1.1), "grown: {}", said(&h));
    let after = crate::labels::ink_box(&h, id);
    assert!(near(mid.get(), after, (after[3] - after[1]) / 50.0), "the letters previewed {:?} are those drawn after {after:?}", mid.get());
}

/// A name raised above its anchor (#659 fix round): resized by a corner, its letters and the
/// handles' box grow about where its letters are set, so both are previewed where they are after
/// the release.
#[test]
fn a_raised_name_previews_letters_and_box_as_drawn() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let (id, c) = add_name(&mut h, "Harrowmere", None, serde_json::json!({ "offset_mu": 200.0 }));
    let anchor = h.state().screen_of(c);
    let from = handle(&h, Grab::Corner(2)).drawn.center();
    let mid = std::cell::RefCell::new(([0.0; 4], [Pos2::ZERO; 2]));
    drag(&mut h, from, &line(from, anchor + (from - anchor) * 1.5, 4), Modifiers::NONE, |h| *mid.borrow_mut() = (preview_bounds(h), handle_box(h)));
    until_committed(&mut h);
    assert!(label_of(&h, id).overrides.size_scale.is_some_and(|s| s > 1.2), "grown: {}", said(&h));
    until_index(&mut h);
    let (previewed, handles) = *mid.borrow();
    let after = crate::labels::ink_box(&h, id);
    assert!(near(previewed, after, (after[3] - after[1]) / 50.0), "the letters previewed {previewed:?} are those drawn after {after:?}");
    let now = handle_box(&h);
    assert!(handles[0].distance(now[0]) < 2.0 && handles[1].distance(now[1]) < 2.0, "the handles' box {handles:?} is the one after {now:?}");
}

/// A selected name is marked by the box round its letters, one that is turned by a turned box, and one on a curve too: no line runs
/// over its letters, which stay to be read.
#[test]
fn a_selected_name_is_marked_by_its_box_not_over_its_letters() {
    use fantasymapcraft_tools::interact::overlay::Geom;
    let m = Machine::new();
    let marked = |anchor: fn([f64; 2]) -> serde_json::Value, rotation: u32| {
        let (mut h, id, _) = with_name(&m, "Harrowmere", anchor);
        if rotation > 0 {
            h.state_mut().run("object.transform", serde_json::json!({ "ids": [id.raw()], "rotate_by": rotation }));
            until_committed(&mut h);
            crate::until_drawn(&mut h);
        }
        click_name(&mut h, id, Modifiers::NONE);
        assert_eq!(h.state().selection(), [id], "{}", said(&h));
        let [mark] = h.state().selection_marks() else { panic!("one mark: {:?}", h.state().selection_marks().len()) };
        let Geom::Box(corners) = &mark.geom else { panic!("a box, not the letters") };
        let ink = crate::labels::ink_box(&h, id);
        let xs: Vec<f64> = corners.iter().map(|p| p.to_mu().0.0).collect();
        let (lo, hi) = (xs.iter().copied().fold(f64::MAX, f64::min), xs.iter().copied().fold(f64::MIN, f64::max));
        assert!(lo <= ink[2] && hi >= ink[0] && hi - lo > (ink[2] - ink[0]) * 0.7, "{corners:?} round {ink:?}");
        let upright = corners[0].y == corners[1].y;
        if upright {
            let (top, foot) = (corners[0].to_mu(), corners[2].to_mu());
            assert!(top.0.0 < ink[0] && top.1.0 < ink[1] && foot.0.0 > ink[2] && foot.1.0 > ink[3], "clear of the letters: {corners:?} round {ink:?}");
        }
        upright
    };
    assert!(marked(|c| serde_json::json!({ "point": c }), 0), "upright");
    assert!(marked(|c| serde_json::json!({ "curve": [[c[0] - 300.0, c[1]], [c[0], c[1] - 60.0], [c[0] + 300.0, c[1]]] }), 0), "upright round a curve");
    assert!(!marked(|c| serde_json::json!({ "point": c }), 30), "turned with the name");
}

/// The box of a name with a wide outline of its own keeps clear of it as the name is made larger: where it is drawn at the drag's end is
/// where it stays once the name is drawn so.
#[test]
fn a_names_box_has_room_for_the_outline_its_new_size_has() {
    let m = Machine::new();
    let (mut h, id, _) = with_name(&m, "Rand", |c| serde_json::json!({ "point": c }));
    h.state_mut().run("label.restyle", serde_json::json!({ "id": id.raw(), "halo": 0.45 }));
    until_committed(&mut h);
    crate::until_drawn(&mut h);
    click_name(&mut h, id, Modifiers::NONE);
    let corners = |h: &Harness<'_, Editor>| [0, 2].map(|k| handle(h, Grab::Corner(k)).drawn.center());
    let (from, c, small) = (corners(&h)[1], box_centre(&h), corners(&h));
    let held = std::cell::RefCell::new(small);
    drag(&mut h, from, &line(from, c + (from - c) * 3.0, 8), Modifiers::NONE, |h| *held.borrow_mut() = corners(h));
    until_committed(&mut h);
    crate::until_drawn(&mut h);
    until_index(&mut h);
    let (held, after) = (held.into_inner(), corners(&h));
    assert!(label_of(&h, id).overrides.size_scale > Some(1.8), "it is much larger: {small:?} {after:?}");
    for (a, b) in held.iter().zip(after) {
        assert!(a.distance(b) < 2.0, "the box moved as the drag ended: {held:?} {after:?}");
    }
}

/// The land object `id`, its coast's bounds in map units.
fn land_of(h: &Harness<'_, Editor>, id: ObjectId) -> [f64; 4] {
    let Payload::Painted { painted, .. } = h.state().session().map().unwrap().object(id).unwrap().payload() else { panic!("expected land") };
    let b = painted.outline.bounds().unwrap();
    [b.min().x, b.min().y, b.max().x, b.max().y].map(|v| v as f64 / fantasymapcraft_base::QUANTA_PER_MU as f64)
}

/// Land with a road and a symbol on it, all selected.
fn land_and_all_on_it(h: &mut Harness<'_, Editor>) -> ObjectId {
    new_world(h);
    h.state_mut().run("land.fill_polygon", serde_json::json!({ "rings": [[[-300, -200], [300, -260], [260, 220], [0, 120], [-280, 240]]] }));
    until_committed(h);
    let is_land = |o: &fantasymapcraft_doc::Object| matches!(o.payload(), Payload::Painted { .. });
    let land = h.state().session().map().unwrap().objects().iter().find(|o| is_land(o)).unwrap().id();
    symbol(h, [-100.0, -60.0]);
    h.state_mut().run("route.draw", serde_json::json!({ "class": "road", "steps": [[-200.0, 40.0], [200.0, 30.0]] }));
    until_committed(h);
    press(h, Modifiers::NONE, Key::V);
    until_index(h);
    let [from, to] = [[-500.0, -400.0], [500.0, 400.0]].map(|p| h.state().screen_of(p));
    drag(h, from, &line(from, to, 5), Modifiers::NONE, |_| ());
    until_index(h);
    assert!(crate::step_until(h, |h| !h.state().selection().is_empty()), "{}", said(h));
    assert_eq!(h.state().selection().len(), 3, "the land, the symbol and the road: {}", said(h));
    land
}

/// Land and what stands on it has one box: its corner makes all of it larger, as it was previewed, in one undo step, and the turning
/// handle turns it. The road keeps its width, and with Line widths too ticked it does not.
#[test]
fn land_is_resized_and_turned_by_its_box_with_what_stands_on_it() {
    let m = Machine::new();
    let mut h = m.editor();
    let land = land_and_all_on_it(&mut h);
    let road = |h: &Harness<'_, Editor>| {
        let map = h.state().session().map().unwrap();
        map.objects().iter().find_map(|o| if let Payload::Line(l) = o.payload() { Some(l.clone()) } else { None }).unwrap()
    };
    let casing = |h: &Harness<'_, Editor>| match road(h).shape {
        fantasymapcraft_doc::LineShape::Route { style, .. } => style.casing_mu,
        _ => panic!("expected a road"),
    };
    let long = |h: &Harness<'_, Editor>| (road(h).steps[1].x - road(h).steps[0].x) as f64;
    let (was, start, steps, wide, length) = (land_of(&h, land), hash(&h), undo_steps(&h), casing(&h), long(&h));

    let (from, c) = (handle(&h, Grab::Corner(0)).drawn.center(), box_centre(&h));
    let shown = std::cell::RefCell::new([0.0; 4]);
    drag(&mut h, from, &line(from, c + (from - c) * 0.5, 6), Modifiers::NONE, |h| {
        assert!(h.state().transform_readout().is_some_and(|r| r.contains("50 %")), "{:?}", h.state().transform_readout());
        *shown.borrow_mut() = preview_bounds(h);
    });
    until_committed(&mut h);
    let now = land_of(&h, land);
    assert!((((now[2] - now[0]) / (was[2] - was[0])) - 0.5).abs() < 0.02, "{was:?} then {now:?}: {}", said(&h));
    assert!(near(shown.into_inner(), now, 4.0), "as it was previewed");
    assert!((long(&h) / length - 0.5).abs() < 0.02 && casing(&h) == wide);
    assert_eq!(undo_steps(&h), steps + 1);
    assert!(said(&h).contains("3 objects"), "{}", said(&h));
    h.state_mut().undo();
    until_committed(&mut h);
    assert_eq!(hash(&h), start);

    until_index(&mut h);
    turn_by(&mut h, 90.0, true, |_| ());
    until_committed(&mut h);
    let turned = land_of(&h, land);
    assert!(((turned[2] - turned[0]) - (was[3] - was[1])).abs() < 1.0, "{was:?} then {turned:?}");
    h.state_mut().undo();
    until_committed(&mut h);
    until_index(&mut h);

    // The same by number, in Properties.
    h.get_by_label("Properties ›").click();
    h.run_steps(4);
    h.get_by_label("Line widths too").click();
    h.run_steps(2);
    for (name, number) in [("Size of all", "50"), ("Turn", "90")] {
        let field = h.get_by_role_and_label(Role::SpinButton, name);
        field.focus();
        h.run_steps(2);
        h.key_press_modifiers(crate::CMD, Key::A);
        h.event(Event::Text(number.to_owned()));
        h.run_steps(1);
        press(&mut h, Modifiers::NONE, Key::Enter);
        until_committed(&mut h);
        until_index(&mut h);
    }
    assert_eq!(undo_steps(&h), steps + 2, "{}", said(&h));
    let both = land_of(&h, land);
    assert!(((both[2] - both[0]) - (was[3] - was[1]) / 2.0).abs() < 1.0, "{was:?} then {both:?}");
    assert!((casing(&h) / wide - 0.5).abs() < 1e-6);
    let size = h.get_by_role_and_label(Role::SpinButton, "Size of all").accesskit_node().numeric_value();
    assert_eq!(size, Some(100.0), "and is what it is now again");
}

/// The rows of Properties stay where they are while an edit has the selection got ready again, so the next click finds its row; and a size
/// entered meanwhile is done once it is ready.
#[test]
fn the_whole_selections_rows_stay_while_an_edit_is_taken_in() {
    let mut m = Machine::new();
    // Tall enough for all of the rows, so nothing is scrolled to as it takes the keyboard.
    m.size.y += 200.0;
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("river.draw", serde_json::json!({ "steps": [[-300, 100], [300, 100]], "preset": { "amplitude": 0, "mouth_width": 40 } }));
    until_committed(&mut h);
    until_index(&mut h);
    click_map(&mut h, [-200.0, 100.0], Modifiers::NONE);
    crate::click(&mut h, "Properties ›");
    until_index(&mut h);
    h.run_steps(2);
    let row = |h: &Harness<'_, Editor>| ["Edit points", "Duplicate"].map(|row| h.get_by_role_and_label(Role::Button, row).rect());
    let at = row(&h);
    let steps = undo_steps(&h);
    h.state_mut().hold_index_builds(true);
    h.get_by_label("One width all along").click();
    until_committed(&mut h);
    assert_eq!((row(&h), undo_steps(&h)), (at, steps + 1));
    let field = h.get_by_role_and_label(Role::SpinButton, "Size");
    field.focus();
    h.run_steps(2);
    h.key_press_modifiers(crate::CMD, Key::A);
    h.event(Event::Text("50".to_owned()));
    h.run_steps(1);
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!((row(&h), undo_steps(&h)), (at, steps + 1), "not ready yet");
    h.state_mut().hold_index_builds(false);
    until_index(&mut h);
    until_committed(&mut h);
    assert_eq!(undo_steps(&h), steps + 2, "{}", said(&h));
}

/// What cannot be turned or resized stays, and is told: the frame alone has no box, and beside a symbol it is left out of the symbol's.
#[test]
fn what_has_no_place_in_the_box_stays_and_is_told() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let id = symbol(&mut h, [0.0, 0.0]);
    h.state_mut().run("finish.frame", serde_json::json!({}));
    until_committed(&mut h);
    crate::tab(&mut h, "Finish");
    until_index(&mut h);
    press(&mut h, CMD, Key::A);
    h.run_steps(3);
    assert_eq!(h.state().selection().len(), 1, "{}", said(&h));
    let note = h.state().transform_note().expect("the reason").to_owned();
    assert!(h.state().transform_handles().is_empty() && note.contains("cannot be turned or resized"), "{note}");
    let before = hash(&h);
    crate::to_canvas(&mut h);
    press(&mut h, Modifiers::NONE, Key::R);
    assert_eq!((said(&h), hash(&h)), (note, before), "R says why it does nothing");

    click_map(&mut h, [0.0, 0.0], Modifiers::SHIFT);
    until_index(&mut h);
    assert_eq!((h.state().selection().len(), h.state().transform_handles().len()), (2, 5), "{}", said(&h));
    let note = h.state().transform_note().expect("what stays").to_owned();
    assert!(note.contains("stays: the frame") && h.query_by_label(&note).is_some(), "{note}");
    let rotation = xform(&h, id).rotation;
    press(&mut h, Modifiers::NONE, Key::R);
    until_committed(&mut h);
    assert!(xform(&h, id).rotation != rotation && said(&h).contains("cannot be turned"), "{}", said(&h));
}

/// The box goes round what a symbol draws, not round its square, and stands off a small one: no handle lies over it, so it is pressed
/// and dragged by any part of it.
#[test]
fn the_box_of_a_small_thing_leaves_it_free_to_be_dragged() {
    let m = Machine::new();
    let mut h = m.editor();
    crate::press(&mut h, crate::CMD, Key::N);
    crate::click(&mut h, "Battle");
    crate::click(&mut h, "Start");
    crate::set_up(&mut h);
    h.state_mut().run("symbol.place", serde_json::json!({ "slot": "prop.barrel", "x": 3, "y": 3 }));
    until_committed(&mut h);
    crate::until_drawn(&mut h);
    let id = h.state().session().map().unwrap().max_id().unwrap();
    select(&mut h, &[[3.0, 3.0]]);
    assert_eq!(h.state().selection(), [id], "{}", said(&h));
    let [mark] = h.state().selection_marks() else { panic!("one mark") };
    let fantasymapcraft_tools::interact::overlay::Geom::Box(corners) = mark.geom.clone() else { panic!("a box") };
    let on_screen = corners.map(|p| h.state().screen_of([p.to_mu().0.0, p.to_mu().1.0]));
    let drawn = egui::Rect::from_points(&on_screen);
    for info in h.state().transform_handles() {
        let over = info.hit.intersect(drawn);
        assert!(over.width() <= 1.0 || over.height() <= 1.0 || drawn.width() > 40.0, "{info:?} over {drawn:?}");
    }
    let at = xform(&h, id);
    // By its corner, where a handle of a box as large as itself would be.
    let from = drawn.lerp_inside(egui::vec2(0.3, 0.3));
    drag(&mut h, from, &line(from, from + egui::vec2(60.0, 0.0), 5), Modifiers::NONE, |_| ());
    until_committed(&mut h);
    let to = xform(&h, id);
    assert!(to.x > at.x && to.scale == at.scale, "moved, not resized: {}", said(&h));
}

/// A road is previewed as wide as it will be: as it is, though its box grows, and with Line widths too ticked as many times as wide.
#[test]
fn a_roads_preview_is_as_wide_as_the_road_will_be() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let road = serde_json::json!({ "class": "road", "curve": "straight", "steps": [[-200.0, 0.0], [200.0, 0.0]], "style": { "casing": 40.0, "fill": 30.0 } });
    h.state_mut().run("route.draw", road);
    until_committed(&mut h);
    select(&mut h, &[[0.0, 0.0]]);
    assert_eq!(h.state().transform_handles().len(), 5, "{}", said(&h));
    let tall = |h: &Harness<'_, Editor>| {
        let b = preview_bounds(h);
        (b[2] - b[0], b[3] - b[1])
    };
    let grown = |h: &mut Harness<'_, Editor>| {
        let (from, c) = (handle(h, Grab::Corner(2)).drawn.center(), box_centre(h));
        let shown = std::cell::RefCell::new((0.0, 0.0));
        drag_then_escape(h, from, &line(from, c + (from - c) * 2.0, 6));
        h.run_steps(2);
        drag(h, from, &line(from, c + (from - c) * 2.0, 6), Modifiers::NONE, |h| *shown.borrow_mut() = tall(h));
        until_committed(h);
        h.state_mut().undo();
        until_committed(h);
        until_index(h);
        shown.into_inner()
    };
    let (long, wide) = grown(&mut h);
    assert!((long - 800.0).abs() < 45.0 && (wide - 40.0).abs() < 1.0, "{long} long and {wide} wide");
    h.get_by_label("Properties ›").click();
    h.run_steps(3);
    h.get_by_label("Line widths too").click_accesskit();
    h.run_steps(2);
    let (_, wide) = grown(&mut h);
    assert!((wide - 80.0).abs() < 2.0, "{wide} wide");
}

/// A house set by hand goes with its street though the layer of the houses is hidden, and that is told before it is done; locked, it keeps
/// the street where it is, and that is told too.
#[test]
fn a_hidden_house_set_by_hand_goes_with_its_street_as_is_told() {
    let m = Machine::new();
    let mut h = m.editor();
    press(&mut h, CMD, Key::N);
    crate::click(&mut h, "City");
    crate::click(&mut h, "Start");
    crate::set_up(&mut h);
    let run = |h: &mut Harness<'_, Editor>, tool: &str, params: serde_json::Value| {
        h.state_mut().run(tool, params);
        until_committed(h);
    };
    run(&mut h, "route.draw", serde_json::json!({ "class": "street", "curve": "straight", "steps": [[-300, 0], [300, 0]] }));
    let street = h.state().session().map().unwrap().objects().iter().find(|o| matches!(o.payload(), Payload::Line(_))).unwrap().id();
    run(&mut h, "houses.row", serde_json::json!({ "street": street.raw(), "seed": 7 }));
    let own = |o: &fantasymapcraft_doc::Object| matches!(o.payload(), Payload::Instance { area: Some((of, _)), .. } if *of == street);
    let house = h.state().session().map().unwrap().objects().iter().find(|o| own(o)).map(|o| o.id()).unwrap_or_else(|| panic!("{}", said(&h)));
    run(&mut h, "object.move", serde_json::json!({ "ids": [house.raw()], "move_by": [2, 3] }));
    run(&mut h, "layer.set_visible", serde_json::json!({ "core": "city.buildings", "on": false }));
    let select_street = |h: &mut Harness<'_, Editor>| {
        crate::tab(h, "Streets");
        until_index(h);
        press(h, CMD, Key::A);
        h.run_steps(3);
        crate::to_canvas(h);
        assert_eq!(h.state().selection(), [street], "{}", said(h));
        h.state().transform_note().unwrap_or_default().to_owned()
    };
    let note = select_street(&mut h);
    assert!(h.state().transform_handles().len() == 5 && note.contains("goes with it, hidden or not"), "{note}");
    let was = xform(&h, house);
    press(&mut h, Modifiers::NONE, Key::R);
    until_committed(&mut h);
    let now = xform(&h, house);
    assert!(now.rotation != was.rotation && now.point() != was.point(), "{}", said(&h));

    run(&mut h, "object.set_locked", serde_json::json!({ "ids": [house.raw()], "locked": true }));
    let note = select_street(&mut h);
    assert!(h.state().transform_handles().is_empty() && note.contains("is locked"), "{note}");
}
