use super::*;

/// #332: free panning must never turn Space taps into unseen paint at a map edge.
#[test]
fn space_refuses_to_paint_when_the_map_is_panned_out_of_view() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    press(&mut h, Modifiers::NONE, Key::B);
    let start = canvas_rect(&h).center();
    drag_with(&mut h, PointerButton::Middle, start, Vec2::new(-10000.0, -10000.0));
    assert!(canvas_focused(&h));
    let before = h.state().session().map().unwrap().semantic_hash();
    press(&mut h, Modifiers::NONE, Key::Space);
    press(&mut h, Modifiers::NONE, Key::Space);
    until_committed(&mut h);
    assert!(h.state().stroke_records().is_empty(), "off-screen taps must not paint");
    assert_eq!(h.state().session().map().unwrap().semantic_hash(), before, "the document is unchanged");
    let message = "The keyboard cursor is outside the visible canvas. Pan back to the map or use Fit before painting or placing.";
    assert_eq!(said(&h), message);
    let live = h.get_by_label(message);
    assert_eq!(live.accesskit_node().live(), egui::accesskit::Live::Polite);
}

const REFUSAL: &str = "The keyboard cursor is outside the visible canvas. Pan back to the map or use Fit before painting or placing.";

fn pan_out(h: &mut Harness<'_, Editor>) {
    let start = canvas_rect(h).center();
    drag_with(h, PointerButton::Middle, start, Vec2::new(-10000.0, -10000.0));
    assert!(canvas_focused(h));
}

fn refused(h: &Harness<'_, Editor>) {
    assert_eq!(said(h), REFUSAL);
    assert_eq!(h.get_by_label(REFUSAL).accesskit_node().live(), egui::accesskit::Live::Polite);
}

#[test]
fn steps_tap_is_refused_off_screen() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Places");
    click(&mut h, "Road, tool");
    pan_out(&mut h);
    let before = h.state().session().map().unwrap().semantic_hash();
    press(&mut h, Modifiers::NONE, Key::Space);
    assert!(h.state().steps_points().is_empty());
    assert_eq!(h.state().session().map().unwrap().semantic_hash(), before);
    refused(&h);
}

#[test]
fn symbol_tap_is_refused_off_screen() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Terrain");
    click(&mut h, "Symbols, tool");
    h.get_all_by_role(egui::accesskit::Role::ListBoxOption).find(|n| n.accesskit_node().label().unwrap_or_default().starts_with("Mountain,")).unwrap().click();
    h.run_steps(2);
    assert_eq!(h.state().armed_symbol(), Some("terrain.mountain"));
    pan_out(&mut h);
    let before = h.state().session().map().unwrap().semantic_hash();
    press(&mut h, Modifiers::NONE, Key::Space);
    until_committed(&mut h);
    assert_eq!(h.state().session().map().unwrap().semantic_hash(), before);
    refused(&h);
}

#[test]
fn spray_tap_is_refused_off_screen() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    ground(&mut h);
    tab(&mut h, "Terrain");
    click(&mut h, "Mountains brush, tool");
    pan_out(&mut h);
    let before = h.state().session().map().unwrap().semantic_hash();
    press(&mut h, Modifiers::NONE, Key::Space);
    press(&mut h, Modifiers::NONE, Key::Space);
    until_committed(&mut h);
    assert_eq!(h.state().session().map().unwrap().semantic_hash(), before);
    refused(&h);
}

#[test]
fn select_polygon_enter_and_tap_are_refused_off_screen() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    press(&mut h, Modifiers::NONE, Key::V);
    press(&mut h, Modifiers::SHIFT, Key::F6);
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    press(&mut h, Modifiers::NONE, Key::F6);
    pan_out(&mut h);
    for (modifiers, key) in
        [(Modifiers::NONE, Key::Enter), (Modifiers::NONE, Key::Enter), (Modifiers::NONE, Key::Enter), (CMD, Key::Enter), (Modifiers::NONE, Key::Space)]
    {
        press(&mut h, modifiers, key);
        assert!(h.state().canvas_selection_polygon().is_empty());
        refused(&h);
    }
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert!(h.state().canvas_selection_polygon().is_empty());
}

#[test]
fn off_screen_stroke_lifts_and_keeps_only_visible_samples() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    press(&mut h, Modifiers::NONE, Key::B);
    press(&mut h, Modifiers::NONE, Key::Space);
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    pan_out(&mut h);
    until_committed(&mut h);
    let records = h.state().stroke_records();
    assert_eq!(records.len(), 1, "visible ink is kept");
    assert_eq!(records[0].samples.len(), 2, "no off-screen final sample");
    refused(&h);
}

#[test]
fn steps_enter_finishes_existing_points_off_screen() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Places");
    click(&mut h, "Road, tool");
    press(&mut h, Modifiers::NONE, Key::Space);
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    press(&mut h, Modifiers::NONE, Key::Space);
    pan_out(&mut h);
    let before = h.state().session().map().unwrap().semantic_hash();
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert_ne!(h.state().session().map().unwrap().semantic_hash(), before);
    assert!(h.state().steps_points().is_empty());
    assert_ne!(said(&h), REFUSAL);
}

#[test]
fn shift_arrow_follows_before_testing_stroke_visibility() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    press(&mut h, Modifiers::NONE, Key::B);
    for _ in 0..8 {
        press(&mut h, CMD, Key::Equals);
    }
    press(&mut h, Modifiers::NONE, Key::Space);
    for _ in 0..8 {
        press(&mut h, Modifiers::SHIFT, Key::ArrowRight);
        assert!(h.state().stroke_records().is_empty(), "recentring must keep the stroke down");
        assert_ne!(said(&h), REFUSAL);
    }
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert_eq!(h.state().stroke_records().len(), 1);
}
