//! Large text and small windows (R8 A1): everything stays in reach, and the map keeps its room.

use egui::accesskit::Role;
use egui::{Key, Modifiers, Vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use fantasymapcraft_doc::MapKind;
use fantasymapcraft_ui_egui::Editor;
use fantasymapcraft_ui_egui::i18n::tr;

use crate::{CMD, Machine, canvas_rect, click, focused_label, press, set_up, until_committed, until_drawn};

/// A 1280 by 800 window with its text at twice its size.
fn small() -> Machine {
    let mut m = Machine::new();
    (m.size, m.pixels_per_point) = (Vec2::new(640.0, 400.0), 2.0);
    m
}

const PANEL_MARGINS: f32 = 24.0;

/// Tab goes on from here to every control, and each that takes the keyboard is in sight: it is not cut off by the window
/// or by the panel it scrolls in, but where it is taller than the panel and fills it. What it passed.
fn all_in_sight(h: &mut Harness<'_, Editor>, what: &str) -> Vec<String> {
    let mut seen = Vec::new();
    for _ in 0..150 {
        press(h, Modifiers::NONE, Key::Tab);
        h.run_steps(2);
        let Some(r) = h.ctx.memory(|m| m.focused()).and_then(|id| h.ctx.read_response(id)) else { continue };
        let name = focused_label(h).unwrap_or_default();
        let (all, shown) = (r.rect, r.interact_rect);
        // The side panel's edge is as high as the panel, which has a margin above and below.
        let panel =
            h.query_by_label(fantasymapcraft_ui_egui::i18n::tr("Width of the side panel")).map_or(f32::INFINITY, |edge| edge.rect().height() - PANEL_MARGINS);
        let fills = all.height() > panel && shown.height() >= panel && shown.width() > 0.8 * all.width();
        assert!(
            shown.is_positive() && (fills || shown.area() > 0.8 * all.area()),
            "{what}: {name} has the keyboard out of sight, {all:?} of which {shown:?} shows"
        );
        if seen.first() == Some(&name) && seen.len() > 5 {
            return seen;
        }
        seen.push(name);
    }
    panic!("{what}: Tab did not come back round: {seen:?}");
}

#[test]
fn every_control_the_keyboard_reaches_is_in_sight_at_twice_the_text_size() {
    let m = small();
    // Maps that open, so that Open map can be pressed.
    crate::start::closed_map(&m, "map 0.fmap");
    let map = m.disk.read("map 0.fmap").unwrap();
    for i in 1..20 {
        let name = fantasymapcraft_base::io::Name::new(&format!("map {i}.fmap")).unwrap();
        fantasymapcraft_base::io::write_durable(&m.disk.dir, &name, &map).unwrap();
    }
    let mut h = m.editor();
    let start = all_in_sight(&mut h, "start");
    assert!(start.iter().any(|s| s == "map 19"), "{start:?}");
    for label in ["World", "Parchment", "Open map"] {
        assert!(start.iter().any(|s| s == label), "{label}: {start:?}");
    }
    // The least window (800 by 560), with why a seed is refused said over Start.
    let mut m = small();
    m.size = Vec2::new(400.0, 280.0);
    let mut h = m.editor();
    h.get_by_label("Seed").focus();
    h.run_steps(2);
    h.event(egui::Event::Text("no number".into()));
    h.run_steps(2);
    let start = all_in_sight(&mut h, "start, no seed");
    assert!(start.iter().any(|s| s == "Start"), "{start:?}");
    for kind in [MapKind::World, MapKind::City, MapKind::Battle] {
        let mut h = small().editor();
        let recipe = h.state().start_recipe(kind);
        h.state_mut().start_map(recipe);
        set_up(&mut h);
        until_committed(&mut h);
        until_drawn(&mut h);
        let what = format!("{kind:?}");
        let (map, window) = (canvas_rect(&h).height(), small().size.y);
        assert!(map > window / 3.0, "{what}: the map has {map} points of {window}");
        let bars = all_in_sight(&mut h, &what);
        assert!(bars.iter().any(|s| s == "Hide panels"), "{what}: {bars:?}");
        click(&mut h, "Properties ›");
        all_in_sight(&mut h, &format!("{what}, properties"));
        click(&mut h, "Export");
        let export = all_in_sight(&mut h, &format!("{what}, export"));
        assert!(export.iter().any(|s| s.starts_with("Export ")), "{what}: {export:?}");
    }
}

/// Opens the sheet of the command `id` as All commands does.
fn open(h: &mut Harness<'_, Editor>, id: &str) {
    press(h, CMD, Key::K);
    h.run_steps(2);
    h.event(egui::Event::Text(id.into()));
    h.run_steps(3);
    press(h, Modifiers::NONE, Key::Enter);
    h.run_steps(4);
}

/// The sheets made for one thing each, and forms made from a command's fields, those of several lines among them.
#[test]
fn tab_goes_through_every_sheet_in_sight_at_twice_the_text_size() {
    let sheets = [
        "finish.frame",
        "finish.travel_grid",
        "look.apply",
        "look.recolour",
        "paper.place_reference",
        "paper.set",
        "scatter.fill",
        "stroke.restyle",
        "symbol.used",
        "world.dress",
        "world.generate",
    ];
    for id in sheets {
        let mut h = small().editor();
        let recipe = h.state().start_recipe(MapKind::World);
        h.state_mut().start_map(recipe);
        set_up(&mut h);
        until_committed(&mut h);
        until_drawn(&mut h);
        open(&mut h, id);
        let passed = all_in_sight(&mut h, id);
        assert!(passed.iter().any(|s| s == "Hide panels"), "{id}: Tab leaves the sheet: {passed:?}");
    }
}

/// F1 lists the keys; nothing in the list takes the keyboard, so the list has it and is read to its end by it, and Tab goes on.
#[test]
fn the_list_of_shortcuts_is_opened_and_read_to_its_end_by_keyboard() {
    let mut h = small().editor();
    let recipe = h.state().start_recipe(MapKind::World);
    h.state_mut().start_map(recipe);
    set_up(&mut h);
    until_committed(&mut h);
    until_drawn(&mut h);
    let last = "Add the object with the keyboard to the selection, or take it out";
    let in_sight = |h: &Harness<'_, Editor>| {
        let (line, edge) = (h.get_by_label(last).rect(), h.get_by_label("Width of the side panel").rect());
        line.top() >= edge.top() && line.bottom() <= edge.bottom()
    };
    press(&mut h, Modifiers::NONE, Key::F1);
    h.run_steps(3);
    assert_eq!(focused_label(&h).as_deref(), Some("Keyboard shortcuts"));
    assert!(!in_sight(&h));
    // As many as the list is long: it grows with the commands.
    for _ in 0..fantasymapcraft_ui_egui::keys::listed().count() {
        press(&mut h, Modifiers::NONE, Key::PageDown);
    }
    h.run_steps(2);
    assert!(in_sight(&h), "the last line");
    all_in_sight(&mut h, "shortcuts");
    press(&mut h, Modifiers::NONE, Key::F1);
    h.run_steps(2);
    assert!(h.query_by_label(last).is_none(), "F1 closes it");
}

/// Translation expansion and large text together, reached by keyboard on the start screen,
/// bars and the most-used sheets. The existing focus-in-view checks apply to translated names.
#[test]
fn longer_translated_controls_stay_in_reach_at_twice_the_text_size() {
    let mut m = Machine::new();
    m.size = Vec2::new(1280.0, 800.0);
    let mut h = m.editor();
    // As in the language inventory test, the default test face lacks the marking brackets.
    h.ctx.set_missing_glyph_policy(egui::epaint::text::MissingGlyphPolicy::Tofu);
    h.state_mut().run("settings.set", serde_json::json!({"key":"general.language", "value":"pseudo"}));
    h.state_mut().run("settings.set", serde_json::json!({"key":"appearance.text_size", "value":200}));
    h.run_steps(3);
    all_in_sight(&mut h, "longer start, 200%");
    uncut(&h, "start");
    let recipe = h.state().start_recipe(MapKind::World);
    h.state_mut().start_map(recipe);
    set_up(&mut h);
    until_committed(&mut h);
    until_drawn(&mut h);
    all_in_sight(&mut h, "longer bars, 200%");
    uncut(&h, "bars");
    for sheet in ["Properties ›", "Layers ›"] {
        let label = fantasymapcraft_ui_egui::i18n::tr(sheet);
        click(&mut h, label);
        all_in_sight(&mut h, sheet);
        uncut(&h, sheet);
        head_apart(&h, sheet, &[tr("Properties"), tr("Layers")]);
    }
    let below = h.get_by_label(tr("Drag things onto a layer to move them.")).rect();
    assert!(below.top() >= h.get_by_role_and_label(Role::RadioButton, &format!("{}, {}", tr("Layers"), tr("side panel"))).rect().bottom(), "{below:?}");
    for id in ["export.png", "world.generate", "look.apply", "paper.set"] {
        open(&mut h, id);
        all_in_sight(&mut h, id);
        uncut(&h, id);
        press(&mut h, Modifiers::NONE, Key::Escape);
        h.run_steps(2);
    }
    open(&mut h, "finish.frame");
    head_apart(&h, "a long title", &[tr("Scale bar and frame")]);
    // The symbols are no wider than their sheet.
    press(&mut h, Modifiers::ALT, Key::Num4);
    h.run_steps(3);
    h.get_by_label(&format!("{}, {}", tr("Symbols"), tr("tool"))).focus();
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(4);
    head_apart(&h, "symbols", &[tr("Symbols")]);
    let (close, packages) = (h.get_by_label(tr("Close")).rect(), h.get_by_label(tr("Asset packages…")).rect());
    assert!(packages.right() <= close.right(), "{packages:?} beyond {close:?}");
    // A menu higher than the window scrolls to its last entries.
    h.get_by_label(tr("View")).focus();
    for _ in 0..40 {
        press(&mut h, Modifiers::NONE, Key::ArrowDown);
        h.run_steps(2);
        if focused_label(&h).as_deref() == Some(tr("Text size")) {
            break;
        }
    }
    let entry = h.ctx.memory(|m| m.focused()).and_then(|id| h.ctx.read_response(id)).unwrap();
    assert_eq!(focused_label(&h).as_deref(), Some(tr("Text size")));
    assert!(entry.interact_rect.area() > 0.8 * entry.rect.area() && h.ctx.content_rect().contains_rect(entry.interact_rect), "{entry:?}");
}

/// What is in the head of a sheet, `words`, ends before Close and is in the window.
fn head_apart(h: &Harness<'_, Editor>, at: &str, words: &[&str]) {
    let close = h.get_by_label(tr("Close")).rect();
    assert!(h.ctx.content_rect().contains_rect(close), "{at}: {close:?}");
    let head = close.y_range().expand(20.0);
    for word in words {
        let there: Vec<_> =
            h.get_all_by_label_contains(word).map(|n| n.rect()).filter(|r| r.right() > close.left() - 260.0 && r.y_range().intersects(head)).collect();
        assert!(!there.is_empty() && !there.iter().any(|r| r.intersects(close)), "{at}: {word} at {there:?}, Close at {close:?}");
    }
}

/// Inspect the painted galleys as well as the accessibility tree: a full accessible name alone
/// can conceal a button or field label drawn with an ellipsis.
fn uncut(h: &Harness<'_, Editor>, at: &str) {
    fn texts(shape: &egui::Shape, cut: &mut Vec<String>) {
        match shape {
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| texts(shape, cut)),
            egui::Shape::Text(text) if text.galley.elided && text.galley.job.text.contains('⟦') => cut.push(text.galley.job.text.clone()),
            _ => {}
        }
    }
    let mut cut = Vec::new();
    for shape in &h.output().shapes {
        texts(&shape.shape, &mut cut);
    }
    // Arbitrary map titles may shorten before the save state; long live messages have a
    // keyboard-accessible notice list. Here the guard is for action and field labels.
    let mut labels = Vec::new();
    let mut nodes: Vec<_> = h.root().children().collect();
    while let Some(node) = nodes.pop() {
        nodes.extend(node.children());
        if matches!(
            node.accesskit_node().role(),
            egui::accesskit::Role::Button
                | egui::accesskit::Role::CheckBox
                | egui::accesskit::Role::RadioButton
                | egui::accesskit::Role::ComboBox
                | egui::accesskit::Role::Tab
        ) && let Some(label) = node.accesskit_node().label()
        {
            labels.push(label);
        }
    }
    cut.retain(|text| labels.iter().any(|label| label.contains(text.as_str())));
    assert!(cut.is_empty(), "{at}: translated control text elided: {cut:?}");
}
