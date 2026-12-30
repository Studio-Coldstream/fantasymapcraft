//! The spray brushes on Terrain (`scatter.spray`; R5 V5b1, E3.3):
//! - a stroke in the editor places what the same samples place through MCP from the same start;
//! - the ghosts shown while the pen is down are what pen-up commits when nothing changed, and one
//!   undo takes the whole stroke back;
//! - when the map changes under the ghosts, pen-up is refused with `base_changed`, said, and keeps
//!   nothing;
//! - a brush sprays by keyboard alone, its density reached by F6 and announced;
//! - Scatter sprays the symbols chosen in the Symbols sheet.

use egui::accesskit::{Live, Role, Toggled};
use egui::{Event, Key, Modifiers, PointerButton};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use fantasymapcraft_doc::{CoreKind, Map, Payload, SymbolChoice, Xform};
use fantasymapcraft_ui_egui::Editor;
use fantasymapcraft_ui_egui::canvas::brush::{Brush, Pen};

use crate::{CMD, Machine, click, drag, focused_label, new_world, press, tab, until_committed, wave};

/// Paints a square of land (`land.fill_polygon`) and draws symbols at their own size (as the fill
/// tests do), zoomed in to them.
fn land_at_symbol_scale(h: &mut Harness<'_, Editor>) {
    h.state_mut().run("land.fill_polygon", land());
    until_committed(h);
    crate::small_symbol_scene(h);
    for _ in 0..4 {
        press(h, CMD, Key::Equals);
    }
}

fn land() -> serde_json::Value {
    serde_json::json!({ "rings": [[[-200.0, -200.0], [200.0, -200.0], [200.0, 200.0], [-200.0, 200.0]]] })
}

/// The hand-placed symbols of the terrain layer (not a fill's), as `(slot, variant seed, xform)`,
/// sorted.
fn sprayed(map: &Map) -> Vec<(String, u64, Xform)> {
    let layer = map.layer(CoreKind::WorldTerrain).unwrap();
    let mut out: Vec<(String, u64, Xform)> = layer
        .nodes
        .iter()
        .flat_map(|n| n.objects().iter())
        .filter_map(|id| match map.object(*id)?.payload() {
            Payload::Instance { choice: SymbolChoice::Slot { slot, variant_seed }, xform, area: None, .. } => {
                Some((slot.as_str().to_owned(), variant_seed.0, *xform))
            }
            _ => None,
        })
        .collect();
    out.sort_by_key(|(s, v, x)| (s.clone(), *v, x.x, x.y));
    out
}

/// A stroke of trees over a windmill and a name leaves both in sight while the one tick is on, as it is at first, and covers the name
/// once it is off; both stay where they are.
#[test]
fn a_stroke_keeps_clear_of_places_and_names_until_the_tick_is_off() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("land.fill_polygon", serde_json::json!({ "rings": [[[-400.0, -300.0], [400.0, -300.0], [400.0, 300.0], [-400.0, 300.0]]] }));
    h.state_mut().run("symbol.place", serde_json::json!({"slot": "landmark.windmill", "core": "world.places", "x": -130, "y": 0, "seed": 1}));
    h.state_mut().run("label.add", serde_json::json!({"text": "Mill End Common", "anchor": {"point": [60, 0]}, "size": 30}));
    until_committed(&mut h);
    h.state_mut().canvas_look_at(Some(([0.0, 0.0], 2.0)));
    tab(&mut h, "Terrain");
    click(&mut h, "Forests brush, tool");
    let there = |h: &Harness<'_, Editor>| -> Vec<_> {
        let map = h.state().session().map().unwrap();
        let of = [CoreKind::WorldPlaces, CoreKind::WorldNames].into_iter().flat_map(|c| &map.layer(c).unwrap().nodes);
        of.flat_map(|n| n.objects()).map(|id| map.object(*id).unwrap().payload().clone()).collect()
    };
    let before = there(&h);
    // Trees whose crowns reach what stands at `x`: a dozen or more, whatever the map's seed, but for the room kept.
    let near = |h: &Harness<'_, Editor>, x: f64, wide: f64| {
        let at = |x: &Xform| {
            let (x, y) = x.point().to_mu();
            (x.0, y.0)
        };
        sprayed(h.state().session().map().unwrap()).iter().map(|(_, _, x)| at(x)).filter(|(tx, ty)| (tx - x).abs() < wide && (-10.0..35.0).contains(ty)).count()
    };
    let path: Vec<[f64; 2]> = (0..=40).map(|i| [-160.0 + 8.0 * f64::from(i), 0.0]).collect();
    for on in [true, false] {
        drag(&mut h, &path, |i| i % 4 == 0);
        until_committed(&mut h);
        assert!(!sprayed(h.state().session().map().unwrap()).is_empty() && there(&h) == before, "{}", said(&h));
        assert!((near(&h, 60.0, 100.0) == 0) == on && (near(&h, -130.0, 6.0) == 0 || !on), "ticked {on}: {}", said(&h));
        press(&mut h, CMD, Key::Z);
        until_committed(&mut h);
        click(&mut h, "Keep on land");
    }
}

/// What a preview listed, in [`sprayed`]'s terms.
fn listed(shown: &[fantasymapcraft_ui_egui::canvas::spray::SprayInstance]) -> Vec<(String, u64, Xform)> {
    let mut out: Vec<(String, u64, Xform)> = shown
        .iter()
        .map(|i| match &i.choice {
            SymbolChoice::Slot { slot, variant_seed } => (slot.as_str().to_owned(), variant_seed.0, i.xform),
            SymbolChoice::Pinned { symbol, .. } => (symbol.as_str().to_owned(), 0, i.xform),
        })
        .collect();
    out.sort_by_key(|(s, v, x)| (s.clone(), *v, x.x, x.y));
    out
}

/// Puts the pointer down at the first map point and moves through the rest, one point a frame,
/// leaving it down.
fn press_along(h: &mut Harness<'_, Editor>, path: &[[f64; 2]]) {
    let first = h.state().screen_of(path[0]);
    h.event(Event::PointerMoved(first));
    h.step();
    h.event(Event::PointerButton { pos: first, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    for p in &path[1..] {
        let at = h.state().screen_of(*p);
        h.event(Event::PointerMoved(at));
        h.step();
    }
}

fn release_at(h: &mut Harness<'_, Editor>, p: [f64; 2]) {
    let at = h.state().screen_of(p);
    h.event(Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.step();
}

fn said(h: &Harness<'_, Editor>) -> String {
    h.state().said().unwrap_or_default().to_owned()
}

/// E3.3: the same samples give the same instances through the editor and MCP. The editor's
/// stroke, sent as its record's parameters through the registry in a fresh session made from the
/// same start, places the same symbols at the same places.
#[test]
fn a_spray_stroke_in_the_editor_equals_the_same_samples_through_mcp() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let meta = h.state().session().map().unwrap().meta().clone();
    let paper = h.state().session().map().unwrap().paper().map(|p| (p.preset.pack.as_str().to_owned(), p.preset.id.as_str().to_owned(), p.seed.0)).unwrap();
    let look = h.state().session().look().cloned().unwrap();
    land_at_symbol_scale(&mut h);

    tab(&mut h, "Terrain");
    click(&mut h, "Mountains brush, tool");
    assert_eq!(h.state().brush(), Some(Brush::Mountains), "{}", said(&h));
    drag(&mut h, &wave([-60.0, -10.0], [60.0, 10.0], 40, 12.0), |i| i % 3 == 0);
    until_committed(&mut h);
    let editor = sprayed(h.state().session().map().unwrap());
    assert!(editor.len() > 3, "the stroke placed mountains: {}", said(&h));
    assert!(editor.iter().all(|(slot, _, _)| slot == "terrain.mountain"), "only mountains, none of the low ones: {editor:?}");
    let records = h.state().spray_records();
    assert_eq!(records.len(), 1);

    let r = fantasymapcraft_tools::registry().unwrap();
    let authority = fantasymapcraft_engine::Authority::without_files(fantasymapcraft_engine::Caller::Mcp);
    let mcp_call = |s: &mut fantasymapcraft_engine::Session, tool: &str, p: serde_json::Value| {
        r.invoke(s, tool, p, &authority, &fantasymapcraft_derive::CancelToken::new(), &fantasymapcraft_derive::NoProgress).unwrap()
    };
    let mut s = fantasymapcraft_engine::Session::new().with_packs(fantasymapcraft_tools::packs::host_packs().unwrap()).with_look(look);
    mcp_call(&mut s, "map.new", serde_json::json!({ "kind": "world", "title": meta.title, "seed": meta.seed.0 }));
    mcp_call(&mut s, "paper.set", serde_json::json!({ "pack": paper.0, "preset": paper.1, "seed": paper.2 }));
    mcp_call(&mut s, "land.fill_polygon", land());
    mcp_call(&mut s, "map.set_content_scale", serde_json::json!({ "scale": 1 }));
    mcp_call(&mut s, "scatter.spray", records[0].params.clone());
    assert_eq!(sprayed(s.map().unwrap()), editor, "the same samples place the same symbols");
}

/// The kind chosen on the bar of a spray brush, as it is read.
fn kind_chosen(h: &Harness<'_, Editor>) -> Option<String> {
    let chosen = |n: &egui_kittest::Node<'_>| n.accesskit_node().toggled() == Some(Toggled::True);
    let mut all = h.get_all_by_role(Role::RadioButton).filter(chosen).filter_map(|n| n.accesskit_node().label());
    all.find_map(|label| label.strip_suffix(", kind").map(str::to_owned))
}

/// The low mountains, the soft and the bold hills and the branching trees are kinds of their own to spray, in every World look,
/// chosen on the bar of the Mountains, the Hills and the Forests brush by pointer or by keyboard, which stays on the choice
/// (D274, D285). Each brush begins with its usual kind, marked as chosen.
#[test]
fn the_other_kinds_are_chosen_on_the_bar_and_sprayed_alone() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    land_at_symbol_scale(&mut h);
    tab(&mut h, "Terrain");
    for look in [None, Some("graphite")] {
        if let Some(look) = look {
            h.state_mut().run("look.apply", serde_json::json!({ "pack": "world-pencil", "look": look }));
            until_committed(&mut h);
        }
        for (entry, tick, kind, slot) in [
            ("Mountains", "Low", "Low mountains", "terrain.mountain.low"),
            ("Mountains", "Hatched", "Hatched mountains", "terrain.mountain.low.hatched.short"),
            ("Mountains", "Fine", "Fine mountains", "terrain.mountain.low.fine"),
            ("Hills", "Soft", "Soft hills", "terrain.hill.soft"),
            ("Hills", "Bold", "Bold hills", "terrain.hill.bold"),
            ("Forests", "Branching", "Branching trees", "tree.broadleaf.open"),
            ("Forests", "Slender", "Slender conifers", "tree.conifer.slender"),
            ("Forests", "Pine", "Pines", "tree.pine"),
        ] {
            click(&mut h, &format!("{entry} brush, tool"));
            let read = format!("{tick}, kind");
            assert_eq!(kind_chosen(&h).as_deref(), Some("Usual"), "{entry} sprays its own kind until told, and says so");
            let canvas = h.get_by_role(Role::Canvas).rect();
            let tick_at = h.get_by_role_and_label(Role::RadioButton, &read).rect();
            if look.is_some() {
                h.get_by_role_and_label(Role::RadioButton, "Usual, kind").focus();
                h.run_steps(1);
                while kind_chosen(&h).as_deref() != Some(tick) {
                    let before = kind_chosen(&h);
                    press(&mut h, Modifiers::NONE, Key::ArrowRight);
                    h.run_steps(1);
                    assert_ne!(kind_chosen(&h), before, "the arrow goes on to {tick}");
                }
                assert_eq!(focused_label(&h).as_deref(), Some(read.as_str()), "the keyboard goes with the choice");
            } else {
                h.get_by_role_and_label(Role::RadioButton, &read).click();
                h.run_steps(2);
                assert!(h.get_by_role(Role::Canvas).accesskit_node().is_focused(), "chosen with the pointer, the map has the keyboard");
            }
            // One with the keyboard is a line wider.
            let moved = h.get_by_role_and_label(Role::RadioButton, &read).rect().center() - tick_at.center();
            assert!(moved.length() < 2.0, "the choice stays under the pointer: {moved:?}");
            assert!(said(&h).contains("Space"), "how to spray by keyboard is said: {}", said(&h));
            assert_eq!(kind_chosen(&h).as_deref(), Some(tick));
            assert_eq!(h.get_by_role(Role::Canvas).rect(), canvas, "the canvas keeps its place under the longer name");
            assert!(said(&h).starts_with(kind), "the choice is said: {}", said(&h));
            // Narrow enough that the thinnest trees are not too many for one stroke.
            crate::type_brush_size(&mut h, 30.0);
            drag(&mut h, &wave([-60.0, -10.0], [60.0, 10.0], 40, 12.0), |i| i % 3 == 0);
            until_committed(&mut h);
            let placed = sprayed(h.state().session().map().unwrap());
            assert!(!placed.is_empty() && placed.iter().all(|(s, _, _)| s == slot), "{kind} places {slot} alone: {placed:?} {}", said(&h));
            press(&mut h, CMD, Key::Z);
            until_committed(&mut h);
        }
        // One kind is in hand at a time, and the usual one is a choice as the others are.
        click(&mut h, "Hills brush, tool");
        for (name, brush) in [("Soft", Brush::SoftHills), ("Bold", Brush::BoldHills), ("Usual", Brush::Hills)] {
            h.get_by_role_and_label(Role::RadioButton, &format!("{name}, kind")).click();
            h.run_steps(2);
            assert_eq!((kind_chosen(&h).as_deref(), h.state().brush()), (Some(name), Some(brush)));
        }
    }
}

/// Rule 15 (D300): the bar offers every kind of a brush, and one that no loaded pack has cannot be chosen and says so; the
/// brush in hand stays what it was.
#[test]
fn a_kind_no_pack_has_is_greyed_on_the_bar_with_its_reason() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Terrain");
    for (entry, tick, slot) in [
        ("Mountains", "Low", "terrain.mountain.low"),
        ("Mountains", "Hatched", "terrain.mountain.low.hatched.short"),
        ("Mountains", "Fine", "terrain.mountain.low.fine"),
        ("Forests", "Branching", "tree.broadleaf.open"),
        ("Forests", "Slender", "tree.conifer.slender"),
        ("Forests", "Pine", "tree.pine"),
    ] {
        click(&mut h, &format!("{entry} brush, tool"));
        let had = h.state().session().packs().iter().any(|p| p.is_area_slot(slot));
        let (off, told) = {
            let read = format!("{tick}, kind");
            let node = h.get_by_role_and_label(Role::RadioButton, &read);
            let node = node.accesskit_node();
            (node.is_disabled(), node.data().description().unwrap_or_default().to_owned())
        };
        assert_eq!((off, told.starts_with("No package here has")), (!had, !had), "{tick}: {told}");
        h.get_by_role_and_label(Role::RadioButton, &format!("{tick}, kind")).click();
        h.run_steps(2);
        assert_eq!(kind_chosen(&h).as_deref(), Some(if had { tick } else { "Usual" }), "{tick} is chosen only where it can spray");
    }
}

/// The brushes with most kinds to choose from have them all beside each other on the bar's first row in the app's own window, nothing after them
/// left out, in a map of one terrain layer and of several, and the canvas keeps its place.
#[test]
fn every_kind_of_a_brush_is_on_the_bars_first_row_in_the_apps_own_window() {
    let mut m = Machine::new();
    m.size = egui::Vec2::new(1280.0, 820.0);
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Terrain");
    let top = h.get_by_role(Role::Canvas).rect().top();
    for layers in 1..=2 {
        if layers == 2 {
            h.state_mut().run("layer.add", serde_json::json!({ "core": "world.terrain", "name": "Northern mountains" }));
            until_committed(&mut h);
        }
        for (entry, kinds) in [("Mountains", ["Usual", "Low", "Hatched", "Fine"]), ("Forests", ["Usual", "Branching", "Slender", "Pine"])] {
            click(&mut h, &format!("{entry} brush, tool"));
            h.run_steps(3);
            let boxes = kinds.map(|kind| h.get_by_role_and_label(Role::RadioButton, &format!("{kind}, kind")).rect());
            let rest = ["Put away"].map(|name| h.get_by_role_and_label(Role::Button, name).rect());
            let row = boxes[0].center().y;
            assert!(boxes.iter().all(|r| (r.center().y - row).abs() < 2.0), "{entry}, {layers}: {boxes:?}");
            assert!(boxes.iter().chain(&rest).all(|r| r.right() < 1280.0 && r.bottom() <= top), "{entry}, {layers}: {boxes:?} {rest:?}");
            assert!(boxes.windows(2).all(|b| b[0].right() < b[1].left()), "{entry}: the choices lie apart: {boxes:?}");
            assert_eq!(h.get_by_role(Role::Canvas).rect().top(), top, "{entry}, {layers}: the canvas keeps its place");
        }
    }
}

/// The bar has the kinds beside each other after their one word in a small window's two rows as well, and all else of the bar; in the
/// large window of a wide screen it is one row.
#[test]
fn the_kinds_are_in_sight_on_two_rows_of_a_small_window_and_one_of_a_wide_one() {
    let mut m = Machine::new();
    m.size = egui::Vec2::new(1600.0, 900.0);
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Terrain");
    for (width, one_row) in [(1600.0, true), (900.0, false)] {
        h.set_size(egui::Vec2::new(width, 900.0));
        h.run_steps(4);
        let top = h.get_by_role(Role::Canvas).rect().top();
        for (entry, kinds) in [("Mountains", ["Usual", "Low", "Hatched", "Fine"]), ("Forests", ["Usual", "Branching", "Slender", "Pine"])] {
            click(&mut h, &format!("{entry} brush, tool"));
            h.run_steps(3);
            assert_eq!(h.get_by_role(Role::Canvas).rect().top(), top, "{width}, {entry}: the canvas keeps its place");
            let mut all: Vec<_> = kinds.iter().map(|kind| h.get_by_role_and_label(Role::RadioButton, &format!("{kind}, kind")).rect()).collect();
            let beside = |a: &egui::Rect, b: &egui::Rect| (a.center().y - b.center().y).abs() < 2.0;
            assert!(all.windows(2).all(|b| beside(&b[0], &b[1])), "{width}, {entry}: the kinds are parted: {all:?}");
            all.push(h.get_by_role_and_label(Role::Button, "Put away").rect());
            assert!(all.iter().all(|r| r.right() <= width && r.bottom() <= top), "{width}, {entry}: {all:?}");
            assert_eq!(beside(&all[0], &all[4]), one_row, "{width}, {entry}: {all:?}");
        }
    }
}

/// Smaller still, where they do not fit beside each other after the name of the layer they go into, the kinds are a list that says which
/// is chosen, opened and chosen from by keyboard; and Properties has them all, moved by the arrows.
#[test]
fn the_kinds_are_a_list_in_the_smallest_window_and_all_in_properties() {
    let mut m = Machine::new();
    m.size = egui::Vec2::new(1600.0, 900.0);
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("layer.add", serde_json::json!({ "core": "world.terrain", "name": "Northern mountains" }));
    until_committed(&mut h);
    let into = h.state().session().map().unwrap().layer(fantasymapcraft_doc::CoreKind::WorldTerrain).unwrap().insert_into.0.raw();
    h.state_mut().run("layer.rename", serde_json::json!({ "layer": into, "name": "Woods and hills of the south" }));
    until_committed(&mut h);
    h.set_size(egui::Vec2::new(800.0, 900.0));
    h.run_steps(4);
    tab(&mut h, "Terrain");
    let top = h.get_by_role(Role::Canvas).rect().top();
    click(&mut h, "Forests brush, tool");
    h.run_steps(3);
    h.get_by_label("Kind: Usual").focus();
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(3);
    h.get_by_role_and_label(Role::Button, "Slender").focus();
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(3);
    assert_eq!(h.state().brush(), Some(Brush::SlenderConifers), "{}", said(&h));
    let rest = [h.get_by_label("Kind: Slender").rect(), h.get_by_role_and_label(Role::Button, "Put away").rect()];
    assert!(rest.iter().all(|r| r.right() < 800.0 && r.bottom() <= top), "{rest:?}");
    assert_eq!(h.get_by_role(Role::Canvas).rect().top(), top, "the canvas keeps its place");
    h.get_by_role_and_label(Role::Button, "Properties ›").click();
    h.run_steps(3);
    let radio = |h: &Harness<'_, Editor>, name: &str| h.get_by_role_and_label(Role::RadioButton, &format!("{name}, kind")).rect();
    let all = ["Usual", "Branching", "Slender", "Pine"].map(|name| radio(&h, name));
    assert!(all.iter().all(|r| (r.width() - all[0].width()).abs() < 2.0), "each as wide as the others: {all:?}");
    h.get_by_role_and_label(Role::RadioButton, "Slender, kind").focus();
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    assert_eq!((h.state().brush(), focused_label(&h).as_deref()), (Some(Brush::Pines), Some("Pine, kind")), "{}", said(&h));
}

/// E3.3: the ghosts shown while the pen is down are what pen-up commits when nothing they read
/// changed (no preview runs again at pen-up); the stroke is one undo step.
#[test]
fn pen_up_places_the_ghosts_shown_and_one_undo_takes_them_back() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    land_at_symbol_scale(&mut h);
    tab(&mut h, "Terrain");
    click(&mut h, "Forests brush, tool");
    let path = wave([-30.0, 12.0], [30.0, -12.0], 30, 6.0);
    press_along(&mut h, &path);
    // The pen held still: the throttled preview catches up with every sample.
    h.run_steps(12);
    let shown = h.state().spray_shown().unwrap_or_else(|| panic!("ghosts while the pen is down: {}", said(&h)));
    assert!(!shown.is_empty(), "the ghosts show trees: {}", said(&h));
    assert!(sprayed(h.state().session().map().unwrap()).is_empty(), "nothing is placed while the pen is down");
    let canvas = h.get_by_role(Role::Canvas).accesskit_node().label().unwrap_or_default().to_owned();
    assert!(canvas.contains("to place"), "the canvas says how many the stroke would place: {canvas}");
    assert!(h.state().spray_ghosts_drawn(), "the ghosts are drawn on the canvas, not only listed");

    release_at(&mut h, *path.last().unwrap());
    until_committed(&mut h);
    let placed = sprayed(h.state().session().map().unwrap());
    assert_eq!(placed, listed(&shown), "pen-up places exactly the ghosts shown");
    let record = h.state().spray_records().pop().unwrap();
    assert!(!record.previewed_at_pen_up && record.left_out == 0, "committed with the stamp of the preview shown, every sample in it");
    let msg = said(&h);
    assert!(
        msg.starts_with("Placed ") && msg.contains(&fantasymapcraft_ui_egui::i18n::integer(placed.len() as u64)) && msg.contains("tree"),
        "announced: {msg}"
    );
    assert_eq!(h.get_by_label(&msg).accesskit_node().live(), Live::Polite);

    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert!(sprayed(h.state().session().map().unwrap()).is_empty(), "one undo takes the whole stroke back");
}

/// §3.4: when what the ghosts read changes before pen-up (here an agent locks the terrain layer),
/// the commit is refused with `base_changed`, said as a warning, and nothing is placed.
#[test]
fn a_map_changed_under_the_ghosts_places_nothing_and_says_so() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    land_at_symbol_scale(&mut h);
    tab(&mut h, "Terrain");
    click(&mut h, "Hills brush, tool");
    let path = wave([-50.0, 0.0], [50.0, 0.0], 30, 10.0);
    press_along(&mut h, &path);
    h.run_steps(12);
    assert!(h.state().spray_shown().is_some_and(|s| !s.is_empty()), "ghosts shown: {}", said(&h));
    let before = h.state().session().map().unwrap().semantic_hash();

    h.state_mut().run("layer.set_locked", serde_json::json!({ "core": "world.terrain", "on": true }));
    release_at(&mut h, *path.last().unwrap());
    h.run_steps(1);
    let msg = said(&h);
    assert!(msg.contains("The map changed while you sprayed, so nothing was placed"), "said: {msg}");
    assert_eq!(h.get_by_label(&msg).accesskit_node().live(), Live::Assertive);
    until_committed(&mut h);
    assert!(sprayed(h.state().session().map().unwrap()).is_empty(), "nothing placed");
    assert!(h.state().spray_records().is_empty(), "nothing kept");
    h.state_mut().run("layer.set_locked", serde_json::json!({ "core": "world.terrain", "on": false }));
    until_committed(&mut h);
    assert_eq!(h.state().session().map().unwrap().semantic_hash(), before, "the map is as it was");
}

/// Rule 21: a spray brush taken from the tray by keyboard sprays by keyboard alone (Space at the
/// cursor, the arrows, Space), `]` makes it bigger, and F6 reaches its density, whose change is
/// said.
#[test]
fn a_spray_brush_works_by_keyboard_and_f6_reaches_its_density() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    land_at_symbol_scale(&mut h);
    // Alt+4 enters Terrain with the first tray entry, the Mountains brush, focused; Tab to Hills.
    press(&mut h, Modifiers::ALT, Key::Num4);
    assert!(focused_label(&h).is_some_and(|l| l.starts_with("Mountains brush, tool")), "{:?}", focused_label(&h));
    press(&mut h, Modifiers::NONE, Key::Tab);
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(h.state().brush(), Some(Brush::Hills), "{}", said(&h));
    let canvas_focused = |h: &Harness<'_, Editor>| h.get_all_by_role(Role::Canvas).any(|n| n.accesskit_node().is_focused());
    assert!(canvas_focused(&h), "the canvas has the keyboard");
    let small = h.state().brush_width().unwrap();
    press(&mut h, Modifiers::NONE, Key::CloseBracket);
    assert!(h.state().brush_width().unwrap() > small, "] makes the footprint bigger");

    press(&mut h, Modifiers::NONE, Key::Space);
    for _ in 0..5 {
        press(&mut h, Modifiers::NONE, Key::ArrowRight);
        assert!(canvas_focused(&h), "the arrows keep the keyboard on the canvas");
    }
    press(&mut h, Modifiers::NONE, Key::Space);
    until_committed(&mut h);
    let placed = sprayed(h.state().session().map().unwrap());
    assert!(!placed.is_empty() && placed.iter().all(|(slot, _, _)| slot == "terrain.hill"), "hills only: {placed:?} {}", said(&h));
    assert!(said(&h).starts_with("Placed ") && said(&h).contains("hill"), "{}", said(&h));

    // F6 from the canvas: the tabs, the tray, then the context bar's density: a slider, or its number where the bar is full.
    let is_density = |name: Option<String>| name.is_some_and(|name| name.starts_with("Density"));
    for _ in 0..4 {
        if h.query_by(|n| n.is_focused()).is_some_and(|n| is_density(n.accesskit_node().label())) {
            break;
        }
        press(&mut h, Modifiers::NONE, Key::F6);
    }
    let focused = h.query_by(|n| n.is_focused()).map(|n| (n.accesskit_node().role(), n.accesskit_node().label().unwrap_or_default().to_owned()));
    assert!(focused.as_ref().is_some_and(|(_, name)| name.starts_with("Density")), "{focused:?}");
    let density = h.state().spray_density();
    let slider = focused.is_some_and(|(role, _)| role == Role::Slider);
    press(&mut h, Modifiers::NONE, if slider { Key::ArrowLeft } else { Key::ArrowDown });
    assert!(h.state().spray_density() < density, "an arrow lowers the density");
    assert!(said(&h).starts_with("Density "), "the change is said: {}", said(&h));
}

/// Scatter sprays the symbols chosen in the Symbols sheet (the mix Fill with symbols takes): taken
/// with none chosen, it opens the sheet to choose them; a stroke places only those.
#[test]
fn scatter_sprays_the_symbols_chosen_in_symbols() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    land_at_symbol_scale(&mut h);
    tab(&mut h, "Terrain");
    click(&mut h, "Scatter brush, tool");
    assert!(said(&h).contains("choose symbols in Symbols"), "{}", said(&h));
    crate::fill::click_symbol(&mut h, "Conifer,");
    h.run_steps(2);
    assert_eq!(h.state().fill_slots(), ["tree.conifer"], "{}", said(&h));
    assert_eq!(h.state().brush(), Some(Brush::Scatter), "choosing the mix keeps the brush");
    drag(&mut h, &wave([-40.0, 0.0], [40.0, 0.0], 30, 8.0), |i| i % 3 == 0);
    until_committed(&mut h);
    let placed = sprayed(h.state().session().map().unwrap());
    assert!(!placed.is_empty() && placed.iter().all(|(slot, _, _)| slot == "tree.conifer"), "conifers only: {placed:?} {}", said(&h));
}

/// A mountain stroke of a brush `wide` map units wide (its own width without) let go before the previews caught up with its last points, the
/// very last farther than the footprint's radius from what they showed, which is returned.
fn tail_after_the_previews(h: &mut Harness<'_, Editor>, wide: Option<f64>) -> Vec<fantasymapcraft_ui_egui::canvas::spray::SprayInstance> {
    new_world(h);
    land_at_symbol_scale(h);
    tab(h, "Terrain");
    click(h, "Mountains brush, tool");
    if let Some(wide) = wide {
        crate::type_brush_size(h, wide);
    }
    let path = wave([-60.0, 0.0], [20.0, 0.0], 24, 10.0);
    press_along(h, &path);
    h.run_steps(12);
    // One more point previews at once (the pen was still); the next comes within the throttle's
    // gap and is not previewed; the last comes with the lift, farther than the footprint's radius
    // from the previewed one.
    let r = h.state().brush_width().unwrap() / 2.0;
    let tail = [[20.0 + r / 4.0, 5.0], [20.0 + r / 2.0, -5.0], [20.0 + 2.0 * r, 0.0]];
    for p in &tail[..2] {
        h.event(Event::PointerMoved(h.state().screen_of(*p)));
        h.step();
    }
    let shown = h.state().spray_shown().expect("ghosts while the pen is down");
    let tried = h.state().spray_previews();
    assert!(!shown.is_empty(), "{}", said(h));
    let at = h.state().screen_of(tail[2]);
    h.event(Event::PointerMoved(at));
    h.event(Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.step();
    assert_eq!(h.state().spray_previews(), tried, "no preview ran between the last shown and the lift");
    until_committed(h);
    shown
}

/// Only a limit cuts a drag: one that would place more than a spray takes keeps the part that was shown, and says why and what to do.
#[test]
fn a_drag_past_what_one_spray_places_keeps_the_part_shown_and_says_why() {
    let m = Machine::new();
    let mut h = m.editor();
    let shown = tail_after_the_previews(&mut h, None);
    let placed = sprayed(h.state().session().map().unwrap());
    let record = h.state().spray_records().pop().unwrap();
    assert!(record.left_out > 0 && placed == listed(&shown), "{}", said(&h));
    let msg = said(&h);
    assert!(
        msg.contains("the first part of the drag only")
            && msg.contains(&format!("more than {}", fantasymapcraft_ui_egui::i18n::integer(16384)))
            && msg.ends_with("Drag again along the rest."),
        "{msg}"
    );
}

/// One drag places all it went along: a pen let go before the previews caught up places what the whole stroke gives, its end too, and
/// nothing is said of an end left out.
#[test]
fn a_drag_let_go_before_the_previews_caught_up_is_placed_whole() {
    let m = Machine::new();
    let mut h = m.editor();
    let shown = tail_after_the_previews(&mut h, Some(40.0));
    let placed = sprayed(h.state().session().map().unwrap());
    let record = h.state().spray_records().pop().unwrap();
    assert!(record.left_out == 0 && record.previewed_at_pen_up, "{record:?}");
    let q = fantasymapcraft_base::units::QUANTA_PER_MU as f64;
    let furthest = |of: &[(String, u64, Xform)]| of.iter().map(|(_, _, x)| x.x as f64 / q).fold(f64::NEG_INFINITY, f64::max);
    assert!(furthest(&placed) > furthest(&listed(&shown)) && placed.len() > shown.len(), "the end of the drag has its mountains");
    assert_eq!(said(&h), format!("Placed {} mountains.", fantasymapcraft_ui_egui::i18n::integer(placed.len() as u64)));
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert!(sprayed(h.state().session().map().unwrap()).is_empty(), "in one step");
}

/// A preview's ghosts are drawn by the next frame: a lift before then places that newer preview, which holds the whole stroke, not the
/// one drawn before it, and makes no other.
#[test]
fn a_lift_places_the_newest_preview_drawn_yet_or_not() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    land_at_symbol_scale(&mut h);
    tab(&mut h, "Terrain");
    click(&mut h, "Mountains brush, tool");
    let path = wave([-60.0, 0.0], [20.0, 0.0], 24, 10.0);
    press_along(&mut h, &path);
    h.run_steps(12);
    let drawn = h.state().spray_shown().expect("ghosts while the pen is down");
    assert!(!drawn.is_empty() && h.state().spray_ghosts_drawn(), "{}", said(&h));
    let radius = h.state().brush_width().unwrap() / 2.0;
    // A step shorter than the footprint's radius: previewed in this frame, drawn only in the next.
    let tried = h.state().spray_previews();
    h.event(Event::PointerMoved(h.state().screen_of([20.0 + radius / 4.0, radius / 4.0])));
    h.step();
    assert_eq!(h.state().spray_previews(), tried + 1, "the new sample was previewed");
    assert_eq!(h.state().spray_shown(), Some(drawn.clone()), "its ghosts are not drawn yet");
    h.state_mut().paint_pens(&[Pen::Up(None)]);
    until_committed(&mut h);
    let record = h.state().spray_records().pop().unwrap();
    assert_eq!(sprayed(h.state().session().map().unwrap()), listed(&record.shown), "the preview is what is placed");
    assert!(record.left_out == 0 && record.previewed_at_pen_up && record.shown != drawn, "{record:?}");
    assert_eq!(h.state().spray_previews(), tried + 1, "no other was made");
}

/// The seed is chosen at pen-down: as a stroke grows, the ghosts away from its end stay where they
/// were (only those near the end, which the next samples re-lay, may move).
#[test]
fn ghosts_away_from_a_growing_strokes_end_stay_put() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    land_at_symbol_scale(&mut h);
    tab(&mut h, "Terrain");
    click(&mut h, "Forests brush, tool");
    // This scenario needs a footprint narrower than its path. Previously its four zoom steps
    // implicitly shrank the brush; D213 keeps the size on the map, so set that width explicitly.
    let scale = (h.state().screen_of([1.0, 0.0]) - h.state().screen_of([0.0, 0.0])).length();
    let width = 80.0 / f64::from(scale);
    crate::type_brush_size(&mut h, width);
    let radius = h.state().brush_width().unwrap() / 2.0;
    let path = wave([-80.0, 0.0], [80.0, 0.0], 40, 10.0);
    press_along(&mut h, &path[..21]);
    h.run_steps(12);
    let before = listed(&h.state().spray_shown().unwrap());
    for p in &path[21..] {
        h.event(Event::PointerMoved(h.state().screen_of(*p)));
        h.step();
    }
    h.run_steps(12);
    let after = listed(&h.state().spray_shown().unwrap());
    let end = path[20];
    let q = fantasymapcraft_base::units::QUANTA_PER_MU as f64;
    let far: Vec<_> = before
        .iter()
        .filter(|(_, _, x)| {
            let (dx, dy) = (x.x as f64 / q - end[0], x.y as f64 / q - end[1]);
            dx * dx + dy * dy > (3.0 * radius) * (3.0 * radius)
        })
        .collect();
    assert!(far.len() > 5, "the stroke had ghosts away from its end: {} of {}", far.len(), before.len());
    assert!(far.iter().all(|g| after.contains(g)), "every ghost away from the end stays put");
    assert!(after.len() > before.len(), "the stroke grew");
    press(&mut h, Modifiers::NONE, Key::Escape);
}

/// A preview that fails clears the ghosts, is said once, and is not tried again until its input
/// changes (here the map: the layer locked, then unlocked); pen-up then places what is shown.
#[test]
fn a_failed_preview_clears_the_ghosts_until_its_input_changes() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    land_at_symbol_scale(&mut h);
    tab(&mut h, "Terrain");
    click(&mut h, "Hills brush, tool");
    let path = wave([-50.0, 0.0], [50.0, 0.0], 30, 10.0);
    press_along(&mut h, &path);
    h.run_steps(12);
    assert!(h.state().spray_ghosts_drawn(), "{}", said(&h));
    h.state_mut().run("layer.set_locked", serde_json::json!({ "core": "world.terrain", "on": true }));
    h.run_steps(12);
    let msg = said(&h);
    assert!(msg.contains("cannot be shown") && msg.contains("places nothing"), "said: {msg}");
    assert!(h.state().spray_shown().is_none() && !h.state().spray_ghosts_drawn(), "the ghosts are cleared");
    let tried = h.state().spray_previews();
    h.run_steps(30);
    assert_eq!(h.state().spray_previews(), tried, "not tried again while nothing changed");
    h.state_mut().run("layer.set_locked", serde_json::json!({ "core": "world.terrain", "on": false }));
    h.run_steps(12);
    assert!(h.state().spray_previews() > tried && h.state().spray_ghosts_drawn(), "tried again once the map changed: {}", said(&h));
    let shown = listed(&h.state().spray_shown().unwrap());
    release_at(&mut h, *path.last().unwrap());
    until_committed(&mut h);
    assert_eq!(sprayed(h.state().session().map().unwrap()), shown);
}

/// A stroke keeps at most the samples one `scatter.spray` takes, its drawn path too, and says
/// that it grows no further.
#[test]
fn a_stroke_stops_at_the_samples_one_spray_takes() {
    let max = fantasymapcraft_tools::scatter::MAX_SAMPLES;
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    land_at_symbol_scale(&mut h);
    tab(&mut h, "Terrain");
    click(&mut h, "Hills brush, tool");
    press_along(&mut h, &[[0.0, 0.0], [10.0, 0.0]]);
    // Past the limit in one frame (more samples than the harness sends in many): the stroke
    // stops at it, its drawn path too, and says why.
    let still = Pen::Move([10.0, 0.0]);
    h.state_mut().paint_pens(&vec![still; max + 100]);
    assert!(said(&h).contains("grows no further"), "said: {}", said(&h));
    h.state_mut().paint_pens(&[Pen::Move([12.0, 0.0])]);
    let (samples, path) = h.state().spray_samples().unwrap();
    assert!(samples == max && path == max, "{samples} samples, {path} path points, of {max}");
    press(&mut h, Modifiers::NONE, Key::Escape);
}

/// #653: a still press previews its disc, commits it once and survives a saved bundle.
fn check_click_circle(name: &str) {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("land.fill_polygon", serde_json::json!({"rings": [[[-10000,-10000],[10000,-10000],[10000,10000],[-10000,10000]]]}));
    until_committed(&mut h);
    tab(&mut h, "Terrain");
    click(&mut h, &format!("{name} brush, tool"));
    if name == "Scatter" {
        crate::fill::click_symbol(&mut h, "Conifer,");
        // The bar takes a second row for the mix and the Colour menu: the canvas settles below it.
        h.run_steps(4);
    }
    let before = h.state().session().map().unwrap().semantic_hash();
    let radius = h.state().brush_width().unwrap() / 2.0;
    press_along(&mut h, &[[0.0, 0.0]]);
    h.run_steps(12);
    let shown = h.state().spray_shown().unwrap_or_else(|| panic!("{name} click ghosts: {}", said(&h)));
    assert!(!shown.is_empty() && h.state().spray_ghosts_drawn(), "{name}: {}", said(&h));
    assert!(
        shown.iter().all(|i| {
            let (x, y) = i.xform.point().to_mu();
            x.0 * x.0 + y.0 * y.0 <= radius * radius
        }),
        "inside the circle {radius}: {:?}",
        shown.iter().map(|i| i.xform.point().to_mu()).map(|(x, y)| (x.0, y.0)).collect::<Vec<_>>()
    );
    let previews = h.state().spray_previews();
    h.run_steps(12);
    assert_eq!(h.state().spray_previews(), previews, "holding still does not spray again");
    release_at(&mut h, [0.0, 0.0]);
    until_committed(&mut h);
    let placed = sprayed(h.state().session().map().unwrap());
    assert_eq!(placed, listed(&shown));
    assert_eq!(h.state().spray_records().len(), 1);
    m.answers.push("spray-click.fmap");
    press(&mut h, CMD | Modifiers::SHIFT, Key::S);
    crate::written(&mut h);
    let bytes = crate::read(&m.fs, "spray-click.fmap").unwrap();
    let reopened = fantasymapcraft_engine::Session::from_bundle(&bytes, None, &fantasymapcraft_format::BundleLimits::default()).unwrap();
    assert_eq!(sprayed(reopened.map().unwrap()), placed);
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_eq!(h.state().session().map().unwrap().semantic_hash(), before);
}

#[test]
fn a_click_sprays_mountains() {
    check_click_circle("Mountains");
}
#[test]
fn a_click_sprays_hills() {
    check_click_circle("Hills");
}
#[test]
fn a_click_sprays_forests() {
    check_click_circle("Forests");
}
#[test]
fn a_click_sprays_scatter() {
    check_click_circle("Scatter");
}

/// #784: a click's trees never vanish between pen-up and the tiles drawn with them. Their ghosts
/// are drawn on while the tiles are on their way (held back here), go once the tiles on screen
/// show the placed trees, and go at once on an undo.
#[test]
fn a_placed_spray_shows_until_its_tiles_do() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("land.fill_polygon", serde_json::json!({"rings": [[[-10000,-10000],[10000,-10000],[10000,10000],[-10000,10000]]]}));
    until_committed(&mut h);
    tab(&mut h, "Terrain");
    click(&mut h, "Forests brush, tool");
    crate::until_drawn(&mut h);
    let apart = h.state().brush_width().unwrap() * 2.0;
    for undo in [false, true] {
        if undo {
            // Steps to redo before the spray (the first pass's two clicks): its commit clears
            // them, and an undo of the spray still takes the ghosts at once.
            for _ in 0..2 {
                press(&mut h, CMD, Key::Z);
                until_committed(&mut h);
            }
            crate::until_drawn(&mut h);
            assert!(sprayed(h.state().session().map().unwrap()).is_empty(), "the first spray undone");
        }
        press_along(&mut h, &[[0.0, 0.0]]);
        h.run_steps(12);
        assert!(h.state().spray_ghosts_drawn(), "ghosts under the pen: {}", said(&h));
        h.state_mut().hold_canvas_tiles(true);
        release_at(&mut h, [0.0, 0.0]);
        until_committed(&mut h);
        assert!(!sprayed(h.state().session().map().unwrap()).is_empty(), "placed");
        h.run_steps(6);
        assert!(h.state().spray_lifted(), "the trees are drawn while their tiles are on their way");
        if undo {
            press(&mut h, CMD, Key::Z);
            h.run_steps(2);
            assert!(!h.state().spray_lifted(), "an undo takes the ghosts at once");
            h.state_mut().hold_canvas_tiles(false);
            crate::until_drawn(&mut h);
        } else {
            // A second click while the first's tiles are on their way keeps the first's ghosts.
            press_along(&mut h, &[[apart, 0.0]]);
            h.run_steps(12);
            assert!(h.state().spray_lifted() && h.state().spray_ghosts_drawn(), "the first click's trees stay drawn under the second's");
            release_at(&mut h, [apart, 0.0]);
            until_committed(&mut h);
            h.state_mut().hold_canvas_tiles(false);
            crate::until_drawn(&mut h);
            h.run_steps(2);
            assert!(!h.state().spray_lifted(), "the ghosts go once the tiles show the trees");
        }
    }
}

#[test]
fn a_click_at_sea_places_nothing_and_says_why() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    land_at_symbol_scale(&mut h);
    tab(&mut h, "Terrain");
    click(&mut h, "Mountains brush, tool");
    h.state_mut().paint_pens(&[Pen::Down([500.0, 500.0]), Pen::Up(None)]);
    until_committed(&mut h);
    assert!(sprayed(h.state().session().map().unwrap()).is_empty());
    assert!(said(&h).contains("off land"), "{}", said(&h));
}

#[test]
fn a_keyboard_click_and_small_pointer_movements_spray_a_disc() {
    for movement in 0..=5 {
        let m = Machine::new();
        let mut h = m.editor();
        new_world(&mut h);
        land_at_symbol_scale(&mut h);
        tab(&mut h, "Terrain");
        click(&mut h, "Hills brush, tool");
        if movement == 0 {
            press(&mut h, Modifiers::NONE, Key::Space);
            h.run_steps(12);
            press(&mut h, Modifiers::NONE, Key::Space);
        } else {
            let origin = h.state().screen_of([0.0, 0.0]);
            let unit = h.state().screen_of([1.0, 0.0]);
            let end = [f64::from(movement) / f64::from(unit.x - origin.x), 0.0];
            press_along(&mut h, &[[0.0, 0.0], end]);
            h.run_steps(12);
            release_at(&mut h, end);
        }
        until_committed(&mut h);
        assert!(!sprayed(h.state().session().map().unwrap()).is_empty(), "movement {movement}: {}", said(&h));
    }
}
