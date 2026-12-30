//! The Symbols sheet and canvas symbol placement (D166 J3, R5 V5 lean):
//! - mouse placement and undo;
//! - keyboard-only navigation, arming, Space placement and Escape disarm;
//! - layer routing (active layer when it accepts symbols, else natural layer);
//! - search box filtering by slot name;
//! - off-UI-thread cached thumbnail rendering;
//! - accessibility tree naming and armed state;
//! - tag chips and "In this map", the empty state, and the ghost against the locked layer and undo.

use std::time::Duration;

use egui::accesskit::{Live, Role};
use egui::{Event, Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use fantasymapcraft_doc::{CoreKind, Payload, SymbolChoice};
use fantasymapcraft_ui_egui::Editor;

use crate::{CMD, Machine, click, click_at, drag, focused_label, new_world, press, tab, until_committed, wave};

/// Placed symbol slot ids in `core`, in layer order.
fn placed_slots(h: &Harness<'_, Editor>, core: CoreKind) -> Vec<String> {
    let map = h.state().session().map().unwrap();
    let Some(layer) = map.layer(core) else { return Vec::new() };
    layer
        .nodes
        .iter()
        .flat_map(|n| n.objects().iter())
        .filter_map(|id| match map.object(*id)?.payload() {
            Payload::Instance { choice: SymbolChoice::Slot { slot, .. }, .. } => Some(slot.as_str().to_owned()),
            _ => None,
        })
        .collect()
}

pub(crate) fn open_symbols(h: &mut Harness<'_, Editor>) {
    h.get_by_label("Symbols, tool").hover();
    h.step();
    h.get_by_label("Symbols, tool").click();
    h.run_steps(2);
}

fn find_symbol<'a>(h: &'a Harness<'_, Editor>, prefix: &str) -> egui_kittest::Node<'a> {
    h.get_all_by_role(Role::ListBoxOption)
        .find(|n| n.accesskit_node().label().unwrap_or_default().starts_with(prefix))
        .unwrap_or_else(|| panic!("no symbol tile starting with {prefix}"))
}

fn click_symbol(h: &mut Harness<'_, Editor>, prefix: &str) {
    find_symbol(h, prefix).scroll_to_me();
    h.run_steps(2);
    find_symbol(h, prefix).hover();
    h.step();
    find_symbol(h, prefix).click();
    h.run_steps(2);
}

/// D166 J3: Terrain, Places, Water and Finish tabs all offer Symbols (none says "No tools on this
/// layer yet."); choosing a mountain and clicking the canvas twice adds two symbols in Terrain,
/// and undo removes one.
#[test]
fn choosing_a_mountain_and_clicking_twice_adds_two_in_terrain_and_undo_removes_one() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);

    for layer_name in ["Water", "Terrain", "Places", "Finish"] {
        tab(&mut h, layer_name);
        assert!(h.query_by_label("Symbols, tool").is_some(), "{layer_name} tab offers Symbols");
        assert!(h.query_by_label_contains("No tools on this layer yet.").is_none(), "{layer_name} tab does not say no tools yet");
    }

    tab(&mut h, "Terrain");
    open_symbols(&mut h);
    click_symbol(&mut h, "Mountain,");
    assert_eq!(h.state().armed_symbol(), Some("terrain.mountain"));

    let p1 = h.state().screen_of([-80.0, 0.0]);
    let p2 = h.state().screen_of([80.0, 0.0]);
    click_at(&mut h, p1);
    until_committed(&mut h);
    click_at(&mut h, p2);
    until_committed(&mut h);

    assert_eq!(placed_slots(&h, CoreKind::WorldTerrain), ["terrain.mountain", "terrain.mountain"]);

    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_eq!(placed_slots(&h, CoreKind::WorldTerrain), ["terrain.mountain"], "undo removes one placement");
}

/// D166 J3, rule 21: keyboard only — open and focus the Symbols sheet, arrow to a settlement
/// (moving real egui focus), Enter to arm, Space on the canvas places it in Places, Escape disarms
/// and a further Space places nothing.
#[test]
fn keyboard_only_chooses_a_settlement_places_it_in_places_and_escape_disarms() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);

    // Alt+5 enters Places (on its first tool, Road), Tab reaches Symbols past the Eraser, Enter opens and focuses the sheet.
    press(&mut h, Modifiers::ALT, Key::Num5);
    press(&mut h, Modifiers::NONE, Key::Tab);
    press(&mut h, Modifiers::NONE, Key::Tab);
    assert!(focused_label(&h).is_some_and(|l| l.starts_with("Symbols, tool")), "tray focused Symbols: {:?}", focused_label(&h));
    press(&mut h, Modifiers::NONE, Key::Enter);
    // Places' own symbols come first.
    assert!(focused_label(&h).is_some_and(|l| l.contains(", Settlements")), "sheet focused first symbol tile: {:?}", focused_label(&h));

    // Arrow right, left and down move real egui focus inside the picture grid; Tab leaves (no trap).
    let first = focused_label(&h);
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    let second = focused_label(&h);
    assert_ne!(second, first, "ArrowRight moves focus to the next tile: {first:?} -> {second:?}");
    press(&mut h, Modifiers::NONE, Key::ArrowLeft);
    assert_eq!(focused_label(&h), first, "ArrowLeft returns focus to the first tile");
    press(&mut h, Modifiers::NONE, Key::Tab);
    assert_ne!(focused_label(&h), first, "Tab leaves the symbol grid (no keyboard trap)");
    press(&mut h, Modifiers::SHIFT, Key::Tab);
    assert_eq!(focused_label(&h), first, "Shift+Tab returns focus to the grid");

    for _ in 0..20 {
        if focused_label(&h).is_some_and(|l| l.contains(", Settlements")) {
            break;
        }
        press(&mut h, Modifiers::NONE, Key::ArrowDown);
    }
    let settlement_label = focused_label(&h).unwrap_or_default();
    assert!(settlement_label.contains(", Settlements"), "arrows reached a settlement: {settlement_label}");

    // Enter chooses it, arms the canvas, moves focus to the canvas and announces arming.
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(h.state().armed_symbol().is_some_and(|s| s.starts_with("settlement.")), "armed settlement: {:?}", h.state().armed_symbol());
    assert!(h.get_all_by_role(Role::Canvas).any(|n| n.accesskit_node().is_focused()), "canvas has keyboard focus after choosing");

    // Space on the canvas places one settlement in Places.
    press(&mut h, Modifiers::NONE, Key::Space);
    until_committed(&mut h);
    let placed = placed_slots(&h, CoreKind::WorldPlaces);
    assert_eq!(placed.len(), 1, "Space placed one settlement in Places: {placed:?}");
    assert!(placed[0].starts_with("settlement."), "placed settlement slot: {placed:?}");

    // Escape disarms and announces; a further Space places nothing.
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert_eq!(h.state().armed_symbol(), None, "Escape disarmed");
    let disarmed_msg = h.state().said().unwrap_or_default().to_owned();
    assert!(disarmed_msg.contains("put away"), "disarm announced: {disarmed_msg}");
    assert_eq!(h.get_by_label(&disarmed_msg).accesskit_node().live(), Live::Polite, "disarm announced in live region");

    press(&mut h, Modifiers::NONE, Key::Space);
    until_committed(&mut h);
    assert_eq!(placed_slots(&h, CoreKind::WorldPlaces).len(), 1, "Space after Escape placed nothing");
}

/// D166 J3: with Finish active, a compass goes to Finish; with Terrain active, Terrain accepts
/// `PayloadKind::Instance` so the active layer takes a windmill (announced and shown in the
/// context bar), but not a settlement, which goes to Places, below no road; with a non-symbol layer active (Land), each slot falls back to its natural layer
/// (terrain/tree -> Terrain, settlement/landmark -> Places, ornament -> Finish).
#[test]
fn finish_tab_places_compass_in_finish_and_layer_routing_matches_the_rule() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);

    // Finish active -> compass goes to Finish.
    tab(&mut h, "Finish");
    open_symbols(&mut h);
    click_symbol(&mut h, "Plain compass,");
    let p = h.state().screen_of([0.0, 0.0]);
    click_at(&mut h, p);
    until_committed(&mut h);
    assert_eq!(placed_slots(&h, CoreKind::WorldFinish), ["ornament.compass.plain"]);

    // Terrain active -> Terrain accepts placed symbols (`CoreKind::WorldTerrain.accepts(Instance)`
    // is true), so per the active-layer rule the windmill goes into Terrain and says so.
    tab(&mut h, "Terrain");
    click_symbol(&mut h, "Windmill,");
    let p = h.state().screen_of([50.0, 0.0]);
    click_at(&mut h, p);
    until_committed(&mut h);
    assert_eq!(placed_slots(&h, CoreKind::WorldTerrain), ["landmark.windmill"]);
    // A settlement goes to Places from there too: in Terrain the road to it would be drawn over its houses.
    click_symbol(&mut h, "Village,");
    let p = h.state().screen_of([50.0, 100.0]);
    click_at(&mut h, p);
    until_committed(&mut h);
    assert_eq!((placed_slots(&h, CoreKind::WorldTerrain).len(), placed_slots(&h, CoreKind::WorldPlaces)), (1, vec!["settlement.village".to_owned()]));

    // Land active (does NOT accept placed symbols) -> each slot falls back to its natural layer:
    // settlement -> Places, mountain -> Terrain, compass -> Finish.
    tab(&mut h, "Land");
    click_symbol(&mut h, "Town,");
    let p = h.state().screen_of([100.0, 0.0]);
    click_at(&mut h, p);
    until_committed(&mut h);
    assert_eq!(placed_slots(&h, CoreKind::WorldPlaces), ["settlement.village", "settlement.town"]);

    click_symbol(&mut h, "Hill,");
    let p = h.state().screen_of([-50.0, 0.0]);
    click_at(&mut h, p);
    until_committed(&mut h);
    assert_eq!(placed_slots(&h, CoreKind::WorldTerrain), ["landmark.windmill", "terrain.hill"]);

    click_symbol(&mut h, "Ornate compass,");
    let p = h.state().screen_of([-100.0, 0.0]);
    click_at(&mut h, p);
    until_committed(&mut h);
    assert_eq!(placed_slots(&h, CoreKind::WorldFinish), ["ornament.compass.plain", "ornament.compass.ornate"]);

    // Water active (accepts placed symbols) -> active layer takes the symbol.
    tab(&mut h, "Water");
    click_symbol(&mut h, "Port,");
    let p = h.state().screen_of([0.0, 80.0]);
    click_at(&mut h, p);
    until_committed(&mut h);
    assert_eq!(placed_slots(&h, CoreKind::WorldWater), ["landmark.port"]);
}

/// D272: the sheet shows first what goes into the layer it was opened in: the compasses in Finish, towns in Places.
#[test]
fn the_symbols_of_the_layer_in_hand_come_first() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    for (layer, first) in [("Finish", ", Ornaments"), ("Places", ", Settlements"), ("Terrain", ", Terrain")] {
        tab(&mut h, layer);
        open_symbols(&mut h);
        let label = h.get_all_by_role(Role::ListBoxOption).next().map(|n| n.accesskit_node().label().unwrap_or_default().to_owned());
        assert!(label.as_deref().is_some_and(|l| l.contains(first)), "{layer}: {label:?}");
        press(&mut h, Modifiers::NONE, Key::Escape);
        h.run_steps(2);
    }
}

/// D166 J3: the search box narrows the symbol list to matching slots.
#[test]
fn search_box_narrows_the_symbol_list_to_matching_slots() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);

    tab(&mut h, "Terrain");
    open_symbols(&mut h);
    let all_count = h.get_all_by_role(Role::ListBoxOption).count();
    assert!(all_count > 0, "all World Parchment slots shown initially: {all_count}");

    // Focus search box and filter by "compass".
    click(&mut h, "Search");
    h.event(Event::Text("compass".into()));
    h.run_steps(2);
    let compass: Vec<String> = h.get_all_by_role(Role::ListBoxOption).filter_map(|n| n.accesskit_node().label()).collect();
    assert!(compass.len() < all_count && !compass.is_empty(), "search narrowed list: {compass:?}");
    assert!(compass.iter().all(|l| l.contains("compass, Ornaments")), "every match is a compass slot: {compass:?}");

    // Clear and filter by "settlement.".
    click(&mut h, "Clear");
    h.event(Event::Text("settlement.".into()));
    h.run_steps(2);
    let settlements: Vec<String> = h.get_all_by_role(Role::ListBoxOption).filter_map(|n| n.accesskit_node().label()).collect();
    assert!(!settlements.is_empty() && settlements.len() < all_count, "search narrows to settlements: {settlements:?}");
    assert!(settlements.iter().all(|l| l.contains(", Settlements")), "only settlement slots shown: {settlements:?}");
}

/// D305: a symbol is found by another word for it than its name, in its group; what a person places from the sheet goes to its
/// own layer: a sea monster over the sea with the compass, an animal and a creature among the trees, a landmark with the places.
#[test]
fn sea_monsters_animals_and_creatures_are_found_by_other_words_and_go_to_their_layers() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let layers = [
        ("nessie", "Sea serpent, Sea monsters", CoreKind::WorldFinish, "ornament.sea.serpent"),
        ("moose", "Elk, Animals", CoreKind::WorldTerrain, "ornament.land.elk"),
        ("ophan", "Watcher, Fantasy creatures", CoreKind::WorldTerrain, "ornament.creature.watcher"),
        ("pyramid", "Pyramid, Landmarks", CoreKind::WorldPlaces, "landmark.pyramid"),
        ("fortress", "Keep, Landmarks", CoreKind::WorldPlaces, "landmark.keep"),
        ("umbrella", "Pine, Trees", CoreKind::WorldTerrain, "tree.pine"),
        ("open tree", "Branching tree, Trees", CoreKind::WorldTerrain, "tree.broadleaf.open"),
    ];
    tab(&mut h, "Terrain");
    open_symbols(&mut h);
    // Land takes no symbols, so each goes to its own layer.
    tab(&mut h, "Land");
    for (i, (word, found, core, slot)) in layers.into_iter().enumerate() {
        click(&mut h, "Search");
        h.event(Event::Text(word.into()));
        h.run_steps(2);
        let labels: Vec<String> = h.get_all_by_role(Role::ListBoxOption).filter_map(|n| n.accesskit_node().label()).collect();
        assert!(matches!(&labels[..], [one] if one.contains(found)), "{word}: {labels:?}");
        click_symbol(&mut h, found);
        let p = h.state().screen_of([-90.0 + 60.0 * i as f64, 0.0]);
        click_at(&mut h, p);
        until_committed(&mut h);
        assert!(placed_slots(&h, core).contains(&slot.to_owned()), "{slot}: {:?}", placed_slots(&h, core));
        click(&mut h, "Clear");
    }
}

/// D302: a map that names castles by their drawings from before their walls had the paper's colour opens with the castles of now,
/// told once in the status line's list, by keyboard; the button beside it has the map name those, in one undo step, and the notice
/// goes.
#[test]
fn castles_drawn_anew_are_shown_and_told_once_and_kept_by_the_notices_button() {
    use fantasymapcraft_doc::{Bookkeeping, LoadedMap};
    use serde_json::{Value, json};
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let map = {
        for x in [-120.0, 0.0, 120.0] {
            h.state_mut().run("symbol.place", json!({"item":"castle.1","pack":"world-parchment","x":x,"y":0}));
            until_committed(&mut h);
        }
        let mut text = serde_json::to_value(h.state().session().map().unwrap()).unwrap();
        let pack = fantasymapcraft_tools::packs::world_parchment_pack().unwrap();
        // The last whose castles had walls without a colour of their own.
        let was = pack.ledger().unwrap().earlier.iter().rfind(|e| e.version.get() < 11).unwrap();
        fn renamed(v: &mut Value, to: &Value) {
            match v {
                Value::Object(o) if o.get("id") == Some(&to["id"]) && o.contains_key("content_hash") => *v = to.clone(),
                Value::Object(o) => o.values_mut().for_each(|v| renamed(v, to)),
                Value::Array(a) => a.iter_mut().for_each(|v| renamed(v, to)),
                _ => {}
            }
        }
        renamed(&mut text, &json!({"id":"world-parchment","version":was.version,"content_hash":was.content_hash}));
        serde_json::from_value::<LoadedMap>(text).unwrap().into_map(&mut Bookkeeping::default()).unwrap()
    };
    crate::open_map(&m, &mut h, map, "castles.fmap");
    crate::until_drawn(&mut h);
    let told = "3 symbols are shown as they are drawn now (Castle).";
    let texts = |h: &Harness<'_, Editor>| h.query_all_by_label_contains("drawn now (").count();
    assert!(texts(&h) == 1 && h.query_by_label_contains(told).is_some(), "told once");
    // With one of them in sight, or none, it is still all of the map's.
    for _ in 0..12 {
        press(&mut h, CMD, Key::Equals);
    }
    crate::until_drawn(&mut h);
    assert!(texts(&h) == 1 && h.query_by_label_contains(told).is_some(), "all of the map's, whatever is in sight");
    assert!(h.query_all_by_label_contains("placeholder").next().is_none());
    crate::words::open_notices(&mut h);
    h.get_by_role_and_label(Role::Button, "Use the drawings of now").focus();
    h.run_steps(2);
    let undos = h.state().session().history().undo_steps().count();
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    crate::until_drawn(&mut h);
    assert_eq!(h.state().session().history().undo_steps().count(), undos + 1, "{:?}", h.state().said());
    assert_eq!(texts(&h), 0, "nothing is left to tell");
}

/// D328: a map that takes symbols from a pack that is not here says so once, with their number on the whole map, whatever of it is
/// in sight and in however many pieces the canvas draws it; and it keeps the pack's name.
#[test]
fn a_pack_that_is_not_here_is_told_once_with_what_the_map_wants_of_it() {
    use fantasymapcraft_doc::{Bookkeeping, LoadedMap};
    use serde_json::json;
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let map = {
        for x in [-300.0, 0.0, 300.0] {
            h.state_mut().run("symbol.place", json!({"slot":"terrain.boulder","x":x,"y":0,"seed":1}));
            until_committed(&mut h);
        }
        let text = serde_json::to_string(h.state().session().map().unwrap()).unwrap().replace("terrain.boulder", "terrain.cactus");
        let mut text: serde_json::Value = serde_json::from_str(&text).unwrap();
        text["map_look"]["filled_from"].as_array_mut().unwrap().push(json!("anna.desert"));
        text["packs"].as_array_mut().unwrap().insert(0, json!({"id":"anna.desert","version":2,"content_hash":vec![7; 32]}));
        serde_json::from_value::<LoadedMap>(text).unwrap().into_map(&mut Bookkeeping::default()).unwrap()
    };
    let packs = map.packs().to_vec();
    crate::open_map(&m, &mut h, map, "desert.fmap");
    crate::until_drawn(&mut h);
    // First in a line of its own, which leads to the package; let be, it is a notice in the same words.
    let line = "This map uses the package “anna.desert”, which is not here. 3 symbols are shown as boxes.";
    assert!(h.query_all_by_label_contains("anna.desert").count() == 1 && h.query_by_label_contains(line).is_some(), "{:?}", h.state().canvas_notices());
    crate::click(&mut h, "Not now");
    h.run_steps(2);
    let once = |h: &Harness<'_, Editor>| h.query_all_by_label_contains("anna.desert").count() == 1 && h.query_by_label_contains(line).is_some();
    assert!(once(&h), "{:?}", h.state().canvas_notices());
    for _ in 0..12 {
        press(&mut h, CMD, Key::Equals);
    }
    crate::until_drawn(&mut h);
    assert!(once(&h), "all of the map's, whatever is in sight: {:?}", h.state().canvas_notices());
    assert_eq!(h.state().session().map().unwrap().packs(), packs);
}

/// D166 J3: thumbnails are built off the UI thread and cached once — subsequent frames do not
/// rebuild them.
#[test]
fn thumbnails_are_built_off_the_ui_thread_and_cached_across_frames() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);

    tab(&mut h, "Terrain");
    open_symbols(&mut h);
    assert!(h.state_mut().wait_for_symbol_thumbnails(Duration::from_secs(30)), "thumbnail worker finished");
    h.run_steps(2);

    assert!(
        h.state().symbol_thumbnails_ready() >= h.get_all_by_role(Role::ListBoxOption).count(),
        "every slot offered has a cached thumbnail: {}",
        h.state().symbol_thumbnails_ready()
    );
    let worker_tid = h.state().symbol_thumbnails_worker_thread().expect("worker thread recorded");
    assert_ne!(worker_tid, std::thread::current().id(), "thumbnails rendered off the UI thread");
    assert_eq!(h.state().symbol_thumbnail_builds(), 1, "built once");

    // Additional frames, filtering, and arming/disarming must not rebuild thumbnails.
    h.run_steps(5);
    click_symbol(&mut h, "Mountain,");
    h.run_steps(3);
    press(&mut h, Modifiers::NONE, Key::Escape);
    h.run_steps(3);
    assert_eq!(h.state().symbol_thumbnail_builds(), 1, "subsequent frames reuse cached thumbnails");
}

/// D166 J3, rule 21: the accessibility tree names each symbol item (starting with its visible
/// label) and exposes the armed state.
#[test]
fn accessibility_tree_names_each_symbol_item_and_shows_armed_state() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);

    tab(&mut h, "Terrain");
    open_symbols(&mut h);

    let items: Vec<(String, Option<bool>)> =
        h.get_all_by_role(Role::ListBoxOption).map(|n| (n.accesskit_node().label().unwrap_or_default().to_owned(), n.accesskit_node().is_selected())).collect();
    assert!(!items.is_empty(), "symbol items exposed in accessibility tree: {}", items.len());
    for (label, sel) in &items {
        assert!(!label.is_empty(), "every symbol item is named");
        assert_eq!(*sel, Some(false), "none armed initially: {label}");
    }
    for expected in ["Mountain,", "Hill,", "Range left,", "Range middle,", "Range right,", "Broadleaf,", "Conifer,", "Castle,", "Town,", "Plain compass,"] {
        assert!(items.iter().any(|(l, _)| l.starts_with(expected)), "missing accessible item starting with {expected}");
    }

    // Arm Mountain and verify both the item's selected state, the canvas's label and the live region.
    click_symbol(&mut h, "Mountain,");
    let mountain =
        h.get_all_by_role(Role::ListBoxOption).find(|n| n.accesskit_node().label().unwrap_or_default().starts_with("Mountain,")).expect("Mountain item");
    assert_eq!(mountain.accesskit_node().is_selected(), Some(true), "armed item exposes selected=true");
    let hill = h.get_all_by_role(Role::ListBoxOption).find(|n| n.accesskit_node().label().unwrap_or_default().starts_with("Hill,")).expect("Hill item");
    assert_eq!(hill.accesskit_node().is_selected(), Some(false), "unarmed item stays selected=false");

    let canvas_label = h.get_all_by_role(Role::Canvas).next().and_then(|n| n.accesskit_node().label()).unwrap_or_default();
    assert!(canvas_label.contains("placing Mountain"), "canvas accessible label shows armed symbol: {canvas_label}");
    let armed_msg = h.state().said().unwrap_or_default().to_owned();
    assert!(armed_msg.contains("Placing Mountain"), "arming announced: {armed_msg}");
    assert_eq!(h.get_by_label(&armed_msg).accesskit_node().live(), Live::Polite, "arming announced in live region");

    // Disarm with Escape and verify selected state clears.
    press(&mut h, Modifiers::NONE, Key::Escape);
    let mountain =
        h.get_all_by_role(Role::ListBoxOption).find(|n| n.accesskit_node().label().unwrap_or_default().starts_with("Mountain,")).expect("Mountain item");
    assert_eq!(mountain.accesskit_node().is_selected(), Some(false), "selected clears after Escape");
}

#[test]
fn accessible_symbol_positions_count_within_each_group() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Terrain");
    open_symbols(&mut h);

    let groups: Vec<_> = h.get_all_by_role(Role::ListBox).collect();
    assert!(groups.len() > 1, "exercise positions beyond the first group");
    for group in groups {
        let items: Vec<_> = group.get_all_by_role(Role::ListBoxOption).collect();
        assert!(!items.is_empty());
        for (index, item) in items.iter().enumerate() {
            assert_eq!(item.accesskit_node().position_in_set(), Some(index + 1));
            assert_eq!(item.accesskit_node().size_of_set(), Some(items.len()));
        }
    }
}

#[test]
fn escape_on_an_armed_tile_disarms_and_keeps_focus() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Terrain");
    open_symbols(&mut h);
    click_symbol(&mut h, "Mountain,");
    for _ in 0..12 {
        press(&mut h, Modifiers::SHIFT, Key::Tab);
        if focused_label(&h).is_some_and(|label| label.starts_with("Mountain,")) {
            break;
        }
    }
    let tile = focused_label(&h);
    assert!(tile.as_ref().is_some_and(|label| label.starts_with("Mountain,")), "{tile:?}");
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert_eq!(h.state().armed_symbol(), None);
    assert_eq!(focused_label(&h), tile);
}

#[test]
fn hidden_placement_is_said_and_switching_layers_disarms() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Terrain");
    let layer = h.state().session().map().unwrap().layer(CoreKind::WorldTerrain).unwrap().insert_into.0.raw();
    h.state_mut().run("layer.set_visible", serde_json::json!({"layer": layer, "on": false}));
    until_committed(&mut h);
    open_symbols(&mut h);
    click_symbol(&mut h, "Mountain,");
    press(&mut h, Modifiers::NONE, Key::Space);
    assert!(h.state().said().unwrap_or_default().contains("layer is hidden"));
    until_committed(&mut h);
    assert!(!placed_slots(&h, CoreKind::WorldTerrain).is_empty());
    tab(&mut h, "Paper");
    assert_eq!(h.state().armed_symbol(), None);
}

#[test]
fn commands_keeps_the_typed_symbol_form() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    press(&mut h, CMD, Key::K);
    super::all_commands(&mut h);
    h.get_by_label("Place symbol").scroll_to_me();
    h.run_steps(2);
    click(&mut h, "Place symbol");
    assert!(h.query_by_label("x *").is_some());
    assert!(h.query_by_label("rotation").is_some());
    assert!(h.query_by_label("scale").is_some());
}

/// The labels and descriptions of the symbol tiles shown.
pub(crate) fn tiles(h: &Harness<'_, Editor>) -> Vec<(String, String)> {
    h.get_all_by_role(Role::ListBoxOption)
        .map(|n| (n.accesskit_node().label().unwrap_or_default().to_owned(), n.accesskit_node().description().unwrap_or_default().to_owned()))
        .collect()
}

/// The pieces for the ways, the low mountains and the soft hills are in the Symbols sheet under their groups, by plain
/// names, in both World looks (D272, D274).
#[test]
fn the_sheet_offers_the_way_pieces_in_both_looks() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    for look in [None, Some("ink")] {
        if let Some(look) = look {
            h.state_mut().run("look.apply", serde_json::json!({ "pack": "world-pencil", "look": look }));
            until_committed(&mut h);
        }
        press(&mut h, Modifiers::ALT, Key::Num4);
        crate::tab_to(&mut h, "Symbols, tool");
        press(&mut h, Modifiers::NONE, Key::Enter);
        let shown = tiles(&h);
        for (name, group) in [
            ("Windmill", "Landmarks"),
            ("Stone bridge", "Landmarks"),
            ("Wooden bridge", "Landmarks"),
            ("Cave", "Landmarks"),
            ("Standing stones", "Landmarks"),
            ("Marsh", "Terrain"),
            ("Open ground", "Terrain"),
            ("Low mountain", "Terrain"),
            ("Soft hill", "Terrain"),
            ("Arrow", "Ornaments"),
        ] {
            let tile = shown.iter().find(|(l, _)| l.starts_with(&format!("{name},"))).unwrap_or_else(|| panic!("{name} in {shown:?}"));
            assert!(tile.0.contains(group), "{tile:?} is under {group}");
        }
        press(&mut h, Modifiers::NONE, Key::Escape);
    }
}

/// E3.4 (N-S-16), R5 V5a: typing a tag narrows the grid to the symbols carrying it, though no
/// name holds the word, and says how many; the keyboard alone chooses one and Space places it at
/// the keyboard cursor, where its ghost was: exactly one new symbol of that slot.
#[test]
fn the_library_finds_a_symbol_by_tag_and_places_it_by_keyboard() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    // Alt+4 enters Terrain (its first entry is the Mountains brush); Tab past the spray brushes
    // and Fill with symbols to Symbols, and Enter opens the sheet on its first tile.
    press(&mut h, Modifiers::ALT, Key::Num4);
    crate::tab_past_spray_brushes(&mut h);
    press(&mut h, Modifiers::NONE, Key::Tab);
    press(&mut h, Modifiers::NONE, Key::Enter);
    let all = tiles(&h).len();
    assert!(all > 1, "the sheet lists the symbols: {all}");
    for _ in 0..30 {
        if h.query_by(|n| n.is_focused()).is_some_and(|n| n.accesskit_node().role() == Role::TextInput) {
            break;
        }
        press(&mut h, Modifiers::SHIFT, Key::Tab);
    }
    assert!(h.query_by(|n| n.is_focused()).is_some_and(|n| n.accesskit_node().role() == Role::TextInput), "Shift+Tab reached the search box");
    h.event(Event::Text("hills".into()));
    h.run_steps(2);
    let found = tiles(&h);
    assert!(!found.is_empty() && found.len() < all, "the tag narrowed the grid: {found:?}");
    for (label, description) in &found {
        let name = label.split(',').next().unwrap_or_default().to_lowercase();
        assert!(!name.contains("hills"), "{label} matched by its name, not its tag");
        assert!(description.contains("Tags:") && description.to_lowercase().contains("hills"), "{label} carries the tag: {description}");
    }
    let said = h.state().said().unwrap_or_default().to_owned();
    assert!(said.starts_with(&found.len().to_string()), "the count is said: {said}");
    assert_eq!(h.get_by_label(&said).accesskit_node().live(), Live::Polite, "in the live region");

    // Down moves to the grid, Enter arms the focused symbol and gives the canvas the keyboard.
    press(&mut h, Modifiers::NONE, Key::ArrowDown);
    let chosen = focused_label(&h).unwrap_or_default();
    assert!(found.iter().any(|(l, _)| *l == chosen), "Down focused a found tile: {chosen}");
    press(&mut h, Modifiers::NONE, Key::Enter);
    let slot = h.state().armed_symbol().expect("Enter armed the symbol").to_owned();
    assert!(chosen.starts_with(&fantasymapcraft_tools::object::slot_label(&slot)), "{chosen} armed {slot}");
    let at = h.state().canvas_ghost_at().expect("the ghost waits at the keyboard cursor");
    let before = placed_slots(&h, CoreKind::WorldTerrain).iter().filter(|s| **s == slot).count();
    press(&mut h, Modifiers::NONE, Key::Space);
    until_committed(&mut h);
    let after = placed_slots(&h, CoreKind::WorldTerrain).iter().filter(|s| **s == slot).count();
    assert_eq!(after, before + 1, "Space placed exactly one {slot}");
    let map = h.state().session().map().unwrap();
    let placed = map.layer(CoreKind::WorldTerrain).unwrap().nodes.iter().flat_map(|n| n.objects().iter()).find_map(|id| match map.object(*id)?.payload() {
        Payload::Instance { xform, .. } => Some(xform.point().to_mu()),
        _ => None,
    });
    let (x, y) = placed.expect("the placed symbol");
    assert!((x.0 - at[0]).abs() < 0.01 && (y.0 - at[1]).abs() < 0.01, "placed at the keyboard cursor, where the ghost was: {at:?}");
}

/// R5 V5a: "In this map" shows a symbol the map holds and not one it does not, says each use on
/// its tile, and follows a placement made after it was switched on.
#[test]
fn in_this_map_lists_a_placed_symbol_and_not_an_unplaced_one() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("symbol.place", serde_json::json!({"slot":"terrain.mountain","x":80,"y":80}));
    until_committed(&mut h);
    tab(&mut h, "Terrain");
    open_symbols(&mut h);
    let all = tiles(&h).len();
    let chip = h.get_all_by_label_contains("In this map").next().expect("the In this map chip").accesskit_node().label().unwrap_or_default().to_owned();
    click(&mut h, &chip);
    let shown = tiles(&h);
    assert!(shown.len() < all, "the filter narrowed the grid: {shown:?}");
    let mountain = shown.iter().find(|(l, _)| l.starts_with("Mountain,")).expect("the placed mountain is listed");
    assert!(mountain.1.contains("Used 1 time in this map."), "{}", mountain.1);
    assert!(!shown.iter().any(|(l, _)| l.starts_with("Hill,")), "an unplaced hill is not: {shown:?}");
    let said = h.state().said().unwrap_or_default().to_owned();
    assert_eq!(h.get_by_label(&said).accesskit_node().live(), Live::Polite, "the count is said: {said}");

    // A hill placed (by automation) while the filter is on joins it.
    h.state_mut().run("symbol.place", serde_json::json!({"slot":"terrain.hill","x":40,"y":80}));
    until_committed(&mut h);
    assert!(tiles(&h).iter().any(|(l, _)| l.starts_with("Hill,")), "the placed hill is listed now: {:?}", tiles(&h));
}

/// The one placed symbol the map draws: its symbol's id and its transform (quanta).
fn drawn_instance(h: &Harness<'_, Editor>) -> (String, [f64; 6]) {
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
    instance_of(&built.list).expect("a placed symbol must draw")
}

fn instance_of(list: &fantasymapcraft_derive::DisplayList) -> Option<(String, [f64; 6])> {
    use fantasymapcraft_derive::{Item, SymbolDef};
    let mut stack: Vec<_> = list.items().iter().collect();
    while let Some(item) = stack.pop() {
        match item {
            Item::Group { items, .. } => stack.extend(items.iter()),
            Item::Instance { symbol, xform, .. } => {
                let Some(SymbolDef::Art(art)) = list.defs().symbol(*symbol) else { return None };
                return Some((art.id().as_str().to_owned(), xform.get()));
            }
            _ => {}
        }
    }
    None
}

/// R5 V5a: the ghost under the pointer is what a click there places: the same symbol (the same
/// variant), the same size from the map scale and the layer's, moved to the click. It follows the
/// pointer without running a command, hides when the pointer leaves the canvas, and goes to the
/// keyboard cursor when a key moves it.
#[test]
fn the_ghost_under_the_pointer_is_what_a_click_places() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Terrain");
    // A layer size other than 1 (#455) is part of what the ghost must match.
    let layer = h.state().session().map().unwrap().layer(CoreKind::WorldTerrain).unwrap().insert_into.0.raw();
    h.state_mut().run("layer.set_size_multiplier", serde_json::json!({"layer": layer, "multiplier": 1.5}));
    until_committed(&mut h);
    // A spray stroke first: its pen-down takes a placement seed, which the ghost must follow.
    click(&mut h, "Mountains brush, tool");
    drag(&mut h, &wave([-40.0, 0.0], [40.0, 0.0], 12, 8.0), |_| true);
    until_committed(&mut h);
    open_symbols(&mut h);
    click_symbol(&mut h, "Mountain,");
    let undo = h.state().session().history().undo_steps().count();
    for p in [[-60.0, 20.0], [30.0, -10.0], [10.0, 15.0]] {
        h.event(Event::PointerMoved(h.state().screen_of(p)));
        h.run_steps(2);
        let at = h.state().canvas_ghost_at().expect("the ghost follows the pointer");
        assert!((at[0] - p[0]).abs() < 1.0 && (at[1] - p[1]).abs() < 1.0, "the ghost is under the pointer: {at:?} for {p:?}");
    }
    assert_eq!(h.state().session().history().undo_steps().count(), undo, "following the pointer ran no command");
    assert!(h.state().pending().is_empty(), "nothing is pending");
    let at = h.state().canvas_ghost_at().unwrap();
    let ghost = h.state().symbol_ghost().expect("the armed mountain has a ghost").clone();
    let (ghost_symbol, g) = instance_of(&ghost.list).expect("the ghost draws the symbol");

    let here = h.state().screen_of([10.0, 15.0]);
    click_at(&mut h, here);
    until_committed(&mut h);
    let (placed_symbol, m) = drawn_instance(&h);
    assert_eq!(placed_symbol, ghost_symbol, "the ghost showed the variant the click placed");
    let q = fantasymapcraft_base::QUANTA_PER_MU as f64;
    for i in 0..4 {
        assert!((m[i] - g[i]).abs() <= 1e-9 * g[i].abs().max(1.0), "same size and turn: {m:?} against {g:?}");
    }
    assert!((m[4] - (g[4] + at[0] * q)).abs() <= 1.0 && (m[5] - (g[5] + at[1] * q)).abs() <= 1.0, "moved to the click: {m:?} against {g:?} at {at:?}");

    // The pointer leaves the canvas: the ghost goes; a key brings it to the keyboard cursor.
    let outside = h.get_all_by_role(Role::ListBoxOption).next().unwrap().rect().center();
    h.event(Event::PointerMoved(outside));
    h.run_steps(2);
    assert_eq!(h.state().canvas_ghost_at(), None, "no ghost off the canvas");
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    assert!(h.state().canvas_ghost_at().is_some(), "a key gives the ghost to the keyboard cursor");
}

/// R5 V5a review (rule 15): over a locked target layer no ghost is drawn as if a click would
/// place it; arming says why, the status line says so, and a click places nothing.
#[test]
fn a_symbol_armed_for_a_locked_layer_draws_no_ghost_and_says_why() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Terrain");
    let layer = h.state().session().map().unwrap().layer(CoreKind::WorldTerrain).unwrap().insert_into.0.raw();
    h.state_mut().run("layer.set_locked", serde_json::json!({"layer": layer, "on": true}));
    until_committed(&mut h);
    open_symbols(&mut h);
    click_symbol(&mut h, "Mountain,");
    let why = "layer is locked: a click places nothing there";
    assert!(h.state().said().unwrap_or_default().contains(why), "arming says why: {:?}", h.state().said());
    let objects = h.state().session().map().unwrap().objects().len();
    h.event(Event::PointerMoved(h.state().screen_of([10.0, 15.0])));
    h.run_steps(2);
    assert!(h.state().symbol_ghost().is_none() && h.state().canvas_ghost_at().is_none(), "no ghost over the locked layer");
    assert!(h.query_all_by_label_contains(why).count() >= 2, "the canvas's name and the status line say why");
    let here = h.state().screen_of([10.0, 15.0]);
    click_at(&mut h, here);
    until_committed(&mut h);
    assert_eq!(h.state().session().map().unwrap().objects().len(), objects, "the click placed nothing");
    // Unlocked, the ghost comes back.
    h.state_mut().run("layer.set_locked", serde_json::json!({"layer": layer, "on": false}));
    until_committed(&mut h);
    h.event(Event::PointerMoved(h.state().screen_of([12.0, 15.0])));
    h.run_steps(2);
    assert!(h.state().canvas_ghost_at().is_some(), "the ghost is back once the layer is unlocked");
    assert!(h.query_all_by_label_contains(why).next().is_none(), "and nothing says it is locked any more");
}

/// #475: the status line's "layer is locked" and the ghost read the same view, the newest, so
/// while a lock or an unlock is pending they agree: a ghost is drawn exactly when nothing says
/// the layer is locked.
#[test]
fn while_a_lock_is_pending_the_ghost_and_the_locked_message_agree() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Terrain");
    let layer = h.state().session().map().unwrap().layer(CoreKind::WorldTerrain).unwrap().insert_into.0.raw();
    open_symbols(&mut h);
    click_symbol(&mut h, "Mountain,");
    h.event(Event::PointerMoved(h.state().screen_of([10.0, 15.0])));
    h.run_steps(2);
    assert!(h.state().canvas_ghost_at().is_some(), "the unlocked layer shows the ghost");
    let why = "layer is locked: a click places nothing there";
    for on in [true, false] {
        h.state_mut().run("layer.set_locked", serde_json::json!({"layer": layer, "on": on}));
        h.step();
        assert!(!h.state().pending().is_empty(), "the frame drew while the change was pending");
        let ghost = h.state().symbol_ghost().is_some();
        let said = h.query_all_by_label_contains(why).next().is_some();
        assert_eq!(ghost, !on, "the ghost follows the newest view (locked: {on})");
        assert_eq!(said, on, "and so does the status line (locked: {on}), agreeing with the ghost");
        until_committed(&mut h);
    }
}

/// The focused node's label and description, if any has the keyboard.
fn focused_node(h: &Harness<'_, Editor>) -> Option<(String, String, Option<egui::accesskit::Toggled>)> {
    h.query_by(|n| n.is_focused()).map(|n| {
        let node = n.accesskit_node();
        (node.label().unwrap_or_default().to_owned(), node.description().unwrap_or_default().to_owned(), node.toggled())
    })
}

/// #475 (rule 21): the tag chips are reached and switched by the keyboard alone. Tab from the
/// search box moves egui's focus to "In this map" and on to each tag chip; Space switches the
/// focused chip on (said as pressed, the keyboard staying on it), which narrows the grid to the
/// symbols carrying its tag and says how many; Space again switches it off and brings them back.
#[test]
fn the_tag_chips_are_reached_and_switched_by_keyboard() {
    let m = Machine::higher();
    let mut h = m.editor();
    new_world(&mut h);
    press(&mut h, Modifiers::ALT, Key::Num4);
    crate::tab_past_spray_brushes(&mut h);
    press(&mut h, Modifiers::NONE, Key::Tab);
    press(&mut h, Modifiers::NONE, Key::Enter);
    let all = sheet_tiles(&h).len();
    for _ in 0..30 {
        if h.query_by(|n| n.is_focused()).is_some_and(|n| n.accesskit_node().role() == Role::TextInput) {
            break;
        }
        press(&mut h, Modifiers::SHIFT, Key::Tab);
    }
    assert!(h.query_by(|n| n.is_focused()).is_some_and(|n| n.accesskit_node().role() == Role::TextInput), "Shift+Tab reached the search box");
    press(&mut h, Modifiers::NONE, Key::Tab);
    let in_map = focused_node(&h).expect("Tab moved the keyboard on");
    assert!(in_map.0.starts_with("In this map"), "Tab from the search box reaches In this map: {in_map:?}");
    press(&mut h, Modifiers::NONE, Key::Tab);
    let (chip, description, toggled) = focused_node(&h).expect("Tab moved the keyboard on");
    assert!(description.starts_with("Tag:"), "the next Tab reaches a tag chip: {chip} ({description})");
    assert_eq!(toggled, Some(egui::accesskit::Toggled::False), "a chip says it is off");

    press(&mut h, Modifiers::NONE, Key::Space);
    let (label, _, toggled) = focused_node(&h).expect("the chip keeps the keyboard");
    assert_eq!(label, chip, "the keyboard stays on the chip");
    assert_eq!(toggled, Some(egui::accesskit::Toggled::True), "and it says it is on");
    let shown = sheet_tiles(&h);
    assert!(!shown.is_empty() && shown.len() < all, "the chip narrowed the grid: {} of {all}", shown.len());
    for (tile, description) in &shown {
        let tags = description.split("Tags: ").nth(1).unwrap_or_default();
        assert!(tags.contains(chip.as_str()), "{tile} carries the tag {chip}: {description}");
    }
    let said = h.state().said().unwrap_or_default().to_owned();
    assert!(said.starts_with(&shown.len().to_string()), "how many are shown is said: {said}");
    assert_eq!(h.get_by_label(&said).accesskit_node().live(), Live::Polite, "in the live region");

    press(&mut h, Modifiers::NONE, Key::Space);
    assert_eq!(focused_node(&h).and_then(|f| f.2), Some(egui::accesskit::Toggled::False), "Space switches it off again");
    assert_eq!(sheet_tiles(&h).len(), all, "and every symbol is back");
}

/// The Symbols sheet's tiles: the list options that say their tags (the map's object nodes are
/// list options too).
fn sheet_tiles(h: &Harness<'_, Editor>) -> Vec<(String, String)> {
    h.query_all_by_role(Role::ListBoxOption)
        .map(|n| (n.accesskit_node().label().unwrap_or_default().to_owned(), n.accesskit_node().description().unwrap_or_default().to_owned()))
        .filter(|(_, d)| d.contains("Tags:"))
        .collect()
}

/// #475: with nothing left to show, the sheet says so and "Clear search and filters" clears the
/// search, the tag chip and "In this map" at once: every symbol is shown again, the count is said
/// and the keyboard is in the search box.
#[test]
fn clear_search_and_filters_brings_every_symbol_back() {
    let m = Machine::higher();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("symbol.place", serde_json::json!({"slot":"terrain.mountain","x":80,"y":80}));
    until_committed(&mut h);
    tab(&mut h, "Terrain");
    open_symbols(&mut h);
    let all = sheet_tiles(&h).len();
    // A tag the placed mountain carries, so the filters alone still show it.
    let mountain = tiles(&h).into_iter().find(|(l, _)| l.starts_with("Mountain,")).expect("the mountain's tile").1;
    let chip = h
        .get_all_by_role(Role::Button)
        .filter(|n| n.accesskit_node().description().is_some_and(|d| d.starts_with("Tag:")))
        .map(|n| n.accesskit_node().label().unwrap_or_default().to_owned())
        .find(|label| mountain.split("Tags: ").nth(1).is_some_and(|tags| tags.contains(label.as_str())))
        .expect("a tag chip the mountain carries");
    click(&mut h, &chip);
    let chip_on = |h: &Harness<'_, Editor>| h.get_by_label(&chip).accesskit_node().toggled() == Some(egui::accesskit::Toggled::True);
    assert!(chip_on(&h));
    let in_map = h.get_all_by_label_contains("In this map").next().expect("the In this map chip").accesskit_node().label().unwrap_or_default().to_owned();
    click(&mut h, &in_map);
    assert!(tiles(&h).iter().any(|(l, _)| l.starts_with("Mountain,")), "the filters alone show the mountain");
    click(&mut h, "Search");
    h.event(Event::Text("no such symbol".into()));
    h.run_steps(2);
    assert!(sheet_tiles(&h).is_empty(), "nothing matches");
    assert!(h.query_by_label("No symbols match the search and filters.").is_some(), "the sheet says why the grid is empty");

    click(&mut h, "Clear search and filters");
    assert_eq!(sheet_tiles(&h).len(), all, "every symbol is shown again");
    assert!(!chip_on(&h), "the tag chip is off");
    assert!(
        h.get_all_by_label_contains("In this map").next().is_some_and(|n| n.accesskit_node().toggled() != Some(egui::accesskit::Toggled::True)),
        "In this map is off"
    );
    assert_eq!(h.get_by_label("Search").accesskit_node().value().unwrap_or_default(), "", "the search is empty");
    assert!(h.query_by(|n| n.is_focused()).is_some_and(|n| n.accesskit_node().role() == Role::TextInput), "the keyboard is in the search box");
    let said = h.state().said().unwrap_or_default().to_owned();
    assert!(said.starts_with(&all.to_string()), "how many are shown is said: {said}");
}

/// #475: after a placement is undone the armed symbol keeps its ghost, and the ghost is still what
/// a click places: the variant the next click puts there is the one it shows.
#[test]
fn after_an_undo_the_ghost_is_still_what_a_click_places() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Terrain");
    open_symbols(&mut h);
    click_symbol(&mut h, "Mountain,");
    let here = h.state().screen_of([10.0, 15.0]);
    h.event(Event::PointerMoved(here));
    h.run_steps(2);
    click_at(&mut h, here);
    until_committed(&mut h);
    assert_eq!(placed_slots(&h, CoreKind::WorldTerrain).len(), 1, "the click placed one");
    h.state_mut().undo();
    until_committed(&mut h);
    assert!(placed_slots(&h, CoreKind::WorldTerrain).is_empty(), "the undo took it back");
    h.event(Event::PointerMoved(here));
    h.run_steps(2);
    assert!(h.state().armed_symbol().is_some(), "the undo left the symbol armed");
    let ghost = h.state().symbol_ghost().expect("the armed symbol has a ghost after the undo").clone();
    let (ghost_symbol, _) = instance_of(&ghost.list).expect("the ghost draws the symbol");
    assert!(h.state().canvas_ghost_at().is_some(), "and the canvas draws it under the pointer");
    click_at(&mut h, here);
    until_committed(&mut h);
    let (placed_symbol, _) = drawn_instance(&h);
    assert_eq!(placed_symbol, ghost_symbol, "the ghost after the undo showed the variant the click placed");
}

/// The sheet starts with one line that says how large things are beside a usual map, opened to the two scales and staying as it was
/// left; at 900 x 700 two rows of symbols show whole, the tags a click away.
#[test]
fn a_small_windows_sheet_shows_two_rows_of_symbols_and_folds_sizes_and_kinds() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.set_size(egui::Vec2::new(900.0, 700.0));
    h.run_steps(4);
    tab(&mut h, "Terrain");
    open_symbols(&mut h);
    h.run_steps(6);
    let sizes = |h: &Harness<'_, Editor>| h.get_by_label_contains("Sizes: ").accesskit_node().label().unwrap();
    assert_eq!(sizes(&h), "Sizes: as the look has them");
    let bottom = h.get_by_role(Role::Canvas).rect().bottom();
    let whole = h
        .get_all_by_role(Role::ListBoxOption)
        .filter(|n| n.rect().bottom() <= bottom && n.accesskit_node().label().is_some_and(|l| l.contains(", Terrain")))
        .count();
    assert!(whole >= 6, "{whole} symbols show whole");
    let chips = |h: &Harness<'_, Editor>| h.query_by_role_and_label(Role::Button, "Broadleaf").is_some();
    let open = |h: &Harness<'_, Editor>| h.get_by_role_and_label(Role::Button, "Kinds").accesskit_node().data().is_expanded();
    assert!(!chips(&h) && open(&h) == Some(false));
    assert!(h.query_by(|n| n.role() == Role::Label && n.value().is_some_and(|l| l.starts_with("Showing "))).is_some(), "how many are shown is told");
    let tags = |h: &Harness<'_, Editor>| h.query_by(|n| n.role() == Role::Label && n.value().is_some_and(|l| l.contains("Tags: "))).is_some();
    assert!(!tags(&h), "the symbols take their room");
    click(&mut h, "Kinds");
    assert!(chips(&h) && open(&h) == Some(true) && tags(&h));
    // One switched on stays in sight with the others folded away.
    click(&mut h, "Broadleaf");
    click(&mut h, "Kinds");
    assert!(chips(&h) && h.query_by_role_and_label(Role::Button, "Compass").is_none());

    crate::open_sizes(&mut h);
    let usual = h.state().session().map().unwrap().first_symbol_scale();
    h.state_mut().run("map.set_scale", serde_json::json!({ "symbol_scale": 1.5 * usual }));
    until_committed(&mut h);
    h.run_steps(3);
    assert_eq!(sizes(&h), "Sizes: symbols 150 %");
    click(&mut h, "Close");
    open_symbols(&mut h);
    h.run_steps(6);
    assert!(h.query_by_role_and_label(Role::SpinButton, "Symbol scale").is_some(), "open as it was left");
}

/// The development pack's bare tree is not offered beside the look's own, unless the map, one from development, has one.
#[test]
fn a_stand_in_drawing_is_offered_only_on_a_map_that_has_it() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Terrain");
    open_symbols(&mut h);
    let offered = |h: &Harness<'_, Editor>| sheet_tiles(h).iter().any(|(name, _)| name.starts_with("Tree,"));
    assert!(!offered(&h) && sheet_tiles(&h).iter().any(|(name, _)| name.starts_with("Broadleaf,")));
    let map = {
        let (map, dev) = (h.state().session().map().unwrap(), fantasymapcraft_tools::packs::dev_world_pack().unwrap());
        let mut look = map.look().clone();
        look.filled_from.push(fantasymapcraft_doc::RefId::new("dev-world").unwrap());
        let mut packs = map.packs().to_vec();
        packs.push(fantasymapcraft_tools::symbol::pack_ref(&dev).unwrap());
        packs.sort_by(|a, b| a.id.cmp(&b.id));
        map.with_look(look, packs).unwrap()
    };
    crate::open_map(&m, &mut h, map, "old.fmap");
    tab(&mut h, "Terrain");
    if sheet_tiles(&h).is_empty() {
        open_symbols(&mut h);
    }
    assert!(!offered(&h));
    h.state_mut().run("symbol.place", serde_json::json!({ "slot": "forest.tree", "x": 0, "y": 0 }));
    until_committed(&mut h);
    h.run_steps(6);
    assert!(offered(&h), "a map that uses it can place more");
}

#[test]
fn packages_are_reachable_with_kinds_folded_in_an_860_high_window() {
    let mut m = Machine::new();
    m.size.y = 860.0;
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Terrain");
    open_symbols(&mut h);
    let button = h.get_by_role_and_label(Role::Button, "Asset packages…");
    button.click();
    h.run_steps(2);
    assert!(h.query_by_role_and_label(Role::Dialog, "Asset packages").is_some());
}
