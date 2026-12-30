//! The Layers panel (R5 V3e; 03b §13, the V3 brief's C12): the layer tree by keyboard and by
//! pointer, each change one registered command, said in the live region. Its layer section and
//! Group (R5 V3f, C13): opacity, the adapt chip, Ctrl G.

use egui::accesskit::{Role, Toggled};
use egui::{Event, Key, Modifiers, PointerButton, Pos2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use fantasymapcraft_doc::{CoreKind, Map, Payload};
use fantasymapcraft_ui_egui::Editor;

use crate::{
    CMD, Machine, click, click_map, fill_triangle_by_clicks, focused_label, new_world, place_at, place_in, press, said, selected, tab, tab_to, until_committed,
    until_drawn, until_index, until_settled, written,
};

const CMD_SHIFT: Modifiers = Modifiers { shift: true, ..CMD };

fn map(h: &Harness<'_, Editor>) -> Map {
    h.state().session().map().unwrap().clone()
}

/// The names of Terrain's user layers and groups, bottom to top.
fn terrain_nodes(h: &Harness<'_, Editor>) -> Vec<String> {
    map(h).layer(CoreKind::WorldTerrain).unwrap().nodes.iter().map(|n| n.name.clone()).collect()
}

/// Presses Shift Tab until the control whose name starts with `prefix` has the keyboard.
fn back_to(h: &mut Harness<'_, Editor>, prefix: &str) {
    for _ in 0..80 {
        if focused_label(h).is_some_and(|l| l.starts_with(prefix)) {
            return;
        }
        press(h, Modifiers::SHIFT, Key::Tab);
    }
    panic!("Shift Tab never reached {prefix}: {:?}", focused_label(h));
}

/// Moves the tree's keyboard with Down (then Up) until the row whose name starts with `prefix` has it.
fn arrow_to(h: &mut Harness<'_, Editor>, prefix: &str) {
    for key in [Key::ArrowDown, Key::ArrowUp] {
        for _ in 0..40 {
            if focused_label(h).is_some_and(|l| l.starts_with(prefix)) {
                return;
            }
            press(h, Modifiers::NONE, key);
        }
    }
    panic!("the arrows never reached {prefix}: {:?}", focused_label(h));
}

/// Opens Layers by its button at the right end of the context bar by keyboard: F6 to the tabs, Shift Tab back to the
/// button, Enter.
fn open_by_keyboard(h: &mut Harness<'_, Editor>) {
    for _ in 0..6 {
        if focused_label(h).is_some_and(|l| l.contains(", layer ")) {
            break;
        }
        press(h, Modifiers::NONE, Key::F6);
    }
    back_to(h, "Layers ›");
    press(h, Modifiers::NONE, Key::Enter);
}

fn row<'a>(h: &'a Harness<'_, Editor>, prefix: &str) -> egui_kittest::Node<'a> {
    h.get_all_by_role(Role::TreeItem).find(|n| n.accesskit_node().label().unwrap_or_default().starts_with(prefix)).unwrap_or_else(|| panic!("no row {prefix}"))
}

/// Points at the row whose name starts with `prefix`, then clicks it.
fn click_row(h: &mut Harness<'_, Editor>, prefix: &str) {
    row(h, prefix).hover();
    h.step();
    row(h, prefix).click();
    h.run_steps(2);
}

fn type_text(h: &mut Harness<'_, Editor>, text: &str) {
    h.event(Event::Text(text.into()));
    h.run_steps(2);
}

/// E1.4 (rename half), rule 21: the sheet opens and works by keyboard alone with egui's focus on
/// the rows: "+ Layer" adds a layer and renames it in place, F2 renames (Escape puts the name
/// back), Ctrl Shift ↓ ↑ move it among its siblings, the eye and the lock are the row's next Tab
/// stops; each is one command, said in the live region, and a locked layer refuses a rename.
#[test]
fn rename_eye_lock_and_reorder_run_from_the_sheet_by_keyboard() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    open_by_keyboard(&mut h);
    assert!(focused_label(&h).is_some_and(|l| l.contains(", main layer, ")), "the sheet gives a row the keyboard: {:?}", focused_label(&h));
    arrow_to(&mut h, "Terrain, main layer");
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    assert_eq!(row(&h, "Terrain, main layer").accesskit_node().data().is_expanded(), Some(true), "Right opens the row");
    press(&mut h, Modifiers::NONE, Key::ArrowDown);
    assert!(focused_label(&h).is_some_and(|l| l.starts_with("Terrain, layer, ")), "{:?}", focused_label(&h));

    // The row's eye and lock, then "+ Layer in Terrain": a new layer, its name typed in place.
    crate::tab_to(&mut h, "+ Layer in Terrain");
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(focused_label(&h).is_some_and(|l| l.starts_with("Name of “New layer")), "{:?}", focused_label(&h));
    type_text(&mut h, "Woods");
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert_eq!(terrain_nodes(&h), ["Terrain", "Woods"], "added on top and named: {}", said(&h));
    assert_eq!(said(&h), "Renamed the layer “New layer” to “Woods”.");
    assert!(focused_label(&h).is_some_and(|l| l.starts_with("Woods, layer, ")), "the row has the keyboard again: {:?}", focused_label(&h));

    // F2, then Escape puts the name back; F2 again and Enter renames.
    press(&mut h, Modifiers::NONE, Key::F2);
    type_text(&mut h, "Old wood");
    press(&mut h, Modifiers::NONE, Key::Escape);
    until_committed(&mut h);
    assert_eq!(terrain_nodes(&h), ["Terrain", "Woods"], "Escape renames nothing");
    assert!(focused_label(&h).is_some_and(|l| l.starts_with("Woods, layer, ")), "{:?}", focused_label(&h));
    press(&mut h, Modifiers::NONE, Key::F2);
    type_text(&mut h, "Mirewood");
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert_eq!(terrain_nodes(&h), ["Terrain", "Mirewood"], "{}", said(&h));
    let live = h.get_by_label("Renamed the layer “Woods” to “Mirewood”.");
    assert_eq!(live.accesskit_node().live(), egui::accesskit::Live::Polite, "said in the live region");

    // Ctrl Shift ↓ and ↑ move it, the keyboard staying on it; past the top nothing moves.
    press(&mut h, CMD_SHIFT, Key::ArrowDown);
    until_committed(&mut h);
    assert_eq!(terrain_nodes(&h), ["Mirewood", "Terrain"], "{}", said(&h));
    assert_eq!(said(&h), "Moved “Mirewood” below “First layer”.");
    assert!(focused_label(&h).is_some_and(|l| l.starts_with("Mirewood, layer, ")), "{:?}", focused_label(&h));
    press(&mut h, CMD_SHIFT, Key::ArrowUp);
    until_committed(&mut h);
    assert_eq!(terrain_nodes(&h), ["Terrain", "Mirewood"], "{}", said(&h));
    press(&mut h, CMD_SHIFT, Key::ArrowUp);
    until_committed(&mut h);
    assert_eq!(terrain_nodes(&h), ["Terrain", "Mirewood"], "at the top already");
    assert!(said(&h).contains("top already"), "{}", said(&h));

    // The eye and the lock: the row's next Tab stops, switches named by what they switch.
    press(&mut h, Modifiers::NONE, Key::Tab);
    assert!(focused_label(&h).is_some_and(|l| l.starts_with("Visible, Mirewood")), "{:?}", focused_label(&h));
    press(&mut h, Modifiers::NONE, Key::Space);
    until_committed(&mut h);
    let node = |h: &Harness<'_, Editor>| map(h).layer(CoreKind::WorldTerrain).unwrap().nodes.iter().find(|n| n.name == "Mirewood").cloned().unwrap();
    assert!(!node(&h).visible, "the eye hides it: {}", said(&h));
    assert_eq!(said(&h), "Hid “Mirewood”.");
    assert_eq!(h.get_by_label("Visible, Mirewood").accesskit_node().toggled(), Some(Toggled::False));
    assert!(row(&h, "Mirewood, layer, ").accesskit_node().label().unwrap_or_default().contains("hidden"));
    press(&mut h, Modifiers::NONE, Key::Tab);
    press(&mut h, Modifiers::NONE, Key::Space);
    until_committed(&mut h);
    assert!(node(&h).locked, "the lock locks it: {}", said(&h));
    assert_eq!(said(&h), "Locked “Mirewood”.");

    // F2 on the row's lock is the row's (not Properties'), and a locked layer refuses a rename.
    press(&mut h, Modifiers::NONE, Key::F2);
    assert_eq!(said(&h), "“Mirewood” is locked, so it cannot be renamed: unlock it first.");
    assert!(h.query_by_role(Role::Tree).is_some(), "the sheet stays: F2 did not open Properties");
    back_to(&mut h, "Mirewood, layer, ");
    press(&mut h, Modifiers::NONE, Key::F2);
    assert!(said(&h).contains("is locked"), "{}", said(&h));
    assert!(focused_label(&h).is_some_and(|l| l.starts_with("Mirewood, layer, ")), "no field opens: {:?}", focused_label(&h));

    // Delete on a row is the row's, not the map selection's: the layer new content goes into is
    // refused, said; a new, empty layer goes.
    arrow_to(&mut h, "First layer, layer, ");
    press(&mut h, Modifiers::NONE, Key::Delete);
    until_committed(&mut h);
    assert_eq!(terrain_nodes(&h), ["Terrain", "Mirewood"], "{}", said(&h));
    assert_eq!(said(&h), "“First layer” is the layer Terrain began with, so it cannot be deleted.");
    crate::tab_to(&mut h, "+ Layer in Terrain");
    press(&mut h, Modifiers::NONE, Key::Enter);
    press(&mut h, Modifiers::NONE, Key::Escape);
    until_committed(&mut h);
    assert_eq!(terrain_nodes(&h), ["Terrain", "Mirewood", "New layer"]);
    assert!(focused_label(&h).is_some_and(|l| l.starts_with("New layer, layer, ")), "{:?}", focused_label(&h));
    press(&mut h, Modifiers::NONE, Key::Delete);
    until_committed(&mut h);
    assert_eq!(terrain_nodes(&h), ["Terrain", "Mirewood"], "{}", said(&h));
    assert_eq!(said(&h), "Deleted “New layer”. What you make on Terrain goes into “First layer” again.");
    assert!(focused_label(&h).is_some_and(|l| l.contains(", main layer, ")), "the keyboard goes to the row above: {:?}", focused_label(&h));
}

/// C11, R8: a row dragged onto the lower half of a sibling goes below it, by one `layer.reorder`
/// at the release (nothing moves while it is dragged), so one undo puts it back.
#[test]
fn dragging_a_row_reorders_it_among_its_siblings_in_one_undo_step() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    for name in ["Ruins", "Woods"] {
        h.state_mut().run("layer.add", serde_json::json!({"core": "world.terrain", "name": name}));
    }
    until_committed(&mut h);
    assert_eq!(terrain_nodes(&h), ["Terrain", "Ruins", "Woods"]);
    tab(&mut h, "Terrain");
    click(&mut h, "Layers ›");
    let steps = h.state().session().history().undo_steps().count();
    drag_row(&mut h, "Woods, layer, ", "First layer, layer, ", false, |h| {
        assert!(h.state().pending().is_empty(), "nothing is sent while the row is dragged");
        assert_eq!(terrain_nodes(h), ["Terrain", "Ruins", "Woods"]);
    });
    assert_eq!(terrain_nodes(&h), ["Woods", "Terrain", "Ruins"], "below the row it was dropped on: {}", said(&h));
    assert_eq!(said(&h), "Moved “Woods” below “First layer”.");
    assert_eq!(h.state().session().history().undo_steps().count(), steps + 1, "one undo step");
    h.state_mut().undo();
    until_committed(&mut h);
    assert_eq!(terrain_nodes(&h), ["Terrain", "Ruins", "Woods"], "one undo puts it back");

    // A drop on the upper half of the row under it leaves it where it is: nothing sent or said.
    let before = said(&h);
    let steps = h.state().session().history().undo_steps().count();
    drag_row(&mut h, "Woods, layer, ", "Ruins, layer, ", true, |_| {});
    assert_eq!(terrain_nodes(&h), ["Terrain", "Ruins", "Woods"]);
    assert_eq!(h.state().session().history().undo_steps().count(), steps, "no step");
    assert_eq!(said(&h), before, "and no move is said");
}

/// Drags the row starting `from` onto the upper (`upper`) or lower half of the row starting `onto`,
/// running `during` before the release.
pub(crate) fn drag_row(h: &mut Harness<'_, Editor>, from: &str, onto: &str, upper: bool, during: impl Fn(&Harness<'_, Editor>)) {
    let (from, onto) = (row(h, from).rect().center(), row(h, onto).rect());
    let to = Pos2::new(onto.center().x, if upper { onto.top() + 3.0 } else { onto.bottom() - 3.0 });
    h.event(Event::PointerMoved(from));
    h.step();
    h.event(Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    for k in 1..=6 {
        h.event(Event::PointerMoved(from + (to - from) * (k as f32 / 6.0)));
        h.step();
    }
    during(h);
    h.event(Event::PointerButton { pos: to, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.run_steps(2);
    until_committed(h);
}

/// C12's bound: a user layer of more objects than the sheet lists shows its topmost ones and says
/// how many more there are, the listed and the more making up the layer as its row and its tab count
/// it, a fill's tombstone (a deleted tree) in none of them; End takes the keyboard to the last row
/// and scrolls it into view (rule 21).
#[test]
fn a_long_layer_lists_its_first_objects_and_says_how_many_more() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    crate::small_symbol_scene(&mut h);
    let placed = 205;
    for i in 0..placed {
        h.state_mut().run("symbol.place", serde_json::json!({"slot":"terrain.mountain","x": f64::from(i % 15) * 40.0,"y": f64::from(i / 15) * 40.0}));
    }
    until_committed(&mut h);
    let ids: Vec<u64> = map(&h).layer(CoreKind::WorldTerrain).unwrap().nodes.iter().flat_map(|n| n.objects()).map(|o| o.raw()).collect();
    assert_eq!(ids.len(), placed as usize);
    // A fill below them, one of its trees deleted: a tombstone in the layer.
    crate::ground(&mut h);
    let ring = serde_json::json!([[[-300.0, -300.0], [-240.0, -300.0], [-240.0, -240.0], [-300.0, -240.0]]]);
    h.state_mut()
        .run("scatter.fill", serde_json::json!({"polygon": ring, "mix": [{"slot":"terrain.mountain"}], "spacing": 12, "keep_on_land": true, "seed": 3}));
    until_committed(&mut h);
    let tree = map(&h).layer(CoreKind::WorldTerrain).unwrap().nodes.iter().flat_map(|n| n.objects()).map(|o| o.raw()).find(|o| {
        !ids.contains(o) && {
            let m = map(&h);
            matches!(m.object(fantasymapcraft_base::ObjectId::from_raw(*o).unwrap()).unwrap().payload(), fantasymapcraft_doc::Payload::Instance { .. })
        }
    });
    h.state_mut().run("object.delete", serde_json::json!({"ids": [tree.expect("the fill placed trees")]}));
    // The bottom one and the top one named, to tell them apart.
    for (id, name) in [(ids[0], "Bottom Fell"), (ids[ids.len() - 1], "Top Fell")] {
        h.state_mut().run("object.rename", serde_json::json!({"id": id, "name": name}));
    }
    until_committed(&mut h);
    let m2 = map(&h);
    let layer: Vec<_> = m2.layer(CoreKind::WorldTerrain).unwrap().nodes.iter().flat_map(|n| n.objects()).filter_map(|o| m2.object(*o)).collect();
    let live = layer.iter().filter(|o| !fantasymapcraft_tools::object::is_tombstone(o) && fantasymapcraft_tools::object::fill_owner(&m2, o).is_none()).count();
    assert!(live < layer.len(), "the layer holds a tombstone");
    tab(&mut h, "Terrain");
    click(&mut h, "Layers ›");
    click_row(&mut h, "Terrain, layer, ");
    let objects: Vec<String> = h
        .get_all_by_role(Role::TreeItem)
        .filter(|n| n.accesskit_node().level() == Some(3))
        .map(|n| n.accesskit_node().label().unwrap_or_default().to_owned())
        .collect();
    let more: Vec<&String> = objects.iter().filter(|l| l.starts_with("and ")).collect();
    let listed = objects.len() - more.len();
    assert_eq!(more.len(), 1, "one line says how many more: {more:?}");
    let n: usize = more[0].trim_start_matches("and ").split(' ').next().and_then(|n| n.parse().ok()).unwrap_or(0);
    assert!(n > 0 && listed > 0, "{listed} listed, {n} more");
    assert_eq!(listed + n, live, "the listed and the more make up the layer");
    let counted = format!(", {live} objects,");
    assert!(row(&h, "Terrain, layer, ").accesskit_node().label().unwrap_or_default().contains(&counted), "the row counts the same");
    let tab = h.get_by_label_contains("Terrain, layer ").accesskit_node().label().unwrap_or_default().to_owned();
    assert_eq!(tab.split(", ").nth(2), Some(format!("{live} objects").as_str()), "so does the tab: {tab}");
    let named = |name: &str| objects.iter().any(|l| l.starts_with(name));
    assert!(named("Top Fell") && !named("Bottom Fell"), "the topmost are listed, the bottom ones counted");

    press(&mut h, Modifiers::NONE, Key::End);
    assert!(focused_label(&h).is_some_and(|l| l.starts_with("Paper, main layer")), "End goes to the last row: {:?}", focused_label(&h));
    let last = row(&h, "Paper, main layer");
    let (at, window) = (last.rect(), h.ctx.content_rect());
    assert!(window.contains_rect(at), "and it is scrolled into view: {at:?} in {window:?}");
}

/// D159, D21: a click on an object's row selects it and enters its main layer, said.
#[test]
fn a_click_on_an_object_row_selects_it_and_enters_its_layer() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let kell = place_at(&mut h, 0.0, -500.0, "Kell");
    tab(&mut h, "Paper");
    click(&mut h, "Layers ›");
    arrow_to(&mut h, "Terrain, main layer");
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    press(&mut h, Modifiers::NONE, Key::ArrowDown);
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    assert!(selected(&h).is_empty());
    click_row(&mut h, "Kell, symbol");
    assert_eq!(selected(&h), vec![kell], "{}", said(&h));
    assert_eq!(said(&h), "Selected Kell, symbol. Entered Terrain.");
    assert_eq!(h.get_by_label_contains("Terrain, layer ").accesskit_node().toggled(), Some(Toggled::True), "the Terrain tab is entered");
    assert_eq!(row(&h, "Kell, symbol").accesskit_node().is_selected(), Some(true), "the row says it is selected");

    // A hidden object's row is refused, as its object node is (V2e), and said.
    let layer = map(&h).layer(CoreKind::WorldTerrain).unwrap().nodes[0].id.0.raw();
    h.state_mut().run("layer.set_visible", serde_json::json!({"layer": layer, "on": false}));
    until_committed(&mut h);
    assert!(selected(&h).is_empty(), "hiding its layer prunes it");
    click_row(&mut h, "Kell, symbol");
    assert!(selected(&h).is_empty(), "{}", said(&h));
    assert_eq!(said(&h), "Kell, symbol is hidden, so it is not selected.");
}

/// Should-fixes 1 and 2 of the review: a rename left by a click on the map leaves the keyboard on
/// the map, so the next Delete deletes what the click selected, not the new layer; Delete on an
/// object's row deletes that object alone and keeps the map's selection, also when refused.
#[test]
fn delete_after_a_rename_and_on_an_object_row_keeps_to_what_the_user_meant() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let ash = place_at(&mut h, -200.0, -500.0, "Ash");
    let birk = place_at(&mut h, 0.0, -500.0, "Birk");
    let cole = place_at(&mut h, 200.0, -500.0, "Cole");
    let dun = place_at(&mut h, 400.0, -500.0, "Dun");
    h.state_mut().run("object.set_locked", serde_json::json!({"ids": [dun.raw()], "locked": true}));
    until_committed(&mut h);
    tab(&mut h, "Terrain");
    click(&mut h, "Layers ›");
    until_index(&mut h);

    // "+ Layer", a name typed, then a click on the map: the rename commits, the map keeps the
    // keyboard, and Delete is the map's (nothing selected), not the new layer's.
    click(&mut h, "+ Layer in Terrain");
    type_text(&mut h, "Woods");
    click_map(&mut h, [-200.0, -650.0], Modifiers::NONE);
    until_committed(&mut h);
    h.run_steps(3);
    assert_eq!(terrain_nodes(&h), ["Terrain", "Woods"], "{}", said(&h));
    assert!(crate::canvas_focused(&h), "the keyboard stays where the click put it: {:?}", focused_label(&h));
    press(&mut h, Modifiers::NONE, Key::Delete);
    until_committed(&mut h);
    assert_eq!(terrain_nodes(&h), ["Terrain", "Woods"], "Delete leaves the layer: {}", said(&h));
    assert!(map(&h).object(ash).is_some());

    // Birk and Cole selected on the map; Delete on Dun's row (locked) is refused, on Cole's row
    // deletes Cole alone; Birk stays selected throughout.
    until_index(&mut h);
    click_map(&mut h, [0.0, -500.0], Modifiers::NONE);
    click_map(&mut h, [200.0, -500.0], Modifiers::SHIFT);
    assert_eq!(selected(&h), vec![birk, cole]);
    click_row(&mut h, "First layer, layer, ");
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    arrow_to(&mut h, "Dun, symbol");
    press(&mut h, Modifiers::NONE, Key::Delete);
    until_committed(&mut h);
    assert!(map(&h).object(dun).is_some(), "a locked object is not deleted: {}", said(&h));
    assert_eq!(selected(&h), vec![birk, cole], "and the selection is as it was");
    arrow_to(&mut h, "Cole, symbol");
    press(&mut h, Modifiers::NONE, Key::Delete);
    until_committed(&mut h);
    assert!(map(&h).object(cole).is_none(), "{}", said(&h));
    assert_eq!(said(&h), "Deleted “Cole, symbol”.");
    assert_eq!(selected(&h), vec![birk], "Birk stays selected");
    assert!(map(&h).object(birk).is_some());
    assert!(focused_label(&h).is_some_and(|l| l.starts_with("Dun, symbol")), "the row above takes the keyboard: {:?}", focused_label(&h));
}

/// D21: with "Switch layer when I select something" off, selecting an object on another layer, on
/// the map or by its row, leaves the tab where it is.
#[test]
fn with_switch_on_select_off_the_tab_stays_where_it_is() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let kell = place_at(&mut h, 0.0, -500.0, "Kell");
    tab(&mut h, "Paper");
    click(&mut h, "Layers ›");
    let switch = h.get_by_label("Switch layer when I select something");
    assert_eq!(switch.accesskit_node().toggled(), Some(Toggled::True), "on to begin with");
    click(&mut h, "Switch layer when I select something");
    assert_eq!(h.get_by_label("Switch layer when I select something").accesskit_node().toggled(), Some(Toggled::False));
    back_to(&mut h, "Paper, main layer");
    let paper = |h: &Harness<'_, Editor>| h.get_by_label_contains("Paper, layer ").accesskit_node().toggled() == Some(Toggled::True);

    // Kell's row shown: Terrain and its layer opened by keyboard.
    arrow_to(&mut h, "Terrain, main layer");
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    press(&mut h, Modifiers::NONE, Key::ArrowDown);
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    until_index(&mut h);
    click_map(&mut h, [0.0, -500.0], Modifiers::NONE);
    assert_eq!(selected(&h), vec![kell], "{}", said(&h));
    assert!(paper(&h), "the tab stays on Paper: {}", said(&h));
    assert_eq!(said(&h), "Selected Kell, symbol.");

    press(&mut h, Modifiers::NONE, Key::Escape);
    assert!(selected(&h).is_empty(), "{}", said(&h));
    click_row(&mut h, "Kell, symbol");
    assert_eq!(selected(&h), vec![kell]);
    assert!(paper(&h), "nor does a click on its row: {}", said(&h));
    assert_eq!(said(&h), "Selected Kell, symbol.");
}

fn steps(h: &Harness<'_, Editor>) -> usize {
    h.state().session().history().undo_steps().count()
}

/// The groups in core layer `kind`, each with the objects of the layers inside it.
fn groups(h: &Harness<'_, Editor>, kind: CoreKind) -> Vec<Vec<fantasymapcraft_base::ObjectId>> {
    let core = map(h).layer(kind).unwrap().clone();
    let group = |n: &fantasymapcraft_doc::LayerNode| matches!(n.kind, fantasymapcraft_doc::NodeKind::Group);
    core.nodes.iter().filter(|g| group(g)).map(|g| core.nodes.iter().filter(|n| n.parent == Some(g.id)).flat_map(|n| n.objects().to_vec()).collect()).collect()
}

/// Says `text` politely, in the status line's live region (rule 21).
fn said_politely(h: &Harness<'_, Editor>) {
    let text = said(h);
    assert_eq!(h.get_by_label(&text).accesskit_node().live(), egui::accesskit::Live::Polite, "{text}");
}

/// E1.3, C13, D54: Ctrl G groups a selection across two core layers into one group in each, by the
/// keyboard from the tree; no object changes main layer, the selection stays, it is one undo step
/// and said. While a text field has the keyboard Ctrl G groups nothing.
#[test]
fn ctrl_g_groups_the_selection_one_group_per_layer_and_keeps_it_selected() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let (pa, pb) = ([-200.0, -400.0], [200.0, -400.0]);
    let a = place_in(&mut h, pa[0], pa[1], "Vey woods", "world.terrain");
    let b = place_in(&mut h, pb[0], pb[1], "Vey", "world.places");
    until_index(&mut h);
    tab(&mut h, "Terrain");
    click_map(&mut h, pa, Modifiers::NONE);
    click_map(&mut h, pb, Modifiers::SHIFT);
    assert_eq!(selected(&h), vec![a, b]);
    click(&mut h, "Layers ›");

    // Typing a layer's name: Ctrl G is the field's, nothing is grouped.
    click(&mut h, "+ Layer in Terrain");
    until_committed(&mut h);
    assert!(focused_label(&h).is_some_and(|l| l.starts_with("Name of “New layer")), "{:?}", focused_label(&h));
    press(&mut h, CMD, Key::G);
    until_committed(&mut h);
    assert!(groups(&h, CoreKind::WorldTerrain).is_empty() && groups(&h, CoreKind::WorldPlaces).is_empty(), "{}", said(&h));
    press(&mut h, Modifiers::NONE, Key::Escape);
    until_committed(&mut h);
    assert!(focused_label(&h).is_some_and(|l| l.starts_with("New layer, layer, ")), "the row has the keyboard: {:?}", focused_label(&h));

    // From the tree's row: one group in each main layer, holding its object; one undo step.
    let before = steps(&h);
    press(&mut h, CMD, Key::G);
    until_committed(&mut h);
    assert_eq!(groups(&h, CoreKind::WorldTerrain), vec![vec![a]], "{}", said(&h));
    assert_eq!(groups(&h, CoreKind::WorldPlaces), vec![vec![b]], "each object stays in its main layer");
    assert_eq!(selected(&h), vec![a, b], "the selection stays");
    assert_eq!(steps(&h), before + 1, "one undo step");
    let text = said(&h);
    assert!(text.starts_with("Grouped") && text.contains("Terrain") && text.contains("Places") && !text.contains("Left out"), "{text}");
    said_politely(&h);
    assert!(row(&h, "Vey woods, group").accesskit_node().label().is_some(), "the new group shows in the tree");
    h.state_mut().undo();
    until_committed(&mut h);
    assert!(groups(&h, CoreKind::WorldTerrain).is_empty() && groups(&h, CoreKind::WorldPlaces).is_empty(), "one undo takes both back");
}

/// Legacy stored names must not make an automatically named Group refuse (#400).
#[test]
fn grouping_legacy_names_uses_a_valid_default_without_renaming_the_object() {
    use fantasymapcraft_base::io::Name;
    use fantasymapcraft_doc::{Bookkeeping, NodeKind};
    use fantasymapcraft_engine::tools::check_name;
    use fantasymapcraft_format::{Build, BundleLimits, bundle};

    for legacy in ["Old\u{0007}town", "Old\u{202e}town", "Old\u{2028}town", "Old\u{2029}town"] {
        let m = Machine::new();
        let mut h = m.editor();
        new_world(&mut h);
        let id = place_at(&mut h, 0.0, -500.0, "Town");
        m.answers.push("placed.fmap");
        press(&mut h, CMD_SHIFT, Key::S);
        written(&mut h);
        let mut bk = Bookkeeping::default();
        let opened = bundle::read(&crate::read(&m.fs, "placed.fmap").unwrap(), &BundleLimits::default(), Build::CURRENT, &mut bk).unwrap();
        // Bypass command admission, as a map saved before the name check could do.
        let mut content = opened.map.object(id).unwrap().content().clone();
        content.name = legacy.to_owned();
        let legacy_map = opened.map.with_object(id, content, &mut bk).unwrap();
        let bytes = bundle::write(&legacy_map, &bk, opened.floors.seq_high_water, &opened.stamp, &BundleLimits::default(), Build::CURRENT).unwrap();
        m.fs.plant("user", &Name::new("legacy.fmap").unwrap(), &bytes);
        // This test checks command admission, not font coverage of legacy separators.
        h.ctx.set_missing_glyph_policy(egui::epaint::text::MissingGlyphPolicy::Tofu);
        h.state_mut().open_path("legacy.fmap");
        h.run_steps(40);
        until_index(&mut h);
        tab(&mut h, "Terrain");
        click_map(&mut h, [0.0, -500.0], Modifiers::NONE);
        assert_eq!(selected(&h), vec![id]);
        let before = steps(&h);
        press(&mut h, CMD, Key::G);
        until_committed(&mut h);
        assert_eq!(groups(&h, CoreKind::WorldTerrain), vec![vec![id]], "{}", said(&h));
        let now = map(&h);
        let core = now.layer(CoreKind::WorldTerrain).unwrap();
        let group = core.nodes.iter().find(|n| matches!(n.kind, NodeKind::Group)).unwrap();
        assert!(check_name("name", &group.name, true, fantasymapcraft_doc::layer::MAX_NAME).is_ok());
        assert_eq!(now.object(id).unwrap().name(), legacy);
        assert_eq!(steps(&h), before + 1);
        h.state_mut().undo();
        until_committed(&mut h);
        assert!(groups(&h, CoreKind::WorldTerrain).is_empty());
        assert_eq!(map(&h).object(id).unwrap().name(), legacy);
    }
}

/// C13: what `layer.group` refuses (painted land) is left out of a Group, named and said; the rest
/// is grouped, and the selection keeps both.
#[test]
fn grouping_a_selection_with_land_leaves_the_land_out_and_says_so() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    crate::ground(&mut h);
    let kell = place_at(&mut h, 0.0, -500.0, "Kell");
    let land: Vec<_> = map(&h).layer(CoreKind::WorldLand).unwrap().nodes.iter().flat_map(|n| n.objects().to_vec()).collect();
    until_index(&mut h);
    tab(&mut h, "Terrain");
    click_map(&mut h, [0.0, -500.0], Modifiers::NONE);
    tab(&mut h, "Land");
    click_map(&mut h, [400.0, 400.0], Modifiers::SHIFT);
    tab(&mut h, "Terrain");
    let picked = selected(&h);
    assert!(picked.contains(&kell) && picked.iter().any(|o| land.contains(o)), "Kell and the land: {picked:?} {}", said(&h));
    press(&mut h, CMD, Key::G);
    until_committed(&mut h);
    assert_eq!(groups(&h, CoreKind::WorldTerrain), vec![vec![kell]], "{}", said(&h));
    assert!(groups(&h, CoreKind::WorldLand).is_empty(), "the land is not grouped");
    let now: Vec<_> = map(&h).layer(CoreKind::WorldLand).unwrap().nodes.iter().flat_map(|n| n.objects().to_vec()).collect();
    assert_eq!(now, land, "and stays where it was");
    assert_eq!(selected(&h), picked, "the selection keeps both");
    let text = said(&h);
    let (grouped, left) = text.split_once("Left out").unwrap_or_else(|| panic!("the land is named as left out: {text}"));
    assert!(grouped.contains("Kell") && left.contains("painted land"), "{text}");
    said_politely(&h);

    // Only the land selected: nothing is grouped, and it says why. The index of the view the
    // grouping made is built first, so Escape clears the selection rather than stopping its build
    // (the frames before no longer take long enough for it: tiles wait for the land's coast
    // treatment, R5 CO1b B2 step 5a-ii).
    until_index(&mut h);
    let steps_before = steps(&h);
    press(&mut h, Modifiers::NONE, Key::Escape);
    tab(&mut h, "Land");
    click_map(&mut h, [400.0, 400.0], Modifiers::NONE);
    assert!(selected(&h).iter().all(|o| land.contains(o)) && !selected(&h).is_empty(), "{}", said(&h));
    press(&mut h, CMD, Key::G);
    until_committed(&mut h);
    assert_eq!(steps(&h), steps_before, "nothing sent");
    assert!(said(&h).starts_with("Nothing grouped"), "{}", said(&h));
}

/// The value AccessKit gives the control named `label` (a visible label may share its name).
fn value_of(h: &Harness<'_, Editor>, label: &str) -> f64 {
    h.query_all_by_label(label).find_map(|n| n.accesskit_node().numeric_value()).unwrap_or_else(|| panic!("{label} has no value"))
}

fn terrain_opacity(h: &Harness<'_, Editor>) -> u8 {
    let core = map(h).layer(CoreKind::WorldTerrain).unwrap().clone();
    core.node(core.insert_into).unwrap().opacity
}

/// E1.4 (opacity UI), LO1, Q7: a pointer drag of the section's opacity slider sends nothing while
/// it is held and one `layer.set_opacity` at the release, so one undo step; the slider, its typed
/// percent and the context bar's all show the layer's opacity; a percent typed by keyboard is one
/// more step, and each is said.
#[test]
fn an_opacity_drag_is_one_undo_step_and_the_typed_percent_agrees() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Terrain");
    click(&mut h, "Layers ›");
    click_row(&mut h, "Terrain, layer, ");
    let full = terrain_opacity(&h);
    let agree = |h: &Harness<'_, Editor>| {
        let now = f64::from(terrain_opacity(h));
        for control in ["Opacity, Terrain", "Opacity, Terrain in percent", "Opacity of “Terrain”", "Opacity of “Terrain” in percent"] {
            assert_eq!(value_of(h, control), now, "{control} shows the layer's opacity");
        }
    };
    agree(&h);

    // A drag from the middle of the slider leftwards.
    let before = steps(&h);
    let rail = h.get_by_role_and_label(Role::Slider, "Opacity, Terrain").rect();
    let (from, to) = (rail.center(), Pos2::new(rail.left() + rail.width() * 0.3, rail.center().y));
    h.event(Event::PointerMoved(from));
    h.step();
    h.event(Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    for k in 1..=6 {
        h.event(Event::PointerMoved(from + (to - from) * (k as f32 / 6.0)));
        h.step();
        assert!(h.state().pending().is_empty() && terrain_opacity(&h) == full, "nothing is sent while the slider is held");
    }
    assert!(value_of(&h, "Opacity, Terrain") < f64::from(full), "the slider follows the pointer");
    h.event(Event::PointerButton { pos: to, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.run_steps(2);
    until_committed(&mut h);
    let dragged = terrain_opacity(&h);
    assert!(dragged < full && dragged > 0, "{}", said(&h));
    assert_eq!(steps(&h), before + 1, "one undo step");
    assert!(said(&h).starts_with("Opacity of “Terrain”"), "{}", said(&h));
    said_politely(&h);
    agree(&h);

    // Left held on the focused slider steps it like a drag: several steps shown, one sent at the
    // release.
    tab_to(&mut h, "Opacity, Terrain");
    assert_eq!(focused_label(&h).as_deref(), Some("Opacity, Terrain"), "the slider has the keyboard");
    let arrow = |pressed: bool, repeat: bool| Event::Key { key: Key::ArrowLeft, physical_key: None, pressed, repeat, modifiers: Modifiers::NONE };
    h.event(arrow(true, false));
    h.step();
    for _ in 0..4 {
        h.event(arrow(true, true));
        h.step();
        assert!(h.state().pending().is_empty() && terrain_opacity(&h) == dragged, "nothing is sent while the key is held");
    }
    let stepped = value_of(&h, "Opacity, Terrain");
    assert!(stepped < f64::from(dragged) - 1.0, "several steps shown: {stepped}");
    h.event(arrow(false, false));
    h.run_steps(2);
    until_committed(&mut h);
    assert_eq!(f64::from(terrain_opacity(&h)), stepped, "what was shown is sent: {}", said(&h));
    assert_eq!(steps(&h), before + 2, "one step for the held key");
    agree(&h);
    let held = terrain_opacity(&h);

    // The typed percent, by keyboard: Tab from the slider, a number, Enter.
    tab_to(&mut h, "Opacity, Terrain in percent");
    let typed = held / 2;
    type_text(&mut h, &typed.to_string());
    assert_eq!(terrain_opacity(&h), held, "nothing is sent while typing");
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert_eq!(terrain_opacity(&h), typed, "the layer takes what was typed: {}", said(&h));
    assert_eq!(steps(&h), before + 3, "one more step");
    agree(&h);
    h.state_mut().undo();
    until_committed(&mut h);
    assert_eq!(terrain_opacity(&h), held, "one undo takes the typed percent back");
    agree(&h);
}

/// The opacity of user layer `kind`'s layer new content goes into.
fn opacity_in(h: &Harness<'_, Editor>, kind: CoreKind) -> u8 {
    let core = map(h).layer(kind).unwrap().clone();
    core.node(core.insert_into).unwrap().opacity
}

/// Presses `pos` with the primary button and moves the pointer `by` in a few frames, still held.
fn press_and_move(h: &mut Harness<'_, Editor>, pos: Pos2, by: egui::Vec2) {
    h.event(Event::PointerMoved(pos));
    h.step();
    h.event(Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    for k in 1..=4 {
        h.event(Event::PointerMoved(pos + by * (k as f32 / 4.0)));
        h.step();
    }
}

fn release(h: &mut Harness<'_, Editor>) {
    let pos = h.ctx.pointer_latest_pos().unwrap_or_default();
    h.event(Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.run_steps(3);
    until_committed(h);
}

/// Finding 1 of the V3f review: a held opacity belongs to its control and the layer it showed. The
/// context bar's slider dragged while the active core layer changes (Alt 5) sends nothing to either
/// layer; the section's slider dragged while its sheet gives way to History is never sent later,
/// when the sheet or the layer shows again.
#[test]
fn a_held_opacity_stays_with_its_layer_and_is_never_sent_later() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Terrain");
    let (terrain, places) = (opacity_in(&h, CoreKind::WorldTerrain), opacity_in(&h, CoreKind::WorldPlaces));
    let before = steps(&h);
    let unchanged = |h: &Harness<'_, Editor>, what: &str| {
        assert_eq!((opacity_in(h, CoreKind::WorldTerrain), opacity_in(h, CoreKind::WorldPlaces)), (terrain, places), "{what}: {}", said(h));
        assert_eq!(steps(h), before, "{what}: no step");
    };

    // The bar's slider held while Places is entered: the bar now shows Places's layer.
    let rail = h.get_by_role_and_label(Role::Slider, "Opacity of “Terrain”").rect();
    press_and_move(&mut h, rail.center(), egui::vec2(-rail.width() * 0.3, 0.0));
    press(&mut h, Modifiers::ALT, Key::Num5);
    assert!(h.query_by_role_and_label(Role::Slider, "Opacity of “Places”").is_some(), "Places is entered");
    h.event(Event::PointerMoved(rail.left_center()));
    h.run_steps(2);
    release(&mut h);
    unchanged(&h, "a drag across a layer change");
    press(&mut h, Modifiers::ALT, Key::Num4);
    h.run_steps(3);
    until_committed(&mut h);
    unchanged(&h, "back on Terrain");

    // The section's slider held while Ctrl H puts History in the sheet's place.
    click(&mut h, "Layers ›");
    click_row(&mut h, "Terrain, layer, ");
    let rail = h.get_by_role_and_label(Role::Slider, "Opacity, Terrain").rect();
    press_and_move(&mut h, rail.center(), egui::vec2(-rail.width() * 0.3, 0.0));
    press(&mut h, CMD, Key::H);
    assert!(h.query_by_role_and_label(Role::Slider, "Opacity, Terrain").is_none(), "History has the sheet");
    release(&mut h);
    click(&mut h, "Layers ›");
    h.run_steps(3);
    until_committed(&mut h);
    unchanged(&h, "the sheet back");
    assert_eq!(value_of(&h, "Opacity, Terrain"), f64::from(terrain), "and the slider shows the layer's own opacity");
}

/// The fills in Terrain's layer: how many adapt.
fn adapting(h: &Harness<'_, Editor>) -> (usize, usize) {
    let m = map(h);
    let core = m.layer(CoreKind::WorldTerrain).unwrap();
    let mut out = (0, 0);
    for o in core.nodes.iter().flat_map(|n| n.objects()).filter_map(|o| m.object(*o)) {
        if let fantasymapcraft_doc::Payload::FillArea(a) = o.payload() {
            if a.adapts { out.0 += 1 } else { out.1 += 1 }
        }
    }
    out
}

/// The adapt chip's AccessKit node: a switch named by its word.
fn chip(h: &Harness<'_, Editor>) -> Option<(String, Option<Toggled>)> {
    h.query_all_by_role(Role::CheckBox)
        .map(|n| n.accesskit_node())
        .find(|n| n.label().is_some_and(|l| l.contains(", the fills in ")))
        .map(|n| (n.label().unwrap_or_default().to_owned(), n.toggled()))
}

/// AD1 (16b), Q6, D110: the layer section's chip says Adapts, Frozen or Mixed for its layer's
/// fills, as its row does, and switches them all by keyboard through `scatter.adapt`, one undo
/// step each, said; a layer with no fill has no chip.
#[test]
fn the_adapt_chip_says_adapts_frozen_or_mixed_and_switches_the_layers_fills() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    crate::ground(&mut h);
    let fill = |h: &mut Harness<'_, Editor>, at: f64, adapts: bool| {
        let ring = serde_json::json!([[[at, at], [at + 120.0, at], [at + 120.0, at + 120.0], [at, at + 120.0]]]);
        let ask = serde_json::json!({"polygon": ring, "mix": [{"slot":"terrain.mountain"}], "spacing": 24, "keep_on_land": true, "seed": 3, "adapts": adapts});
        h.state_mut().run("scatter.fill", ask);
        until_committed(h);
    };
    fill(&mut h, -300.0, true);
    tab(&mut h, "Terrain");
    click(&mut h, "Layers ›");
    click_row(&mut h, "Terrain, layer, ");
    // Closed again (a click opens it), so its rows stay in view.
    press(&mut h, Modifiers::NONE, Key::ArrowLeft);
    let row_says = |h: &Harness<'_, Editor>, word: &str| row(h, "Terrain, layer, ").accesskit_node().label().unwrap_or_default().contains(word);
    assert_eq!(chip(&h).map(|c| c.1), Some(Some(Toggled::True)), "{:?}", chip(&h));
    assert!(chip(&h).is_some_and(|c| c.0.starts_with("Adapts")) && row_says(&h, ", fills adapt,"), "{:?}", chip(&h));

    fill(&mut h, 100.0, false);
    assert!(chip(&h).is_some_and(|c| c.0.starts_with("Mixed") && c.1 == Some(Toggled::Mixed)), "{:?}", chip(&h));
    assert!(row_says(&h, ", fills mixed,"));

    // By keyboard: Mixed lets them all adapt, then Adapts freezes them all.
    let before = steps(&h);
    tab_to(&mut h, "Mixed, the fills in Terrain");
    press(&mut h, Modifiers::NONE, Key::Space);
    until_committed(&mut h);
    assert_eq!(adapting(&h).1, 0, "all adapt: {}", said(&h));
    assert!(chip(&h).is_some_and(|c| c.0.starts_with("Adapts")), "{:?}", chip(&h));
    assert_eq!(steps(&h), before + 1, "one undo step");
    said_politely(&h);
    assert!(focused_label(&h).is_some_and(|l| l.starts_with("Adapts")), "the chip keeps the keyboard: {:?}", focused_label(&h));
    press(&mut h, Modifiers::NONE, Key::Space);
    until_committed(&mut h);
    assert_eq!(adapting(&h).0, 0, "all frozen: {}", said(&h));
    assert!(chip(&h).is_some_and(|c| c.0.starts_with("Frozen") && c.1 == Some(Toggled::False)), "{:?}", chip(&h));
    assert!(row_says(&h, ", fills frozen,"));
    said_politely(&h);

    // A layer with no fill: no chip.
    h.state_mut().run("layer.add", serde_json::json!({"core": "world.terrain", "name": "Ruins"}));
    until_committed(&mut h);
    click_row(&mut h, "Ruins, layer, ");
    assert!(chip(&h).is_none(), "{:?}", chip(&h));

    // A group's chip counts the fills of the layers inside it: one frozen, one adapting.
    h.state_mut().run("layer.add", serde_json::json!({"core": "world.terrain", "name": "Forest", "group": true}));
    until_committed(&mut h);
    let forest = map(&h).layer(CoreKind::WorldTerrain).unwrap().nodes.iter().find(|n| n.name == "Forest").unwrap().id.0.raw();
    for (name, at, adapts) in [("North", 300.0, false), ("South", -100.0, true)] {
        h.state_mut().run("layer.add", serde_json::json!({"core": "world.terrain", "name": name, "parent": forest}));
        until_committed(&mut h);
        let layer = map(&h).layer(CoreKind::WorldTerrain).unwrap().nodes.iter().find(|n| n.name == name).unwrap().id.0.raw();
        let ring = serde_json::json!([[[at, at], [at + 80.0, at], [at + 80.0, at + 80.0], [at, at + 80.0]]]);
        let ask = serde_json::json!({"polygon": ring, "mix": [{"slot":"terrain.mountain"}], "spacing": 24, "keep_on_land": true, "seed": 3, "adapts": adapts, "layer": layer});
        h.state_mut().run("scatter.fill", ask);
        until_committed(&mut h);
    }
    click_row(&mut h, "Forest, group");
    assert!(chip(&h).is_some_and(|c| c.0.starts_with("Mixed, the fills in Forest") && c.1 == Some(Toggled::Mixed)), "{:?}", chip(&h));
    assert!(row(&h, "Forest, group").accesskit_node().label().unwrap_or_default().contains(", fills mixed,"));

    // Locked: the section's controls are shown but disabled, and it says why.
    h.state_mut().run("layer.set_locked", serde_json::json!({"layer": forest, "on": true}));
    until_committed(&mut h);
    let disabled = |h: &Harness<'_, Editor>, role: Role, label: &str| {
        h.query_all_by_role(role).any(|n| n.accesskit_node().label().is_some_and(|l| l.starts_with(label)) && n.accesskit_node().is_disabled())
    };
    assert!(disabled(&h, Role::CheckBox, "Mixed, the fills in Forest"), "the chip is disabled");
    assert!(disabled(&h, Role::Slider, "Opacity, Forest") && disabled(&h, Role::SpinButton, "Opacity, Forest in percent"), "so is the opacity");
    assert!(h.query_by_label("“Forest” is locked: unlock it to change these.").is_some(), "and it says why");
}

/// One drawing placed for itself is called what a drawing of its kind is, not by the kind's id; a name given by hand stays.
#[test]
fn one_drawing_placed_for_itself_has_a_readable_name() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("symbol.place", serde_json::json!({ "item": "castle.1", "pack": "world-parchment", "x": 0, "y": 0, "core": "world.terrain" }));
    until_committed(&mut h);
    let id = map(&h).objects().iter().next().unwrap().id();
    tab(&mut h, "Terrain");
    click(&mut h, "Layers ›");
    click_row(&mut h, "Terrain, layer, ");
    let castle = fantasymapcraft_tools::object::slot_label("landmark.castle");
    assert!(row(&h, &castle).accesskit_node().label().unwrap().starts_with(&castle));
    h.state_mut().run("object.rename", serde_json::json!({ "id": id, "name": "castle.keep" }));
    until_committed(&mut h);
    assert!(row(&h, "castle.keep").accesskit_node().label().unwrap().starts_with("castle.keep"));
}

#[test]
fn two_symbol_fills_have_independent_rows() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    crate::small_symbol_scene(&mut h);
    for (x, slot) in [(0.0, "tree.conifer"), (120.0, "terrain.mountain")] {
        h.state_mut().run(
            "scatter.fill",
            serde_json::json!({
                "polygon": [[[x,0.0],[x+80.0,0.0],[x+80.0,80.0],[x,80.0]]],
                "mix": [{"slot":slot}], "spacing":20, "keep_on_land":false, "avoid":[], "seed":3
            }),
        );
        until_committed(&mut h);
    }
    let fills = map(&h).objects().iter().filter(|o| matches!(o.payload(), fantasymapcraft_doc::Payload::FillArea(_))).count();
    assert_eq!(fills, 2, "{}", said(&h));
    tab(&mut h, "Terrain");
    click(&mut h, "Layers ›");
    click_row(&mut h, "Terrain, layer, ");
    let rows: Vec<_> = h
        .get_all_by_role(Role::TreeItem)
        .filter(|n| n.accesskit_node().level() == Some(3))
        .map(|n| n.accesskit_node().label().unwrap_or_default().to_owned())
        .collect();
    assert_eq!(rows.len(), 2, "one row per fill: {rows:?}");
    for slot in ["tree.conifer", "terrain.mountain"] {
        let name = fantasymapcraft_tools::object::slot_label(slot);
        assert!(rows.iter().any(|r| r.starts_with(&name)), "{rows:?}");
    }
    let before = map(&h);
    let a = before
        .objects()
        .iter()
        .find(|o| matches!(o.payload(), fantasymapcraft_doc::Payload::FillArea(_)) && fantasymapcraft_tools::object::resolved_name(o) == "Conifer")
        .unwrap()
        .id();
    let b = before.objects().iter().find(|o| matches!(o.payload(), fantasymapcraft_doc::Payload::FillArea(_)) && o.id() != a).unwrap().id();
    let other: Vec<_> =
        before.objects().iter().filter(|o| fantasymapcraft_tools::object::fill_owner(&before, o) == Some(b)).map(|o| (o.id(), o.content().clone())).collect();
    click_row(&mut h, "Conifer, fill");
    assert_eq!(selected(&h), vec![a]);
    press(&mut h, Modifiers::NONE, Key::Tab);
    assert!(focused_label(&h).is_some_and(|s| s.starts_with("Visible, Conifer")));
    press(&mut h, Modifiers::NONE, Key::Space);
    until_committed(&mut h);
    assert!(row(&h, "Conifer, fill").accesskit_node().label().unwrap().contains("hidden"));
    assert!(selected(&h).is_empty(), "hiding the fill prunes selection");
    press(&mut h, Modifiers::NONE, Key::Space);
    until_committed(&mut h);
    back_to(&mut h, "Conifer, fill");
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    press(&mut h, Modifiers::NONE, Key::ArrowDown);
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(selected(&h).iter().all(|id| map(&h).object(*id).is_some_and(|o| fantasymapcraft_tools::object::fill_owner(&map(&h), o) == Some(a))));
    assert!(!selected(&h).is_empty());
    assert_eq!(row(&h, "Conifer, fill").accesskit_node().is_selected(), Some(true), "the fill row reflects its selected symbol");
    press(&mut h, Modifiers::NONE, Key::ArrowLeft);
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(selected(&h), vec![a]);
    press(&mut h, Modifiers::NONE, Key::Delete);
    until_committed(&mut h);
    let after = map(&h);
    assert!(after.object(a).is_none());
    assert!(after.objects().iter().all(|o| !matches!(o.payload(), fantasymapcraft_doc::Payload::Instance { area: Some((fill, _)), .. } if *fill == a)));
    for (id, content) in other {
        assert_eq!(after.object(id).unwrap().content(), &content);
    }
    assert!(row(&h, "Mountain, fill").accesskit_node().label().unwrap().starts_with("Mountain"));
}

/// Visibility must not re-derive a second fill that avoids the hidden fill.
#[test]
fn hiding_a_fill_keeps_symbols_of_a_fill_that_avoids_it() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    crate::small_symbol_scene(&mut h);
    let mut a = None;
    for (x, slot) in [(0.0, "tree.conifer"), (40.0, "terrain.mountain")] {
        let avoid = a.map_or_else(Vec::new, |id| vec![serde_json::json!({"object":id})]);
        h.state_mut().run(
            "scatter.fill",
            serde_json::json!({
                "polygon": [[[x,0.0],[x+80.0,0.0],[x+80.0,80.0],[x,80.0]]],
                "mix": [{"slot":slot}], "spacing":20, "keep_on_land":false, "avoid":avoid, "seed":3
            }),
        );
        until_committed(&mut h);
        if a.is_none() {
            a = map(&h).objects().iter().find(|o| matches!(o.payload(), fantasymapcraft_doc::Payload::FillArea(_))).map(|o| o.id().raw());
            assert!(a.is_some(), "{}", said(&h));
        }
    }
    let before = map(&h);
    let b = before.objects().iter().find(|o| matches!(o.payload(), fantasymapcraft_doc::Payload::FillArea(_)) && Some(o.id().raw()) != a).unwrap().id();
    let symbols = |map: &Map| {
        map.objects().iter().filter(|o| fantasymapcraft_tools::object::fill_owner(map, o) == Some(b)).map(|o| (o.id(), o.content().clone())).collect::<Vec<_>>()
    };
    let original = symbols(&before);
    assert!(!original.is_empty());
    tab(&mut h, "Terrain");
    click(&mut h, "Layers ›");
    click_row(&mut h, "Terrain, layer, ");
    click_row(&mut h, "Conifer, fill");
    press(&mut h, Modifiers::NONE, Key::Tab);
    assert!(focused_label(&h).is_some_and(|s| s.starts_with("Visible, Conifer")));
    for visible in [false, true] {
        press(&mut h, Modifiers::NONE, Key::Space);
        until_committed(&mut h);
        assert_eq!(h.get_by_label("Visible, Conifer, fill").accesskit_node().toggled(), Some(if visible { Toggled::True } else { Toggled::False }));
        assert_eq!(symbols(&map(&h)), original, "visibility {visible} changed the avoiding fill");
    }
}

#[test]
fn a_fill_row_counts_one_symbol_and_many_symbols() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    crate::small_symbol_scene(&mut h);
    h.state_mut().run(
        "scatter.fill",
        serde_json::json!({
            "polygon":[[[0,0],[80,0],[80,80],[0,80]]],"mix":[{"slot":"tree.conifer"}],
            "spacing":20,"keep_on_land":false,"seed":3,"adapts":false
        }),
    );
    until_committed(&mut h);
    let ids: Vec<_> = map(&h).objects().iter().filter(|o| matches!(o.payload(), fantasymapcraft_doc::Payload::Instance { .. })).map(|o| o.id().raw()).collect();
    assert!(ids.len() > 1);
    tab(&mut h, "Terrain");
    click(&mut h, "Layers ›");
    click_row(&mut h, "Terrain, layer, ");
    assert!(row(&h, "Conifer, fill").accesskit_node().label().unwrap().contains(&format!("{} symbols", ids.len())));
    h.state_mut().run("object.delete", serde_json::json!({"ids":&ids[1..]}));
    until_committed(&mut h);
    let name = row(&h, "Conifer, fill").accesskit_node().label().unwrap().to_owned();
    assert!(name.contains("1 symbol") && !name.contains("1 symbols"), "{name}");
}

#[test]
fn resized_fill_child_leads_keyboard_order_and_keeps_object_focus() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    crate::small_symbol_scene(&mut h);
    h.state_mut().run(
        "scatter.fill",
        serde_json::json!({
            "polygon":[[[0,0],[80,0],[80,80],[0,80]]],"mix":[{"slot":"tree.conifer"}],
            "spacing":20,"keep_on_land":false,"avoid":[],"seed":3
        }),
    );
    until_committed(&mut h);
    let before = map(&h);
    let fill = before.objects().iter().find(|o| matches!(o.payload(), fantasymapcraft_doc::Payload::FillArea(_))).unwrap().id();
    let layer = before.layer(CoreKind::WorldTerrain).unwrap().nodes.iter().find(|n| n.objects().contains(&fill)).unwrap();
    let children: Vec<_> = layer
        .objects()
        .iter()
        .rev()
        .copied()
        .filter(|id| before.object(*id).and_then(|o| fantasymapcraft_tools::object::fill_owner(&before, o)) == Some(fill))
        .collect();
    assert!(children.len() > 1);
    let edited = *children.last().unwrap();
    h.state_mut().run("object.rename", serde_json::json!({"id":edited.raw(),"name":"Special tree"}));
    until_committed(&mut h);
    tab(&mut h, "Terrain");
    click(&mut h, "Layers ›");
    click_row(&mut h, "Terrain, layer, ");
    click_row(&mut h, "Conifer, fill");
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    arrow_to(&mut h, "Special tree");
    h.state_mut().run("object.transform", serde_json::json!({"ids":[edited.raw()],"scale_by":2}));
    until_committed(&mut h);
    assert!(focused_label(&h).is_some_and(|s| s.starts_with("Special tree")), "focus follows the object: {:?}", focused_label(&h));
    let shown: Vec<_> = h
        .get_all_by_role(Role::TreeItem)
        .filter(|n| n.accesskit_node().level() == Some(4))
        .map(|n| n.accesskit_node().label().unwrap_or_default().to_owned())
        .collect();
    assert!(shown[0].starts_with("Special tree"), "{shown:?}");
    press(&mut h, Modifiers::NONE, Key::ArrowUp);
    assert!(focused_label(&h).is_some_and(|s| s.starts_with("Conifer, fill")));
    press(&mut h, Modifiers::NONE, Key::ArrowDown);
    assert!(focused_label(&h).is_some_and(|s| s.starts_with("Special tree")));
    let ordered = fantasymapcraft_tools::object::important_first(&map(&h), children, Some(h.state().session().history()));
    assert_eq!(ordered[0], edited);
    let r = fantasymapcraft_tools::registry().unwrap();
    let mut query = fantasymapcraft_engine::Session::with_map(map(&h), None).unwrap();
    let cancel = fantasymapcraft_derive::CancelToken::new();
    let authority = fantasymapcraft_engine::Authority::without_files(fantasymapcraft_engine::tool::Caller::Ui);
    let result = r
        .submit(
            &mut query,
            "object.list",
            serde_json::json!({}),
            &fantasymapcraft_engine::Call { invocation: None, authority: &authority, cancel: &cancel, progress: &fantasymapcraft_derive::NoProgress },
        )
        .unwrap();
    let objects = result.value["objects"].as_array().unwrap();
    let listed = objects.iter().find(|o| o["id"] == fill.raw()).unwrap();
    assert_eq!(listed["children"][0], edited.raw(), "command and accessible rows agree");
}

/// #490: in a map kept in memory only, each commit brings the notice that its edits are not saved
/// to disk. A layer's move and delete are said with that notice after them, never replaced by it;
/// a move and an agent's edit (which says nothing) admitted before the move commits settle in one
/// frame, and the move is still said, with the notice the two commits bring said once.
#[test]
fn layer_moves_and_deletes_kept_in_memory_are_said_before_the_not_saved_notice() {
    use fantasymapcraft_engine::session::NOT_SAVED;
    let m = Machine::new();
    let mut h = crate::kept_in_memory(&m);
    for name in ["Ruins", "Woods"] {
        h.state_mut().run("layer.add", serde_json::json!({"core": "world.terrain", "name": name}));
    }
    until_committed(&mut h);
    assert_eq!(terrain_nodes(&h), ["Terrain", "Ruins", "Woods"]);
    open_by_keyboard(&mut h);
    arrow_to(&mut h, "Terrain, main layer");
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    arrow_to(&mut h, "Woods, layer, ");

    press(&mut h, CMD_SHIFT, Key::ArrowDown);
    until_committed(&mut h);
    assert_eq!(terrain_nodes(&h), ["Terrain", "Woods", "Ruins"], "{}", said(&h));
    let text = said(&h);
    assert!(text.starts_with("Moved “Woods” below “Ruins”.") && text.ends_with(NOT_SAVED), "{text}");

    // The move, and an agent's edit admitted before it commits: both settle in one frame, and
    // what the later one brings does not replace what was said for the move.
    h.event(Event::Key { key: Key::ArrowDown, physical_key: None, pressed: true, repeat: false, modifiers: CMD_SHIFT });
    h.step();
    h.state_mut().run("layer.add", serde_json::json!({"core": "world.terrain", "name": "Barrows"}));
    h.event(Event::Key { key: Key::ArrowDown, physical_key: None, pressed: false, repeat: false, modifiers: CMD_SHIFT });
    until_committed(&mut h);
    assert_eq!(terrain_nodes(&h), ["Woods", "Terrain", "Ruins", "Barrows"], "{}", said(&h));
    let text = said(&h);
    assert!(text.starts_with("Moved “Woods” below “First layer”.") && text.ends_with(NOT_SAVED), "{text}");
    assert_eq!(text.matches(NOT_SAVED).count(), 1, "{text}");

    crate::tab_to(&mut h, "+ Layer in Terrain");
    press(&mut h, Modifiers::NONE, Key::Enter);
    press(&mut h, Modifiers::NONE, Key::Escape);
    until_committed(&mut h);
    assert!(focused_label(&h).is_some_and(|l| l.starts_with("New layer, layer, ")), "{:?}", focused_label(&h));
    press(&mut h, Modifiers::NONE, Key::Delete);
    until_committed(&mut h);
    assert_eq!(terrain_nodes(&h), ["Woods", "Terrain", "Ruins", "Barrows"], "{}", said(&h));
    let text = said(&h);
    assert!(text.starts_with("Deleted “New layer”.") && text.ends_with(NOT_SAVED), "{text}");
}

/// Canvas selection identifies its collapsed fill without opening it or taking focus.
#[test]
fn a_collapsed_fill_says_it_holds_the_canvas_selection() {
    collapsed_fill_selection(false);
}

#[test]
fn a_collapsed_fill_past_the_cutoff_is_listed_for_its_selected_symbol() {
    collapsed_fill_selection(true);
}

fn collapsed_fill_selection(past_cutoff: bool) {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    crate::small_symbol_scene(&mut h);
    h.state_mut().run(
        "scatter.fill",
        serde_json::json!({
            "polygon":[[[-100,-580],[100,-580],[100,-420],[-100,-420]]],
            "mix":[{"slot":"tree.conifer"}],"spacing":40,"keep_on_land":false,"avoid":[],"seed":3
        }),
    );
    until_committed(&mut h);
    let before = map(&h);
    let (id, point) = before
        .objects()
        .iter()
        .find_map(|o| match o.payload() {
            fantasymapcraft_doc::Payload::Instance { xform, .. } => Some((
                o.id(),
                [xform.x as f64 / fantasymapcraft_base::units::QUANTA_PER_MU as f64, xform.y as f64 / fantasymapcraft_base::units::QUANTA_PER_MU as f64],
            )),
            _ => None,
        })
        .unwrap();
    if past_cutoff {
        for _ in 0..205 {
            h.state_mut().run("symbol.place", serde_json::json!({"slot":"terrain.mountain","x":300.0,"y":-500.0}));
        }
        until_committed(&mut h);
    }
    tab(&mut h, "Terrain");
    click(&mut h, "Layers ›");
    click_row(&mut h, "Terrain, layer, ");
    if past_cutoff {
        assert!(!h.get_all_by_role(Role::TreeItem).any(|n| n.accesskit_node().label().is_some_and(|s| s.starts_with("Conifer, fill"))));
    } else {
        assert_eq!(row(&h, "Conifer, fill").accesskit_node().data().is_expanded(), Some(false));
    }
    until_index(&mut h);
    click_map(&mut h, point, Modifiers::NONE);
    assert_eq!(selected(&h), vec![id]);
    let fill = row(&h, "Conifer, fill");
    assert_eq!(fill.accesskit_node().is_selected(), Some(true));
    assert_eq!(fill.accesskit_node().data().is_expanded(), Some(false));
    assert!(fill.accesskit_node().label().unwrap().contains("holds a selected symbol"));
    assert!(crate::canvas_focused(&h), "finding a row must not move keyboard focus");
}

/// The selected tail row is an extra, not a replacement or a permanent expansion of the cap.
#[test]
fn a_selected_object_past_the_cutoff_is_listed_once_until_deselected() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    crate::small_symbol_scene(&mut h);
    for i in 0..235 {
        h.state_mut().run("symbol.place", serde_json::json!({"slot":"terrain.mountain","x":if i == 0 {0.0} else {200.0},"y":-500.0}));
    }
    until_committed(&mut h);
    let before = map(&h);
    let bottom = before.objects().iter().find(|o| matches!(o.payload(), fantasymapcraft_doc::Payload::Instance {xform, ..} if xform.x == 0)).unwrap().id();
    tab(&mut h, "Terrain");
    click(&mut h, "Layers ›");
    click_row(&mut h, "Terrain, layer, ");
    let names = |h: &Harness<'_, Editor>| {
        h.get_all_by_role(Role::TreeItem)
            .filter(|n| n.accesskit_node().level() == Some(3))
            .map(|n| n.accesskit_node().label().unwrap_or_default().to_owned())
            .collect::<Vec<_>>()
    };
    let original = names(&h);
    assert!(original.last().unwrap().starts_with("and 35 more"));
    until_index(&mut h);
    click_map(&mut h, [0.0, -500.0], Modifiers::NONE);
    assert_eq!(selected(&h), vec![bottom]);
    let listed = names(&h);
    assert_eq!(listed.len(), original.len() + 1);
    assert!(listed.last().unwrap().starts_with("and 34 more"));
    assert_eq!(
        h.get_all_by_role(Role::TreeItem).filter(|n| n.accesskit_node().level() == Some(3) && n.accesskit_node().is_selected() == Some(true)).count(),
        1
    );
    assert!(crate::canvas_focused(&h));
    // Wait for scrolling to settle, then scroll away by hand. Idle frames must leave it there.
    let selected_rect = |h: &Harness<'_, Editor>| {
        h.get_all_by_role(Role::TreeItem).find(|n| n.accesskit_node().level() == Some(3) && n.accesskit_node().is_selected() == Some(true)).unwrap().rect()
    };
    for _ in 0..200 {
        if h.ctx.content_rect().contains_rect(selected_rect(&h)) {
            break;
        }
        h.step();
    }
    assert!(h.ctx.content_rect().contains_rect(selected_rect(&h)), "selection scrolls into view");
    row(&h, "Terrain, main layer").scroll_to_me();
    let mut previous = selected_rect(&h);
    let mut settled = false;
    for _ in 0..200 {
        h.step();
        let now = selected_rect(&h);
        if now == previous && h.ctx.content_rect().contains_rect(row(&h, "Terrain, main layer").rect()) {
            settled = true;
            break;
        }
        previous = now;
    }
    assert!(settled, "manual scroll settles at the top");
    let away = selected_rect(&h);
    assert!(!h.ctx.content_rect().intersects(away), "manual scrolling leaves the selected row");
    for _ in 0..20 {
        h.step();
        assert_eq!(selected_rect(&h), away, "idle frames must not scroll back");
    }
    click_map(&mut h, [-200.0, -650.0], Modifiers::NONE);
    assert!(selected(&h).is_empty());
    assert_eq!(names(&h), original, "deselection removes the extra row and restores the count");
    press(&mut h, CMD, Key::A);
    assert_eq!(selected(&h).len(), 235);
    let bounded = names(&h);
    assert_eq!(bounded.len(), original.len() + 20, "extra rows remain bounded for a large selection");
    assert!(bounded.last().unwrap().starts_with("and 15 more"));
}

#[test]
fn an_expanded_fill_lists_a_selected_symbol_past_its_child_cutoff() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    crate::small_symbol_scene(&mut h);
    h.state_mut().run(
        "scatter.fill",
        serde_json::json!({
            "polygon":[[[-200,-600],[200,-600],[200,-400],[-200,-400]]],
            "mix":[{"slot":"tree.conifer"}],"spacing":8,"keep_on_land":false,"avoid":[],"seed":3
        }),
    );
    until_committed(&mut h);
    let before = map(&h);
    let (_id, point) = before
        .objects()
        .iter()
        .find_map(|o| match o.payload() {
            fantasymapcraft_doc::Payload::Instance { xform, .. } => Some((
                o.id(),
                [xform.x as f64 / fantasymapcraft_base::units::QUANTA_PER_MU as f64, xform.y as f64 / fantasymapcraft_base::units::QUANTA_PER_MU as f64],
            )),
            _ => None,
        })
        .unwrap();
    let children = before.objects().iter().filter(|o| matches!(o.payload(), fantasymapcraft_doc::Payload::Instance { .. })).count();
    assert!(children > 200);
    tab(&mut h, "Terrain");
    click(&mut h, "Layers ›");
    click_row(&mut h, "Terrain, layer, ");
    click_row(&mut h, "Conifer, fill");
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    let child_rows = |h: &Harness<'_, Editor>| h.get_all_by_role(Role::TreeItem).filter(|n| n.accesskit_node().level() == Some(4)).count();
    let original = child_rows(&h);
    until_index(&mut h);
    click_map(&mut h, point, Modifiers::NONE);
    let picked = selected(&h);
    assert_eq!(picked.len(), 1);
    let prefix: Vec<_> = before
        .layer(CoreKind::WorldTerrain)
        .unwrap()
        .nodes
        .iter()
        .flat_map(|n| n.objects().iter().rev())
        .filter(|id| before.object(**id).is_some_and(|o| matches!(o.payload(), fantasymapcraft_doc::Payload::Instance { .. })))
        .take(original)
        .copied()
        .collect();
    assert!(!prefix.contains(&picked[0]), "the canvas picked a symbol beyond the original child prefix");
    assert_eq!(child_rows(&h), original + 1);
    assert_eq!(
        h.get_all_by_role(Role::TreeItem).filter(|n| n.accesskit_node().level() == Some(4) && n.accesskit_node().is_selected() == Some(true)).count(),
        1
    );
    assert!(row(&h, "Conifer, fill").accesskit_node().label().unwrap().contains(&format!("{} shown", original + 1)));
    click_map(&mut h, [-200.0, -650.0], Modifiers::NONE);
    assert!(selected(&h).is_empty());
    assert_eq!(child_rows(&h), original);
}

fn selected_tail_pair() -> (Harness<'static, Editor>, fantasymapcraft_base::ObjectId) {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    crate::small_symbol_scene(&mut h);
    for i in 0..235 {
        h.state_mut().run("symbol.place", serde_json::json!({"slot":"terrain.mountain","x":if i < 2 {i as f64 * 100.0} else {300.0},"y":-500.0}));
    }
    until_committed(&mut h);
    tab(&mut h, "Terrain");
    click(&mut h, "Layers ›");
    click_row(&mut h, "Terrain, layer, ");
    until_index(&mut h);
    click_map(&mut h, [0.0, -500.0], Modifiers::NONE);
    let first = selected(&h)[0];
    click_map(&mut h, [100.0, -500.0], Modifiers::SHIFT);
    assert_eq!(selected(&h).len(), 2);
    (h, first)
}

#[test]
fn command_selection_changes_leave_the_tree_keyboard_and_scroll_alone() {
    let (mut h, first) = selected_tail_pair();
    row(&h, "Terrain, main layer").scroll_to_me();
    for _ in 0..200 {
        h.step();
        if h.ctx.content_rect().contains_rect(row(&h, "Terrain, main layer").rect()) {
            break;
        }
    }
    click_row(&mut h, "Terrain, main layer");
    let focus = focused_label(&h);
    assert!(focus.as_ref().is_some_and(|s| s.starts_with("Terrain, main layer")));
    let mut previous = row(&h, "Terrain, main layer").rect();
    for _ in 0..200 {
        h.step();
        let now = row(&h, "Terrain, main layer").rect();
        if now == previous && h.ctx.content_rect().contains_rect(now) {
            break;
        }
        previous = now;
    }
    let at = row(&h, "Terrain, main layer").rect();
    assert!(h.ctx.content_rect().contains_rect(at));
    h.state_mut().run("object.set_locked", serde_json::json!({"ids":[first.raw()],"locked":true}));
    until_committed(&mut h);
    assert_eq!(selected(&h).len(), 1);
    for _ in 0..20 {
        h.step();
        assert_eq!(focused_label(&h), focus);
        assert_eq!(row(&h, "Terrain, main layer").rect(), at, "the tree keeps its scroll position");
    }
}

#[test]
fn a_vanished_focused_extra_row_hands_the_keyboard_to_the_current_row() {
    let (mut h, _) = selected_tail_pair();
    row(&h, "Terrain, main layer").scroll_to_me();
    for _ in 0..200 {
        h.step();
        if h.ctx.content_rect().contains_rect(row(&h, "Terrain, main layer").rect()) {
            break;
        }
    }
    click_row(&mut h, "Terrain, main layer");
    press(&mut h, Modifiers::NONE, Key::End);
    for _ in 0..40 {
        if h.get_all_by_role(Role::TreeItem).any(|n| {
            n.is_focused()
                && n.accesskit_node().is_selected() == Some(true)
                && n.accesskit_node().level() == Some(3)
                && !n.accesskit_node().label().unwrap_or_default().starts_with("and ")
        }) {
            break;
        }
        press(&mut h, Modifiers::NONE, Key::ArrowUp);
    }
    assert!(
        h.get_all_by_role(Role::TreeItem).any(|n| n.is_focused()
            && n.accesskit_node().is_selected() == Some(true)
            && n.accesskit_node().level() == Some(3)
            && !n.accesskit_node().label().unwrap_or_default().starts_with("and ")),
        "{:?}",
        focused_label(&h)
    );
    let gone: Vec<_> = selected(&h).iter().map(|id| id.raw()).collect();
    h.state_mut().run("object.set_locked", serde_json::json!({"ids":gone,"locked":true}));
    until_committed(&mut h);
    for _ in 0..20 {
        if focused_label(&h).is_some_and(|s| s.starts_with("Terrain, main layer")) {
            break;
        }
        h.step();
    }
    assert!(focused_label(&h).is_some_and(|s| s.starts_with("Terrain, main layer")), "{:?}", focused_label(&h));
    press(&mut h, Modifiers::NONE, Key::ArrowDown);
    assert!(focused_label(&h).is_some_and(|s| s.starts_with("Terrain, layer, ")));
}

#[test]
fn opening_another_unedited_map_recounts_its_layers() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    crate::small_symbol_scene(&mut h);
    // Supply paths through the same dialog interface as the desktop.
    m.answers.push("empty.fmap");
    h.state_mut().save(true);
    written(&mut h);
    place_at(&mut h, 0.0, -500.0, "Mountain");
    m.answers.push("full.fmap");
    h.state_mut().save(true);
    written(&mut h);
    h.state_mut().open_path("empty.fmap");
    h.step();
    h.state_mut().open_path("full.fmap");
    assert!(h.state_mut().wait_for_file(std::time::Duration::from_secs(30)));
    h.step();
    until_index(&mut h);
    tab(&mut h, "Terrain");
    click(&mut h, "Layers ›");
    let full = row(&h, "Terrain, layer, ").accesskit_node().label().unwrap().to_owned();
    assert!(full.contains("1 object"), "{full}");
    let view = h.state().session().committed_view();
    h.state_mut().open_path("empty.fmap");
    assert!(h.state_mut().wait_for_file(std::time::Duration::from_secs(30)));
    h.step();
    tab(&mut h, "Terrain");
    click(&mut h, "Layers ›");
    until_index(&mut h);
    h.step();
    assert_eq!(h.state().session().committed_view(), view);
    let empty = row(&h, "Terrain, layer, ").accesskit_node().label().unwrap().to_owned();
    assert_ne!(empty, full, "a new session with the same ViewId must recount");
    assert!(empty.contains("0 objects"), "{empty}");
}

/// The stored transform of the placed symbol `id`.
fn xform_of(h: &Harness<'_, Editor>, id: fantasymapcraft_base::ObjectId) -> fantasymapcraft_doc::Xform {
    match map(h).object(id).unwrap().payload() {
        Payload::Instance { xform, .. } => *xform,
        other => panic!("not a symbol: {other:?}"),
    }
}

/// #655: with a symbol selected through the layers list and a row holding the keyboard, the
/// selection's keys work as on the canvas (R held previews and turns 15° on release, Shift R
/// turns back, + and − resize, Alt+arrows nudge), each one undo step and said politely, while
/// the plain arrows stay the list's and the focus never leaves the row.
#[test]
fn the_selection_keys_turn_resize_and_nudge_from_a_layers_row() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let kell = place_at(&mut h, 0.0, -500.0, "Kell");
    tab(&mut h, "Terrain");
    click(&mut h, "Layers ›");
    click_row(&mut h, "Terrain, layer, ");
    click_row(&mut h, "Kell, symbol");
    assert_eq!(selected(&h), vec![kell], "{}", said(&h));
    assert!(focused_label(&h).is_some_and(|l| l.starts_with("Kell, symbol")), "the row has the keyboard: {:?}", focused_label(&h));
    until_index(&mut h);
    assert_eq!(h.state().transform_handles().len(), 5, "the symbol's box is drawn");

    // R held: previewed, nothing sent until let go, then the same 15° step as on the canvas.
    let (start, at) = (xform_of(&h, kell), steps(&h));
    h.event(Event::Key { key: Key::R, physical_key: Some(Key::R), pressed: true, repeat: false, modifiers: Modifiers::NONE });
    h.run_steps(2);
    assert!(h.state().transform_readout().is_some(), "held R previews the turn: {}", said(&h));
    assert_eq!(xform_of(&h, kell).rotation, start.rotation, "nothing is sent while R is held");
    h.event(Event::Key { key: Key::R, physical_key: Some(Key::R), pressed: false, repeat: false, modifiers: Modifiers::NONE });
    h.run_steps(2);
    until_committed(&mut h);
    let turned = xform_of(&h, kell);
    let delta = (i64::from(turned.rotation) - i64::from(start.rotation)).rem_euclid(65536) as f64 * 360.0 / 65536.0;
    assert!((delta - 15.0).abs() < 0.1, "R turned by the canvas's step: {delta} degrees");
    assert_eq!(steps(&h), at + 1, "one undo step");
    assert!(said(&h).starts_with("Turned") && said(&h).contains("clockwise"), "{}", said(&h));
    said_politely(&h);
    assert!(focused_label(&h).is_some_and(|l| l.starts_with("Kell, symbol")), "the focus stays in the list: {:?}", focused_label(&h));

    until_index(&mut h);
    press(&mut h, Modifiers::SHIFT, Key::R);
    until_committed(&mut h);
    assert_eq!(xform_of(&h, kell).rotation, start.rotation, "Shift R turns it back");
    assert_eq!(steps(&h), at + 2);
    assert!(focused_label(&h).is_some_and(|l| l.starts_with("Kell, symbol")), "{:?}", focused_label(&h));

    until_index(&mut h);
    let (before, at) = (xform_of(&h, kell), steps(&h));
    press(&mut h, Modifiers::NONE, Key::Plus);
    until_committed(&mut h);
    assert!(xform_of(&h, kell).scale > before.scale, "+ made it bigger: {}", said(&h));
    assert_eq!(steps(&h), at + 1);
    until_index(&mut h);
    let bigger = xform_of(&h, kell).scale;
    press(&mut h, Modifiers::NONE, Key::Minus);
    until_committed(&mut h);
    assert!(xform_of(&h, kell).scale < bigger, "− made it smaller");
    assert_eq!(steps(&h), at + 2);
    assert!(focused_label(&h).is_some_and(|l| l.starts_with("Kell, symbol")), "{:?}", focused_label(&h));

    until_index(&mut h);
    let (before, at) = (xform_of(&h, kell), steps(&h));
    press(&mut h, Modifiers::ALT, Key::ArrowDown);
    until_committed(&mut h);
    assert!(xform_of(&h, kell).y > before.y, "Alt+Down nudged it down: {}", said(&h));
    assert!(said(&h).starts_with("Moved"), "{}", said(&h));
    assert_eq!(steps(&h), at + 1);
    assert!(focused_label(&h).is_some_and(|l| l.starts_with("Kell, symbol")), "Alt+Down did not move the row: {:?}", focused_label(&h));

    // The plain arrows are still the list's.
    press(&mut h, Modifiers::NONE, Key::ArrowDown);
    assert!(!focused_label(&h).is_some_and(|l| l.starts_with("Kell, symbol")), "plain Down moves the row: {:?}", focused_label(&h));
}

/// #655: while a row's rename field has the keyboard, R types a letter there and turns nothing.
#[test]
fn r_in_a_layers_rename_field_types_and_turns_nothing() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let kell = place_at(&mut h, 0.0, -500.0, "Kell");
    tab(&mut h, "Terrain");
    click(&mut h, "Layers ›");
    click_row(&mut h, "Terrain, layer, ");
    click_row(&mut h, "Kell, symbol");
    assert_eq!(selected(&h), vec![kell], "{}", said(&h));
    until_index(&mut h);
    press(&mut h, Modifiers::NONE, Key::F2);
    assert!(focused_label(&h).is_some_and(|l| l.starts_with("Name of “Kell")), "the rename field has the keyboard: {:?}", focused_label(&h));
    let (rotation, at) = (xform_of(&h, kell).rotation, steps(&h));
    press(&mut h, Modifiers::NONE, Key::R);
    type_text(&mut h, "R");
    until_committed(&mut h);
    assert_eq!(xform_of(&h, kell).rotation, rotation, "R turned nothing: {}", said(&h));
    assert_eq!(steps(&h), at, "no undo step from R");
    assert!(focused_label(&h).is_some_and(|l| l.starts_with("Name of “Kell")), "the field keeps the keyboard: {:?}", focused_label(&h));
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert_eq!(map(&h).object(kell).unwrap().name(), "R", "the letter landed in the field: {}", said(&h));
    assert_eq!(xform_of(&h, kell).rotation, rotation, "renaming turned nothing either");
    assert_eq!(steps(&h), at + 1, "only the rename is one undo step");
}

/// R5 V3g: each layer tab shows a picture of its layer alone, drawn with the navigator's. Land has
/// none while it has nothing drawn, gets one when land is painted and a new one when it changes;
/// a layer the change does not touch keeps the picture it had.
#[test]
fn each_layer_tab_shows_its_layer_alone_and_follows_its_changes() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    until_settled(&mut h);
    let picture = |h: &Harness<'_, Editor>, core| h.state().layer_picture_digest(core);
    assert!(picture(&h, CoreKind::WorldLand).is_none(), "no land, no picture");
    let paper = picture(&h, CoreKind::WorldPaper);
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    until_settled(&mut h);
    let land = picture(&h, CoreKind::WorldLand).expect("a picture of the land");
    assert_eq!(picture(&h, CoreKind::WorldPaper), paper, "the paper's picture is the same");
    h.state_mut().run("land.fill_polygon", serde_json::json!({ "rings": [[[400.0, 400.0], [700.0, 400.0], [700.0, 700.0]]] }));
    until_committed(&mut h);
    until_settled(&mut h);
    let more = picture(&h, CoreKind::WorldLand).expect("a picture of more land");
    assert_ne!(more, land, "a new picture when the land changes");
    assert_eq!(picture(&h, CoreKind::WorldPaper), paper, "and still the same paper");
}

/// R5 V3h: "Dim other layers" (Ctrl Shift D; off at first, D21) draws the layers but the active
/// one fainter on the canvas, and the paper only while Paper is active, when the others step back
/// further; the navigator's and the tabs' pictures are never dimmed. Off, the canvas is as before.
#[test]
fn dimming_steps_back_the_other_layers_on_the_canvas_alone() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().keep_canvas_tile_copies(true);
    fill_triangle_by_clicks(&mut h);
    until_committed(&mut h);
    until_settled(&mut h);
    let tile = |h: &Harness<'_, Editor>| h.state().canvas_tile_at([0.0, 0.0]).expect("a tile over the land").1.rgba().to_vec();
    let full = tile(&h);
    let land = h.state().layer_picture_digest(CoreKind::WorldLand).expect("a picture of the land");
    press(&mut h, CMD_SHIFT, Key::D);
    assert_eq!(said(&h), "Other layers dimmed.");
    until_drawn(&mut h);
    assert_eq!(tile(&h), full, "Land is active and the paper never dims: as before");
    tab(&mut h, "Terrain");
    until_drawn(&mut h);
    let fainter = tile(&h);
    assert_ne!(fainter, full, "the land steps back while Terrain is active");
    tab(&mut h, "Paper");
    until_drawn(&mut h);
    let paper = tile(&h);
    assert!(paper != fainter && paper != full, "with Paper active the land steps back further");
    until_settled(&mut h);
    assert_eq!(h.state().layer_picture_digest(CoreKind::WorldLand), Some(land), "the tab's picture is not dimmed");
    press(&mut h, CMD_SHIFT, Key::D);
    assert_eq!(said(&h), "Other layers drawn in full.");
    until_drawn(&mut h);
    assert_eq!(tile(&h), full, "off: as before");
}

/// R5 V3h, review: dragging the typed percent of "Other layers at" holds the value until it is
/// let go, as the slider does, so the map is drawn again once and the change is said once.
#[test]
fn a_dragged_dimming_percent_is_taken_once_at_the_release() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    press(&mut h, CMD_SHIFT, Key::D);
    assert_eq!(said(&h), "Other layers dimmed.");
    click(&mut h, "Layers ›");
    let opened = said(&h);
    let before = value_of(&h, "Other layers at");
    let field = h.get_by_label("Other layers at, in percent").rect();
    let (from, to) = (field.center(), field.center() + egui::vec2(60.0, 0.0));
    h.event(Event::PointerMoved(from));
    h.step();
    h.event(Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    for k in 1..=6 {
        h.event(Event::PointerMoved(from + (to - from) * (k as f32 / 6.0)));
        h.step();
        assert_eq!(said(&h), opened, "nothing is taken while the percent is held");
    }
    assert!(value_of(&h, "Other layers at") > before, "the slider follows the drag");
    h.event(Event::PointerButton { pos: to, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.run_steps(2);
    let now = value_of(&h, "Other layers at");
    assert_eq!(said(&h), format!("Other layers at {now} %."), "taken and said at the release");
}
