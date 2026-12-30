//! D181: keyboard edits exercise real commands, drawing, accessible values and history.
use super::*;
use egui::accesskit::Role;
use egui::{PointerButton, Pos2};
use fantasymapcraft_doc::{Payload, object::SCALE_ONE};
use serde_json::json;

fn type_factor(h: &mut Harness<'_, Editor>, label: &str, value: &str) {
    // In Start they stand by themselves.
    if matches!(label, "Map scale" | "Symbol scale") && h.query_by_role_and_label(Role::SpinButton, label).is_none() {
        crate::open_sizes(h);
    }
    if let Some(layer) = label.strip_prefix("Size of all, ") {
        let kind = if layer == "Mountains" { "group" } else { "layer" };
        crate::unfold(h, &format!("Whole {kind}: {layer}"));
    }
    let role = if matches!(label, "Size" | "Resize each by" | "Map scale" | "Symbol scale") { Role::SpinButton } else { Role::TextInput };
    h.get_by_role_and_label(role, label).focus();
    h.run_steps(2);
    press(h, CMD, Key::A);
    // The panels speak of percent.
    let typed = value.parse::<f64>().map_or_else(|_| value.to_owned(), |n| (n * 100.0).to_string());
    h.event(Event::Text(typed));
    h.run_steps(2);
}

fn hash(h: &Harness<'_, Editor>) -> fantasymapcraft_doc::SemanticHash {
    h.state().session().map().unwrap().semantic_hash()
}

fn symbol_width(h: &Harness<'_, Editor>) -> f64 {
    use fantasymapcraft_derive::*;
    let s = h.state().session();
    let (map, id) = s.view();
    let map = map.unwrap();
    let cancel = CancelToken::new();
    let built = build_display_list(
        View { id, map, packs: s.packs(), fonts: s.fonts().unwrap(), workers: &InOrder },
        s.look().unwrap(),
        Lod::FULL,
        map.meta().extent,
        &Partition::none(),
        &mut Work::new(Budget::default(), &cancel, &NoProgress),
    )
    .unwrap();
    let mut stack: Vec<_> = built.list.items().iter().collect();
    while let Some(item) = stack.pop() {
        match item {
            Item::Group { items, .. } => stack.extend(items.iter()),
            Item::Instance { xform, .. } => return xform.get()[0].abs(),
            _ => {}
        }
    }
    panic!("a placed symbol must draw");
}

/// Opens the Symbols sheet, where the map's two scale numbers live (D217).
fn open_symbols(h: &mut Harness<'_, Editor>) {
    tab(h, "Terrain");
    click(h, "Symbols, tool");
    h.run_steps(2);
}

/// Presses on the scale `label` and drags it `by` points, without letting go; where the pointer is.
fn drag_scale(h: &mut Harness<'_, Editor>, label: &str, by: f32) -> Pos2 {
    crate::open_sizes(h);
    let from = h.get_by_role_and_label(Role::SpinButton, label).rect().center();
    h.event(Event::PointerMoved(from));
    h.step();
    h.event(Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    for part in [0.5, 1.0] {
        h.event(Event::PointerMoved(from + egui::vec2(by * part, 0.0)));
        h.step();
    }
    h.run_steps(2);
    from + egui::vec2(by, 0.0)
}

/// #660 review P2: a scale drag dropped meanwhile by Undo, or by a scale change from elsewhere
/// (`external`) stays dropped: moving on shows nothing and letting go keeps nothing; the next
/// drag works.
fn a_dropped_scale_drag_keeps_nothing(external: bool) {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("symbol.place", json!({"slot":"terrain.mountain","x":80,"y":80}));
    until_committed(&mut h);
    open_symbols(&mut h);
    let steps = |h: &Harness<'_, Editor>| h.state().session().history().undo_steps().count();
    let symbol = h.state().session().map().unwrap().settings().symbol_scale();
    let at = drag_scale(&mut h, "Symbol scale", -60.0);
    assert!(h.state().candidate_drawn());
    if external {
        h.state_mut().run("map.set_scale", json!({"map_scale": 2.0, "symbol_scale": symbol}));
        until_committed(&mut h);
    } else {
        h.state_mut().undo();
    }
    h.run_steps(2);
    let (after, undos) = (hash(&h), steps(&h));
    for by in [-20.0, -40.0] {
        h.event(Event::PointerMoved(at + egui::vec2(by, 0.0)));
        h.run_steps(2);
    }
    assert!(!h.state().candidate_drawn(), "moving on shows no scale");
    let_go(&mut h, at + egui::vec2(-40.0, 0.0));
    assert_eq!((hash(&h), steps(&h)), (after, undos), "letting go keeps nothing");
    assert_eq!(h.state().session().map().unwrap().settings().symbol_scale(), symbol);

    let at = drag_scale(&mut h, "Symbol scale", -60.0);
    assert!(h.state().candidate_drawn(), "a new drag shows its scale");
    let_go(&mut h, at);
    assert_eq!(steps(&h), undos + 1, "and keeps it");
    assert!(h.state().session().map().unwrap().settings().symbol_scale() < symbol);
}

#[test]
fn a_scale_drag_dropped_by_undo_keeps_nothing_however_it_moves_on() {
    a_dropped_scale_drag_keeps_nothing(false);
}

#[test]
fn a_scale_drag_dropped_by_a_change_from_elsewhere_keeps_nothing_however_it_moves_on() {
    a_dropped_scale_drag_keeps_nothing(true);
}

// D217: the two numbers live in the Symbols sheet, not in Properties. A drag shows the symbols
// at the new size before it is kept in one undo step; typing and Enter keeps it likewise.
#[test]
fn map_scale_keyboard_changes_the_drawing_and_undoes_once() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("symbol.place", json!({"slot":"terrain.mountain","x":80,"y":80}));
    until_committed(&mut h);
    open_symbols(&mut h);
    crate::open_sizes(&mut h);
    let node = h.get_by_role_and_label(Role::SpinButton, "Symbol scale");
    let shown = node.accesskit_node().value().unwrap().to_owned();
    assert_eq!(shown, "100 %", "as a new map has it");
    h.state_mut().keep_canvas_tile_copies(true);
    crate::until_drawn(&mut h);
    let (area_before, pixels_before) = h.state().canvas_tile_at([80.0, 70.0]).expect("symbol tile");
    let width = symbol_width(&h);
    let before = hash(&h);
    let undos = h.state().session().history().undo_steps().count();
    // Dragged smaller: shown on the map while dragging, held until released, then one undo step.
    let at = drag_scale(&mut h, "Symbol scale", -60.0);
    assert!(h.state().candidate_drawn(), "the drag draws the map's tiles at the new size");
    assert_eq!(hash(&h), before, "and holds the map as it was");
    assert_eq!(h.state().session().history().undo_steps().count(), undos);
    let_go(&mut h, at);
    assert!(symbol_width(&h) < width, "kept at the shown size");
    assert_eq!(h.state().session().history().undo_steps().count(), undos + 1, "one undo step for the drag");
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_eq!(hash(&h), before);
    assert_eq!(symbol_width(&h), width);
    // Typed and kept with Enter.
    type_factor(&mut h, "Symbol scale", "0.5");
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert!((symbol_width(&h) / width - 0.5).abs() < 0.01);
    crate::until_drawn(&mut h);
    let (area_after, pixels_after) = h.state().canvas_tile_at([80.0, 70.0]).expect("rescaled symbol tile");
    assert_eq!(area_after, area_before);
    assert!(pixels_after.rgba() != pixels_before.rgba(), "scale invalidates the displayed canvas tiles");
    assert_eq!(h.state().session().history().undo_steps().count(), undos + 1, "its own step (the drag's was just undone)");
    assert_eq!(focused_label(&h).as_deref(), Some("Symbol scale"));
    assert!(h.state().said().unwrap().contains("symbol scale 50 %"), "{}", h.state().said().unwrap());
    assert_eq!(h.get_by_label("Map scale is now 100 %, symbol scale 50 %.").accesskit_node().live(), egui::accesskit::Live::Polite);
    // Back to the canvas: Ctrl+Z in the field belongs to its text editor.
    press(&mut h, Modifiers::SHIFT, Key::F6);
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_eq!(hash(&h), before);
    assert_eq!(symbol_width(&h), width);
}

/// Where `p` differs from `bare` (the same tile with nothing placed): the box of those pixels
/// (first and last column and row) and how many there are.
fn ink(bare: &fantasymapcraft_derive::Pixels, p: &fantasymapcraft_derive::Pixels) -> Option<([u32; 4], usize)> {
    let width = p.width();
    let mut found: Option<([u32; 4], usize)> = None;
    for (i, (a, b)) in bare.rgba().as_chunks::<4>().0.iter().zip(p.rgba().as_chunks::<4>().0).enumerate() {
        if a != b {
            let (x, y) = (i as u32 % width, i as u32 / width);
            found = Some(match found {
                None => ([x, y, x, y], 1),
                Some((r, n)) => ([r[0].min(x), r[1].min(y), r[2].max(x), r[3].max(y)], n + 1),
            });
        }
    }
    found
}

/// D217 (#660 review P1): while the symbol scale is dragged smaller, the canvas's own tiles draw
/// the symbol smaller: its ink lies inside where the old one was and covers less, with nothing of
/// the old drawing left round it; the map holds as it was. Escape puts the stored picture back,
/// pixel for pixel, and the release then keeps nothing.
#[test]
fn a_scale_drag_redraws_the_symbol_without_the_old_one_and_escape_puts_the_picture_back() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    open_symbols(&mut h);
    h.state_mut().keep_canvas_tile_copies(true);
    crate::until_drawn(&mut h);
    let (area, bare) = h.state().canvas_tile_at([80.0, 70.0]).expect("a tile");
    h.state_mut().run("symbol.place", json!({"slot":"terrain.mountain","x":80,"y":80}));
    until_committed(&mut h);
    crate::until_drawn(&mut h);
    let (big_area, big) = h.state().canvas_tile_at([80.0, 70.0]).expect("the symbol's tile");
    assert_eq!(big_area, area);
    let (big_box, big_ink) = ink(&bare, &big).expect("the symbol inks its tile");
    let (before, undos) = (hash(&h), h.state().session().history().undo_steps().count());

    let at = drag_scale(&mut h, "Symbol scale", -60.0);
    crate::until_drawn(&mut h);
    assert!(h.state().candidate_drawn(), "the tiles are drawn at the dragged scale");
    let (small_area, small) = h.state().canvas_tile_at([80.0, 70.0]).expect("the symbol's tile, redrawn");
    assert_eq!(small_area, area);
    let (small_box, small_ink) = ink(&bare, &small).expect("the smaller symbol still inks its tile");
    let inside = small_box[0] >= big_box[0] && small_box[1] >= big_box[1] && small_box[2] <= big_box[2] && small_box[3] <= big_box[3];
    assert!(inside, "no ink outside where the old symbol was: {small_box:?} in {big_box:?}");
    assert!(small_box[2] - small_box[0] < big_box[2] - big_box[0], "nothing of the old symbol is left round the new one: {small_box:?} in {big_box:?}");
    assert!(small_ink < big_ink, "less ink: {small_ink} of {big_ink}");
    assert_eq!((hash(&h), h.state().session().history().undo_steps().count()), (before, undos), "nothing is stored while dragging");

    press(&mut h, Modifiers::NONE, Key::Escape);
    crate::until_drawn(&mut h);
    assert!(!h.state().candidate_drawn());
    let (_, back) = h.state().canvas_tile_at([80.0, 70.0]).expect("the symbol's tile, back");
    assert!(back.rgba() == big.rgba(), "Escape puts the stored picture back");
    assert_eq!(hash(&h), before);
    let_go(&mut h, at);
    assert_eq!((hash(&h), h.state().session().history().undo_steps().count()), (before, undos), "the release after Escape keeps nothing");
}

/// D217 (#660 review P2): on a map with a name alone, dragging the map scale redraws the name
/// before the release; dragging the symbol scale leaves it exactly as drawn.
#[test]
fn a_name_changes_while_map_scale_is_dragged_and_not_while_symbol_scale_is() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("label.add", json!({"text":"Highwatch","style":"names.default","anchor":{"point":[80,80]}}));
    until_committed(&mut h);
    open_symbols(&mut h);
    h.state_mut().keep_canvas_tile_copies(true);
    crate::until_drawn(&mut h);
    let (area, named) = h.state().canvas_tile_at([80.0, 80.0]).expect("the name's tile");
    let (before, undos) = (hash(&h), h.state().session().history().undo_steps().count());

    let at = drag_scale(&mut h, "Symbol scale", -60.0);
    crate::until_drawn(&mut h);
    assert!(h.state().candidate_drawn());
    let (same_area, same) = h.state().canvas_tile_at([80.0, 80.0]).expect("the name's tile");
    assert_eq!(same_area, area);
    assert!(same.rgba() == named.rgba(), "the symbol scale leaves the name as it was");
    press(&mut h, Modifiers::NONE, Key::Escape);
    let_go(&mut h, at);
    assert_eq!(hash(&h), before);

    let at = drag_scale(&mut h, "Map scale", 40.0);
    crate::until_drawn(&mut h);
    assert!(h.state().candidate_drawn());
    let (grown_area, grown) = h.state().canvas_tile_at([80.0, 80.0]).expect("the name's tile");
    assert_eq!(grown_area, area);
    assert!(grown.rgba() != named.rgba(), "the map scale redraws the name while it is dragged");
    assert_eq!((hash(&h), h.state().session().history().undo_steps().count()), (before, undos), "and stores nothing yet");
    let_go(&mut h, at);
    assert_ne!(hash(&h), before, "the release keeps it");
    assert_eq!(h.state().session().history().undo_steps().count(), undos + 1);
}

/// D217 (#660 review P3): a scale typed outside its range is refused in words and the number
/// shown stays as it was (never clamped to an end); nothing is stored.
#[test]
fn a_typed_scale_out_of_range_is_refused_and_the_old_number_stays() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    open_symbols(&mut h);
    crate::open_sizes(&mut h);
    let (before, undos) = (hash(&h), h.state().session().history().undo_steps().count());
    for (label, text) in [("Map scale", "1000"), ("Symbol scale", "-1"), ("Symbol scale", "9.2"), ("Map scale", "0.1")] {
        let old = h.get_by_role_and_label(Role::SpinButton, label).accesskit_node().value().unwrap_or_default().to_owned();
        type_factor(&mut h, label, text);
        press(&mut h, Modifiers::NONE, Key::Enter);
        h.run_steps(3);
        until_committed(&mut h);
        let said = h.state().said().unwrap_or_default().to_owned();
        let range = if label == "Map scale" { "Map scale is from 25 to 6400 %." } else { "Symbol scale is from 1 to 914 %." };
        assert!(said.contains(range), "{label} {text}: {said}");
        let now = h.get_by_role_and_label(Role::SpinButton, label).accesskit_node().value().unwrap_or_default().to_owned();
        // Where the keyboard is in the field the "%" stands beside what is typed.
        assert_eq!(now.trim_end_matches(" %"), old.trim_end_matches(" %"), "{label} {text}: the old number stays");
        assert_eq!((hash(&h), h.state().session().history().undo_steps().count()), (before, undos), "{label} {text}");
    }
}

/// D217 (#660 review P3): the start screen refuses a typed scale outside its range in words and
/// keeps the number it had; one inside the range is taken.
#[test]
fn the_start_screen_refuses_a_typed_scale_out_of_range() {
    let m = Machine::new();
    let mut h = m.editor();
    if h.query_by_label("Start").is_none() {
        press(&mut h, CMD, Key::N);
    }
    h.run_steps(2);
    let had = h.state().screen_recipe();
    for (label, text) in [("Map scale", "1000"), ("Symbol scale", "-1")] {
        let old = h.get_by_role_and_label(Role::SpinButton, label).accesskit_node().value().unwrap_or_default().to_owned();
        type_factor(&mut h, label, text);
        press(&mut h, Modifiers::NONE, Key::Enter);
        h.run_steps(3);
        let said = h.state().said().unwrap_or_default().to_owned();
        let range = if label == "Map scale" { "Map scale is from 25 to 6400 %." } else { "Symbol scale is from 1 to 914 %." };
        assert!(said.contains(range), "{label} {text}: {said}");
        let now = h.state().screen_recipe();
        assert_eq!((now.map_scale, now.symbol_scale), (had.map_scale, had.symbol_scale), "{label} {text}: the old number stays");
        let shown = h.get_by_role_and_label(Role::SpinButton, label).accesskit_node().value().unwrap_or_default().to_owned();
        assert_eq!(shown, old, "{label} {text}: and is shown");
    }
    type_factor(&mut h, "Map scale", "2");
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(3);
    assert_eq!(h.state().screen_recipe().map_scale, 2.0, "a number in range is taken");
}

/// Both scales say 100 % on a new map of every kind, in Start and in Symbols, whatever is stored: the symbol scale is told beside what such a
/// map has. Typed, it is that share of it, and what it may be is said in the same percent. Another
/// kind of map keeps the share that was chosen.
#[test]
fn a_new_map_of_every_kind_has_its_scales_at_a_hundred_percent() {
    let shown = |h: &Harness<'_, Editor>, label: &str| {
        let value = h.get_by_role_and_label(Role::SpinButton, label).accesskit_node().value().unwrap_or_default().to_owned();
        format!("{} %", value.trim_end_matches('%').trim_end())
    };
    let enter = |h: &mut Harness<'_, Editor>, label: &str, value: &str| {
        type_factor(h, label, value);
        press(h, Modifiers::NONE, Key::Enter);
        h.run_steps(3);
        until_committed(h);
    };
    let usual_both = ("100 %".to_owned(), "100 %".to_owned());
    for (kind, layer, most) in [("World", "Terrain", 914), ("City", "Buildings", 1280), ("Battle", "Props", 400)] {
        let m = Machine::new();
        let mut h = m.editor();
        click(&mut h, kind);
        h.run_steps(2);
        assert_eq!((shown(&h, "Map scale"), shown(&h, "Symbol scale")), usual_both, "{kind}, Start");
        let usual = h.state().screen_recipe().symbol_scale;
        click(&mut h, "Start");
        for _ in 0..500 {
            h.run_steps(2);
            if h.state().session().map().is_some() && !h.state().setting() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let stored = |h: &Harness<'_, Editor>| h.state().session().map().unwrap().settings().symbol_scale();
        assert_eq!(stored(&h), usual, "{kind}");
        // The map is there a frame before its tabs are.
        assert!(crate::step_until(&mut h, |h| h.query_by_label_contains(&format!("{layer}, layer ")).is_some()), "{kind}: the start page stays");
        tab(&mut h, layer);
        click(&mut h, "Symbols, tool");
        crate::open_sizes(&mut h);
        assert_eq!((shown(&h, "Map scale"), shown(&h, "Symbol scale")), usual_both, "{kind}, Symbols");
        enter(&mut h, "Symbol scale", "2");
        assert_eq!(stored(&h), 2.0 * usual, "{kind}: {}", h.state().said().unwrap_or_default());
        press(&mut h, Modifiers::NONE, Key::ArrowDown);
        press(&mut h, Modifiers::NONE, Key::Enter);
        until_committed(&mut h);
        assert!((stored(&h) / usual - 2.0 + 0.01).abs() < 1e-9, "{kind}: a step is one percent of the usual, {}", stored(&h) / usual);
        enter(&mut h, "Symbol scale", "20");
        let said = h.state().said().unwrap_or_default().to_owned();
        assert!(said.starts_with("Symbol scale is from ") && said.contains(&format!(" to {most} %.")), "{kind}: {said}");
    }
    // High enough for all of Start's steps at once.
    let mut m = Machine::new();
    m.size = egui::Vec2::new(1280.0, 1100.0);
    let mut h = m.editor();
    enter(&mut h, "Symbol scale", "0.5");
    click(&mut h, "Battle");
    h.run_steps(2);
    assert_eq!((shown(&h, "Symbol scale"), h.state().screen_recipe().symbol_scale), ("50 %".to_owned(), 32.0));
}

/// The Symbols sheet of a new World map after `command`, and what its field of the symbol scale says.
fn symbols_after<'a>(m: &'a Machine, command: &str, params: serde_json::Value) -> Harness<'a, Editor> {
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run(command, params);
    until_committed(&mut h);
    open_symbols(&mut h);
    crate::open_sizes(&mut h);
    h
}

fn shown_symbol_scale(h: &Harness<'_, Editor>) -> String {
    let value = h.get_by_role_and_label(Role::SpinButton, "Symbol scale").accesskit_node().value().unwrap_or_default().to_owned();
    value.trim_end_matches('%').trim_end().to_owned()
}

/// A World map of before the two numbers has its symbol scale told beside a new map's too, so that keeping another number, which stores
/// both, does not change what it says.
#[test]
fn what_an_older_maps_symbol_scale_says_stays_as_the_map_scale_changes() {
    // 16 is what a new map's names have: such a map is not told from a new one once both numbers are stored.
    for old in [16.0, 40.0] {
        let m = Machine::new();
        let mut h = symbols_after(&m, "map.set_content_scale", json!({ "scale": old }));
        let map = h.state().session().map().unwrap();
        assert!(map.settings().symbol_scale.is_none());
        let share = (old / map.usual_symbol_scale() * 100.0).round().to_string();
        assert_eq!(shown_symbol_scale(&h), share);
        type_factor(&mut h, "Map scale", "2");
        press(&mut h, Modifiers::NONE, Key::Enter);
        until_committed(&mut h);
        let set = h.state().session().map().unwrap().settings().clone();
        assert_eq!((set.map_scale(), set.symbol_scale()), (2.0, old));
        assert_eq!(shown_symbol_scale(&h), share);
        let said = h.state().said().unwrap_or_default().to_owned();
        let told = said.split("symbol scale ").nth(1).and_then(|s| s.split(' ').next()).and_then(|n| n.parse::<f64>().ok());
        assert_eq!(told.map(|n| n.round().to_string()), Some(share), "{said}");
    }
}

/// Typing what a scale already says keeps the number stored, which is not always a whole percent and may be past the most a person is told.
#[test]
fn typing_the_share_that_stands_there_keeps_the_stored_symbol_scale() {
    let m = Machine::new();
    let mut h = symbols_after(&m, "map.set_scale", json!({ "symbol_scale": 30 }));
    for stored in [30.0, 256.0, 0.25] {
        h.state_mut().run("map.set_scale", json!({ "symbol_scale": stored }));
        until_committed(&mut h);
        h.run_steps(3);
        let before = hash(&h);
        let shown = shown_symbol_scale(&h);
        type_factor(&mut h, "Symbol scale", &format!("{shown} %"));
        press(&mut h, Modifiers::NONE, Key::Enter);
        h.run_steps(3);
        until_committed(&mut h);
        assert_eq!((hash(&h), shown_symbol_scale(&h)), (before, shown), "{stored}");
        assert_eq!(h.state().session().map().unwrap().settings().symbol_scale(), stored);
    }
}

#[test]
fn size_keyboard_resizes_symbols_and_labels_together_and_undoes_once() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("symbol.place", json!({"slot":"terrain.mountain","x":0,"y":0}));
    h.state_mut().run("label.add", json!({"text":"Doom","style":"names.default","anchor":{"point":[0,200]}}));
    until_committed(&mut h);
    press(&mut h, Modifiers::NONE, Key::V);
    crate::until_index(&mut h);
    crate::click_map(&mut h, [0.0, 0.0], Modifiers::NONE);
    crate::click_map(&mut h, [50.0, 180.0], Modifiers::SHIFT);
    until_committed(&mut h);
    assert_eq!(h.state().selection().len(), 2, "{}", h.state().said().unwrap_or_default());
    click(&mut h, "Properties ›");
    let before = hash(&h);
    let width = symbol_width(&h);
    let undos = h.state().session().history().undo_steps().count();
    type_factor(&mut h, "Resize each by", "1.7");
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert!(symbol_width(&h) > width);
    for id in h.state().selection() {
        match h.state().session().map().unwrap().object(id).unwrap().payload() {
            Payload::Instance { xform, .. } => assert!(xform.scale > SCALE_ONE),
            Payload::Label(l) => assert!(l.overrides.size_scale.unwrap() > 1.0),
            _ => panic!("only a symbol and label selected"),
        }
    }
    assert_eq!(h.state().session().history().undo_steps().count(), undos + 1);
    assert_eq!(focused_label(&h).as_deref(), Some("Resize each by"));
    assert_eq!(h.get_by_label("2 selected objects are 170 % of the size they had.").accesskit_node().live(), egui::accesskit::Live::Polite);
    // Leave the text field: Ctrl+Z there belongs to the text editor.
    press(&mut h, Modifiers::NONE, Key::Tab);
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_eq!(hash(&h), before);
}

/// Leaving the size keeps it, as a typed name or position is kept, for the symbol it was typed for.
#[test]
fn a_size_left_by_selecting_another_symbol_is_kept_for_the_first_alone() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let ids = [-300.0, 300.0].map(|x| crate::place_at(&mut h, x, 0.0, "Peak"));
    select_and_open(&mut h, [-300.0, 0.0]);
    let undos = h.state().session().history().undo_steps().count();
    type_factor(&mut h, "Size", "1.7");
    crate::click_map(&mut h, [300.0, 0.0], Modifiers::NONE);
    until_committed(&mut h);
    crate::until_index(&mut h);
    assert_eq!(h.state().selection(), vec![ids[1]], "{:?}", h.state().said());
    assert!(scale(&h, ids[0]) > SCALE_ONE && scale(&h, ids[1]) == SCALE_ONE);
    assert_eq!(h.state().session().history().undo_steps().count(), undos + 1);
}

fn scale(h: &Harness<'_, Editor>, id: fantasymapcraft_base::ObjectId) -> u32 {
    match h.state().session().map().unwrap().object(id).unwrap().payload() {
        Payload::Instance { xform, .. } => xform.scale,
        _ => panic!("not a symbol"),
    }
}

/// Selects what is at `at` and opens Properties.
fn select_and_open(h: &mut Harness<'_, Editor>, at: [f64; 2]) {
    press(h, Modifiers::NONE, Key::V);
    crate::until_index(h);
    crate::click_map(h, at, Modifiers::NONE);
    click(h, "Properties ›");
    crate::until_index(h);
}

/// Presses on the size and drags it `by` points, without letting go; where the pointer is.
fn drag_size(h: &mut Harness<'_, Editor>, by: f32) -> Pos2 {
    let from = h.get_by_role_and_label(Role::SpinButton, "Size").rect().center();
    h.event(Event::PointerMoved(from));
    h.step();
    h.event(Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    for part in [0.5, 1.0] {
        h.event(Event::PointerMoved(from + egui::vec2(by * part, 0.0)));
        h.step();
    }
    h.run_steps(2);
    from + egui::vec2(by, 0.0)
}

fn let_go(h: &mut Harness<'_, Editor>, pos: Pos2) {
    h.event(Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.run_steps(2);
    until_committed(h);
}

/// #651: the map shows a dragged size before the release, which keeps it in one undo step;
/// Escape puts it back, and is not the map's own Escape.
#[test]
fn a_dragged_size_shows_on_the_map_before_it_is_kept_and_escape_puts_it_back() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let id = crate::place_at(&mut h, 0.0, 0.0, "Peak");
    select_and_open(&mut h, [0.0, 0.0]);
    let (before, undos) = (hash(&h), h.state().session().history().undo_steps().count());

    let shown = |h: &Harness<'_, Editor>| h.state().transform_preview().first().map(|(_, x)| x.scale);
    drag_size(&mut h, 60.0);
    assert!(shown(&h).is_some_and(|s| s > SCALE_ONE), "the map shows it larger: {:?}", shown(&h));
    assert_eq!(hash(&h), before, "and holds it as it was");
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert_eq!(shown(&h), None, "Escape puts it back");
    let at = h.get_by_role_and_label(Role::SpinButton, "Size").rect().center();
    let_go(&mut h, at);
    assert_eq!((hash(&h), h.state().session().history().undo_steps().count()), (before, undos));
    assert_eq!(h.state().selection(), vec![id], "the selection stays");

    let at = drag_size(&mut h, 60.0);
    let larger = shown(&h).unwrap();
    let_go(&mut h, at);
    assert_eq!(scale(&h, id), larger, "kept as it was shown");
    assert_eq!(h.state().session().history().undo_steps().count(), undos + 1, "one undo step");
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_eq!(hash(&h), before);
}

/// A symbol resized, locked or deleted by something else while its size is typed or dragged: the
/// size is dropped, which is said, and never sent; the map shows what is stored.
#[test]
fn a_size_is_dropped_and_said_when_its_symbol_is_changed_meanwhile() {
    for dragged in [true, false] {
        for (tool, params) in [("object.transform", json!({"scale_to": 3.0})), ("object.set_locked", json!({"locked": true})), ("object.delete", json!({}))] {
            let m = Machine::new();
            let mut h = m.editor();
            new_world(&mut h);
            let id = crate::place_at(&mut h, 0.0, 0.0, "Peak");
            select_and_open(&mut h, [0.0, 0.0]);
            let mut at = Pos2::ZERO;
            if dragged {
                at = drag_size(&mut h, 60.0);
            } else {
                type_factor(&mut h, "Size", "2");
            }
            let steps = h.state().session().history().undo_steps().count();
            let mut params = params;
            params["ids"] = json!([id.raw()]);
            h.state_mut().run(tool, params);
            h.step();
            assert!(h.state().said().unwrap_or_default().starts_with("The size was put back"), "{tool}: {:?}", h.state().said());
            assert!(h.state().transform_preview().is_empty(), "{tool}: no size is shown but the stored one");
            until_committed(&mut h);
            let after = hash(&h);
            if dragged {
                h.event(Event::PointerMoved(at + egui::vec2(20.0, 0.0)));
                h.run_steps(2);
                let_go(&mut h, at);
            } else {
                press(&mut h, Modifiers::NONE, Key::Tab);
            }
            h.run_steps(3);
            until_committed(&mut h);
            let now = (hash(&h), h.state().session().history().undo_steps().count());
            assert_eq!(now, (after, steps + 1), "{tool}, dragged {dragged}: the size is not sent later");
        }
    }
}

/// A size typed and not left yet shows on the map, so a save keeps it first.
#[test]
fn ctrl_s_saves_the_size_still_being_typed() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    m.answers.push("maps/size.fmap");
    h.state_mut().save(false);
    crate::written(&mut h);
    let id = crate::place_at(&mut h, 0.0, 0.0, "Peak");
    select_and_open(&mut h, [0.0, 0.0]);
    type_factor(&mut h, "Size", "2");
    press(&mut h, CMD, Key::S);
    crate::written(&mut h);
    until_committed(&mut h);
    assert_eq!(h.state().save_text().0, "Saved");
    let kept = scale(&h, id);
    assert!(kept > SCALE_ONE);
    h.state_mut().close();
    h.run_steps(2);
    h.state_mut().open_path("maps/size.fmap");
    h.run_steps(3);
    assert_eq!(scale(&h, id), kept, "the file holds it");
}

#[test]
fn map_scale_announces_fills_held_by_a_locked_layer() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run(
        "scatter.fill",
        json!({
            "polygon":[[[-400,-400],[400,-400],[400,400],[-400,400]]],
            "mix":[{"slot":"terrain.mountain"}],"spacing":8,"keep_on_land":false,"seed":425,"adapts":true
        }),
    );
    h.state_mut().run("layer.set_locked", json!({"core":"world.terrain","on":true}));
    until_committed(&mut h);
    let before = hash(&h);
    open_symbols(&mut h);
    type_factor(&mut h, "Symbol scale", "0.7");
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    // Both in one live-region message: the held notice does not replace the change (#454).
    let said = h.state().said().unwrap_or_default().to_owned();
    assert!(said.starts_with("Map scale is now 100 %, symbol scale 70 %."), "{said}");
    assert!(said.contains("1 symbol fill was held because it is locked."), "{said}");
    assert_eq!(h.get_by_label(said.trim_end()).accesskit_node().live(), egui::accesskit::Live::Polite);
    // Back to the canvas: Ctrl+Z in the field belongs to its text editor.
    press(&mut h, Modifiers::SHIFT, Key::F6);
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_eq!(hash(&h), before);
}

#[test]
fn layer_size_announces_the_change_and_a_locked_fill_held() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run(
        "scatter.fill",
        json!({
            "polygon":[[[-400,-400],[400,-400],[400,400],[-400,400]]],
            "mix":[{"slot":"terrain.mountain"}],"spacing":8,"keep_on_land":false,"seed":454,"adapts":true
        }),
    );
    until_committed(&mut h);
    let fill = h.state().session().map().unwrap().objects().iter().find(|o| matches!(o.payload(), Payload::FillArea(_))).unwrap().id();
    h.state_mut().run("object.set_locked", json!({"ids":[fill.raw()],"locked":true}));
    until_committed(&mut h);
    tab(&mut h, "Terrain");
    click(&mut h, "Properties ›");
    type_factor(&mut h, "Size of all, Terrain", "2");
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    let said = h.state().said().unwrap_or_default().to_owned();
    assert!(said.starts_with("Size of all is now 200 %."), "{said}");
    assert!(said.contains("1 symbol fill was held because it is locked."), "{said}");
}

#[test]
fn layer_size_keyboard_changes_the_drawing_and_undoes_once() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("symbol.place", json!({"slot":"terrain.mountain","x":80,"y":80}));
    until_committed(&mut h);
    tab(&mut h, "Terrain");
    click(&mut h, "Properties ›");
    crate::unfold(&mut h, "Whole layer: Terrain");
    let node = h.get_by_role_and_label(Role::TextInput, "Size of all, Terrain");
    assert!(node.accesskit_node().value().unwrap().ends_with(" %"));
    h.state_mut().keep_canvas_tile_copies(true);
    crate::until_drawn(&mut h);
    let (area_before, pixels_before) = h.state().canvas_tile_at([80.0, 70.0]).expect("symbol tile");
    let width = symbol_width(&h);
    let before = hash(&h);
    let undos = h.state().session().history().undo_steps().count();
    type_factor(&mut h, "Size of all, Terrain", "2");
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert!(symbol_width(&h) > width);
    assert_eq!(h.get_by_role_and_label(Role::TextInput, "Size of all, Terrain").accesskit_node().value().as_deref(), Some("200 %"));
    crate::until_drawn(&mut h);
    let (area_after, pixels_after) = h.state().canvas_tile_at([80.0, 70.0]).expect("rescaled symbol tile");
    assert_eq!(area_after, area_before);
    assert!(pixels_after.rgba() != pixels_before.rgba(), "scale invalidates the displayed canvas tiles");
    assert_eq!(h.state().session().history().undo_steps().count(), undos + 1);
    assert_eq!(focused_label(&h).as_deref(), Some("Size of all, Terrain"));
    assert!(h.state().said().unwrap().contains("Size of all is now"));
    assert_eq!(h.get_by_label("Size of all is now 200 %.").accesskit_node().live(), egui::accesskit::Live::Polite);
    // Leave the text field: Ctrl+Z there belongs to the text editor.
    press(&mut h, Modifiers::NONE, Key::Tab);
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_eq!(hash(&h), before);
    assert_eq!(symbol_width(&h), width);
}

#[test]
fn group_size_keyboard_changes_the_drawing_and_undoes_once() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("symbol.place", json!({"slot":"terrain.mountain","x":80,"y":80}));
    until_committed(&mut h);
    let object = h.state().session().map().unwrap().objects().iter().find(|o| matches!(o.payload(), Payload::Instance { .. })).unwrap().id();
    h.state_mut().run("layer.group", json!({"ids":[object.raw()],"name":"Mountains"}));
    until_committed(&mut h);
    tab(&mut h, "Terrain");
    click(&mut h, "Layers ›");
    h.get_all_by_role(Role::TreeItem).find(|n| n.accesskit_node().label().unwrap_or_default().starts_with("Mountains, group")).unwrap().click();
    h.run_steps(3);
    click(&mut h, "Properties ›");
    crate::unfold(&mut h, "Whole group: Mountains");
    let node = h.get_by_role_and_label(Role::TextInput, "Size of all, Mountains");
    assert!(node.accesskit_node().value().unwrap().ends_with(" %"));
    h.state_mut().keep_canvas_tile_copies(true);
    crate::until_drawn(&mut h);
    let (area_before, pixels_before) = h.state().canvas_tile_at([80.0, 70.0]).expect("symbol tile");
    let width = symbol_width(&h);
    let before = hash(&h);
    let undos = h.state().session().history().undo_steps().count();
    type_factor(&mut h, "Size of all, Mountains", "2");
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert!(symbol_width(&h) > width);
    assert_eq!(h.get_by_role_and_label(Role::TextInput, "Size of all, Mountains").accesskit_node().value().as_deref(), Some("200 %"));
    crate::until_drawn(&mut h);
    let (area_after, pixels_after) = h.state().canvas_tile_at([80.0, 70.0]).expect("rescaled symbol tile");
    assert_eq!(area_after, area_before);
    assert!(pixels_after.rgba() != pixels_before.rgba(), "scale invalidates the displayed canvas tiles");
    assert_eq!(h.state().session().history().undo_steps().count(), undos + 1);
    assert_eq!(focused_label(&h).as_deref(), Some("Size of all, Mountains"));
    assert!(h.state().said().unwrap().contains("Size of all is now"));
    assert_eq!(h.get_by_label("Size of all is now 200 %.").accesskit_node().live(), egui::accesskit::Live::Polite);
    // Leave the text field: Ctrl+Z there belongs to the text editor.
    press(&mut h, Modifiers::NONE, Key::Tab);
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_eq!(hash(&h), before);
    assert_eq!(symbol_width(&h), width);
}

/// #490: two commits settled together, each holding a locked fill, say the held notice twice: a
/// notice about an object is never merged with an equal one from another commit.
#[test]
fn two_size_changes_settled_together_each_say_their_held_fill() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run(
        "scatter.fill",
        json!({
            "polygon":[[[-400,-400],[400,-400],[400,400],[-400,400]]],
            "mix":[{"slot":"terrain.mountain"}],"spacing":8,"keep_on_land":false,"seed":490,"adapts":true
        }),
    );
    until_committed(&mut h);
    let map = h.state().session().map().unwrap().clone();
    let fill = map.objects().iter().find(|o| matches!(o.payload(), Payload::FillArea(_))).unwrap().id();
    let layer = map.layer(fantasymapcraft_doc::CoreKind::WorldTerrain).unwrap().insert_into;
    h.state_mut().run("object.set_locked", json!({"ids":[fill.raw()],"locked":true}));
    until_committed(&mut h);
    tab(&mut h, "Terrain");
    click(&mut h, "Properties ›");
    type_factor(&mut h, "Size of all, Terrain", "2");
    // The change by Enter, and an agent's before it commits: both settle in one frame.
    h.event(Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE });
    h.step();
    assert_eq!(h.state().pending().len(), 1, "{:?}", h.state().said());
    h.state_mut().run("layer.set_size_multiplier", json!({"layer": layer.0.raw(), "multiplier": 3}));
    h.event(Event::Key { key: Key::Enter, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE });
    until_committed(&mut h);
    let said = h.state().said().unwrap_or_default().to_owned();
    assert!(said.starts_with("Size of all is now 200 %."), "{said}");
    assert_eq!(said.matches("1 symbol fill was held because it is locked.").count(), 2, "{said}");
}

/// #676: while a symbol is held smaller on the CPU canvas, the tiles under it are the map without
/// the symbol, so nowhere around the smaller overlay does the old symbol show; Escape puts it back.
#[test]
fn while_a_symbol_is_held_smaller_the_map_leaves_the_old_one_out() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().keep_canvas_tile_copies(true);
    crate::until_drawn(&mut h);
    let (bare_area, bare) = h.state().canvas_tile_at([80.0, 70.0]).expect("bare tile");

    crate::place_at(&mut h, 80.0, 80.0, "Peak");
    crate::until_drawn(&mut h);
    let (with_area, with_sym) = h.state().canvas_tile_at([80.0, 70.0]).expect("tile with symbol");
    assert_eq!(with_area, bare_area);
    assert!(with_sym.rgba() != bare.rgba(), "the symbol changed the tile's pixels");

    select_and_open(&mut h, [80.0, 80.0]);
    let at = drag_size(&mut h, -50.0);
    crate::until_drawn(&mut h);
    assert!(h.state().draft_drawing().is_some(), "the smaller overlay is drawn");
    let (_, held) = h.state().canvas_tile_at([80.0, 70.0]).expect("tile while held");
    assert!(held.rgba() == bare.rgba(), "while held smaller, the map tile leaves the old symbol out");

    // Escape restores the symbol to the tile.
    press(&mut h, Modifiers::NONE, Key::Escape);
    let_go(&mut h, at);
    crate::until_drawn(&mut h);
    let (_, back) = h.state().canvas_tile_at([80.0, 70.0]).expect("tile after escape");
    assert!(back.rgba() == with_sym.rgba(), "after Escape, the map tile draws the original symbol again");
}

/// #676 (GPU path): the same on the GPU canvas: while held smaller the composited map picture
/// equals the map without the symbol, and letting go draws the smaller symbol into the tiles.
#[test]
fn gpu_while_a_symbol_is_held_smaller_the_map_leaves_the_old_one_out() {
    let Some(device) = crate::gpu("gpu_while_a_symbol_is_held_smaller_the_map_leaves_the_old_one_out") else { return };
    let mut m = Machine::new();
    m.gpu = Some(device);
    let mut h = m.editor();
    new_world(&mut h);
    // Open Properties before taking the baseline picture so the canvas keeps the same width.
    click(&mut h, "Properties ›");
    crate::until_drawn(&mut h);
    let bare = h.state().canvas_picture().expect("GPU picture").unwrap().pixels;

    crate::place_at(&mut h, 80.0, 80.0, "Peak");
    crate::until_drawn(&mut h);
    let with_sym = h.state().canvas_picture().expect("GPU picture with symbol").unwrap().pixels;
    assert!(with_sym.rgba() != bare.rgba(), "the symbol changed the GPU picture");

    press(&mut h, Modifiers::NONE, Key::V);
    crate::until_index(&mut h);
    crate::click_map(&mut h, [80.0, 80.0], Modifiers::NONE);
    crate::until_index(&mut h);
    let at = drag_size(&mut h, -50.0);
    crate::until_drawn(&mut h);
    assert!(h.state().draft_drawing().is_some(), "the smaller overlay is drawn");
    let held = h.state().canvas_picture().expect("GPU picture while held").unwrap().pixels;
    assert!(held.rgba() == bare.rgba(), "while held smaller, the GPU map picture leaves the old symbol out");

    let_go(&mut h, at);
    crate::until_drawn(&mut h);
    h.run_steps(2);
    assert!(h.state().draft_drawing().is_none(), "overlay clears once tiles settle");
    let kept = h.state().canvas_picture().expect("GPU picture after commit").unwrap().pixels;
    assert!(kept.rgba() != bare.rgba(), "the committed smaller symbol is in the GPU tiles");
    assert!(kept.rgba() != with_sym.rgba(), "and differs from the original size");
}

/// #676: leaving a changed symbol out redraws only the tiles it touches, once when the change
/// begins and once when it is dropped, and never while the value changes while held. (A change kept
/// is an edit: every tile is drawn again, as after any.)
#[test]
fn changing_a_symbol_redraws_only_its_tiles_once_at_start_and_end() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    // Zoom in so several tiles cover the screen while one symbol touches only a subset.
    h.state_mut().canvas_look_at(Some(([80.0, 80.0], 1.5)));
    crate::place_at(&mut h, 80.0, 80.0, "Peak");
    crate::until_drawn(&mut h);
    select_and_open(&mut h, [80.0, 80.0]);
    crate::until_drawn(&mut h);
    let on_screen = h.state().canvas_tiles_on_screen() as u64;
    assert!(on_screen >= 4, "several tiles on screen: {on_screen}");

    let (u0, b0) = (h.state().canvas_uploads().uploaded, h.state().canvas_builds());
    let at = drag_size(&mut h, -40.0);
    crate::until_drawn(&mut h);
    let (u1, b1) = (h.state().canvas_uploads().uploaded, h.state().canvas_builds());
    let touched = u1 - u0;
    assert!(touched > 0 && touched < on_screen, "only touched tiles redrawn at start: {touched} of {on_screen}");
    assert_eq!(b1 - b0, 1, "display list built once at start");

    // Moving the size while held (and idling for several frames) redraws nothing.
    for dx in [-15.0f32, -30.0, -10.0] {
        h.event(Event::PointerMoved(at + egui::vec2(dx, 0.0)));
        h.run_steps(3);
    }
    assert_eq!(h.state().canvas_uploads().uploaded, u1, "no tile redrawn while held value changes");
    assert_eq!(h.state().canvas_builds(), b1, "no list rebuilt while held value changes");

    // Cancelling with Escape redraws only those same touched tiles, once.
    press(&mut h, Modifiers::NONE, Key::Escape);
    let_go(&mut h, at);
    crate::until_drawn(&mut h);
    let (u2, b2) = (h.state().canvas_uploads().uploaded, h.state().canvas_builds());
    assert_eq!(u2 - u1, touched, "only the touched tiles redrawn at end: {} vs {touched}", u2 - u1);
    assert_eq!(b2 - b1, 1, "display list built once at end");
}

/// #676: at every frame after letting go, after Escape and after Undo — even while tiles take
/// several frames to arrive — the symbol is on screen once, in the tiles or in the overlay, never
/// in neither and never in both (a translucent one would darken).
/// When its layer is hidden or the object is deleted meanwhile, the overlay drops cleanly.
#[test]
fn the_symbol_stays_on_screen_at_every_frame_after_letting_go_and_escape() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().keep_canvas_tile_copies(true);
    crate::until_drawn(&mut h);
    let (_, bare) = h.state().canvas_tile_at([80.0, 70.0]).expect("bare tile");

    let id = crate::place_at(&mut h, 80.0, 80.0, "Peak");
    // A second, unrelated edit so Undo cancels the held drag while `id` stays on the map.
    crate::place_at(&mut h, -200.0, -200.0, "Peak");
    crate::until_drawn(&mut h);
    select_and_open(&mut h, [80.0, 80.0]);

    let tile_has_symbol = |h: &Harness<'_, Editor>| h.state().canvas_tile_at([80.0, 70.0]).is_some_and(|(_, p)| p.rgba() != bare.rgba());

    for way in ["escape", "undo", "let go"] {
        let at = drag_size(&mut h, -50.0);
        crate::until_drawn(&mut h);
        assert!(!tile_has_symbol(&h), "{way}: tile leaves symbol out while held");
        assert!(h.state().draft_drawing().is_some(), "{way}: overlay draws symbol while held");

        // Hold the tile lane so restoring tiles takes multiple frames.
        h.state_mut().hold_canvas_tiles(true);
        match way {
            "escape" => {
                press(&mut h, Modifiers::NONE, Key::Escape);
                h.event(Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
            }
            "undo" => {
                h.state_mut().undo();
                h.event(Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
            }
            _ => {
                h.event(Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
            }
        }
        // Step several frames while tiles are held: symbol must never disappear.
        for frame in 0..4 {
            h.step();
            assert!(tile_has_symbol(&h) != h.state().draft_drawing().is_some(), "{way} held frame {frame}: in the tile {}", tile_has_symbol(&h));
        }
        h.state_mut().hold_canvas_tiles(false);
        let clock = fantasymapcraft_platform::SystemClock::new();
        let start = fantasymapcraft_base::Clock::now(&clock);
        loop {
            h.step();
            assert!(tile_has_symbol(&h) != h.state().draft_drawing().is_some(), "{way} settling: in the tile {}", tile_has_symbol(&h));
            if h.state().canvas_drawn().is_ok() && h.state().draft_drawing().is_none() {
                break;
            }
            assert!(
                fantasymapcraft_base::Clock::now(&clock).saturating_sub(start) < DRAWN_WITHIN,
                "{way}: did not settle ({:?}, draft: {})",
                h.state().canvas_drawn(),
                h.state().draft_drawing().is_some()
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(tile_has_symbol(&h), "{way}: tile shows the symbol once settled");
        assert!(h.state().draft_drawing().is_none(), "{way}: overlay is gone once settled");
    }

    // Hiding its layer while held drops the overlay and restores normal tiles when shown again.
    let at = drag_size(&mut h, -40.0);
    crate::until_drawn(&mut h);
    assert!(h.state().draft_drawing().is_some());
    h.state_mut().run("layer.set_visible", json!({ "core": "world.terrain", "on": false }));
    until_committed(&mut h);
    crate::until_drawn(&mut h);
    h.run_steps(2);
    assert!(h.state().draft_drawing().is_none(), "overlay drops when its layer is hidden");
    h.event(Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.state_mut().run("layer.set_visible", json!({ "core": "world.terrain", "on": true }));
    until_committed(&mut h);
    crate::until_drawn(&mut h);
    assert!(tile_has_symbol(&h), "symbol draws again when its layer returns");

    // Deleting the symbol while held drops the overlay cleanly.
    press(&mut h, Modifiers::NONE, Key::V);
    crate::until_index(&mut h);
    crate::click_map(&mut h, [80.0, 80.0], Modifiers::NONE);
    crate::until_index(&mut h);
    let at = drag_size(&mut h, -40.0);
    crate::until_drawn(&mut h);
    assert!(h.state().draft_drawing().is_some());
    h.state_mut().run("object.delete", json!({ "ids": [id.raw()] }));
    until_committed(&mut h);
    crate::until_drawn(&mut h);
    h.run_steps(2);
    assert!(h.state().draft_drawing().is_none(), "overlay drops when the symbol is deleted");
    h.event(Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
}

/// #676: a tile that cannot be drawn when a change ends keeps the symbol's overlay on screen, not
/// only until the canvas has done all it can, but until a tile that has the symbol is shown.
#[test]
fn a_changed_symbol_stays_over_tiles_that_failed_until_they_have_it() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    crate::until_drawn(&mut h);
    let id = crate::place_at(&mut h, 80.0, 80.0, "Peak");
    crate::until_drawn(&mut h);
    select_and_open(&mut h, [80.0, 80.0]);
    let at = drag_size(&mut h, -50.0);
    crate::until_drawn(&mut h);
    assert_eq!(h.state().drafts_drawn(), [id], "drawn over the map while held");

    h.state_mut().break_canvas_tile_lane(true);
    press(&mut h, Modifiers::NONE, Key::Escape);
    let_go(&mut h, at);
    assert!(crate::until_settled(&mut h).is_some(), "tiles failed, and the canvas has done all it can");
    h.run_steps(4);
    assert_eq!(h.state().drafts_drawn(), [id], "no tile has the symbol, so it is still drawn over the map");

    // Something else changes with the lane mended: the tiles have the symbol and the overlay goes.
    h.state_mut().break_canvas_tile_lane(false);
    crate::place_at(&mut h, -200.0, -200.0, "Peak");
    crate::until_drawn(&mut h);
    assert!(h.state().drafts_drawn().is_empty(), "the tiles have it again");
}

/// #676: another symbol's change begun before the last one's tiles are in does not take the last
/// one off the screen: each is drawn over the map until its own tiles have it.
#[test]
fn a_second_symbols_change_leaves_the_first_on_screen() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().keep_canvas_tile_copies(true);
    crate::until_drawn(&mut h);
    let (_, bare) = h.state().canvas_tile_at([80.0, 70.0]).expect("bare tile");
    let first = crate::place_at(&mut h, 80.0, 80.0, "Peak");
    let second = crate::place_at(&mut h, -200.0, -200.0, "Peak");
    crate::until_drawn(&mut h);
    select_and_open(&mut h, [80.0, 80.0]);
    let at = drag_size(&mut h, -50.0);
    crate::until_drawn(&mut h);

    // The first let go and the second's begun with every tile held back.
    h.state_mut().hold_canvas_tiles(true);
    let_go(&mut h, at);
    crate::until_index(&mut h);
    crate::click_map(&mut h, [-200.0, -200.0], Modifiers::NONE);
    crate::until_index(&mut h);
    let at = drag_size(&mut h, -30.0);
    let has = |h: &Harness<'_, Editor>| h.state().canvas_tile_at([80.0, 70.0]).is_some_and(|(_, p)| p.rgba() != bare.rgba());
    assert!(!has(&h), "the first's tile is still the one without it");
    assert_eq!(h.state().drafts_drawn(), [first, second], "both are drawn over the map");

    // Its tiles in, the first's overlay goes and the second's stays.
    h.state_mut().hold_canvas_tiles(false);
    crate::until_drawn(&mut h);
    assert!(has(&h), "the first is in its tile again");
    assert_eq!(h.state().drafts_drawn(), [second], "only the second, still held, is drawn over the map");
    let_go(&mut h, at);
    crate::until_drawn(&mut h);
    assert!(h.state().drafts_drawn().is_empty());
}

/// #676: a symbol across two tiles, one of which comes back and one that fails, is drawn by its
/// overlay over the failed one alone: never twice where a tile has it.
#[test]
fn a_changed_symbol_across_two_tiles_is_drawn_over_the_one_that_lacks_it_alone() {
    let m = Machine::higher();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().keep_canvas_tile_copies(true);
    crate::until_drawn(&mut h);
    let (area, _) = h.state().canvas_tile_at([80.0, 70.0]).expect("a tile");
    let mu = |p: fantasymapcraft_geom::GridPoint| p.to_mu();
    let ((_, y0), (east, y1)) = (mu(area.min()), mu(area.max()));
    let (east, mid) = (east.0, (y0.0 + y1.0) / 2.0);
    let (west, near_east) = ([east - 1.0, mid], [east + 1.0, mid]);
    let (_, bare) = h.state().canvas_tile_at(west).expect("the west tile");
    let id = crate::place_at(&mut h, east, mid, "Peak");
    crate::until_drawn(&mut h);
    let (_, with) = h.state().canvas_tile_at(west).expect("the west tile with the symbol");
    assert!(with.rgba() != bare.rgba(), "the symbol reaches into the west tile");
    assert!(h.state().canvas_tile_at(near_east).is_some(), "and the east tile is on screen");

    select_and_open(&mut h, [east, mid]);
    let at = drag_size(&mut h, -30.0);
    crate::until_drawn(&mut h);
    h.state_mut().fail_canvas_tiles_east_of(Some(east));
    press(&mut h, Modifiers::NONE, Key::Escape);
    let_go(&mut h, at);
    crate::until_settled(&mut h);
    h.run_steps(2);
    let (_, back) = h.state().canvas_tile_at(west).expect("the west tile came back");
    assert!(back.rgba() == with.rgba(), "the west tile has the symbol again");
    let lacking = h.state().draft_lacking(id).expect("drawn over the failed tile");
    assert!(!lacking.is_empty() && lacking.iter().all(|a| a[0] >= east - 1e-6), "only over tiles east of the line: {lacking:?}");

    h.state_mut().fail_canvas_tiles_east_of(None);
    crate::place_at(&mut h, -200.0, -200.0, "Peak");
    crate::until_drawn(&mut h);
    assert!(h.state().drafts_drawn().is_empty(), "every tile has it again");
}

/// #676 (second half): a symbol whose size is being dragged is drawn over the map at its layer's
/// opacity, as the map draws it once let go, not at full strength.
#[test]
fn a_symbol_being_resized_is_drawn_at_its_layers_opacity() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    crate::place_at(&mut h, 0.0, 0.0, "Peak");
    select_and_open(&mut h, [0.0, 0.0]);
    let at = drag_size(&mut h, 60.0);
    let full = h.state().draft_opacity().expect("drawn over the map");
    let_go(&mut h, at);
    let map = h.state().session().map().unwrap().clone();
    let core = map.layer(fantasymapcraft_doc::CoreKind::WorldTerrain).unwrap();
    let layer = core.insert_into.0.raw();
    h.state_mut().run("layer.set_opacity", json!({ "layer": layer, "opacity": 50 }));
    until_committed(&mut h);
    let at = drag_size(&mut h, 60.0);
    let half = h.state().draft_opacity().expect("drawn over the map");
    assert!(half < full, "fainter in a translucent layer: {half} < {full}");
    let_go(&mut h, at);
}

/// #783: a placed symbol dragged with Select follows the pointer (drawn over the map where the
/// move carries it, the tiles leaving it out), and once let go stays drawn where it was let go
/// until the tiles have it there: it never waits at its old place and then jumps.
#[test]
fn a_dragged_symbol_stays_where_it_is_let_go() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    crate::until_drawn(&mut h);
    let id = crate::place_at(&mut h, 80.0, 80.0, "Peak");
    crate::until_drawn(&mut h);
    press(&mut h, Modifiers::NONE, Key::V);
    crate::until_index(&mut h);
    crate::click_map(&mut h, [80.0, 80.0], Modifiers::NONE);
    crate::until_index(&mut h);
    let anchor = |h: &Harness<'_, Editor>| match h.state().session().map().unwrap().object(id).unwrap().payload() {
        Payload::Instance { xform, .. } => xform.x,
        _ => panic!("a placed symbol"),
    };
    let x0 = anchor(&h);
    let from = h.state().screen_of([80.0, 80.0]);
    h.event(Event::PointerMoved(from));
    h.step();
    h.event(Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    let to = h.state().screen_of([140.0, 80.0]);
    for k in 1..=4 {
        h.event(Event::PointerMoved(from + (to - from) * (k as f32 / 4.0)));
        h.step();
    }
    crate::until_drawn(&mut h);
    // Nearer `x` than `from` (map units), where the overlay is drawn.
    let near = |h: &Harness<'_, Editor>, x: f64, from: f64| h.state().draft_drawn_at().is_some_and(|at| (at[0] - x).abs() < (at[0] - from).abs());
    assert_eq!(h.state().drafts_drawn(), [id], "the symbol is drawn while dragged");
    assert!(near(&h, 140.0, 80.0), "where the drag carries it: {:?}", h.state().draft_drawn_at());
    h.state_mut().hold_canvas_tiles(true);
    let_go(&mut h, to);
    assert!(anchor(&h) > x0, "the release moved it");
    h.run_steps(4);
    assert_eq!(h.state().drafts_drawn(), [id], "drawn while its tiles are on their way");
    assert!(near(&h, 140.0, 80.0), "where it was let go: {:?}", h.state().draft_drawn_at());
    h.state_mut().hold_canvas_tiles(false);
    crate::until_drawn(&mut h);
    h.run_steps(2);
    assert!(h.state().drafts_drawn().is_empty(), "the tiles have it where it was let go");

    // A drag cancelled by Escape puts it back where it is.
    let x1 = anchor(&h);
    let (from, far) = (h.state().screen_of([140.0, 80.0]), h.state().screen_of([220.0, 80.0]));
    h.event(Event::PointerMoved(from));
    h.step();
    h.event(Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    for k in 1..=4 {
        h.event(Event::PointerMoved(from + (far - from) * (k as f32 / 4.0)));
        h.step();
    }
    assert!(near(&h, 220.0, 140.0), "drawn where the second drag carries it: {:?}", h.state().draft_drawn_at());
    press(&mut h, Modifiers::NONE, Key::Escape);
    h.run_steps(2);
    assert!(h.state().draft_drawn_at().is_none_or(|_| near(&h, 140.0, 220.0)), "back where it is: {:?}", h.state().draft_drawn_at());
    let_go(&mut h, far);
    crate::until_drawn(&mut h);
    h.run_steps(2);
    assert!(h.state().drafts_drawn().is_empty(), "the tiles have it again");
    assert_eq!(anchor(&h), x1, "Escape kept it in place");
}
