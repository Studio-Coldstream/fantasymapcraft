//! Fill an area with symbols on Terrain (`scatter.fill`; D166 J4, R5.3/V5):
//! - a lasso on Terrain with two tree slots adds symbols inside the area only, of those slots
//!   only; one undo removes them all; redo brings the same ones back at the same positions;
//! - a road or river through the area leaves a clear band (no symbol on it), both initially and
//!   when a road is drawn through an existing forest (AD1);
//! - keyboard-only: enter Terrain, open Fill with symbols, multi-select slots in the Symbols
//!   sheet, follow the hint key (Shift+F6) to the canvas, place polygon points with Space and fill
//!   with Enter;
//! - too small an area or no slot chosen is refused with a message, leaving the document unchanged;
//! - History stays open, switching to Symbols announces Fill ended, and Fill cleans up its slots,
//!   sheet and half-drawn lasso on cancel, tab, tool or map switch.

use std::collections::BTreeSet;

use egui::accesskit::{Live, Role};
use egui::{Event, Key, Modifiers, PointerButton};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use fantasymapcraft_base::{ObjectId, QUANTA_PER_MU, Quanta};
use fantasymapcraft_derive::{Budget, CancelToken, NoProgress, Work};
use fantasymapcraft_doc::object::SCALE_ONE;
use fantasymapcraft_doc::{CoreKind, LineShape, Payload, RoadRoom, SymbolChoice};
use fantasymapcraft_geom::GridPoint;
use fantasymapcraft_tools::interact::select::{HitIndex, Inputs};
use fantasymapcraft_ui_egui::Editor;

use crate::{CMD, Machine, click, click_at, drag_map, focused_label, new_world, press, set_up, tab, until_committed, written};

fn click_map(h: &mut Harness<'_, Editor>, p: [f64; 2]) {
    let pos = h.state().screen_of(p);
    click_at(h, pos);
}

fn find_symbol<'a>(h: &'a Harness<'_, Editor>, prefix: &str) -> egui_kittest::Node<'a> {
    h.get_all_by_role(Role::ListBoxOption)
        .find(|n| n.accesskit_node().label().unwrap_or_default().starts_with(prefix))
        .unwrap_or_else(|| panic!("no symbol tile starting with {prefix}"))
}

/// Scrolls the Symbols sheet to the tile whose name starts with `prefix` and clicks it.
pub(crate) fn click_symbol(h: &mut Harness<'_, Editor>, prefix: &str) {
    find_symbol(h, prefix).scroll_to_me();
    h.run_steps(2);
    find_symbol(h, prefix).hover();
    h.step();
    find_symbol(h, prefix).click();
    h.run_steps(2);
}

fn paint_land(h: &mut Harness<'_, Editor>, half: f64) {
    h.state_mut().run("land.fill_polygon", serde_json::json!({ "rings": [[[-half, -half], [half, -half], [half, half], [-half, half]]] }));
    until_committed(h);
}

/// Zooms in from the whole-world fit to regional tree scale so pointer drags and keyboard steps
/// work at World Parchment's ~1.5 mu tree size.
fn zoom_to_forest_scale(h: &mut Harness<'_, Editor>) {
    crate::small_symbol_scene(h);
    for _ in 0..4 {
        press(h, CMD, Key::Equals);
    }
}

fn terrain_fills(h: &Harness<'_, Editor>) -> Vec<ObjectId> {
    let map = h.state().session().map().unwrap();
    let Some(layer) = map.layer(CoreKind::WorldTerrain) else { return Vec::new() };
    layer
        .nodes
        .iter()
        .flat_map(|n| n.objects().iter())
        .copied()
        .filter(|&id| matches!(map.object(id).map(|o| o.payload()), Some(Payload::FillArea(_))))
        .collect()
}

/// Every non-tombstone fill instance in `WorldTerrain`: `(fill_id, slot, x_quanta, y_quanta, scale)`.
fn terrain_fill_instances(h: &Harness<'_, Editor>) -> Vec<(ObjectId, String, i64, i64, u32)> {
    let map = h.state().session().map().unwrap();
    let Some(layer) = map.layer(CoreKind::WorldTerrain) else { return Vec::new() };
    let mut out: Vec<(ObjectId, String, i64, i64, u32)> = layer
        .nodes
        .iter()
        .flat_map(|n| n.objects().iter())
        .filter_map(|&id| match map.object(id)?.payload() {
            Payload::Instance { choice: SymbolChoice::Slot { slot, .. }, xform, area: Some((fill, _)), placement } if !placement.tombstone => {
                Some((*fill, slot.as_str().to_owned(), xform.x, xform.y, xform.scale))
            }
            _ => None,
        })
        .collect();
    out.sort();
    out
}

/// Starts a primary-button lasso drag along `path` on the canvas without releasing the button.
fn start_lasso_drag(h: &mut Harness<'_, Editor>, path: &[[f64; 2]]) {
    let first = h.state().screen_of(path[0]);
    h.event(Event::PointerMoved(first));
    h.step();
    h.event(Event::PointerButton { pos: first, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    for &p in &path[1..] {
        let pos = h.state().screen_of(p);
        h.event(Event::PointerMoved(pos));
        h.step();
    }
}

/// Releases the primary pointer button at map point `p`.
fn release_primary_at(h: &mut Harness<'_, Editor>, p: [f64; 2]) {
    let pos = h.state().screen_of(p);
    h.event(Event::PointerMoved(pos));
    h.step();
    h.event(Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.run_steps(2);
}

/// Whether the grid point (`x`, `y`) is inside the closed `ring` of map units or on its edge, by winding number: the ring's corners are put
/// on the grid first, as the fill's area has them, so that a symbol on the very edge counts as in it.
fn point_in_ring(ring: &[[f64; 2]], x: i64, y: i64) -> bool {
    let ring: Vec<[i64; 2]> = ring.iter().map(|p| p.map(|v| (v * QUANTA_PER_MU as f64).round() as i64)).collect();
    let mut winding = 0i32;
    for (i, &[ax, ay]) in ring.iter().enumerate() {
        let [bx, by] = ring[(i + 1) % ring.len()];
        let side = (bx - ax) * (y - ay) - (x - ax) * (by - ay);
        if side == 0 && (ax.min(bx)..=ax.max(bx)).contains(&x) && (ay.min(by)..=ay.max(by)).contains(&y) {
            return true;
        } else if ay <= y && by > y && side > 0 {
            winding += 1;
        } else if ay > y && by <= y && side < 0 {
            winding -= 1;
        }
    }
    winding != 0
}

/// Builds a `HitIndex` for the whole map so tests can verify no symbol stands on a road or river.
fn hit_index(h: &Harness<'_, Editor>) -> HitIndex {
    let session = h.state().session();
    let (map, view_id) = session.view();
    let map = map.expect("open map");
    let inputs = Inputs::new(map, view_id, session.look(), session.packs()).expect("hit index inputs");
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    HitIndex::build(&inputs, map.meta().extent, &mut work).expect("hit index builds")
}

/// D166 J4: on Terrain, a freehand lasso with two tree slots (`tree.broadleaf` and `tree.conifer`)
/// adds symbols inside the lasso only (none in the concave notch or outside), of those two slots
/// only; one undo removes the fill and every symbol; redo brings the exact same symbols back at
/// the exact same positions.
#[test]
fn lasso_on_terrain_fills_inside_with_chosen_slots_and_undo_redo_restores_positions() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    paint_land(&mut h, 200.0);
    zoom_to_forest_scale(&mut h);

    // Places does not accept FillArea in doc::CoreKind, so Fill with symbols is on Terrain only.
    tab(&mut h, "Places");
    assert!(h.query_by_label("Fill with symbols, tool").is_none(), "Places does not offer Fill with symbols");

    tab(&mut h, "Terrain");
    assert!(h.query_by_label("Fill with symbols, tool").is_some(), "Terrain offers Fill with symbols");
    assert!(h.query_by_label("Symbols, tool").is_some(), "Terrain keeps Symbols");

    click(&mut h, "Fill with symbols, tool");
    // Symbols sheet opens in multi-select mode; choose Broadleaf and Conifer together.
    assert!(h.get_all_by_role(Role::ListBox).any(|n| n.accesskit_node().is_multiselectable()), "Symbols sheet exposes multiselectable lists in Fill mode");
    click_symbol(&mut h, "Broadleaf,");
    click_symbol(&mut h, "Conifer,");
    assert_eq!(h.state().fill_slots(), ["tree.broadleaf", "tree.conifer"]);
    assert_eq!(find_symbol(&h, "Broadleaf,").accesskit_node().is_selected(), Some(true));
    assert_eq!(find_symbol(&h, "Conifer,").accesskit_node().is_selected(), Some(true));
    assert_eq!(find_symbol(&h, "Mountain,").accesskit_node().is_selected(), Some(false));

    // Draw a concave U-shaped lasso inside the land: symbols must stay inside the U, never in its notch.
    let u = [[-28.0, -24.0], [-8.0, -24.0], [-8.0, 4.0], [8.0, 4.0], [8.0, -24.0], [28.0, -24.0], [28.0, 24.0], [-28.0, 24.0]];
    drag_map(&mut h, &u, Modifiers::NONE);
    until_committed(&mut h);

    let fills = terrain_fills(&h);
    assert_eq!(fills.len(), 1, "one FillArea created: {:?}", h.state().said());
    let placed = terrain_fill_instances(&h);
    assert!(placed.len() > 10, "forest filled with multiple trees: {}", placed.len());

    let allowed: BTreeSet<&str> = ["tree.broadleaf", "tree.conifer"].into_iter().collect();
    let mut seen = BTreeSet::new();
    let mu = QUANTA_PER_MU as f64;
    for &(fill, ref slot, x, y, _) in &placed {
        assert_eq!(fill, fills[0], "every instance belongs to the fill");
        assert!(allowed.contains(slot.as_str()), "unexpected slot {slot}");
        seen.insert(slot.clone());
        let (mx, my) = (x as f64 / mu, y as f64 / mu);
        assert!(point_in_ring(&u, x, y), "symbol at ({mx:.2}, {my:.2}) lies outside the lasso");
    }
    assert_eq!(seen.len(), 2, "both chosen tree slots appear in the fill: {seen:?}");

    let msg = h.state().said().unwrap_or_default().to_owned();
    assert!(msg.starts_with("Filled area with "), "fill announced: {msg}");
    assert_eq!(h.get_by_label(&msg).accesskit_node().live(), Live::Polite);

    // One undo removes the fill and every symbol it placed.
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert!(terrain_fills(&h).is_empty(), "one undo removes the fill");
    assert!(terrain_fill_instances(&h).is_empty(), "one undo removes all placed symbols");

    // Redo brings the exact same symbols back at the exact same positions.
    press(&mut h, CMD | Modifiers::SHIFT, Key::Z);
    until_committed(&mut h);
    let redone = terrain_fill_instances(&h);
    assert_eq!(redone.len(), placed.len(), "redo restores the same number of symbols");
    let before_pos: Vec<(String, i64, i64)> = placed.iter().map(|(_, s, x, y, _)| (s.clone(), *x, *y)).collect();
    let after_pos: Vec<(String, i64, i64)> = redone.iter().map(|(_, s, x, y, _)| (s.clone(), *x, *y)).collect();
    assert_eq!(after_pos, before_pos, "redo restores every symbol to its exact position");
}

/// D166 J4: a road and a river running through the filled area each leave a clear band with no
/// symbol on them, and a road drawn later through the forest also clears its band (AD1).
#[test]
fn road_and_river_through_fill_area_leave_clear_bands() {
    leaves_clear_bands(&Machine::new());
}

/// The map where a tree stood on the bank of a river, whose line is drawn wider than the look's: symbols kept whole off water are kept off
/// its bank too.
#[test]
fn a_tree_beside_a_wide_bank_stands_clear_of_it() {
    leaves_clear_bands(&Machine::of_seed(10764931550394606583));
}

fn leaves_clear_bands(m: &Machine) {
    let mut h = m.editor();
    new_world(&mut h);
    paint_land(&mut h, 200.0);
    zoom_to_forest_scale(&mut h);

    // Draw an east-west road along y = 0 and a north-south river along x = 0 through the area.
    h.state_mut().run("route.draw", serde_json::json!({ "class": "road", "steps": [[-160.0, 0.0], [160.0, 0.0]] }));
    until_committed(&mut h);
    let road_id = h.state().session().map().unwrap().max_id().expect("road id");

    h.state_mut().run("river.draw", serde_json::json!({ "steps": [[0.0, -160.0], [0.0, 0.0], [0.0, 202.0]] }));
    until_committed(&mut h);
    let river_id = h.state().session().map().unwrap().max_id().expect("river id");

    tab(&mut h, "Terrain");
    click(&mut h, "Fill with symbols, tool");
    click_symbol(&mut h, "Broadleaf,");
    click_symbol(&mut h, "Conifer,");

    let area = [[-32.0, -28.0], [32.0, -28.0], [32.0, 28.0], [-32.0, 28.0]];
    drag_map(&mut h, &area, Modifiers::NONE);
    until_committed(&mut h);

    let placed = terrain_fill_instances(&h);
    assert!(placed.len() > 10, "forest populated around road and river: {}", placed.len());
    let index = hit_index(&h);
    let mu = QUANTA_PER_MU as f64;
    let (mut north, mut south, mut west, mut east) = (0usize, 0usize, 0usize, 0usize);
    assert_eq!(drawn_over(&h, &index, &placed, river_id), [], "no symbol is drawn over the river or its bank");
    assert_eq!(drawn_over_road(&h, &placed, road_id, 0.0), [], "nor over the road");
    for &(.., x, y, _) in &placed {
        let (mx, my) = (x as f64 / mu, y as f64 / mu);
        if my < 0.0 {
            north += 1;
        } else if my > 0.0 {
            south += 1;
        }
        if mx < 0.0 {
            west += 1;
        } else if mx > 0.0 {
            east += 1;
        }
    }
    assert!(north > 0 && south > 0, "trees stand on both sides of the road (north={north}, south={south})");
    assert!(west > 0 && east > 0, "trees stand on both sides of the river (west={west}, east={east})");

    // Drawing a second road later through the southern trees adapts the forest (AD1) to clear it too.
    h.state_mut().run("route.draw", serde_json::json!({ "class": "road", "steps": [[-160.0, 14.0], [160.0, 14.0]] }));
    until_committed(&mut h);
    let map = h.state().session().map().unwrap();
    let second_road = map
        .layer(CoreKind::WorldPlaces)
        .unwrap()
        .nodes
        .iter()
        .flat_map(|n| n.objects().iter())
        .copied()
        .find(|&id| id != road_id && matches!(map.object(id).map(|o| o.payload()), Some(Payload::Line(_))))
        .expect("second road id");
    let (index, placed) = (hit_index(&h), terrain_fill_instances(&h));
    assert_eq!(drawn_over(&h, &index, &placed, river_id), []);
    assert_eq!(drawn_over_road(&h, &placed, road_id, 0.0), []);
    assert_eq!(drawn_over_road(&h, &placed, second_road, 14.0), [], "none is left over the new road");
}

/// How far the drawings of `slot` reach up from where they stand and how wide they stand to either side, in quanta at `scale`: the least of them.
fn drawn_at_least(h: &Harness<'_, Editor>, slot: &str, scale: u32) -> [f64; 2] {
    let of = |s: &fantasymapcraft_pack::Symbol| {
        let (a, k) = (s.anchor(), s.info().default_size as f64 / s.size().x.max(1) as f64);
        let fills = s.parts().iter().filter_map(|p| if let fantasymapcraft_pack::Geometry::Fill(area) = &p.geometry { area.bounds() } else { None });
        let up = fills.map(|b| a.y - b.min().y).max().unwrap_or(0) as f64;
        let foot = {
            let b = s.footprint().outer().bounds();
            (b.max().x - a.x).min(a.x - b.min().x) as f64
        };
        [up * k, foot * k]
    };
    let world = |s: &&fantasymapcraft_pack::Symbol| s.slot().as_str() == slot && s.mode() == fantasymapcraft_pack::Mode::World;
    let pack = h.state().session().packs().iter().find(|p| p.symbols().any(|s| world(&s))).expect("a pack that draws it");
    let least = pack.symbols().filter(world).map(of).reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1])]).unwrap();
    least.map(|v| v * f64::from(scale) / f64::from(SCALE_ONE))
}

/// Those of `placed` that are drawn over `line`: where they stand, along their feet and up to their tops.
fn drawn_over(h: &Harness<'_, Editor>, index: &HitIndex, placed: &[(ObjectId, String, i64, i64, u32)], line: ObjectId) -> Vec<(String, i64, i64)> {
    let over = |(_, slot, x, y, scale): &(ObjectId, String, i64, i64, u32)| {
        let [up, foot] = drawn_at_least(h, slot, *scale);
        assert!(up > 0.0 && foot > 0.0, "{slot} is drawn");
        let mut spots = (-8..=8).map(|i| (foot * f64::from(i) / 8.0, 0.0)).chain((0..=16).map(|i| (0.0, up * f64::from(i) / 16.0)));
        let meets = |(dx, dy): (f64, f64)| {
            let p = GridPoint::new(x + dx as i64, y - dy as i64);
            index.pick(p, Quanta(0), None).expect("inside the extent").hits.iter().any(|hit| hit.object == line)
        };
        spots.any(meets).then(|| (slot.clone(), *x, *y))
    };
    placed.iter().filter_map(over).collect()
}

/// Those of `placed` that are drawn over the straight road `road`, along `y`.
fn drawn_over_road(h: &Harness<'_, Editor>, placed: &[(ObjectId, String, i64, i64, u32)], road: ObjectId, y: f64) -> Vec<(String, i64, i64)> {
    let map = h.state().session().map().unwrap();
    let half = match map.object(road).map(|o| o.payload()) {
        Some(Payload::Line(l)) if let LineShape::Route { style, .. } = &l.shape => style.casing_mu.max(style.fill_mu) / 2.0,
        _ => panic!("a road"),
    };
    let edge = |side: f64| (y + side * half) * QUANTA_PER_MU as f64;
    let over = |(_, slot, x, at, scale): &(ObjectId, String, i64, i64, u32)| {
        let (foot, top) = (*at as f64, *at as f64 - drawn_at_least(h, slot, *scale)[0]);
        (foot > edge(-1.0) && top < edge(1.0)).then(|| (slot.clone(), *x, *at))
    };
    placed.iter().filter_map(over).collect()
}

/// D166 J4, rule 21: keyboard-only end-to-end flow — Alt+4 enters Terrain, Tab reaches Fill with
/// symbols, Enter opens Symbols in multi-select mode, arrows + Enter choose Broadleaf and Conifer
/// (keeping focus in the grid), Shift+F6 focuses the canvas, arrows + Space place a polygon,
/// Backspace removes a stray point, Enter commits the fill, Ctrl+Z undoes it, and Escape ends.
#[test]
fn keyboard_only_chooses_slots_places_polygon_and_fills() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    paint_land(&mut h, 200.0);
    zoom_to_forest_scale(&mut h);
    let canvas_focused = |h: &Harness<'_, Editor>| h.get_all_by_role(Role::Canvas).any(|n| n.accesskit_node().is_focused());

    // Alt+4 enters Terrain (focus on the first tray entry, the Mountains brush); Tab past the
    // spray brushes reaches Fill with symbols.
    press(&mut h, Modifiers::ALT, Key::Num4);
    crate::tab_past_spray_brushes(&mut h);
    assert!(focused_label(&h).is_some_and(|l| l.starts_with("Fill with symbols, tool")), "Tab reached Fill with symbols: {:?}", focused_label(&h));

    // Enter activates Fill with symbols, opening Symbols sheet with focus on the grid.
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(focused_label(&h).is_some_and(|l| l.contains(", Terrain")), "Symbols sheet focused first tile: {:?}", focused_label(&h));

    // Arrow to Broadleaf, press Enter to toggle it on (focus stays in the grid so we can pick more).
    for _ in 0..20 {
        if focused_label(&h).is_some_and(|l| l.starts_with("Broadleaf,")) {
            break;
        }
        press(&mut h, Modifiers::NONE, Key::ArrowDown);
    }
    assert!(focused_label(&h).is_some_and(|l| l.starts_with("Broadleaf,")), "arrows reached Broadleaf: {:?}", focused_label(&h));
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(h.state().fill_slots(), ["tree.broadleaf"]);
    assert!(focused_label(&h).is_some_and(|l| l.starts_with("Broadleaf,")), "focus stays on tile for multi-select");

    // ArrowRight to Conifer and press Enter to add it too.
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    assert!(focused_label(&h).is_some_and(|l| l.starts_with("Conifer,")), "ArrowRight reached Conifer: {:?}", focused_label(&h));
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(h.state().fill_slots(), ["tree.broadleaf", "tree.conifer"]);

    // Follow the chosen tile's accessible hint from the sheet directly to the canvas (F1).
    let hint = find_symbol(&h, "Conifer,").accesskit_node().description().unwrap_or_default().to_owned();
    assert!(hint.contains("Shift+F6"), "chosen tile hint names Shift+F6: {hint}");
    assert!(!hint.contains("press F6"), "chosen tile hint does not give wrong F6 key: {hint}");
    let mods = if hint.contains("Shift+F6") { Modifiers::SHIFT } else { Modifiers::NONE };
    press(&mut h, mods, Key::F6);
    assert!(canvas_focused(&h), "following the sheet hint's key landed on the canvas: {:?}", focused_label(&h));
    let canvas_label = h.get_all_by_role(Role::Canvas).next().and_then(|n| n.accesskit_node().label()).unwrap_or_default();
    assert!(canvas_label.contains("Fill with symbols") && canvas_label.contains("Broadleaf, Conifer"), "canvas label names tool and slots: {canvas_label}");

    // Place a 4-point rectangle by keyboard cursor + Space (exercising Backspace once too).
    for _ in 0..3 {
        press(&mut h, Modifiers::NONE, Key::ArrowLeft);
        press(&mut h, Modifiers::NONE, Key::ArrowUp);
    }
    press(&mut h, Modifiers::NONE, Key::Space);
    assert_eq!(h.state().steps_points().len(), 1);

    for _ in 0..6 {
        press(&mut h, Modifiers::NONE, Key::ArrowRight);
    }
    press(&mut h, Modifiers::NONE, Key::Space);
    assert_eq!(h.state().steps_points().len(), 2);

    // Backspace removes the last point, then Space replaces it.
    press(&mut h, Modifiers::NONE, Key::Backspace);
    assert_eq!(h.state().steps_points().len(), 1);
    press(&mut h, Modifiers::NONE, Key::Space);
    assert_eq!(h.state().steps_points().len(), 2);

    for _ in 0..6 {
        press(&mut h, Modifiers::NONE, Key::ArrowDown);
    }
    press(&mut h, Modifiers::NONE, Key::Space);
    assert_eq!(h.state().steps_points().len(), 3);

    for _ in 0..6 {
        press(&mut h, Modifiers::NONE, Key::ArrowLeft);
    }
    press(&mut h, Modifiers::NONE, Key::Space);
    assert_eq!(h.state().steps_points().len(), 4);
    let poly = h.state().steps_points().to_vec();

    // Enter commits the fill.
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert!(h.state().steps_points().is_empty(), "points cleared after commit: {:?}", h.state().said());

    let placed = terrain_fill_instances(&h);
    assert!(!placed.is_empty(), "keyboard polygon filled with symbols: {:?}", h.state().said());
    for &(_, ref slot, x, y, _) in &placed {
        assert!(slot == "tree.broadleaf" || slot == "tree.conifer", "only chosen slots placed: {slot}");
        assert!(point_in_ring(&poly, x, y), "symbol lies inside the keyboard polygon");
    }

    // Properties sheet (opened by F2) names Symbols… on the context bar (F6), which reaches Symbols and then Shift+F6 returns to the canvas (F1).
    press(&mut h, Modifiers::NONE, Key::F2);
    assert!(h.query_by_label_contains("Symbols… on the context bar").is_some(), "Properties hint points to Symbols… on the context bar");
    assert!(h.query_by_label_contains("in the Symbols sheet (F6)").is_none(), "Properties does not point F6 to a closed Symbols sheet");
    // From Properties (SheetStart), F6 cycles Tab -> FirstTool -> ContextBar (Symbols…).
    for _ in 0..4 {
        if focused_label(&h).as_deref() == Some("Symbols…") {
            break;
        }
        press(&mut h, Modifiers::NONE, Key::F6);
    }
    assert_eq!(focused_label(&h).as_deref(), Some("Symbols…"), "F6 reached Symbols… on the context bar");
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(
        focused_label(&h).is_some_and(|l| l.contains(", Trees") || l.contains(", Terrain")),
        "Enter on Symbols… focused Symbols sheet: {:?}",
        focused_label(&h)
    );
    press(&mut h, Modifiers::SHIFT, Key::F6);
    assert!(canvas_focused(&h), "Shift+F6 returned to canvas from Symbols sheet");

    // One undo removes the fill; Escape ends the Fill tool.
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert!(terrain_fills(&h).is_empty() && terrain_fill_instances(&h).is_empty(), "one undo removes keyboard fill");

    press(&mut h, Modifiers::NONE, Key::Escape);
    assert!(h.state().said().is_some_and(|s| s.contains("Fill with symbols ended")), "Escape ends Fill tool: {:?}", h.state().said());
}

/// D166 J4, rule 15: no slot chosen, too few points, too small an area, or an area off land are
/// each refused with an assertive message in the live region, leaving the document unchanged.
#[test]
fn too_small_area_or_no_slot_chosen_is_refused_leaving_document_unchanged() {
    let m = Machine::new();
    let mut h = m.editor();
    // A fill's seed follows the map's, fresh at each Start, and step 4b's tiny triangle still
    // holds a tree for about one seed in seventy, as the preview and the commit agree (#443): the
    // map's seed is fixed so that the triangle holds none.
    h.state_mut().run("map.new", serde_json::json!({ "kind": "world", "seed": 1 }));
    set_up(&mut h);
    written(&mut h);
    paint_land(&mut h, 200.0);
    zoom_to_forest_scale(&mut h);

    let baseline_hash = h.state().session().map().unwrap().semantic_hash();
    let baseline_objects = h.state().session().map().unwrap().objects().len();

    tab(&mut h, "Terrain");
    click(&mut h, "Fill with symbols, tool");
    assert!(h.state().fill_slots().is_empty(), "no slots chosen initially");

    // 1. Lasso with no slot chosen -> refused, document unchanged.
    drag_map(&mut h, &[[-20.0, -20.0], [20.0, -20.0], [20.0, 20.0], [-20.0, 20.0]], Modifiers::NONE);
    until_committed(&mut h);
    let msg = h.state().said().unwrap_or_default().to_owned();
    assert!(msg.contains("Choose at least one symbol"), "no-slot lasso refused: {msg}");
    assert_eq!(h.get_by_label(&msg).accesskit_node().live(), Live::Assertive);
    assert_eq!(h.state().session().map().unwrap().semantic_hash(), baseline_hash);
    assert_eq!(h.state().session().map().unwrap().objects().len(), baseline_objects);

    // 2. Polygon with no slot chosen -> refused, document unchanged.
    click_map(&mut h, [-20.0, -20.0]);
    click_map(&mut h, [20.0, -20.0]);
    click_map(&mut h, [0.0, 20.0]);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    let msg = h.state().said().unwrap_or_default().to_owned();
    assert!(msg.contains("Choose at least one symbol"), "no-slot polygon refused: {msg}");
    assert_eq!(h.get_by_label(&msg).accesskit_node().live(), Live::Assertive);
    assert_eq!(h.state().session().map().unwrap().semantic_hash(), baseline_hash);
    for _ in 0..3 {
        press(&mut h, Modifiers::NONE, Key::Backspace);
    }

    // Choose a tree slot so the remaining checks test area refusals.
    click_symbol(&mut h, "Broadleaf,");
    assert_eq!(h.state().fill_slots(), ["tree.broadleaf"]);

    // 3. Polygon with too few points (2 points) -> refused, document unchanged.
    click_map(&mut h, [-15.0, 0.0]);
    click_map(&mut h, [15.0, 0.0]);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    let msg = h.state().said().unwrap_or_default().to_owned();
    assert!(msg.contains("at least 3 points"), "too-few-points refused: {msg}");
    assert_eq!(h.get_by_label(&msg).accesskit_node().live(), Live::Assertive);
    assert_eq!(h.state().session().map().unwrap().semantic_hash(), baseline_hash);
    press(&mut h, Modifiers::NONE, Key::Backspace);
    press(&mut h, Modifiers::NONE, Key::Backspace);

    // 4a. Too small a lasso (only a straight 2-point drag) -> refused, document unchanged.
    drag_map(&mut h, &[[0.0, 0.0], [10.0, 0.0]], Modifiers::NONE);
    until_committed(&mut h);
    let msg = h.state().said().unwrap_or_default().to_owned();
    assert!(msg.contains("too small"), "tiny lasso refused: {msg}");
    assert_eq!(h.get_by_label(&msg).accesskit_node().live(), Live::Assertive);
    assert_eq!(h.state().session().map().unwrap().semantic_hash(), baseline_hash);

    // 4b. Too small a polygon (tiny 3-point triangle on land where no tree can fit) -> refused,
    // document unchanged (no empty FillArea committed).
    // Zoom in further so 0.1 mu clicks are distinct on screen.
    for _ in 0..4 {
        press(&mut h, CMD, Key::Equals);
    }
    click_map(&mut h, [0.0, 0.0]);
    click_map(&mut h, [0.1, 0.0]);
    click_map(&mut h, [0.0, 0.1]);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    let msg = h.state().said().unwrap_or_default().to_owned();
    assert_eq!(msg, "The area is too small for the chosen symbols.", "tiny triangle refused with the exact preview refusal: {msg}");
    assert_eq!(h.get_by_label(&msg).accesskit_node().live(), Live::Assertive);
    assert_eq!(h.state().session().map().unwrap().semantic_hash(), baseline_hash);
    assert_eq!(h.state().session().map().unwrap().objects().len(), baseline_objects);
    for _ in 0..3 {
        press(&mut h, Modifiers::NONE, Key::Backspace);
    }

    // 5. Area completely off land (in the sea) -> refused, document unchanged.
    press(&mut h, CMD, Key::Num0); // Fit the whole map so the sea around the island is on screen.
    click_map(&mut h, [300.0, -30.0]);
    click_map(&mut h, [350.0, -30.0]);
    click_map(&mut h, [350.0, 30.0]);
    click_map(&mut h, [300.0, 30.0]);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    let msg = h.state().said().unwrap_or_default().to_owned();
    assert!(msg.contains("No symbols fit"), "off-land area refused: {msg}");
    assert_eq!(h.get_by_label(&msg).accesskit_node().live(), Live::Assertive);
    assert_eq!(h.state().session().map().unwrap().semantic_hash(), baseline_hash);
    assert_eq!(h.state().session().map().unwrap().objects().len(), baseline_objects);
}

/// D166 J4 (F5, F6): Fill keeps an open History sheet beside the canvas; switching to Symbols on
/// the Terrain tray ends Fill and announces it in the live region; cancelling Fill closes the
/// Symbols sheet (keeping chosen symbols on the same map); opening or closing a map clears chosen
/// symbols; and a half-drawn lasso is dropped on tab, tool or map switch.
#[test]
fn fill_keeps_history_announces_symbols_switch_and_cleans_up() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    paint_land(&mut h, 200.0);
    zoom_to_forest_scale(&mut h);
    let canvas_focused = |h: &Harness<'_, Editor>| h.get_all_by_role(Role::Canvas).any(|n| n.accesskit_node().is_focused());
    let canvas_label = |h: &Harness<'_, Editor>| h.get_all_by_role(Role::Canvas).next().and_then(|n| n.accesskit_node().label()).unwrap_or_default().to_owned();
    let symbols_open = |h: &Harness<'_, Editor>| h.query_all_by_role(Role::ListBoxOption).next().is_some();

    // F5: History stays open beside the canvas when Fill is activated, as with other steps tools.
    click(&mut h, "History");
    let history_on =
        |h: &Harness<'_, Editor>| h.get_by_role_and_label(Role::Button, "History").accesskit_node().toggled() == Some(egui::accesskit::Toggled::True);
    assert!(history_on(&h), "History sheet opened");
    tab(&mut h, "Terrain");
    click(&mut h, "Fill with symbols, tool");
    assert!(history_on(&h), "History stayed open beside Fill");
    assert!(!symbols_open(&h), "Symbols sheet did not replace History");
    assert!(canvas_focused(&h), "canvas focused while History stays open");
    assert!(canvas_label(&h).contains("Fill with symbols"), "Fill is active: {}", canvas_label(&h));
    let history_hint = h.state().said().unwrap_or_default().to_owned();
    assert!(history_hint.contains("Symbols… on the context bar"), "History-open Fill hint names Symbols… on the context bar: {history_hint}");
    assert!(!history_hint.contains("in the Symbols sheet"), "History-open Fill hint does not send user to closed Symbols sheet: {history_hint}");
    // Cancelling Fill while History is open leaves History open.
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert!(history_on(&h), "cancelling Fill leaves History open");
    h.get_by_role_and_label(Role::Button, "History").click();
    h.run_steps(2);
    assert!(!history_on(&h), "History sheet closed");

    // F5: choosing Symbols while Fill is active ends Fill, announces it in the live region, and
    // puts the Symbols sheet into single-symbol placement mode (not multiselectable).
    click(&mut h, "Fill with symbols, tool");
    assert!(symbols_open(&h), "Symbols sheet opened for Fill");
    assert!(h.state().said().unwrap_or_default().contains("in the Symbols sheet"), "Symbols-open Fill hint names the Symbols sheet: {:?}", h.state().said());
    assert!(h.get_all_by_role(Role::ListBox).any(|n| n.accesskit_node().is_multiselectable()), "Symbols sheet is multiselectable in Fill mode");
    click(&mut h, "Symbols, tool");
    let ended = h.state().said().unwrap_or_default().to_owned();
    assert_eq!(ended, "Fill with symbols ended.", "switching to Symbols announces Fill ended: {ended}");
    assert_eq!(h.get_by_label(&ended).accesskit_node().live(), Live::Polite);
    assert!(!canvas_label(&h).contains("Fill with symbols"), "Fill is no longer active: {}", canvas_label(&h));
    assert!(symbols_open(&h), "Symbols sheet stays open in placement mode");
    assert!(!h.get_all_by_role(Role::ListBox).any(|n| n.accesskit_node().is_multiselectable()), "Symbols sheet left multi-select mode");

    // Same when polygon points were already placed: switching to Symbols cancels Fill and drops points.
    click(&mut h, "Fill with symbols, tool");
    click_symbol(&mut h, "Broadleaf,");
    click_map(&mut h, [-20.0, -20.0]);
    assert_eq!(h.state().steps_points().len(), 1);
    click(&mut h, "Symbols, tool");
    assert_eq!(h.state().said(), Some("Fill with symbols cancelled."));
    assert!(h.state().steps_points().is_empty(), "switching to Symbols dropped placed points");

    // F6: cancelling Fill (Escape) closes the Symbols sheet it opened (one the person opened stays, as beside any tool) and
    // focuses the canvas, while keeping the chosen symbols for the next Fill on the same map.
    click(&mut h, "Close");
    click(&mut h, "Fill with symbols, tool");
    assert!(symbols_open(&h), "Symbols sheet opened for Fill");
    assert_eq!(h.state().fill_slots(), ["tree.broadleaf"], "chosen symbols kept on the same map");
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert!(!symbols_open(&h), "Escape closed the Symbols sheet");
    assert!(canvas_focused(&h), "Escape focused the canvas");
    assert_eq!(h.state().fill_slots(), ["tree.broadleaf"], "Escape on the same map keeps chosen symbols");

    // F6: a half-drawn lasso is dropped on tab switch (Alt+3), tool switch (V) and map switch.
    // Re-entering Fill before releasing the pointer ensures any stale canvas lasso would commit.
    let partial = [[-24.0, -24.0], [24.0, -24.0], [24.0, 24.0]];

    // 1. Tab switch drops a half-drawn lasso.
    click(&mut h, "Fill with symbols, tool");
    start_lasso_drag(&mut h, &partial);
    press(&mut h, Modifiers::ALT, Key::Num3); // Water tab
    press(&mut h, Modifiers::ALT, Key::Num4); // back to Terrain
    crate::tab_past_spray_brushes(&mut h); // Fill with symbols
    press(&mut h, Modifiers::NONE, Key::Enter); // re-activate Fill before releasing pointer
    release_primary_at(&mut h, [-24.0, 24.0]);
    until_committed(&mut h);
    assert!(terrain_fills(&h).is_empty(), "tab switch dropped half-drawn lasso: {:?}", h.state().said());

    // 2. Tool switch (Select, V) drops a half-drawn lasso.
    start_lasso_drag(&mut h, &partial);
    press(&mut h, Modifiers::NONE, Key::V); // Select
    press(&mut h, Modifiers::ALT, Key::Num4); // Terrain
    crate::tab_past_spray_brushes(&mut h); // Fill with symbols
    press(&mut h, Modifiers::NONE, Key::Enter); // re-activate Fill before releasing pointer
    release_primary_at(&mut h, [-24.0, 24.0]);
    until_committed(&mut h);
    assert!(terrain_fills(&h).is_empty(), "tool switch dropped half-drawn lasso: {:?}", h.state().said());

    // 3. Map switch drops a half-drawn lasso AND clears the chosen symbols.
    // Save the current land map (`first.fmap`), open a second clean land map (`other.fmap`), start
    // a half-drawn lasso with a symbol chosen, then switch back to `first.fmap` by keyboard
    // (keeping the primary pointer held so a stale canvas lasso would still be dragged). Check the
    // chosen symbols were cleared, then re-activate Fill and pick a symbol by keyboard before
    // releasing the pointer so any surviving lasso would commit on `first.fmap`'s land.
    m.answers.push("first.fmap");
    press(&mut h, CMD, Key::S);
    written(&mut h);
    let first_id = h.state().session().map().unwrap().meta().id;
    press(&mut h, CMD, Key::N);
    click(&mut h, "Empty sea");
    click(&mut h, "Start");
    set_up(&mut h);
    paint_land(&mut h, 200.0);
    zoom_to_forest_scale(&mut h);
    m.answers.push("other.fmap");
    press(&mut h, CMD, Key::S);
    written(&mut h);
    assert_ne!(h.state().session().map().unwrap().meta().id, first_id, "created second land map");
    tab(&mut h, "Terrain");
    click(&mut h, "Fill with symbols, tool");
    click_symbol(&mut h, "Broadleaf,");
    assert_eq!(h.state().fill_slots(), ["tree.broadleaf"]);
    start_lasso_drag(&mut h, &partial);
    m.answers.push("first.fmap");
    press(&mut h, CMD, Key::O);
    h.run_steps(2);
    assert_eq!(h.state().session().map().unwrap().meta().id, first_id, "switched back to first.fmap");
    assert!(h.state().fill_slots().is_empty(), "switching maps clears chosen fill symbols");
    press(&mut h, Modifiers::ALT, Key::Num4); // Terrain
    crate::tab_past_spray_brushes(&mut h); // Fill with symbols
    press(&mut h, Modifiers::NONE, Key::Enter); // re-activate Fill before releasing pointer
    press(&mut h, Modifiers::NONE, Key::Enter); // re-choose first symbol on the new map
    assert!(!h.state().fill_slots().is_empty(), "re-chose a symbol on the new map");
    release_primary_at(&mut h, [-24.0, 24.0]);
    until_committed(&mut h);
    assert!(terrain_fills(&h).is_empty(), "map switch dropped half-drawn lasso: {:?}", h.state().said());

    // F6: replacing a clean saved map (`first.fmap`) with a new map closes the previous map
    // (`close_map_inner`), clearing the chosen symbols.
    assert!(!h.state().fill_slots().is_empty(), "a symbol is chosen before replacing first.fmap");
    press(&mut h, CMD, Key::N);
    click(&mut h, "Empty sea");
    click(&mut h, "Start");
    set_up(&mut h);
    assert_ne!(h.state().session().map().unwrap().meta().id, first_id, "replaced clean saved map");
    assert!(h.state().fill_slots().is_empty(), "replacing a clean saved map clears chosen fill symbols");

    // F6: opening a saved map over a clean open map (`File › Open map…`) closes the previous map
    // (`close_map_inner`), clearing the chosen symbols.
    m.answers.push("second.fmap");
    press(&mut h, CMD, Key::S);
    written(&mut h);
    tab(&mut h, "Terrain");
    click(&mut h, "Fill with symbols, tool");
    click_symbol(&mut h, "Broadleaf,");
    assert_eq!(h.state().fill_slots(), ["tree.broadleaf"]);
    m.answers.push("first.fmap");
    click(&mut h, "File");
    click(&mut h, "Open map…");
    h.run_steps(2);
    assert_eq!(h.state().session().map().unwrap().meta().id, first_id, "opened saved map");
    assert!(h.state().fill_slots().is_empty(), "opening a saved map clears chosen fill symbols");

    // F6: closing a map (File › Close) clears the chosen symbols too.
    tab(&mut h, "Terrain");
    click(&mut h, "Fill with symbols, tool");
    click_symbol(&mut h, "Broadleaf,");
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert_eq!(h.state().fill_slots(), ["tree.broadleaf"]);
    click(&mut h, "File");
    click(&mut h, "Close");
    if h.query_by_label("Don't save").is_some() {
        click(&mut h, "Don't save");
    }
    h.run_steps(2);
    assert!(h.state().session().map().is_none(), "map closed");
    assert!(h.state().fill_slots().is_empty(), "closing a map clears chosen fill symbols");
}

#[test]
fn fill_choices_offer_area_symbols_while_place_keeps_every_slot() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Terrain");
    click(&mut h, "Fill with symbols, tool");
    let slots = |h: &Harness<'_, Editor>| h.get_all_by_role(Role::ListBoxOption).filter_map(|n| n.accesskit_node().label()).collect::<Vec<_>>();
    let offered = slots(&h);
    for slot in ["Broadleaf, Trees", "Conifer, Trees", "Mountain, Terrain"] {
        assert!(offered.iter().any(|name| name.contains(slot)), "fill lacks {slot}: {offered:?}");
    }
    for slot in ["Castle, Landmarks", "Town, Settlements", "Plain compass, Ornaments"] {
        assert!(!offered.iter().any(|name| name.contains(slot)), "fill offers {slot}");
    }
    click(&mut h, "Symbols, tool");
    let offered = slots(&h);
    for slot in ["Broadleaf, Trees", "Mountain, Terrain", "Castle, Landmarks", "Town, Settlements", "Plain compass, Ornaments"] {
        assert!(offered.iter().any(|name| name.contains(slot)), "place lacks {slot}: {offered:?}");
    }
}

/// N-B-18: the chosen symbols have a number each, how often they are picked, typed or stepped by
/// keyboard, which the fill and its preview are made with; a tree of the fill shows them in
/// Properties, where Apply fills again as one undo step.
#[test]
fn a_mixes_numbers_decide_how_often_each_symbol_is_picked() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    paint_land(&mut h, 200.0);
    zoom_to_forest_scale(&mut h);
    tab(&mut h, "Terrain");
    click(&mut h, "Fill with symbols, tool");
    click_symbol(&mut h, "Broadleaf,");
    let numbers = |h: &Harness<'_, Editor>| h.query_all_by_role(Role::SpinButton).filter_map(|n| n.accesskit_node().label()).collect::<Vec<_>>();
    assert!(!numbers(&h).contains(&"How often Broadleaf is picked".to_owned()), "one symbol has nothing to be weighed against: {:?}", numbers(&h));
    click_symbol(&mut h, "Conifer,");
    let set = |h: &mut Harness<'_, Editor>, name: &str, n: &str| {
        h.get_by_role_and_label(Role::SpinButton, name).focus();
        h.run_steps(2);
        press(h, CMD, Key::A);
        h.event(egui::Event::Text(n.into()));
        h.run_steps(2);
        press(h, Modifiers::NONE, Key::Tab);
    };
    set(&mut h, "How often Conifer is picked", "9");
    assert!(h.query_by_label("90 %").is_some() && h.query_by_label("10 %").is_some());
    let square = [[-28.0, -24.0], [28.0, -24.0], [28.0, 24.0], [-28.0, 24.0], [-28.0, -20.0]];
    drag_map(&mut h, &square, Modifiers::NONE);
    until_committed(&mut h);
    let count = |h: &Harness<'_, Editor>| {
        let placed = terrain_fill_instances(h);
        let of = |slot: &str| placed.iter().filter(|p| p.1 == slot).count();
        (of("tree.broadleaf"), of("tree.conifer"))
    };
    let (broad, conifers) = count(&h);
    assert!(broad > 0 && conifers > 4 * broad, "{broad} and {conifers}");

    // A tree of it: the fill's numbers, and other ones applied.
    let before = h.state().session().history().undo_steps().count();
    let mu = QUANTA_PER_MU as f64;
    let (.., x, y, _) = terrain_fill_instances(&h).into_iter().min_by_key(|p| p.2.abs() + p.3.abs()).unwrap();
    press(&mut h, Modifiers::NONE, Key::V);
    // From its foot up, as the trees stand elsewhere on each run and a click at the very foot may miss the drawing.
    for up in 0..12 {
        if h.state().selection().is_empty() {
            click_map(&mut h, [x as f64 / mu, y as f64 / mu - f64::from(up) * 0.25]);
            // A click so soon after a fill is kept, and made once what lies under the pointer is known.
            crate::until_index(&mut h);
        }
    }
    assert!(!h.state().selection().is_empty(), "a tree is selected");
    press(&mut h, Modifiers::NONE, Key::F2);
    h.run_steps(3);
    let apply = |h: &Harness<'_, Editor>| h.get_by_label("Apply to the wood").accesskit_node().is_disabled();
    assert!(apply(&h), "nothing to apply yet");
    set(&mut h, "How often Conifer is picked", "1");
    set(&mut h, "How often Broadleaf is picked", "9");
    assert_eq!(count(&h), (broad, conifers), "not until Apply");
    click_in_view(&mut h, "Apply to the wood");
    until_committed(&mut h);
    let (broad_now, conifers_now) = count(&h);
    assert!(conifers_now > 0 && broad_now > 4 * conifers_now, "{broad_now} and {conifers_now}: {:?}", h.state().said());
    assert!(apply(&h) && h.state().session().history().undo_steps().count() == before + 1);
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_eq!(count(&h), (broad, conifers));

    // And how much room it leaves roads and water: whole symbols, as made, or their feet alone.
    let room = |h: &Harness<'_, Editor>| {
        let map = h.state().session().map().unwrap();
        map.objects().iter().find_map(|o| if let Payload::FillArea(f) = o.payload() { Some([f.roads, f.water]) } else { None })
    };
    let marked = |h: &Harness<'_, Editor>, name: &str| h.get_by_label(name).accesskit_node().toggled() == Some(egui::accesskit::Toggled::True);
    assert!(room(&h) == Some([Some(RoadRoom::Whole); 2]) && marked(&h, "Stay clear of them, beside roads and water"));
    click_in_view(&mut h, "May overlap them, beside roads and water");
    until_committed(&mut h);
    assert!(room(&h) == Some([Some(RoadRoom::Feet); 2]) && marked(&h, "May overlap them, beside roads and water"), "{:?}", h.state().said());
    // And settlements, landmarks and names, by a tick of their own.
    let clear = |h: &Harness<'_, Editor>| {
        let map = h.state().session().map().unwrap();
        map.objects().iter().find_map(|o| if let Payload::FillArea(f) = o.payload() { Some(f.off_places) } else { None })
    };
    assert_eq!(clear(&h), Some(true), "a new wood keeps clear of them");
    click_in_view(&mut h, "Clear of places and names");
    until_committed(&mut h);
    assert_eq!(clear(&h), Some(false), "{:?}", h.state().said());
}

/// The colours of its own that each standing tree of the fills has, its leaves' first and then their shade.
fn tree_colours(h: &Harness<'_, Editor>) -> Vec<(ObjectId, Vec<[u8; 4]>)> {
    let map = h.state().session().map().unwrap();
    let standing = |p: &Payload| matches!(p, Payload::Instance { area: Some(_), placement, .. } if !placement.tombstone);
    let trees = map.objects().iter().filter(|o| standing(o.payload()));
    trees.map(|o| (o.id(), o.content().style.colours.iter().map(|c| c.rgba).collect())).collect()
}

/// How many trees have leaves in `rgb`, or no colour of their own.
fn wearing(h: &Harness<'_, Editor>, rgb: Option<[u8; 3]>) -> usize {
    let wants = rgb.map(|[r, g, b]| [r, g, b, 255]);
    tree_colours(h).iter().filter(|(_, c)| c.first() == wants.as_ref()).count()
}

/// Sets the number field called `name`, by keyboard.
fn set_number(h: &mut Harness<'_, Editor>, name: &str, n: &str) {
    h.get_by_role_and_label(Role::SpinButton, name).focus();
    h.run_steps(2);
    press(h, CMD, Key::A);
    h.event(egui::Event::Text(n.into()));
    h.run_steps(2);
    press(h, Modifiers::NONE, Key::Tab);
}

const STRAW: [u8; 3] = [0xdd, 0xca, 0x8e];
const RUST: [u8; 3] = [0xb4, 0x6b, 0x40];

/// Scrolls to the control called `label` and clicks it.
fn click_in_view(h: &mut Harness<'_, Editor>, label: &str) {
    h.get_by_label(label).scroll_to_me();
    h.run_steps(2);
    click(h, label);
}

/// The swatches of the open colours that are ticked, by name.
fn ticked(h: &Harness<'_, Editor>) -> Vec<String> {
    let on = |n: &egui_kittest::Node<'_>| n.accesskit_node().toggled() == Some(egui::accesskit::Toggled::True);
    h.query_all_by_role(Role::RadioButton).filter(on).filter_map(|n| n.accesskit_node().label()).filter(|l| l.contains(", #")).collect()
}

/// Terrain with Fill with symbols in hand and Broadleaf chosen, on land.
fn choosing_a_mix(m: &Machine) -> Harness<'static, Editor> {
    let mut h = m.editor();
    new_world(&mut h);
    paint_land(&mut h, 200.0);
    zoom_to_forest_scale(&mut h);
    tab(&mut h, "Terrain");
    click(&mut h, "Fill with symbols, tool");
    click_symbol(&mut h, "Broadleaf,");
    h.run_steps(4);
    h
}

const AGAIN: &str = "+ Colour: Broadleaf again, in another colour";

/// A wood of one kind of tree in several colours, mostly the look's: "+ Colour" puts the tree in the mix again in another colour,
/// with the colours open, a swatch is a click, and the numbers say how many are what. Properties of a tree heads the whole wood
/// before the one tree, changes the colours of the wood that stands, all in one step, and leaves the tree coloured by hand, which
/// it says.
#[test]
fn a_wood_of_one_tree_in_three_colours_is_made_and_changed() {
    let m = Machine::new();
    // The first symbol chosen brings its row into sight, so no scrolling is needed to find its colours.
    let mut h = choosing_a_mix(&m);
    click(&mut h, AGAIN);
    h.run_steps(2);
    let [start] = &ticked(&h)[..] else { panic!("one colour is ticked: {:?}", ticked(&h)) };
    assert_eq!(focused_label(&h).as_ref(), Some(start), "the keyboard is on the ticked colour");
    click_in_view(&mut h, "Straw, #ddca8e");
    assert_eq!(ticked(&h), ["Straw, #ddca8e"]);
    click_in_view(&mut h, "Done");
    assert_eq!(focused_label(&h).as_deref(), Some("Broadleaf, Straw: choose its colours"));
    assert_eq!(h.state().said(), Some("Broadleaf is now Straw."));
    // Escape takes a colour just added out again, and puts back what a row had before.
    click_in_view(&mut h, AGAIN);
    click_in_view(&mut h, "Rust, #b46b40");
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert!(h.query_by_label("Straw, #ddca8e").is_none() && h.query_all_by_label("50 %").count() == 2, "closed, with two rows");
    click_in_view(&mut h, "Broadleaf, Straw: choose its colours");
    click_in_view(&mut h, "Rust, #b46b40");
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert!(h.query_by_label("Broadleaf, Straw: choose its colours").is_some());
    click_in_view(&mut h, AGAIN);
    click_in_view(&mut h, "Rust, #b46b40");
    click_in_view(&mut h, "Done");
    set_number(&mut h, "How often Broadleaf is picked", "6");
    assert!(h.query_by_label("75 %").is_some() && h.query_all_by_label("12.5 %").count() == 2, "they add up");
    assert_eq!(h.state().fill_slots(), ["tree.broadleaf"], "one symbol, in three colours");
    assert!(h.query_all_by_label("Broadleaf, 3 colours").count() > 1, "on the bar and in the sheet");
    let square = [[-28.0, -24.0], [28.0, -24.0], [28.0, 24.0], [-28.0, 24.0], [-28.0, -20.0]];
    drag_map(&mut h, &square, Modifiers::NONE);
    until_committed(&mut h);
    let (green, pale, brown) = (wearing(&h, None), wearing(&h, Some(STRAW)), wearing(&h, Some(RUST)));
    assert!(pale > 0 && brown > 0 && green > 2 * (pale + brown), "{green} green, {pale} pale, {brown} brown");
    // The shaded side of the leaves goes with them, darker.
    let light = |c: &[u8; 4]| c[..3].iter().map(|v| u32::from(*v)).sum::<u32>();
    let coloured: Vec<_> = tree_colours(&h).into_iter().map(|t| t.1).filter(|c| !c.is_empty()).collect();
    assert!(coloured.iter().all(|c| matches!(&c[..], [leaves, shade] if light(shade) < light(leaves))), "{:?}", coloured.first());

    // The wood itself: its brown ones turned green again in Properties, but for the one coloured by hand.
    let mu = QUANTA_PER_MU as f64;
    let by_hand = tree_colours(&h).iter().find(|(_, c)| c.first() == Some(&[RUST[0], RUST[1], RUST[2], 255])).unwrap().0;
    h.state_mut().run("object.restyle", serde_json::json!({ "ids": [by_hand.raw()], "role": "forest", "colour": "#102030" }));
    until_committed(&mut h);
    let before = (h.state().session().history().undo_steps().count(), tree_colours(&h));
    let (.., x, y, _) = terrain_fill_instances(&h).into_iter().min_by_key(|p| p.2.abs() + p.3.abs()).unwrap();
    press(&mut h, Modifiers::NONE, Key::V);
    for up in 0..12 {
        if h.state().selection().is_empty() {
            click_map(&mut h, [x as f64 / mu, y as f64 / mu - f64::from(up) * 0.25]);
            // A click so soon after a fill is kept, and made once what lies under the pointer is known.
            crate::until_index(&mut h);
        }
    }
    press(&mut h, Modifiers::NONE, Key::F2);
    h.run_steps(3);
    let at = |h: &Harness<'_, Editor>, label: &str| h.get_by_role_and_label(Role::Button, label).rect().top();
    let parts = ["The whole wood", "Apply to the wood", "This tree", "Leaves: pick a colour"].map(|l| at(&h, l));
    assert!(parts.is_sorted(), "the wood first, then the one tree and its colours: {parts:?}");
    assert!(h.query_by_label("1 symbol coloured by hand keeps its colours.").is_some());
    click_in_view(&mut h, "Broadleaf, Rust: choose its colours");
    assert!(h.query_by_label("Apply to the wood").is_none(), "nothing beside Done to press");
    click_in_view(&mut h, "Moss, #6d7c49");
    click_in_view(&mut h, "Done");
    assert_eq!(tree_colours(&h), before.1, "not until it is applied");
    click_in_view(&mut h, "Apply to the wood");
    until_committed(&mut h);
    assert_eq!((wearing(&h, Some(RUST)), wearing(&h, Some([0x6d, 0x7c, 0x49])), wearing(&h, Some([0x10, 0x20, 0x30]))), (0, brown - 1, 1));
    assert!(h.state().said().unwrap_or_default().contains("1 symbol coloured by hand"), "{:?}", h.state().said());
    assert_eq!(h.state().session().history().undo_steps().count(), before.0 + 1);
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_eq!(tree_colours(&h), before.1);
}

/// The open colours are those of their own row whatever is added to the mix or taken out of it meanwhile, and close when their
/// row goes.
#[test]
fn the_open_colours_stay_with_their_row_as_the_mix_changes() {
    let m = Machine::new();
    let mut h = choosing_a_mix(&m);
    click_symbol(&mut h, "Conifer,");
    click_in_view(&mut h, "Conifer: choose its colours");
    click_symbol(&mut h, "Mountain,");
    click_symbol(&mut h, "Broadleaf,");
    assert_eq!(h.state().fill_slots(), ["tree.conifer", "terrain.mountain"]);
    click_in_view(&mut h, "Straw, #ddca8e");
    for (label, there) in [("Conifer, Straw: choose its colours", true), ("Mountain: choose its colours", true)] {
        assert_eq!(h.query_by_label(label).is_some(), there, "{label}");
    }
    click_symbol(&mut h, "Conifer,");
    assert!(h.query_by_label("Straw, #ddca8e").is_none(), "closed with its row");
    assert!(h.query_by_label("Mountain: choose its colours").is_some(), "the row left has the colours it had");
}

/// A swatch clicked is a choice, also of the very colour the look gives the tree now: it is stored, so another look leaves it.
#[test]
fn a_swatch_of_the_colour_the_look_gives_is_chosen_all_the_same() {
    let m = Machine::new();
    let mut h = choosing_a_mix(&m);
    click_in_view(&mut h, "Broadleaf: choose its colours");
    let [now] = &ticked(&h)[..] else { panic!("the look's colour is ticked: {:?}", ticked(&h)) };
    let now = now.clone();
    click_in_view(&mut h, &now);
    click_in_view(&mut h, "Done");
    let square = [[-28.0, -24.0], [28.0, -24.0], [28.0, 24.0], [-28.0, 24.0], [-28.0, -20.0]];
    drag_map(&mut h, &square, Modifiers::NONE);
    until_committed(&mut h);
    let trees = tree_colours(&h);
    assert!(!trees.is_empty() && trees.iter().all(|(_, c)| !c.is_empty()), "{now}: {:?}", trees.first());
}

/// A fill has the density a brush has: chosen on the bar for the ones to come, and in Properties for the fill selected, in one
/// step; the number there is what was chosen, and mountains stand farther apart the lower it is.
#[test]
fn a_fills_density_is_chosen_before_and_after() {
    let mut m = Machine::new();
    m.size = egui::Vec2::new(1200.0, 1400.0);
    let mut h = m.editor();
    new_world(&mut h);
    paint_land(&mut h, 200.0);
    zoom_to_forest_scale(&mut h);
    tab(&mut h, "Terrain");
    click(&mut h, "Fill with symbols, tool");
    click_symbol(&mut h, "Mountain,");
    let of_bar = |h: &Harness<'_, Editor>| h.get_by_role_and_label(Role::Slider, "Density").accesskit_node().value();
    assert_eq!(of_bar(&h).as_deref(), Some("100 %"));
    let area = [[-28.0, -24.0], [28.0, -24.0], [28.0, 24.0], [-28.0, 24.0]];
    drag_map(&mut h, &area, Modifiers::NONE);
    until_committed(&mut h);
    let range = terrain_fill_instances(&h).len();
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    let change = |h: &mut Harness<'_, Editor>, times: usize, key: Key| {
        h.get_by_role_and_label(Role::Slider, "Density").focus();
        h.run_steps(2);
        for _ in 0..times {
            press(h, Modifiers::NONE, key);
            until_committed(h);
        }
    };
    change(&mut h, 12, Key::ArrowLeft);
    assert!(h.state().said().unwrap_or_default().contains("40 %"), "{:?}", h.state().said());
    drag_map(&mut h, &area, Modifiers::NONE);
    until_committed(&mut h);
    let thin = terrain_fill_instances(&h).len();
    assert!(thin * 3 < range * 2, "{thin} at 40 %, {range} in a range");

    // Its own number, in Properties; one more step denser is one undo step.
    press(&mut h, Modifiers::NONE, Key::V);
    let (id, ..) = terrain_fill_instances(&h)[0];
    crate::until_index(&mut h);
    let at = terrain_fill_instances(&h).iter().map(|(_, _, x, y, _)| [*x as f64 / QUANTA_PER_MU as f64, *y as f64 / QUANTA_PER_MU as f64]).next().unwrap();
    click_map(&mut h, [at[0], at[1] - 0.8]);
    click(&mut h, "Properties ›");
    let own = h.get_by_role_and_label(Role::Slider, "Density");
    assert_eq!(own.accesskit_node().numeric_value().map(f64::round), Some(40.0), "{:?}", h.state().said());
    let steps = h.state().session().history().undo_steps().count();
    change(&mut h, 12, Key::ArrowRight);
    assert_eq!(h.state().session().history().undo_steps().count(), steps + 12);
    let dense = terrain_fill_instances(&h);
    assert!(dense.len() * 2 > thin * 3 && dense.iter().all(|(f, ..)| *f == id), "{} of {range}", dense.len());
    // Arranged again as it is, it stands as it stood; it is one step to undo.
    click(&mut h, "Arrange again");
    until_committed(&mut h);
    assert!(h.state().said().is_some_and(|s| s.contains("Arranged again.")), "{:?}", h.state().said());
    assert_eq!(terrain_fill_instances(&h), dense);
}

/// Two fills too far down their chains to be arranged with the edit of the first, "Fill 0": how many are switched off then.
fn two_left(h: &mut Harness<'_, Editor>) -> usize {
    let rect = |w: f64| serde_json::json!([[[0.0, 0.0], [w, 0.0], [w, 300.0], [0.0, 300.0]]]);
    let fill = |h: &mut Harness<'_, Editor>, mut p: serde_json::Value, name: &str| {
        for (field, value) in [
            ("mix", serde_json::json!([{ "slot": "terrain.hill" }])),
            ("name", serde_json::json!(name)),
            ("seed", serde_json::json!(1)),
            ("keep_on_land", serde_json::json!(false)),
        ] {
            p[field] = value;
        }
        let had: BTreeSet<_> = h.state().session().map().unwrap().objects().iter().map(|o| o.id()).collect();
        h.state_mut().run("scatter.fill", p);
        until_committed(h);
        let now = h.state().session().map().unwrap();
        now.objects().iter().find(|o| !had.contains(&o.id()) && matches!(o.payload(), Payload::FillArea(_))).expect("a fill").id()
    };
    let first = fill(h, serde_json::json!({ "polygon": rect(300.0) }), "Fill 0");
    for of in ["A", "B"] {
        // Each takes the area of the one before.
        let mut last = first;
        for k in 1..=6 {
            last = fill(h, serde_json::json!({ "object": last.raw() }), &format!("Fill {of}{k}"));
        }
    }
    h.state_mut().run("scatter.update", serde_json::json!({ "fill": first.raw(), "polygon": rect(400.0) }));
    until_committed(h);
    switched_off(h)
}

fn switched_off(h: &Harness<'_, Editor>) -> usize {
    h.state().session().map().unwrap().objects().iter().filter(|o| matches!(o.payload(), Payload::FillArea(f) if !f.adapts)).count()
}

/// Presses what arranges them, in the list of notices.
fn arrange_them(h: &mut Harness<'_, Editor>) {
    let button = h.query_all_by_label_contains(" notice").find(|n| n.accesskit_node().role() == Role::Button).unwrap();
    button.click();
    h.run_steps(3);
    assert!(h.query_by_label_contains("were not arranged again: that was too much").is_some());
    click(h, "Arrange them again");
}

/// Fills an edit had no room to arrange again are told in one short line, by how many; which they are stands in the list of notices, whose button
/// arranges them, all in one step to undo.
#[test]
fn fills_left_as_they_were_are_told_in_a_line_and_arranged_by_a_button() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let left = two_left(&mut h);
    let said = h.state().said().unwrap_or_default().to_owned();
    assert!(left == 2 && said.contains("2 filled areas were not arranged again.") && !said.contains("Fill A") && !said.contains("switched"), "{left}: {said}");
    let hash = h.state().session().map().unwrap().semantic_hash();
    arrange_them(&mut h);
    for _ in 0..10 {
        until_committed(&mut h);
        h.run_steps(2);
    }
    assert!(switched_off(&h) == 0 && h.state().said().unwrap_or_default().starts_with("Arranged 2"), "{:?}", h.state().said());
    h.state_mut().undo();
    until_committed(&mut h);
    assert_eq!(h.state().session().map().unwrap().semantic_hash(), hash, "one undo");
}

/// Two fills left to arrange, of which the first is asked for and waits for the disk, which [`let_go`] frees.
fn held_at_the_first(h: &mut Harness<'_, Editor>) {
    assert_eq!(two_left(h), 2);
    h.state_mut().pace_disk_lane(false);
    h.state().disk_lane_hooks().0.store(true, std::sync::atomic::Ordering::SeqCst);
    arrange_them(h);
    for _ in 0..20 {
        if h.state().pending().len() == 1 {
            break;
        }
        h.step();
    }
    h.run_steps(3);
    assert!(h.state().pending().len() == 1 && switched_off(h) == 2, "the first alone is on its way: {:?}", h.state().said());
}

/// Frees the disk, and goes on until all that was asked for is done.
fn let_go(h: &mut Harness<'_, Editor>) {
    h.state().disk_lane_hooks().0.store(false, std::sync::atomic::Ordering::SeqCst);
    h.state_mut().pace_disk_lane(true);
    for _ in 0..3 {
        until_committed(h);
    }
}

/// Whatever is edited while they are arranged, what is arranged is one step: a program's edit waits for the end, and a person's ends it, said.
#[test]
fn arranging_fills_stays_one_step_whatever_is_edited_meanwhile() {
    let hash = |h: &Harness<'_, Editor>| h.state().session().map().unwrap().semantic_hash();
    for by_a_program in [true, false] {
        let m = Machine::new();
        let mut h = m.editor();
        new_world(&mut h);
        let client = crate::agents::Client::on(&mut h);
        held_at_the_first(&mut h);
        let before = hash(&h);
        let hill = serde_json::json!({ "slot": "terrain.hill", "x": -400, "y": 0 });
        if by_a_program {
            let answer = client.send(&crate::agents::request(1, "A hill"), "symbol.place", hill);
            h.run_steps(3);
            assert!(answer.try_recv().is_err() && h.state().pending().len() == 1, "it waits");
            let_go(&mut h);
            assert!(answer.try_recv().unwrap().is_ok());
            assert_eq!(switched_off(&h), 0, "it came after both");
        } else {
            h.state_mut().run("symbol.place", hill);
            let_go(&mut h);
            assert!(switched_off(&h) == 1 && h.state().said().unwrap_or_default().contains("1 is left"), "{:?}", h.state().said());
        }
        for _ in 0..2 {
            assert_ne!(hash(&h), before);
            h.state_mut().undo();
            until_committed(&mut h);
        }
        assert_eq!(hash(&h), before, "the hill, then all that was arranged");
    }
}

/// With automation stopped, what a program asked for while fills are arranged is refused and says why, and is not done after them.
#[test]
fn what_waits_for_fills_is_refused_when_automation_stops() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let client = crate::agents::Client::on(&mut h);
    held_at_the_first(&mut h);
    let steps = |h: &Harness<'_, Editor>| h.state().session().history().undo_steps().filter(|s| s.tool == "symbol.place").count();
    let before = steps(&h);
    let answer = client.send(&crate::agents::request(1, "A hill"), "symbol.place", serde_json::json!({ "slot": "terrain.hill", "x": -400, "y": 0 }));
    h.run_steps(2);
    h.state_mut().stop_automation();
    assert!(crate::agents::why(answer.try_recv().expect("it is answered")).contains("stopped automation"));
    let_go(&mut h);
    assert_eq!((switched_off(&h), steps(&h)), (0, before));
}
