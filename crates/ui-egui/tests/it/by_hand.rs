//! Making a crowded map by hand without needing patience: rubbing out, keys that wait for the click before them,
//! clicks that take what is pointed at, and a right-click that acts on it.
use super::*;
use egui::accesskit::{Role, Toggled};
use fantasymapcraft_base::ObjectId;
use fantasymapcraft_doc::Payload;
use fantasymapcraft_ui_egui::canvas::brush::Brush;
use serde_json::json;

/// What the status line shows of what was said, as it is drawn: cut short where it has not the room.
fn status_text(h: &Harness<'_, Editor>) -> String {
    let texts = h.output().shapes.iter().filter_map(|s| if let egui::Shape::Text(t) = &s.shape { Some(t.galley.clone()) } else { None });
    texts
        .filter(|g| g.text().starts_with("Eraser: ") || g.text().starts_with("Select: "))
        .map(|g| if g.elided { format!("{} (cut)", g.rows.iter().map(|r| r.text()).collect::<String>()) } else { g.text().to_owned() })
        .collect()
}

/// The symbols that stand, by slot, with their feet in map units.
fn standing(h: &Harness<'_, Editor>) -> Vec<(String, [f64; 2])> {
    let map = h.state().session().map().unwrap();
    let stands = |o: &fantasymapcraft_doc::Object| match o.payload() {
        Payload::Instance { choice: fantasymapcraft_doc::SymbolChoice::Slot { slot, .. }, xform, placement, .. } if !placement.tombstone => {
            let (x, y) = xform.point().to_mu();
            Some((slot.as_str().to_owned(), [x.0, y.0]))
        }
        _ => None,
    };
    map.objects().iter().filter_map(|o| stands(o)).collect()
}

fn slots(h: &Harness<'_, Editor>) -> Vec<String> {
    let mut all: Vec<String> = standing(h).into_iter().map(|s| s.0).collect();
    all.sort();
    all
}

fn put(h: &mut Harness<'_, Editor>, slot: &str, x: f64, y: f64) -> ObjectId {
    h.state_mut().run("symbol.place", json!({ "slot": slot, "x": x, "y": y, "seed": 1 }));
    until_committed(h);
    h.state().session().map().unwrap().max_id().unwrap()
}

fn tick(h: &mut Harness<'_, Editor>, name: &str) {
    h.get_by_role_and_label(Role::CheckBox, name).click();
    h.run_steps(2);
}

fn choose(h: &mut Harness<'_, Editor>, name: &str) {
    h.get_by_role_and_label(Role::RadioButton, name).click();
    h.run_steps(2);
}

/// A right-click, once what lies there is known: until then the menu waits.
fn right_click(h: &mut Harness<'_, Editor>, p: [f64; 2]) {
    until_index(h);
    let pos = h.state().screen_of(p);
    h.event(Event::PointerMoved(pos));
    h.step();
    for pressed in [true, false] {
        h.event(Event::PointerButton { pos, button: PointerButton::Secondary, pressed, modifiers: Modifiers::NONE });
        h.step();
    }
    h.run_steps(2);
}

fn entries(h: &Harness<'_, Editor>) -> Vec<String> {
    h.query_all_by_role(Role::MenuItem).filter_map(|n| n.accesskit_node().label()).collect()
}

/// A row of mountains with a hill between them, in the Terrain layer.
fn row(h: &mut Harness<'_, Editor>) {
    new_world(h);
    small_symbol_scene(h);
    for x in [-60.0, -20.0, 20.0, 60.0] {
        put(h, "terrain.mountain", x, 0.0);
    }
    put(h, "terrain.hill", 0.0, 0.0);
    tab(h, "Terrain");
}

/// What the eraser's strip offers, and which is chosen.
fn kinds(h: &Harness<'_, Editor>) -> Vec<(String, bool)> {
    let of = |n: egui_kittest::Node<'_>| {
        let n = n.accesskit_node();
        let label = n.label()?;
        Some((label.strip_suffix(", rubbed out")?.to_owned(), n.toggled() == Some(Toggled::True)))
    };
    h.query_all_by_role(Role::RadioButton).filter_map(of).collect()
}

/// The one chosen, or the one there is where there is no choice.
fn chosen(h: &Harness<'_, Editor>) -> String {
    let only = || h.query_by(|n| n.role() == Role::Label && n.value().is_some_and(|v| v.starts_with("All of "))).and_then(|n| n.value());
    kinds(h).into_iter().find(|k| k.1).map(|k| k.0).or_else(only).unwrap_or_default()
}

/// The eraser takes away what it passes over in one undo step, marks what will go while the pen is down, and says how many went;
/// taken from a brush it takes that brush's kind, and everything when told.
#[test]
fn the_eraser_rubs_out_what_it_passes_over() {
    let m = Machine::new();
    let mut h = m.editor();
    row(&mut h);
    let before = h.state().session().map().unwrap().semantic_hash();
    click(&mut h, "Mountains brush, tool");
    let canvas = h.get_by_role(Role::Canvas).rect();
    click(&mut h, "Eraser, tool");
    assert_eq!(h.get_by_role(Role::Canvas).rect(), canvas, "the map keeps its place");
    assert_eq!(kinds(&h), [("All of Terrain".to_owned(), false), ("Mountains".to_owned(), true), ("Hills".to_owned(), false)]);
    type_brush_size(&mut h, 24.0);
    let path = wave([-70.0, 0.0], [30.0, 0.0], 20, 0.0);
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
    let canvas_says = h.get_by_role(Role::Canvas).accesskit_node().label().unwrap_or_default();
    assert!(canvas_says.contains("3 to erase"), "{canvas_says}");
    assert_eq!(slots(&h).len(), 5, "nothing goes while the pen is down");
    // While it is drawn the line says what goes, that no other layer does, and the way out, however narrow the window.
    for words in ["Mountains in Terrain", "other layers stay", "Escape cancels"] {
        assert!(status_text(&h).contains(words), "{words}: {}", status_text(&h));
    }
    let end = h.state().screen_of(path[path.len() - 1]);
    h.event(Event::PointerButton { pos: end, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.step();
    assert_eq!(said(&h), "Rubbed out 3 mountains.");
    until_committed(&mut h);
    assert_eq!(slots(&h), ["terrain.hill", "terrain.mountain"]);
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_eq!(h.state().session().map().unwrap().semantic_hash(), before, "one undo step");

    // Over the hill alone it takes nothing, and says what would.
    crate::click_map(&mut h, [0.0, 0.0], Modifiers::NONE);
    assert!(said(&h).contains("All of Terrain"), "{}", said(&h));
    click(&mut h, "All of Terrain, rubbed out");
    drag(&mut h, &path, |_| false);
    until_committed(&mut h);
    assert_eq!(slots(&h), ["terrain.mountain"], "{}", said(&h));
}

/// `X` takes it from any tool and goes back to that tool, whose size is its own; it stands in the tray of the layers symbols are in
/// and in no other.
#[test]
fn x_takes_the_eraser_and_goes_back_to_the_tool_before() {
    let m = Machine::new();
    let mut h = m.editor();
    row(&mut h);
    click(&mut h, "Hills brush, tool");
    type_brush_size(&mut h, 200.0);
    let own = h.state().brush_width().unwrap();
    to_canvas(&mut h);
    press(&mut h, Modifiers::NONE, Key::X);
    assert_eq!((h.state().brush(), chosen(&h).as_str()), (Some(Brush::Eraser), "Hills"), "{}", said(&h));
    assert!(said(&h).contains('X'), "how to go back is said: {}", said(&h));
    type_brush_size(&mut h, 30.0);
    let small = h.state().brush_width().unwrap();
    press(&mut h, Modifiers::NONE, Key::X);
    assert_eq!((h.state().brush(), h.state().brush_width().unwrap()), (Some(Brush::Hills), own));
    press(&mut h, Modifiers::NONE, Key::X);
    assert_eq!(h.state().brush_width().unwrap(), small, "it keeps its size");
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert_eq!(h.state().brush(), None);

    // From a tool that places points, and from Select.
    tab(&mut h, "Places");
    click(&mut h, "Road, tool");
    to_canvas(&mut h);
    press(&mut h, Modifiers::NONE, Key::X);
    assert_eq!((h.state().brush(), chosen(&h).as_str()), (Some(Brush::Eraser), "All of Places"));
    assert!(kinds(&h).is_empty(), "nothing to choose, so no button that looks like a choice: {:?}", kinds(&h));
    press(&mut h, Modifiers::NONE, Key::X);
    assert!(h.state().brush().is_none() && h.query_by_label("Road, kind").is_some(), "{}", said(&h));

    for (layer, there) in [("Land", true), ("Terrain", true), ("Places", true), ("Names", false), ("Realms", false)] {
        tab(&mut h, layer);
        assert_eq!(h.query_by_label("Eraser, tool").is_some(), there, "{layer}");
    }
    to_canvas(&mut h);
    press(&mut h, Modifiers::NONE, Key::X);
    assert!(h.state().brush().is_none() && said(&h).contains("Terrain"), "where there is nothing to rub out it says where there is: {}", said(&h));
}

/// By keyboard alone: Space to put it down, the arrows, Space to lift it. In a locked layer nothing goes, said. It takes nothing of
/// another layer, and no road: how a road is removed is said, once.
#[test]
fn the_eraser_works_by_keyboard_in_its_own_layer_alone() {
    let m = Machine::new();
    let mut h = m.editor();
    row(&mut h);
    h.state_mut().run("symbol.place", json!({ "slot": "settlement.village", "x": 0, "y": 5, "core": "world.places" }));
    h.state_mut().run("route.draw", json!({ "class": "road", "steps": [[-300, 0], [300, 0]] }));
    until_committed(&mut h);
    let lines = |h: &Harness<'_, Editor>| h.state().session().map().unwrap().objects().iter().filter(|o| matches!(o.payload(), Payload::Line(_))).count();
    let all = slots(&h).len();
    to_canvas(&mut h);
    press(&mut h, Modifiers::NONE, Key::X);
    h.state_mut().run("layer.set_locked", json!({ "core": "world.terrain", "on": true }));
    until_committed(&mut h);
    press(&mut h, Modifiers::NONE, Key::Space);
    assert!(said(&h).contains("locked"), "{}", said(&h));
    press(&mut h, Modifiers::NONE, Key::Space);
    until_committed(&mut h);
    assert_eq!(slots(&h).len(), all);
    h.state_mut().run("layer.set_locked", json!({ "core": "world.terrain", "on": false }));
    until_committed(&mut h);
    press(&mut h, Modifiers::NONE, Key::Space);
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    press(&mut h, Modifiers::NONE, Key::Space);
    until_committed(&mut h);
    assert_eq!((slots(&h), lines(&h)), (vec!["settlement.village".to_owned()], 1), "{}", said(&h));
    let how = "press Delete";
    assert!(said(&h).contains(how), "{}", said(&h));
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    crate::click_map(&mut h, [20.0, 0.0], Modifiers::NONE);
    until_committed(&mut h);
    assert!(said(&h).starts_with("Rubbed out") && !said(&h).contains(how), "said once: {}", said(&h));
}

/// Search finds it by what people call it, and takes it where symbols are.
#[test]
fn search_finds_the_eraser_by_its_other_names() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let found = |h: &Harness<'_, Editor>| h.query_all_by_role(Role::ListBoxOption).any(|n| n.accesskit_node().label().is_some_and(|l| l.starts_with("Eraser")));
    for word in ["erase", "eraser", "rub out", "delete", "clear", "remove"] {
        press(&mut h, CMD, Key::K);
        h.event(Event::Text(word.to_owned()));
        h.run_steps(3);
        assert!(found(&h), "{word}");
        press(&mut h, Modifiers::NONE, Key::Escape);
    }
    press(&mut h, CMD, Key::K);
    h.event(Event::Text("eraser".to_owned()));
    h.run_steps(3);
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(2);
    assert_eq!(h.state().brush(), Some(Brush::Sea), "in the Land tab, that of land: {}", said(&h));
}

/// The branching trees are found by the name they had, and taken with it.
#[test]
fn search_finds_the_branching_trees_by_their_earlier_name() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    press(&mut h, CMD, Key::K);
    h.event(Event::Text("open trees brush".to_owned()));
    h.run_steps(3);
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(2);
    assert_eq!(h.state().brush(), Some(Brush::OpenTrees), "{}", said(&h));
}

/// A key pressed while a click still waits for the objects to be found goes for what that click selects, once; another click or
/// Escape calls it off, and what was selected before is never what it takes.
#[test]
fn a_key_waits_for_the_click_before_it() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let a = place_at(&mut h, 0.0, 0.0, "Fell");
    let b = place_at(&mut h, 300.0, 0.0, "Tarn");
    press(&mut h, Modifiers::NONE, Key::V);
    until_index(&mut h);
    click_map(&mut h, [300.0, 0.0], Modifiers::NONE);
    assert_eq!(selected(&h), vec![b]);
    let on_map = |h: &Harness<'_, Editor>, id: ObjectId| h.state().session().map().unwrap().object(id).is_some();
    // Held while the index is made again after a change.
    let change = |h: &mut Harness<'_, Editor>, y: f64| {
        h.state_mut().hold_index_builds(true);
        place_at(h, 0.0, y, "Knott");
    };

    change(&mut h, 400.0);
    click_map(&mut h, [0.0, 0.0], Modifiers::NONE);
    press(&mut h, Modifiers::NONE, Key::Delete);
    press(&mut h, Modifiers::NONE, Key::Delete);
    until_committed(&mut h);
    assert!(on_map(&h, a) && on_map(&h, b), "nothing goes before it is known what was clicked: {}", said(&h));
    h.state_mut().hold_index_builds(false);
    until_index(&mut h);
    until_committed(&mut h);
    assert!(!on_map(&h, a) && on_map(&h, b), "what was clicked goes, once: {}", said(&h));

    change(&mut h, -400.0);
    click_map(&mut h, [300.0, 0.0], Modifiers::NONE);
    press(&mut h, Modifiers::NONE, Key::Delete);
    click_map(&mut h, [-300.0, 0.0], Modifiers::NONE);
    h.state_mut().hold_index_builds(false);
    until_index(&mut h);
    until_committed(&mut h);
    assert!(on_map(&h, b), "a click elsewhere calls it off: {}", said(&h));

    change(&mut h, -200.0);
    click_map(&mut h, [300.0, 0.0], Modifiers::NONE);
    press(&mut h, Modifiers::ALT, Key::ArrowRight);
    press(&mut h, Modifiers::ALT, Key::ArrowRight);
    h.state_mut().hold_index_builds(false);
    until_index(&mut h);
    until_committed(&mut h);
    let at = |h: &Harness<'_, Editor>| match h.state().session().map().unwrap().object(b).unwrap().payload() {
        Payload::Instance { xform, .. } => xform.point().to_mu().0.0,
        _ => panic!("a symbol"),
    };
    assert!(at(&h) > 300.0, "the arrows move what was clicked: {}", said(&h));

    change(&mut h, 200.0);
    let moved = [at(&h), 0.0];
    click_map(&mut h, moved, Modifiers::NONE);
    press(&mut h, CMD, Key::D);
    press(&mut h, Modifiers::NONE, Key::Escape);
    h.state_mut().hold_index_builds(false);
    let had = standing(&h).len();
    click_map(&mut h, [-300.0, -300.0], Modifiers::NONE);
    until_index(&mut h);
    until_committed(&mut h);
    assert_eq!(standing(&h).len(), had, "Escape calls it off");
}

/// Among symbols that overlap a click takes the one drawn under the pointer, though another's box, in front, holds it too; there
/// again it goes to the one behind, and round to the front.
#[test]
fn a_click_takes_the_symbol_drawn_there_and_then_the_one_behind() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let behind = put(&mut h, "terrain.mountain", 0.0, 0.0);
    press(&mut h, Modifiers::NONE, Key::V);
    until_index(&mut h);
    click_map(&mut h, [0.0, -2.0], Modifiers::NONE);
    assert_eq!(selected(&h), vec![behind], "{}", said(&h));
    let bounds = h.state().transform_handles().iter().map(|i| i.drawn.center()).fold(egui::Rect::NOTHING, |r, p| r.union(egui::Rect::from_pos(p)));
    // The corner of the front one's box, beside its peak, lies over the back one's body.
    let on_map = |h: &Harness<'_, Editor>, p: Pos2| {
        let (o, x) = (h.state().screen_of([0.0, 0.0]), h.state().screen_of([100.0, 0.0]));
        let k = 100.0 / f64::from(x.x - o.x);
        [f64::from(p.x - o.x) * k, f64::from(p.y - o.y) * k]
    };
    let (lo, hi) = (on_map(&h, bounds.min), on_map(&h, bounds.max));
    let (wide, high) = (hi[0] - lo[0], hi[1] - lo[1]);
    let front = put(&mut h, "terrain.mountain", 0.40 * wide, 0.45 * high);
    until_index(&mut h);
    press(&mut h, Modifiers::NONE, Key::Escape);
    let at = [0.0, -0.1 * high];
    assert!(at[0] > 0.40 * wide + lo[0] && at[1] > 0.45 * high + lo[1], "in the front one's box: {at:?} {lo:?} {hi:?}");
    click_map(&mut h, at, Modifiers::NONE);
    assert_eq!(selected(&h), vec![behind], "{}", said(&h));

    // Where both are drawn, the front one, then the one behind, then round again.
    let twin = put(&mut h, "terrain.mountain", 0.0, 0.01);
    until_index(&mut h);
    press(&mut h, Modifiers::NONE, Key::Escape);
    let mut seen = Vec::new();
    for _ in 0..3 {
        // Later than a double-click would be.
        h.run_steps(60);
        click_map(&mut h, at, Modifiers::NONE);
        seen.push(selected(&h));
    }
    assert_eq!(seen[0], vec![twin], "{front:?}");
    assert_eq!(seen[1], vec![behind]);
    assert_ne!(seen[2], vec![behind]);
}

/// A right-click offers what can be done with what is under the pointer, whatever tool is in hand, and does it; on empty ground
/// the brushes, or in a layer that has none what the tool offers.
#[test]
fn a_right_click_acts_on_what_is_under_the_pointer() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("route.draw", json!({ "class": "trail", "name": "Mill way", "steps": [[-200, 0], [200, 0]] }));
    until_committed(&mut h);
    let road = h.state().session().map().unwrap().max_id().unwrap();
    tab(&mut h, "Places");
    press(&mut h, Modifiers::NONE, Key::V);
    until_index(&mut h);
    right_click(&mut h, [50.0, 0.0]);
    let menu = entries(&h);
    let wanted = ["Edit points", "Width…", "Properties", "Duplicate", "Move to layer…", "Delete", "Select all trails"];
    assert_eq!(menu[..wanted.len()], wanted, "the likeliest first");
    assert_eq!(selected(&h), vec![road], "it is seen which one is meant");
    let titled = |l: String| l.contains("Mill way") && l.contains("Places");
    assert!(h.query_all_by_role(Role::Menu).any(|n| n.accesskit_node().label().is_some_and(titled)));
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert!(entries(&h).is_empty() && canvas_focused(&h), "Escape gives the keyboard back");

    // An entry leads to the very control it names.
    right_click(&mut h, [50.0, 0.0]);
    press(&mut h, Modifiers::NONE, Key::ArrowDown);
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(2);
    assert_eq!(focused_label(&h).as_deref(), Some("Width"), "{}", said(&h));
    click(&mut h, "Properties ›");

    // On empty ground, in a layer without brushes, what makes something there, and never that it has none.
    right_click(&mut h, [0.0, 300.0]);
    assert!(
        h.query_by_label_contains("has no brushes").is_none()
            && entries(&h).starts_with(&["Draw a road".to_owned(), "Place symbols".to_owned(), "Erase symbols".to_owned()]),
        "{:?}",
        entries(&h)
    );
    press(&mut h, Modifiers::NONE, Key::Escape);

    // With a brush in hand no index is kept: the menu comes once it is known what is there, and the brush stays in hand.
    tab(&mut h, "Terrain");
    click(&mut h, "Hills brush, tool");
    right_click(&mut h, [50.0, 0.0]);
    assert!(step_until(&mut h, |h| !entries(h).is_empty()), "{}", said(&h));
    let menu = entries(&h);
    assert!(menu.iter().any(|e| e.contains("Places layer")) && menu.iter().any(|e| e.starts_with("Brushes")), "its layer and the brushes: {menu:?}");
    assert_eq!(h.state().brush(), Some(Brush::Hills));
    // By keyboard: down to Delete, Enter.
    let to = menu.iter().position(|e| e == "Delete").unwrap();
    for _ in 0..to {
        press(&mut h, Modifiers::NONE, Key::ArrowDown);
    }
    assert_eq!(focused_label(&h).as_deref(), Some("Delete"));
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert!(h.state().session().map().unwrap().object(road).is_none(), "{}", said(&h));
    // On empty ground the brush's own picker, as ever.
    right_click(&mut h, [0.0, 300.0]);
    assert!(step_until(&mut h, |h| h.query_by_role_and_label(Role::Dialog, "Terrain brushes").is_some()), "{}", said(&h));
}

/// A name's menu leads to its text, and a symbol's gives it another drawing of its kind.
#[test]
fn the_menu_begins_with_what_is_most_often_done_with_such_a_thing() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("label.add", json!({ "text": "Harrowmere", "style": "names.default", "anchor": { "point": [0, -300] } }));
    until_committed(&mut h);
    let mountain = put(&mut h, "terrain.mountain", 0.0, 200.0);
    press(&mut h, Modifiers::NONE, Key::V);
    until_index(&mut h);
    right_click(&mut h, [0.0, -300.0]);
    assert!(entries(&h)[0].contains("text"), "{:?}", entries(&h));
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(2);
    assert_eq!(focused_label(&h).as_deref(), Some("Text"), "{}", said(&h));
    click(&mut h, "Properties ›");

    let drawing = |h: &Harness<'_, Editor>| match h.state().session().map().unwrap().object(mountain).unwrap().payload() {
        Payload::Instance { choice, xform, .. } => (choice.clone(), *xform),
        _ => panic!("a symbol"),
    };
    let had = drawing(&h);
    right_click(&mut h, [0.0, 198.0]);
    assert_eq!(entries(&h)[0], "Change the picture");
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    let now = drawing(&h);
    assert!(now.0 != had.0 && now.1 == had.1, "{}", said(&h));
}

/// A map made before the hatched low mountains were drawn anew keeps those it has (D346), and who works on it sees one kind: Symbols
/// counts them and those of now as one, all of both are like either, and another picture for an earlier one is one of those of now.
#[test]
fn an_earlier_kind_of_mountain_is_one_kind_with_that_of_now() {
    const NOW: &str = "terrain.mountain.low.hatched.short";
    const KEPT: &str = "terrain.mountain.low.hatched";
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let earlier = put(&mut h, NOW, 0.0, 200.0);
    let text = serde_json::to_string(h.state().session().map().unwrap()).unwrap().replace(NOW, KEPT);
    let map = serde_json::from_str::<fantasymapcraft_doc::LoadedMap>(&text).unwrap().into_map(&mut Default::default()).unwrap();
    crate::open_map(&m, &mut h, map, "before.fmap");
    let slot = |h: &Harness<'_, Editor>| match h.state().session().map().unwrap().object(earlier).unwrap().payload() {
        Payload::Instance { choice: fantasymapcraft_doc::SymbolChoice::Slot { slot, .. }, .. } => slot.as_str().to_owned(),
        _ => panic!("a symbol by its kind"),
    };
    assert_eq!(slot(&h), KEPT, "{}", said(&h));
    let now = put(&mut h, NOW, 300.0, 200.0);

    tab(&mut h, "Terrain");
    crate::symbols::open_symbols(&mut h);
    let named: Vec<(String, String)> =
        crate::symbols::tiles(&h).into_iter().filter(|(l, told)| l.starts_with("Hatched low mountain") && !told.is_empty()).collect();
    assert!(named.len() == 1 && named[0].1.contains("Used 2 times in this map.") && !named[0].1.contains("short"), "{named:?}");

    press(&mut h, Modifiers::NONE, Key::V);
    until_index(&mut h);
    crate::click_map(&mut h, [300.0, 198.0], Modifiers::NONE);
    until_index(&mut h);
    press(&mut h, Modifiers::NONE, Key::A);
    let both: std::collections::BTreeSet<_> = crate::selected(&h).into_iter().collect();
    assert_eq!(both, [earlier, now].into(), "{}", said(&h));

    press(&mut h, Modifiers::NONE, Key::Escape);
    assert!(crate::selected(&h).is_empty(), "{}", said(&h));
    right_click(&mut h, [0.0, 198.0]);
    assert_eq!(entries(&h)[0], "Change the picture");
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert_eq!(slot(&h), NOW, "{}", said(&h));
}

/// Where there is nothing to offer there is no menu, and the status line says so.
#[test]
fn a_right_click_with_nothing_to_offer_opens_nothing() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    // Pan makes nothing, and there is nothing here, nor an eraser for it.
    tab(&mut h, "Paper");
    click(&mut h, "Pan, moves the view");
    right_click(&mut h, [0.0, 0.0]);
    assert!(step_until(&mut h, |h| said(h).contains("Nothing to do here")), "{} {:?}", said(&h), entries(&h));
    assert!(entries(&h).is_empty(), "{:?}", entries(&h));
}

/// On a new World map the first strokes fit beside each other: trees and hills smaller than mountains, a name no wider than a part of
/// the page; on a map made before, everything begins at its own size, as what is there did.
#[test]
fn first_sizes_fit_a_new_map_and_leave_an_older_one_alone() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let size = |h: &mut Harness<'_, Editor>, brush: &str| {
        tab(h, "Terrain");
        click(h, &format!("{brush} brush, tool"));
        let field = h.query_all_by_label("Symbol size").find(|n| n.accesskit_node().role() == Role::SpinButton).unwrap();
        field.accesskit_node().numeric_value().unwrap()
    };
    let new = ["Mountains", "Forests", "Hills"].map(|b| size(&mut h, b));
    size(&mut h, "Forests");
    choose(&mut h, "Pine, kind");
    let field = h.query_all_by_label("Symbol size").find(|n| n.accesskit_node().role() == Role::SpinButton).unwrap();
    assert_eq!(field.accesskit_node().numeric_value(), Some(new[1]), "another kind of tree is as large as the others");
    assert!(new[1] < new[0] && new[2] < new[0], "{new:?}");
    // As World maps were made before: one number for symbols and names.
    let map = h.state().session().map().unwrap().clone();
    let mut settings = map.settings().clone();
    (settings.content_scale, settings.symbol_scale) = (Some(40.0), None);
    open_map(&m, &mut h, map.with_settings(settings).unwrap(), "older.fmap");
    until_drawn(&mut h);
    let old = ["Mountains", "Forests", "Hills"].map(|b| size(&mut h, b));
    assert!(old.iter().all(|s| *s == new[0]), "{old:?}");
}

/// A lake is no land: selecting all like it takes the lakes alone, whatever is done with them then.
#[test]
fn all_like_a_lake_are_the_lakes_and_not_the_land() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let ring = |x: f64, y: f64, r: f64| json!([[x - r, y - r], [x + r, y - r], [x + r, y + r], [x - r, y + r]]);
    h.state_mut().run("land.fill_polygon", json!({ "rings": [ring(0.0, 0.0, 400.0)] }));
    until_committed(&mut h);
    let land = h.state().session().map().unwrap().max_id().unwrap();
    for x in [-200.0, 200.0] {
        h.state_mut().run("land.outline", json!({ "sketch": ring(x, 0.0, 60.0), "lake": true, "seed": 1 }));
        until_committed(&mut h);
    }
    let lakes: Vec<ObjectId> = {
        let map = h.state().session().map().unwrap();
        map.layer(fantasymapcraft_doc::CoreKind::WorldWater).unwrap().nodes.iter().flat_map(|n| n.objects().iter().copied()).collect()
    };
    assert_eq!(lakes.len(), 2, "{}", said(&h));
    tab(&mut h, "Water");
    press(&mut h, Modifiers::NONE, Key::V);
    until_index(&mut h);
    click_map(&mut h, [200.0, 0.0], Modifiers::NONE);
    assert!(lakes.contains(&selected(&h)[0]), "{}", said(&h));
    press(&mut h, Modifiers::NONE, Key::A);
    let mut all = selected(&h);
    all.sort_unstable();
    assert_eq!(all, lakes, "{}", said(&h));
    assert!(!all.contains(&land) && said(&h).contains("lake"), "{}", said(&h));
}

/// The colour chosen for one brush is its own: another tool has the look's, and the brush has it still when it is taken again.
#[test]
fn a_brushs_colour_stays_with_the_brush() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Terrain");
    click(&mut h, "Mountains brush, tool");
    let colour = |h: &Harness<'_, Editor>| h.get_by_label_contains("is painted in it").accesskit_node().label().unwrap_or_default();
    let own = colour(&h);
    h.get_by_label_contains("is painted in it").click();
    h.run_steps(2);
    click(&mut h, "Moss, #6d7c49");
    assert!(colour(&h).contains("Moss"));
    choose(&mut h, "Low, kind");
    assert!(colour(&h).contains("Moss"), "its other kinds are the same brush");
    click(&mut h, "Hills brush, tool");
    assert_eq!(colour(&h), own);
    click(&mut h, "Mountains brush, tool");
    assert!(colour(&h).contains("Moss"));
}

/// Another program that edits the open map.
struct Other(crate::agents::Client, u64);

impl Other {
    fn on(h: &mut Harness<'_, Editor>) -> Other {
        Other(crate::agents::Client::on(h), 0)
    }

    fn does(&mut self, h: &mut Harness<'_, Editor>, tool: &'static str, params: serde_json::Value) {
        self.1 += 1;
        self.0.ask(h, &crate::agents::request(self.1, "Tidy the hills"), tool, params).unwrap();
    }
}

fn foot(h: &Harness<'_, Editor>, id: ObjectId) -> Option<[f64; 2]> {
    match h.state().session().map().unwrap().object(id)?.payload() {
        Payload::Instance { xform, .. } => {
            let (x, y) = xform.point().to_mu();
            Some([x.0, y.0])
        }
        _ => None,
    }
}

/// The eraser takes what it marked and nothing else: what another program puts where the stroke has passed stays, as does what it moves
/// away, which loses its mark and is told of.
#[test]
fn the_eraser_takes_only_what_it_marked() {
    let m = Machine::new();
    let mut h = m.editor();
    row(&mut h);
    let mut other = Other::on(&mut h);
    let moved = h.state().session().map().unwrap().objects().iter().find(|o| foot(&h, o.id()) == Some([-60.0, 0.0])).unwrap().id();
    click(&mut h, "Eraser, tool");
    type_brush_size(&mut h, 24.0);
    let pen = |h: &mut Harness<'_, Editor>, pressed: bool, p: [f64; 2]| {
        let pos = h.state().screen_of(p);
        h.event(Event::PointerMoved(pos));
        h.step();
        h.event(Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
        h.step();
    };
    let to = |h: &mut Harness<'_, Editor>, p: [f64; 2]| {
        let pos = h.state().screen_of(p);
        h.event(Event::PointerMoved(pos));
        h.step();
    };
    pen(&mut h, true, [-75.0, 0.0]);
    (0..=10).for_each(|i| to(&mut h, [-70.0 + f64::from(i) * 9.0, 0.0]));
    let marked = |h: &Harness<'_, Editor>| h.get_by_role(Role::Canvas).accesskit_node().label().unwrap_or_default();
    assert!(marked(&h).contains("4 to erase"), "{}", marked(&h));
    let had = h.state().session().map().unwrap().max_id().unwrap();
    other.does(&mut h, "symbol.place", json!({ "slot": "terrain.mountain", "x": -40, "y": 0 }));
    let late = h.state().session().map().unwrap().max_id().unwrap();
    assert_ne!(late, had);
    other.does(&mut h, "object.move", json!({ "ids": [moved.raw()], "offset": [4, 0] }));
    assert!(marked(&h).contains("3 to erase"), "what is no longer as it was marked is not marked: {}", marked(&h));
    pen(&mut h, false, [25.0, 0.0]);
    assert!(said(&h).contains("Rubbed out 3") && said(&h).contains("1 that was marked was changed meanwhile"), "{}", said(&h));
    until_committed(&mut h);
    assert!(foot(&h, late).is_some() && foot(&h, moved) == Some([-56.0, 0.0]), "{}", said(&h));
    assert_eq!(standing(&h).len(), 3);
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_eq!(standing(&h).len(), 6, "one step brings back all it took");
}

/// A key that waits for a click is for what that click takes: where the click takes nothing, here a thing of another layer than the one
/// kept to, nothing is done with what was selected before.
#[test]
fn a_key_after_a_click_that_is_refused_does_nothing() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let before = put(&mut h, "terrain.mountain", 0.0, 0.0);
    h.state_mut().run("symbol.place", json!({ "slot": "settlement.town", "x": 300, "y": 0, "core": "world.places" }));
    until_committed(&mut h);
    tab(&mut h, "Terrain");
    press(&mut h, Modifiers::NONE, Key::V);
    tick(&mut h, "Only the active layer (Alt)");
    for (turn, (keys, key)) in [(Modifiers::NONE, Key::Delete), (CMD, Key::D), (Modifiers::ALT, Key::ArrowRight)].into_iter().enumerate() {
        until_index(&mut h);
        click_map(&mut h, [0.0, 0.0], Modifiers::NONE);
        assert_eq!(selected(&h), vec![before], "{}", said(&h));
        h.state_mut().hold_index_builds(true);
        put(&mut h, "terrain.hill", -300.0, -300.0 + turn as f64 * 50.0);
        let had = (standing(&h).len(), foot(&h, before));
        click_map(&mut h, [300.0, -3.0], Modifiers::NONE);
        press(&mut h, keys, key);
        h.state_mut().hold_index_builds(false);
        until_index(&mut h);
        until_committed(&mut h);
        assert_eq!((standing(&h).len(), foot(&h, before)), had, "{key:?}: {}", said(&h));
        assert!(said(&h).contains("is in Places") && selected(&h) == vec![before], "the click met the town, and took nothing: {}", said(&h));
        assert!(said(&h).contains("nothing was done"), "{}", said(&h));
    }
}

/// A click that waits is for the map it was made on: an undo, or another program that moves what was clicked away, calls it off with the
/// key after it, and what lies there by then stays.
#[test]
fn a_click_that_waits_is_called_off_by_an_undo_and_by_another_program() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let mut other = Other::on(&mut h);
    let behind = put(&mut h, "terrain.mountain", 0.0, 0.0);
    let front = put(&mut h, "terrain.mountain", 0.0, 0.5);
    press(&mut h, Modifiers::NONE, Key::V);
    until_index(&mut h);
    for undone in [false, true] {
        h.state_mut().hold_index_builds(true);
        put(&mut h, "terrain.hill", -300.0, if undone { 0.0 } else { 300.0 });
        let had = standing(&h).len();
        click_map(&mut h, [0.0, -2.0], Modifiers::NONE);
        press(&mut h, Modifiers::NONE, Key::Delete);
        if undone {
            press(&mut h, CMD, Key::Z);
        } else {
            other.does(&mut h, "object.move", json!({ "ids": [front.raw()], "offset": [500, 0] }));
        }
        h.state_mut().hold_index_builds(false);
        until_index(&mut h);
        until_committed(&mut h);
        assert!(foot(&h, behind).is_some() && foot(&h, front).is_some(), "{}", said(&h));
        assert_eq!(standing(&h).len(), had - usize::from(undone), "{}", said(&h));
        assert!(selected(&h).is_empty() && said(&h).contains("click again"), "{}", said(&h));
    }
}

/// The menu acts on what it names. The map's keys stop at it: one that stands beside an entry does that entry, any other does nothing.
/// It closes, doing nothing, once what it is about changes.
#[test]
fn the_menu_acts_on_what_it_names_and_closes_when_that_changes() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let mut other = Other::on(&mut h);
    let named = put(&mut h, "terrain.mountain", 0.0, 0.0);
    let far = [put(&mut h, "terrain.mountain", 300.0, 0.0), put(&mut h, "terrain.mountain", -300.0, 0.0)];
    tab(&mut h, "Terrain");
    press(&mut h, Modifiers::NONE, Key::V);
    until_index(&mut h);
    right_click(&mut h, [0.0, -2.0]);
    press(&mut h, CMD, Key::A);
    assert!(!entries(&h).is_empty() && selected(&h) == vec![named], "Ctrl A does not go past it: {}", said(&h));
    let at = h.get_by_role_and_label(Role::MenuItem, "Delete");
    at.click();
    h.run_steps(2);
    until_committed(&mut h);
    assert!(foot(&h, named).is_none() && far.iter().all(|id| foot(&h, *id).is_some()), "{}", said(&h));

    // The key beside an entry is that entry's.
    until_index(&mut h);
    right_click(&mut h, [300.0, -2.0]);
    press(&mut h, Modifiers::NONE, Key::Delete);
    until_committed(&mut h);
    assert!(entries(&h).is_empty() && foot(&h, far[0]).is_none() && foot(&h, far[1]).is_some(), "{}", said(&h));

    until_index(&mut h);
    right_click(&mut h, [-300.0, -2.0]);
    assert!(!entries(&h).is_empty());
    other.does(&mut h, "object.move", json!({ "ids": [far[1].raw()], "offset": [0, 50] }));
    h.run_steps(2);
    assert!(entries(&h).is_empty() && said(&h).contains("was changed, so it closed"), "{}", said(&h));
    assert!(foot(&h, far[1]).is_some());
}

/// At 900 points the status line has the eraser's words whole, and names whole what the pointer is over, with its layer: a tool's hint
/// gives it room.
#[test]
fn a_narrow_status_line_says_what_goes_and_what_is_under_the_pointer() {
    let mut m = Machine::new();
    m.size = Vec2::new(900.0, 700.0);
    let mut h = m.editor();
    new_world(&mut h);
    // Its name is long, so the hint has not the room beside it.
    let named = put(&mut h, "terrain.mountain", 0.0, 0.0);
    h.state_mut().run("object.rename", json!({ "id": named.raw(), "name": "The Old Man of Harrow Fell" }));
    until_committed(&mut h);
    tab(&mut h, "Terrain");
    click(&mut h, "Eraser, tool");
    let said_whole = status_text(&h);
    assert!(said_whole.ends_with("Escape cancels.") && !said_whole.contains("(cut)"), "{said_whole}");
    press(&mut h, Modifiers::NONE, Key::V);
    until_index(&mut h);
    hover_map(&mut h, [0.0, -2.0]);
    let over = h.state().canvas_hover().map(str::to_owned).unwrap();
    let shown = |h: &Harness<'_, Editor>| {
        h.output().shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == format!("Pointer over: {over}") && !t.galley.elided))
    };
    assert!(over.contains("Terrain") && shown(&h), "{over}");
    // The hint that gave way stands whole on the bar, once the line has told that it does not show it all.
    h.run_steps(2);
    let hint = h.output().shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text().starts_with("Click to select") && !t.galley.elided));
    assert!(hint, "the hint on the bar");
}

/// The menu opens by keyboard on the object that has it, whatever lies over that, and gives it back; Shift F10 does as the context-menu
/// key does unless a brush is in hand.
#[test]
fn the_menu_opens_by_keyboard_on_an_object() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let under = put(&mut h, "terrain.mountain", 0.0, 0.0);
    let over = put(&mut h, "terrain.mountain", 0.0, 1.0);
    tab(&mut h, "Terrain");
    press(&mut h, Modifiers::NONE, Key::V);
    until_index(&mut h);
    for (keys, key) in [(Modifiers::NONE, Key::Menu), (Modifiers::SHIFT, Key::F10)] {
        to_canvas(&mut h);
        for _ in 0..4 {
            if focused_object(&h).is_some() {
                break;
            }
            press(&mut h, Modifiers::NONE, Key::Tab);
        }
        let before = focused_object(&h).expect("an object has the keyboard");
        press(&mut h, keys, key);
        assert!(step_until(&mut h, |h| !entries(h).is_empty()), "{key:?}: {}", said(&h));
        assert!(entries(&h).iter().any(|e| e == "Delete") && selected(&h) == vec![under], "{key:?}: {}", said(&h));
        press(&mut h, Modifiers::NONE, Key::Escape);
        assert_eq!(focused_object(&h).map(|o| o.0), Some(before.0), "Escape gives the object the keyboard back");
    }
    assert!(foot(&h, over).is_some());
}

/// The menu opens beside a small thing, which has no tag while the menu names it.
#[test]
fn the_menu_leaves_what_it_is_about_in_sight() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    put(&mut h, "terrain.mountain", 0.0, 0.0);
    press(&mut h, Modifiers::NONE, Key::V);
    until_index(&mut h);
    click_map(&mut h, [0.0, -2.0], Modifiers::NONE);
    h.run_steps(2);
    let tags = |h: &Harness<'_, Editor>| {
        h.output()
            .shapes
            .iter()
            .filter(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == "Mountain, symbol" && t.pos.y > 200.0 && t.pos.y < 600.0))
            .count()
    };
    let thing = h.state().transform_handles().iter().map(|i| i.drawn.center()).fold(egui::Rect::NOTHING, |r, p| r.union(egui::Rect::from_pos(p)));
    let had = tags(&h);
    assert!(had > 0, "its tag");
    right_click(&mut h, [0.0, -2.0]);
    let menu = h.query_all_by_role(Role::MenuItem).map(|n| n.rect()).reduce(|a, b| a.union(b)).unwrap();
    assert!(!menu.intersects(thing), "{menu:?} over {thing:?}");
    assert!(tags(&h) < had, "the tag goes while the menu names it");
}

/// As shown means still seen, still free to change and in the same place, by its layer and groups too: when another program hides or locks
/// one of those, or the fill a symbol is of, the menu closes, saying why, and the eraser leaves what it marked.
#[test]
fn what_is_hidden_or_locked_with_its_layer_or_group_is_no_longer_as_shown() {
    let m = Machine::new();
    let mut h = m.editor();
    row(&mut h);
    let mut other = Other::on(&mut h);
    let grouped = h.state().session().map().unwrap().objects().iter().find(|o| foot(&h, o.id()) == Some([20.0, 0.0])).unwrap().id();
    h.state_mut().run("layer.group", json!({ "ids": [grouped.raw()], "name": "Kept" }));
    until_committed(&mut h);
    let map = h.state().session().map().unwrap();
    let terrain = map.layer(fantasymapcraft_doc::CoreKind::WorldTerrain).unwrap();
    let group = terrain.nodes.iter().find(|n| matches!(n.kind, fantasymapcraft_doc::NodeKind::Group)).unwrap().id.0.raw();
    let own = terrain.insert_into.0.raw();
    let had = standing(&h).len();
    press(&mut h, Modifiers::NONE, Key::V);
    let ways = [
        ("layer.set_visible", json!({ "layer": own, "on": false }), json!({ "layer": own, "on": true }), -60.0, "was hidden"),
        ("layer.set_visible", json!({ "layer": group, "on": false }), json!({ "layer": group, "on": true }), 20.0, "was hidden"),
        ("layer.set_locked", json!({ "layer": group, "on": true }), json!({ "layer": group, "on": false }), 20.0, "was locked"),
    ];
    for (tool, on, off, x, why) in ways {
        until_index(&mut h);
        right_click(&mut h, [x, 0.0]);
        assert!(entries(&h).iter().any(|e| e == "Delete"), "{tool} {on}: {}", said(&h));
        other.does(&mut h, tool, on.clone());
        h.run_steps(2);
        assert!(entries(&h).is_empty() && said(&h).contains(why), "{tool} {on}: {}", said(&h));
        press(&mut h, Modifiers::NONE, Key::Delete);
        press(&mut h, Modifiers::NONE, Key::Escape);
        // What is locked is the person's to unlock.
        h.state_mut().run(tool, off);
        until_committed(&mut h);
    }
    until_committed(&mut h);
    assert_eq!(standing(&h).len(), had);

    // A stroke over what is hidden before the pen lifts takes nothing.
    click(&mut h, "Eraser, tool");
    let pos = h.state().screen_of([-60.0, 0.0]);
    h.event(Event::PointerMoved(pos));
    h.step();
    h.event(Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    // How many are marked is told on the frame after.
    h.run_steps(2);
    let marked = |h: &Harness<'_, Editor>| h.get_by_role(Role::Canvas).accesskit_node().label().unwrap_or_default();
    assert!(marked(&h).contains("to erase") && !marked(&h).contains("· 0 to erase"), "{}", marked(&h));
    other.does(&mut h, "layer.set_visible", json!({ "layer": own, "on": false }));
    // The marks go, or the stroke with them where it is told that the layer is hidden.
    assert!(!marked(&h).contains("to erase") || marked(&h).contains("· 0 to erase"), "{}", marked(&h));
    h.event(Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.run_steps(2);
    until_committed(&mut h);
    assert_eq!(standing(&h).len(), had, "{}", said(&h));
}

/// In a small window the menu stays on the canvas, clear of the status line that explains its keys, and nothing under the pointer is marked
/// while it is open.
#[test]
fn the_menu_stays_on_the_canvas_and_nothing_is_marked_under_it() {
    let mut m = Machine::new();
    m.size = Vec2::new(900.0, 700.0);
    let mut h = m.editor();
    new_world(&mut h);
    // A sheet with straight edges: an aged one is torn by lot, and the pointer below may stand in a tear.
    h.state_mut().run("paper.set", json!({"pack": "basics", "preset": "plain"}));
    until_committed(&mut h);
    h.state_mut().run("land.fill_polygon", json!({}));
    until_committed(&mut h);
    tab(&mut h, "Places");
    press(&mut h, Modifiers::NONE, Key::V);
    until_index(&mut h);
    let canvas = h.get_by_role(Role::Canvas).rect();
    let at = {
        let o = h.state().screen_of([0.0, 0.0]);
        let k = 100.0 / f64::from(h.state().screen_of([100.0, 0.0]).x - o.x);
        [0.0, f64::from(canvas.bottom() - 12.0 - o.y) * k]
    };
    h.state_mut().run("realm.draw", json!({ "name": "Hollin", "colour": "realm_2", "rings": [[[-100, -100], [100, -100], [100, 100], [-100, 100]]] }));
    until_committed(&mut h);
    until_index(&mut h);
    let mark = |h: &Harness<'_, Editor>| {
        let marker = fantasymapcraft_ui_egui::theme::Tokens::get(&h.ctx).marker;
        let of = |s: &egui::Shape| matches!(s, egui::Shape::Path(p) if p.points.len() > 3 && matches!(p.stroke.color, egui::epaint::ColorMode::Solid(c) if c == marker));
        h.output().shapes.iter().any(|s| of(&s.shape))
    };
    hover_map(&mut h, [0.0, 0.0]);
    assert!(mark(&h), "the realm is what a click would take: {:?}", h.state().canvas_hover());
    right_click(&mut h, at);
    h.run_steps(2);
    let menu = h.query_all_by_role(Role::MenuItem).map(|n| n.rect()).reduce(|a, b| a.union(b)).expect("a menu");
    assert!(canvas.contains_rect(menu), "{menu:?} in {canvas:?}");
    hover_map(&mut h, [0.0, 0.0]);
    assert!(!mark(&h), "no mark while a menu is open");
}

/// What is on screen over the map that says what is selected or under the pointer: the words of its tags.
pub(crate) fn tags(h: &Harness<'_, Editor>) -> Vec<String> {
    let canvas = canvas_rect(h);
    let texts = h.output().shapes.iter().filter_map(|s| match &s.shape {
        egui::Shape::Text(t) if canvas.contains(t.visual_bounding_rect().center()) => Some(t.galley.text().to_owned()),
        _ => None,
    });
    texts.collect()
}

/// The fields and choices shown, but for the canvas's bar: what a panel lets one set.
fn settings(h: &Harness<'_, Editor>) -> Vec<String> {
    let left = h.get_by_role_and_label(Role::Splitter, "Width of the side panel").rect().left();
    let mut all: Vec<String> = [Role::TextInput, Role::RadioButton, Role::CheckBox]
        .into_iter()
        .flat_map(|role| h.query_all_by_role(role))
        .filter(|n| n.rect().left() > left)
        .filter_map(|n| n.accesskit_node().label())
        .collect();
    all.sort();
    all
}

/// A world of land all over, with a title box at its top and a scale bar; the title's and the bar's ids.
fn finished_world(h: &mut Harness<'_, Editor>) -> [ObjectId; 2] {
    new_world(h);
    h.state_mut().run("land.fill_polygon", json!({ "rings": [[[-900, -900], [900, -900], [900, 900], [-900, 900]]] }));
    until_committed(h);
    let add = |h: &mut Harness<'_, Editor>, tool: &str, params: serde_json::Value| {
        h.state_mut().run(tool, params);
        until_committed(h);
        h.state().session().map().unwrap().max_id().unwrap()
    };
    let title = add(h, "finish.title", json!({ "text": "The Vale" }));
    h.state_mut().run("map.set_distance", json!({ "unit": "miles", "across": 500 }));
    until_committed(h);
    [title, add(h, "finish.scale_bar", json!({}))]
}

/// Where the middle of `id` is drawn, in map units.
fn middle_of(h: &Harness<'_, Editor>, id: ObjectId) -> [f64; 2] {
    let session = h.state().session();
    let map = session.map().unwrap();
    let cancel = fantasymapcraft_derive::CancelToken::new();
    let mut work = fantasymapcraft_derive::Work::new(fantasymapcraft_derive::Budget::default(), &cancel, &fantasymapcraft_derive::NoProgress);
    let inputs = fantasymapcraft_tools::interact::select::Inputs::of_session(session).unwrap();
    let index = fantasymapcraft_tools::interact::select::HitIndex::build(&inputs, map.meta().extent, &mut work).unwrap();
    let r = index.boxes_of(|o| o == id)[&id];
    let (x, y) = fantasymapcraft_geom::GridPoint::new((r.min().x + r.max().x) / 2, (r.min().y + r.max().y) / 2).to_mu();
    [x.0, y.0]
}

/// A title box and a scale bar are set where they are: selected, Properties has every field and choice of their tools' own panel, and
/// what is changed there is the map's.
#[test]
fn properties_of_a_title_box_and_a_scale_bar_have_their_tools_settings() {
    let mut m = Machine::new();
    m.size = Vec2::new(1600.0, 1400.0);
    let mut h = m.editor();
    let [title, bar] = finished_world(&mut h);
    tab(&mut h, "Finish");
    click(&mut h, "Title box, tool");
    h.run_steps(3);
    let of_title = settings(&h);
    click(&mut h, "Scale bar and frame, tool");
    h.run_steps(3);
    let of_bar: Vec<String> =
        settings(&h).into_iter().filter(|s| !["None, frame", "One line, frame", "Double line, frame", "Boxes, frame"].contains(&s.as_str())).collect();
    click(&mut h, "Close");
    press(&mut h, Modifiers::NONE, Key::V);
    tab(&mut h, "Terrain");
    until_index(&mut h);
    for (id, tools) in [(title, of_title), (bar, of_bar)] {
        let at = middle_of(&h, id);
        click_map(&mut h, at, Modifiers::NONE);
        assert_eq!(selected(&h), [id], "{}", said(&h));
        if h.query_by_role_and_label(Role::Splitter, "Width of the side panel").is_none() {
            click(&mut h, "Properties ›");
        }
        h.run_steps(3);
        let here = settings(&h);
        assert!(tools.len() > 1 && tools.iter().all(|s| here.contains(s)), "{tools:?} in {here:?}");
    }
    let at = middle_of(&h, title);
    click_map(&mut h, at, Modifiers::NONE);
    h.run_steps(2);
    choose(&mut h, "Banner, border");
    until_committed(&mut h);
    let map = h.state().session().map().unwrap();
    assert_eq!(fantasymapcraft_tools::finish::title(map).unwrap().1.border, fantasymapcraft_doc::TitleBorder::Banner);
}

/// The land has its colour in its Properties: the whole map's, as Palette sets it, and said so; and a tick lets the paper show through.
#[test]
fn the_land_has_its_colour_and_the_papers_marks_in_its_properties() {
    let mut m = Machine::new();
    m.size = Vec2::new(1600.0, 1000.0);
    let mut h = m.editor();
    finished_world(&mut h);
    tab(&mut h, "Land");
    until_index(&mut h);
    click_map(&mut h, [0.0, 500.0], Modifiers::NONE);
    click(&mut h, "Properties ›");
    h.run_steps(3);
    assert!(h.query_by_label_contains("Changes all land on this map").is_some());
    let own = |h: &Harness<'_, Editor>| h.state().session().view().0.unwrap().look().overrides.colours.clone();
    assert!(own(&h).is_empty());
    h.get_by_role_and_label(Role::TextInput, "Colour of the land").focus();
    h.run_steps(2);
    press(&mut h, CMD, Key::A);
    h.event(Event::Text("#7a9a5c".into()));
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert!(matches!(own(&h).as_slice(), [c] if c.rgba == [0x7a, 0x9a, 0x5c, 255]), "{}", said(&h));
    click(&mut h, "Reset Colour of the land: Back to the look's");
    assert!(own(&h).is_empty());
    tick(&mut h, "Paper shows through");
    let marks = |h: &Harness<'_, Editor>| h.state().session().view().0.unwrap().settings().paper_marks().over_all;
    assert!(marks(&h), "{}", said(&h));
    tick(&mut h, "Paper shows through");
    assert!(!marks(&h));
}

/// With Terrain active, what is taken and named under the pointer is the title box, not the tree it hides, and a drag moves it; the
/// frame's own line has a menu that leads to its settings.
#[test]
fn what_is_seen_is_taken_whatever_layer_is_active() {
    let mut m = Machine::new();
    m.size = Vec2::new(1600.0, 1400.0);
    let mut h = m.editor();
    let [title, _] = finished_world(&mut h);
    let at = middle_of(&h, title);
    let tree = put(&mut h, "forest.conifer", at[0], at[1] + 20.0);
    tab(&mut h, "Terrain");
    until_index(&mut h);
    hover_map(&mut h, at);
    assert!(h.state().canvas_hover().is_some_and(|over| over.starts_with("Title")), "{:?}", h.state().canvas_hover());
    click_map(&mut h, at, Modifiers::NONE);
    assert_eq!(selected(&h), [title], "not {tree:?}: {}", said(&h));
    press(&mut h, Modifiers::NONE, Key::Escape);
    h.run_steps(2);
    drag_map(&mut h, &[at, [at[0], at[1] + 60.0], [at[0], at[1] + 120.0]], Modifiers::NONE);
    until_committed(&mut h);
    assert!((middle_of(&h, title)[1] - at[1] - 120.0).abs() < 20.0, "{}", said(&h));

    h.state_mut().run("finish.frame", json!({ "style": "double", "inset": 100, "thickness": 4 }));
    until_committed(&mut h);
    until_index(&mut h);
    let edge = h.state().session().map().unwrap().meta().extent.max().to_mu().0.0 - 104.0;
    let line = (0..40).map(|i| [edge - f64::from(i) * 2.0, 300.0]).find(|p| {
        hover_map(&mut h, *p);
        h.state().canvas_hover().is_some_and(|over| over.contains("Finish"))
    });
    right_click(&mut h, line.expect("the frame's line"));
    assert!(step_until(&mut h, |h| !entries(h).is_empty()), "{}", said(&h));
    assert_eq!(entries(&h)[..2], ["Properties", "Delete"]);
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(3);
    assert!(settings(&h).iter().any(|s| s == "Thickness"), "{:?}", settings(&h));
}

/// The ground of each kind of map is taken by a click on its own tab alone: elsewhere a click there takes nothing, a drag moves nothing, and
/// how it is picked is said, as the hover says it. A box and Search take it as ever (D365).
#[test]
fn bare_land_is_taken_on_its_own_tab_alone() {
    let ring = json!([[-200.0, -200.0], [200.0, -200.0], [200.0, 200.0], [-200.0, 200.0]]);
    let kinds = [
        ("World", "Terrain", "Land", "land.fill_polygon", json!({ "rings": [ring] })),
        ("City", "Buildings", "Ground", "surface.draw", json!({ "kind": "field", "outline": ring })),
        ("Battle", "Props", "Ground", "surface.draw", json!({ "kind": "grass", "outline": ring })),
    ];
    for (kind, other, own, tool, params) in kinds {
        let m = Machine::new();
        let mut h = m.editor();
        press(&mut h, CMD, Key::N);
        click(&mut h, kind);
        click(&mut h, "Start");
        set_up(&mut h);
        tab(&mut h, other);
        press(&mut h, Modifiers::NONE, Key::V);
        h.state_mut().run(tool, params);
        until_committed(&mut h);
        let land = h.state().session().map().unwrap().max_id().unwrap();
        until_index(&mut h);
        let at = [30.0, 20.0];
        assert!(selected(&h).is_empty(), "{kind}");
        hover_map(&mut h, at);
        let told = h.state().canvas_hover().map(str::to_owned).unwrap_or_default();
        assert!(told.contains(&format!("on the {own} tab")), "{kind}: {told}");
        assert!(h.query_by_label_contains(&told).is_some() && h.query_by_label_contains("Pointer over:").is_none(), "{kind}: said in the status line");
        click_map(&mut h, at, Modifiers::NONE);
        assert!(selected(&h).is_empty() && said(&h) == told, "{kind}: {}", said(&h));
        let before = h.state().session().drawn_view().1;
        drag_map(&mut h, &[at, [60.0, 20.0], [90.0, 40.0]], Modifiers::NONE);
        until_idle(&mut h);
        assert_eq!(h.state().session().drawn_view().1, before, "{kind}: nothing is moved");
        // A box round it, from another tab.
        drag_map(&mut h, &[[-230.0, -230.0], [0.0, 0.0], [230.0, 230.0]], Modifiers::NONE);
        until_idle(&mut h);
        assert_eq!(selected(&h), [land], "{kind}: {}", said(&h));
        // Escape stops an index being built.
        until_index(&mut h);
        press(&mut h, Modifiers::NONE, Key::Escape);
        tab(&mut h, own);
        until_index(&mut h);
        click_map(&mut h, at, Modifiers::NONE);
        assert_eq!(selected(&h), [land], "{kind}: {}", said(&h));
    }
}

/// What is locked and seen stops the click, whatever tab is in front: what lies under it is not taken, nor by a second click, and the lock is
/// named, a layer's as that layer's. A realm's wash, locked, stops nothing; the menu is the locked thing's own (D365).
#[test]
fn a_locked_thing_that_is_seen_stops_the_click() {
    let mut m = Machine::new();
    m.size = Vec2::new(1600.0, 1400.0);
    let mut h = m.editor();
    let [title, _] = finished_world(&mut h);
    let at = middle_of(&h, title);
    let tree = put(&mut h, "forest.conifer", at[0], at[1] + 20.0);
    tab(&mut h, "Terrain");
    until_index(&mut h);
    let lock = |h: &mut Harness<'_, Editor>, on: bool, layer: &str| {
        h.state_mut().run("layer.set_locked", json!({ "core": layer, "on": on }));
        until_committed(h);
        until_index(h);
    };
    lock(&mut h, true, "world.finish");
    for _ in 0..2 {
        click_map(&mut h, at, Modifiers::NONE);
        assert!(selected(&h).is_empty(), "not {tree:?}: {}", said(&h));
        assert!(said(&h).contains("Unlock “Finish” in Layers first"), "{}", said(&h));
    }
    assert_eq!(h.state().canvas_hover().map(str::to_owned), Some(said(&h)));
    lock(&mut h, false, "world.finish");
    h.state_mut().run("object.set_locked", json!({ "ids": [title.raw()], "locked": true }));
    until_committed(&mut h);
    until_index(&mut h);
    click_map(&mut h, at, Modifiers::NONE);
    assert!(selected(&h).is_empty() && said(&h).contains("Unlock it in Layers first"), "{}", said(&h));
    right_click(&mut h, at);
    assert!(step_until(&mut h, |h| !entries(h).is_empty()));
    assert!(entries(&h).iter().any(|e| e == "Unlock"), "{:?}", entries(&h));
    press(&mut h, Modifiers::NONE, Key::Escape);

    let town = put(&mut h, "settlement.town", 0.0, 0.0);
    h.state_mut().run("realm.draw", json!({ "name": "Hollin", "colour": "realm_2", "rings": [[[-300, -300], [300, -300], [300, 300], [-300, 300]]] }));
    until_committed(&mut h);
    lock(&mut h, true, "world.realms");
    let on = middle_of(&h, town);
    click_map(&mut h, on, Modifiers::NONE);
    assert_eq!(selected(&h), [town], "through the locked wash: {}", said(&h));
}

/// Land that is selected, in its own layer, is dragged by any part of it, also where a tree stands; the tree stays.
#[test]
fn selected_land_is_dragged_by_what_stands_on_it() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("land.fill_polygon", json!({ "rings": [[[-300, -300], [300, -300], [300, 300], [-300, 300]]] }));
    until_committed(&mut h);
    let land = h.state().session().map().unwrap().max_id().unwrap();
    let tree = put(&mut h, "terrain.mountain", 0.0, 0.0);
    tab(&mut h, "Land");
    until_index(&mut h);
    click_map(&mut h, [200.0, 200.0], Modifiers::NONE);
    assert_eq!(selected(&h), [land], "{}", said(&h));
    let feet = standing(&h);
    let over = middle_of(&h, tree);
    hover_map(&mut h, over);
    assert!(h.state().canvas_hover().is_some_and(|o| o.contains("Terrain")), "a click takes what stands there: {:?}", h.state().canvas_hover());
    let before = middle_of(&h, land);
    drag_map(&mut h, &[over, [over[0] + 60.0, over[1]], [over[0] + 120.0, over[1]]], Modifiers::NONE);
    until_committed(&mut h);
    assert!((middle_of(&h, land)[0] - before[0] - 120.0).abs() < 10.0, "{}", said(&h));
    assert_eq!(standing(&h), feet);
}

/// The map stands still while what is beside it comes and goes, and one rule goes for every tool: a panel the person opened stays when a
/// tool is taken, one a tool opened for itself goes with it.
#[test]
fn the_map_stands_still_and_a_panel_stays_whatever_tool_is_taken() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    until_drawn(&mut h);
    let still = |h: &Harness<'_, Editor>| [[0.0, 0.0], [300.0, -200.0]].map(|p| h.state().screen_of(p));
    let before = still(&h);
    let near = |h: &Harness<'_, Editor>, what: &str| {
        let now = still(h);
        assert!(now.iter().zip(before).all(|(a, b)| a.distance(b) < 1.0), "{what}: {before:?} {now:?}");
    };
    let open = |h: &Harness<'_, Editor>| h.query_by_role_and_label(Role::Splitter, "Width of the side panel").is_some();
    for layer in ["Terrain", "Places", "Names", "Land"] {
        tab(&mut h, layer);
        press(&mut h, CMD, Key::H);
        assert!(open(&h));
        near(&h, "opened");
        let tools: Vec<String> = h.query_all_by(|n| n.label().is_some_and(|l| l.ends_with(", tool"))).filter_map(|n| n.accesskit_node().label()).collect();
        for tool in tools {
            // Those that are a panel, and those that open their own.
            let own = ["Symbols", "Generate", "Decorate", "Scatter", "Fill", "Commands", "All commands", "Tidy"].iter().any(|own| tool.starts_with(own));
            if own || h.query_by_label(&tool).is_none_or(|n| n.accesskit_node().is_disabled()) {
                continue;
            }
            click(&mut h, &tool);
            assert!(open(&h), "{tool} in {layer} leaves the panel");
            near(&h, &tool);
        }
        press(&mut h, Modifiers::NONE, Key::V);
        assert!(open(&h), "and so does Select");
        press(&mut h, CMD, Key::H);
        assert!(!open(&h));
        near(&h, "closed");
    }
    // Symbols, opened by Scatter for its mix, goes with it; opened by the person it stays.
    tab(&mut h, "Terrain");
    click(&mut h, "Scatter brush, tool");
    assert!(open(&h));
    click(&mut h, "Forests brush, tool");
    assert!(!open(&h), "opened by the tool");
    click(&mut h, "Symbols, tool");
    click(&mut h, "Forests brush, tool");
    assert!(open(&h), "opened by the person");
    near(&h, "last");
}

/// While a tool that draws is in hand what was selected stays so, but no mark of it lies over the map and Properties is the tool's; a key
/// that would delete it brings Select and its marks back first.
#[test]
fn an_old_selection_is_not_marked_while_a_tool_draws() {
    let m = Machine::new();
    let mut h = m.editor();
    row(&mut h);
    let hill = put(&mut h, "terrain.hill", 0.0, 120.0);
    h.state_mut().run("object.rename", json!({ "id": hill.raw(), "name": "Barrow" }));
    until_committed(&mut h);
    until_index(&mut h);
    click_map(&mut h, [0.0, 116.0], Modifiers::NONE);
    assert_eq!(selected(&h), [hill], "{}", said(&h));
    let away = h.state().screen_of([400.0, 400.0]);
    h.event(Event::PointerMoved(away));
    h.run_steps(3);
    let marked = |h: &Harness<'_, Editor>| tags(h).iter().any(|t| t.contains("Barrow"));
    assert!(marked(&h), "{:?}", tags(&h));
    click(&mut h, "Properties ›");
    for tool in ["Forests brush, tool", "Eraser, tool"] {
        click(&mut h, tool);
        h.event(Event::PointerMoved(away));
        h.run_steps(3);
        assert!(!marked(&h) && selected(&h) == [hill], "{tool}: {:?}", tags(&h));
        assert!(h.query_by_role_and_label(Role::TextInput, "Name").is_none(), "{tool}: Properties is the tool's");
    }
    // Chosen with the tool in hand it is no old one, until the tool draws again.
    click(&mut h, "Forests brush, tool");
    right_click(&mut h, [0.0, 116.0]);
    assert!(step_until(&mut h, |h| !entries(h).is_empty()), "{}", said(&h));
    press(&mut h, Modifiers::NONE, Key::Escape);
    h.run_steps(3);
    let named = |h: &Harness<'_, Editor>| h.query_by_role_and_label(Role::TextInput, "Name").is_some();
    assert!(named(&h) && h.state().brush() == Some(Brush::Forests), "Properties is about it: {}", said(&h));
    drag_map(&mut h, &[[300.0, 500.0], [340.0, 500.0], [380.0, 520.0]], Modifiers::NONE);
    h.event(Event::PointerMoved(away));
    h.run_steps(3);
    assert!(!marked(&h) && !named(&h), "{:?}", tags(&h));
    until_committed(&mut h);
    press(&mut h, Modifiers::NONE, Key::Delete);
    assert!(marked(&h) && h.state().brush().is_none(), "{}", said(&h));
    assert!(h.state().session().map().unwrap().object(hill).is_some());
    press(&mut h, Modifiers::NONE, Key::Delete);
    until_committed(&mut h);
    assert!(h.state().session().map().unwrap().object(hill).is_none());
}

/// The Label tool, taken again, sets the next name as it did the last one.
#[test]
fn the_label_tool_keeps_its_style() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Names");
    click(&mut h, "Name, tool");
    choose(&mut h, "Water, style");
    press(&mut h, Modifiers::NONE, Key::V);
    click(&mut h, "Name, tool");
    assert_eq!(h.get_by_role_and_label(Role::RadioButton, "Water, style").accesskit_node().toggled(), Some(Toggled::True));
    click_map(&mut h, [0.0, 0.0], Modifiers::NONE);
    h.event(Event::Text("Rill".into()));
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    let map = h.state().session().map().unwrap();
    let style = map.objects().iter().find_map(|o| if let Payload::Label(l) = o.payload() { Some(l.style.as_str().to_owned()) } else { None });
    assert_eq!(style.as_deref(), Some("names.water"));
}

/// The brushes' list: a row for each brush of the tray with its kinds beside it, the eraser apart under them, all of it on the canvas and
/// low enough for a small window, with nothing marked under it; the arrows go along a row and from row to row.
#[test]
fn the_brushes_stand_in_rows_with_their_kinds_beside_them() {
    let mut m = Machine::new();
    m.size = Vec2::new(1280.0, 820.0);
    let mut h = m.editor();
    row(&mut h);
    until_index(&mut h);
    click_map(&mut h, [20.0, -10.0], Modifiers::NONE);
    assert_eq!(selected(&h).len(), 1, "{}", said(&h));
    right_click(&mut h, [0.0, 300.0]);
    assert!(step_until(&mut h, |h| h.query_by_role_and_label(Role::Dialog, "Terrain brushes").is_some()), "{}", said(&h));
    h.run_steps(2);
    let at = |h: &Harness<'_, Editor>, name: &str| {
        let own = |n: &egui_kittest::kittest::AccessKitNode<'_>| {
            n.role() == Role::Button && n.bounding_box().is_some() && n.label().is_some_and(|l| l.starts_with(&format!("{name}, ")))
        };
        h.query_all_by(own).map(|n| n.rect()).find(|r| canvas_rect(h).contains_rect(*r)).unwrap_or_else(|| panic!("{name} is on the canvas"))
    };
    let rows = [
        &["Mountains brush", "Low mountains brush", "Hatched mountains brush", "Fine mountains brush"][..],
        &["Hills brush", "Soft hills brush", "Bold hills brush"],
        &["Forests brush", "Branching trees brush", "Slender conifers brush", "Pines brush"],
        &["Scatter brush"],
        &["Eraser"],
    ];
    let mut last = f32::MIN;
    for names in rows {
        let these: Vec<egui::Rect> = names.iter().map(|name| at(&h, name)).collect();
        assert!(these.iter().all(|r| (r.top() - these[0].top()).abs() < 1.0), "{names:?} in a row: {these:?}");
        assert!(these.windows(2).all(|w| w[0].right() <= w[1].left()) && these[0].top() > last, "{names:?}: {these:?}");
        last = these[0].bottom();
    }
    assert!(
        (at(&h, "Low mountains brush").left() - at(&h, "Soft hills brush").left()).abs() < 1.0,
        "the kinds in columns: {:?} {:?}",
        at(&h, "Low mountains brush"),
        at(&h, "Soft hills brush")
    );
    let foot = h.get_by_label("Escape closes").rect();
    let dialog = at(&h, "Mountains brush").union(at(&h, "Fine mountains brush")).union(foot).expand(12.0);
    assert!(canvas_rect(&h).contains_rect(dialog) && dialog.height() < 0.6 * canvas_rect(&h).height(), "{dialog:?} on {:?}", canvas_rect(&h));
    assert!(tags(&h).iter().all(|t| !t.contains("ountain, symbol")), "nothing is marked under it: {:?}", tags(&h));
    let on = |h: &Harness<'_, Editor>, name: &str| focused_label(h).is_some_and(|l| l.starts_with(&format!("{name}, ")));
    assert!(on(&h, "Mountains brush"), "{:?}", focused_label(&h));
    for (key, name) in [
        (Key::ArrowRight, "Low mountains brush"),
        (Key::ArrowDown, "Soft hills brush"),
        (Key::ArrowDown, "Branching trees brush"),
        (Key::ArrowDown, "Scatter brush"),
        (Key::ArrowUp, "Forests brush"),
    ] {
        press(&mut h, Modifiers::NONE, key);
        assert!(on(&h, name), "{key:?} to {name}: {:?}", focused_label(&h));
    }
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(h.state().brush(), Some(Brush::OpenTrees));
}

/// What is typed for the title box and not applied yet is applied as it is left, by closing the panel or by selecting another thing, as a
/// name is; Escape puts the old one back, and what is refused is said and gone.
#[test]
fn a_title_typed_is_applied_as_its_panel_is_left() {
    let mut m = Machine::new();
    m.size = Vec2::new(1600.0, 1400.0);
    let mut h = m.editor();
    let [title, bar] = finished_world(&mut h);
    until_index(&mut h);
    let (on_title, on_bar) = (middle_of(&h, title), middle_of(&h, bar));
    let text = |h: &Harness<'_, Editor>| fantasymapcraft_tools::finish::title(h.state().session().view().0.unwrap()).unwrap().1.clone();
    let select = |h: &mut Harness<'_, Editor>, at: [f64; 2]| {
        until_index(h);
        click_map(h, at, Modifiers::NONE);
        h.run_steps(3);
    };
    let type_in = |h: &mut Harness<'_, Editor>, field: &str, words: &str| {
        h.get_by_role_and_label(Role::TextInput, field).focus();
        h.run_steps(2);
        press(h, CMD, Key::A);
        h.event(Event::Text(words.into()));
        h.run_steps(2);
    };
    select(&mut h, on_title);
    click(&mut h, "Properties ›");
    h.run_steps(3);
    assert!(h.query_by_role_and_label(Role::TextInput, "Name").is_some());
    type_in(&mut h, "Title", "The Dale");
    click(&mut h, "Close");
    h.run_steps(2);
    until_committed(&mut h);
    assert_eq!(text(&h).text, "The Dale", "{}", said(&h));

    click(&mut h, "Properties ›");
    type_in(&mut h, "Title", "The Fell");
    select(&mut h, on_bar);
    until_committed(&mut h);
    assert_eq!((text(&h).text.as_str(), selected(&h)), ("The Fell", vec![bar]), "{}", said(&h));
    // The bar's own fields likewise.
    type_in(&mut h, "Boxes", "7");
    select(&mut h, on_title);
    until_committed(&mut h);
    assert_eq!(fantasymapcraft_tools::finish::scale_bar(h.state().session().map().unwrap()).unwrap().1.divisions, 7, "{}", said(&h));

    let steps = h.state().session().history().undo_steps().count();
    type_in(&mut h, "Title", "Not this");
    press(&mut h, Modifiers::NONE, Key::Escape);
    type_in(&mut h, "Size of the title box", "vast");
    click(&mut h, "Close");
    h.run_steps(2);
    until_committed(&mut h);
    assert_eq!((text(&h).text.as_str(), h.state().session().history().undo_steps().count()), ("The Fell", steps), "{}", said(&h));
    select(&mut h, on_title);
    click(&mut h, "Properties ›");
    h.run_steps(3);
    assert_ne!(h.get_by_role_and_label(Role::TextInput, "Size of the title box").value().as_deref(), Some("vast"));
}

/// With a panel open over a part of a fitted map in a small window, the overview does not cover what is left of it: it is away, or on empty
/// ground beside it, and in its corner again as the panel closes. On a map larger than the canvas it stays.
#[test]
fn the_overview_covers_no_map_beside_an_open_panel() {
    let mut m = Machine::new();
    let seen = |h: &Harness<'_, Editor>| h.query_by_label_contains("Navigator:").map(|n| n.rect());
    for size in [Vec2::new(900.0, 700.0), Vec2::new(1280.0, 820.0), Vec2::new(1600.0, 1000.0)] {
        m = Machine::new();
        m.size = size;
        let mut h = m.editor();
        new_world(&mut h);
        h.run_steps(3);
        let before = seen(&h);
        let e = h.state().session().map().unwrap().meta().extent;
        let page = |h: &Harness<'_, Editor>| {
            let at = |p: fantasymapcraft_geom::GridPoint| h.state().screen_of([p.x as f64 / 1024.0, p.y as f64 / 1024.0]);
            egui::Rect::from_min_max(at(e.min()), at(e.max()))
        };
        press(&mut h, CMD, Key::H);
        h.run_steps(3);
        assert!(seen(&h).is_none_or(|r| !r.intersects(page(&h)) && canvas_rect(&h).contains_rect(r)), "{size:?}: {:?} on {:?}", seen(&h), page(&h));
        press(&mut h, CMD, Key::H);
        h.run_steps(3);
        assert_eq!(seen(&h), before, "{size:?}");
        press(&mut h, CMD, Key::H);
        let middle = canvas_rect(&h).center();
        for _ in 0..6 {
            wheel(&mut h, middle, 1.0);
        }
        h.run_steps(3);
        assert!(seen(&h).is_some(), "{size:?}: a map larger than its canvas has it");
    }
    drop(m);
}

/// Delete is for the row of Layers that has the keyboard, not for what was selected before the tool in hand was taken.
#[test]
fn delete_goes_for_the_row_that_has_the_keyboard() {
    let m = Machine::new();
    let mut h = m.editor();
    row(&mut h);
    until_index(&mut h);
    click_map(&mut h, [20.0, -10.0], Modifiers::NONE);
    let old = selected(&h);
    assert_eq!(old.len(), 1, "{}", said(&h));
    let there = |h: &Harness<'_, Editor>, id: ObjectId| h.state().session().map().unwrap().object(id).is_some();
    click(&mut h, "Forests brush, tool");
    click(&mut h, "Layers ›");
    h.run_steps(3);
    let layers = |h: &Harness<'_, Editor>| h.state().session().map().unwrap().layers().iter().map(|c| c.nodes.len()).sum::<usize>();
    let before = layers(&h);
    // A new layer's row, its name left as it is, has the keyboard.
    h.get_by_label("+ Layer in Terrain").focus();
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Enter);
    press(&mut h, Modifiers::NONE, Key::Escape);
    until_committed(&mut h);
    assert_eq!(layers(&h), before + 1, "{}", said(&h));
    assert!(focused_label(&h).is_some_and(|l| l.starts_with("New layer, layer, ")), "{:?}", focused_label(&h));
    press(&mut h, Modifiers::NONE, Key::Delete);
    until_committed(&mut h);
    assert_eq!(layers(&h), before, "the row's layer went: {} ({:?})", said(&h), focused_label(&h));
    assert!(there(&h, old[0]) && h.state().brush() == Some(Brush::Forests));
}

/// Layers and Properties are the two halves of one side panel: their buttons stand at the same place over it, whatever layer and tool there is
/// and in a small window too, show which is open and close it when pressed again.
#[test]
fn the_side_panels_buttons_stand_still_whatever_tool_is_in_hand() {
    for size in [Vec2::new(1600.0, 1000.0), Vec2::new(1280.0, 820.0), Vec2::new(900.0, 700.0)] {
        let mut m = Machine::new();
        m.size = size;
        let mut h = m.editor();
        new_world(&mut h);
        let places = |h: &Harness<'_, Editor>| ["Properties ›", "Layers ›"].map(|b| h.get_by_role_and_label(Role::Button, b).rect());
        let at = places(&h);
        assert!(at[0].right() <= at[1].left() && at[1].right() <= size.x && at[0].top() == at[1].top(), "{at:?}");
        for layer in ["Land", "Water", "Terrain", "Places", "Names", "Finish"] {
            tab(&mut h, layer);
            let tools: Vec<String> = h.query_all_by(|n| n.label().is_some_and(|l| l.ends_with(", tool"))).filter_map(|n| n.accesskit_node().label()).collect();
            for tool in tools {
                if h.query_by_label(&tool).is_some_and(|n| !n.accesskit_node().is_disabled()) {
                    click(&mut h, &tool);
                    h.run_steps(2);
                    assert_eq!(places(&h), at, "{tool} at {size:?}");
                }
            }
            press(&mut h, Modifiers::NONE, Key::V);
        }
        if h.query_by_role(Role::Splitter).is_some() {
            click(&mut h, "Close");
        }
        let on = |h: &Harness<'_, Editor>, b: &str| h.get_by_role_and_label(Role::Button, b).accesskit_node().toggled() == Some(Toggled::True);
        for (this, other) in [("Layers ›", "Properties ›"), ("Properties ›", "Layers ›")] {
            click(&mut h, this);
            assert!(on(&h, this) && !on(&h, other), "{this}");
            let panel = h.get_by_role(Role::Splitter).rect();
            assert!(at.iter().all(|r| r.left() > panel.left() && r.bottom() <= panel.top() + 12.0), "over the panel: {at:?} {panel:?}");
            click(&mut h, this);
            assert!(!on(&h, this) && h.query_by_role(Role::Splitter).is_none(), "{this} closes it again");
        }
    }
}

/// What is typed for a title box and not applied yet goes with the map as it is closed: it is asked about, being an edit; what does not fit
/// keeps the map open. It is never given to another box that took the first one's place.
#[test]
fn a_title_typed_is_not_lost_as_the_map_closes_nor_given_to_another() {
    let mut m = Machine::new();
    m.size = Vec2::new(1600.0, 1400.0);
    let mut h = m.editor();
    let [title, _] = finished_world(&mut h);
    let text = |h: &Harness<'_, Editor>| fantasymapcraft_tools::finish::title(h.state().session().view().0.unwrap()).unwrap().1.text.clone();
    let type_in = |h: &mut Harness<'_, Editor>, field: &str, words: &str| {
        h.get_by_role_and_label(Role::TextInput, field).focus();
        h.run_steps(2);
        press(h, CMD, Key::A);
        h.event(Event::Text(words.into()));
        h.run_steps(2);
    };
    let open = |h: &mut Harness<'_, Editor>| {
        until_index(h);
        let at = middle_of(h, fantasymapcraft_tools::finish::title(h.state().session().map().unwrap()).unwrap().0);
        click_map(h, at, Modifiers::NONE);
        if h.query_by_role(Role::Splitter).is_none() {
            click(h, "Properties ›");
        }
        h.run_steps(3);
    };
    tab(&mut h, "Finish");
    click(&mut h, "Title box, tool");
    type_in(&mut h, "Title", "The Dale");
    // Another program takes the box away and puts one like it in its place.
    h.state_mut().run("object.delete", json!({ "ids": [title.raw()] }));
    h.state_mut().run("finish.title", json!({ "text": "The Vale" }));
    until_committed(&mut h);
    assert!(text(&h) == "The Vale" && said(&h).contains("What was typed is dropped"), "{}: {}", text(&h), said(&h));

    open(&mut h);
    type_in(&mut h, "Size of the title box", "vast");
    h.state_mut().close();
    h.run_steps(2);
    assert!(h.state().session().map().is_some() && h.query_by_label("Save").is_none(), "{}", said(&h));
    click(&mut h, "Go back to it");
    press(&mut h, Modifiers::NONE, Key::Escape);
    type_in(&mut h, "Size of the title box", "200");
    type_in(&mut h, "Title", "The Dale");
    h.state_mut().close();
    assert_eq!(text(&h), "The Dale", "{}", said(&h));
}

/// Where on the panel each section's heading is, top to bottom.
fn headings(h: &Harness<'_, Editor>) -> Vec<String> {
    let panel = h.get_by_role(Role::Splitter).rect().left();
    let mut all: Vec<(f32, String)> = h
        .query_all_by_role(Role::Button)
        .filter(|n| n.rect().left() > panel && n.accesskit_node().data().is_expanded().is_some())
        .filter_map(|n| Some((n.rect().top(), n.accesskit_node().label()?)))
        .collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    all.into_iter().map(|(_, l)| l).collect()
}

/// One thing's own settings come before its size and turn, which are not called the selection's; of several things those of all of them
/// come first. A title box has the one size it had, a lake its own colour before the water's.
#[test]
fn one_things_own_settings_come_before_its_size_and_turn() {
    let mut m = Machine::new();
    m.size = Vec2::new(1500.0, 1800.0);
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("river.draw", json!({ "steps": [[-400, 100], [-100, 100]], "preset": { "amplitude": 0, "mouth_width": 40 } }));
    until_committed(&mut h);
    h.state_mut().run("land.outline", json!({ "sketch": [[200, -60], [320, -60], [320, 60], [200, 60]], "lake": true, "seed": 1 }));
    until_committed(&mut h);
    h.state_mut().run("finish.title", json!({ "text": "The Vale" }));
    until_committed(&mut h);
    until_index(&mut h);
    let at = |h: &Harness<'_, Editor>, name: &str| headings(h).iter().position(|l| l == name);
    click_map(&mut h, [-300.0, 100.0], Modifiers::NONE);
    click(&mut h, "Properties ›");
    until_index(&mut h);
    h.run_steps(2);
    assert!(at(&h, "Shape").is_some() && at(&h, "Shape") < at(&h, "Size and turn") && at(&h, "The whole selection").is_none(), "{:?}", headings(&h));
    click_map(&mut h, [260.0, 0.0], Modifiers::NONE);
    until_index(&mut h);
    h.run_steps(2);
    assert!(at(&h, "This lake").is_some() && at(&h, "This lake") < at(&h, "The sea and all lakes"), "{:?}", headings(&h));
    assert!(at(&h, "The sea and all lakes") < at(&h, "Whole map"), "{:?}", headings(&h));
    click_map(&mut h, [-300.0, 100.0], Modifiers::SHIFT);
    until_index(&mut h);
    h.run_steps(2);
    assert_eq!(at(&h, "The whole selection"), Some(0), "{:?}", headings(&h));
    let title = h.state().session().map().unwrap().objects().iter().find_map(|o| match o.payload() {
        fantasymapcraft_doc::Payload::Decoration(fantasymapcraft_doc::Decoration::Title(t)) => Some(t.at.to_mu()),
        _ => None,
    });
    let (x, y) = title.unwrap();
    click_map(&mut h, [x.0, y.0], Modifiers::NONE);
    until_index(&mut h);
    h.run_steps(2);
    assert!(at(&h, "Text and size").is_some() && at(&h, "Size and turn").is_none(), "{:?}", headings(&h));
}

/// Several things of one kind: what differs reads "mixed", its name whole on one line, and says how it is changed; a layer is named only
/// where all of them are in it.
#[test]
fn what_several_things_differ_in_is_told_as_a_value() {
    let mut m = Machine::new();
    m.size = Vec2::new(1500.0, 1500.0);
    let mut h = m.editor();
    row(&mut h);
    put(&mut h, "terrain.hill", 0.0, 120.0);
    put(&mut h, "terrain.hill", 90.0, 200.0);
    until_index(&mut h);
    click_map(&mut h, [0.0, 116.0], Modifiers::NONE);
    click_map(&mut h, [90.0, 196.0], Modifiers::SHIFT);
    assert_eq!(selected(&h).len(), 2, "{}", said(&h));
    click(&mut h, "Properties ›");
    h.run_steps(2);
    let label = h.get_by_role_and_label(Role::Label, "X (map units)").rect();
    let line = h.get_by_role_and_label(Role::Label, "Y (map units)").rect();
    assert!((label.height() - line.height()).abs() < 1.0 && h.query_all_by_value("X (map units): mixed").count() == 1);
    assert!(shows(&h, "Select one to change them.") && headings(&h).iter().any(|l| l.starts_with("Whole layer")));
    h.state_mut().run("label.add", json!({ "text": "Harrow", "style": "names.default", "anchor": { "point": [-100, 200] } }));
    until_committed(&mut h);
    until_index(&mut h);
    click_map(&mut h, [-100.0, 200.0], Modifiers::SHIFT);
    assert_eq!(selected(&h).len(), 3, "{}", said(&h));
    h.run_steps(3);
    assert!(!headings(&h).iter().any(|l| l.starts_with("Whole layer")), "{:?}", headings(&h));
}

/// Several roads are given one class together: none is marked while they differ, and all of them get the one chosen in one step.
#[test]
fn several_roads_are_given_one_class_in_one_step() {
    let mut m = Machine::new();
    m.size = Vec2::new(1500.0, 1500.0);
    let mut h = m.editor();
    new_world(&mut h);
    for (class, y) in [("road", 100.0), ("trail", 250.0)] {
        h.state_mut().run("route.draw", json!({ "class": class, "steps": [[-300, y], [300, y]] }));
        until_committed(&mut h);
    }
    until_index(&mut h);
    click_map(&mut h, [0.0, 100.0], Modifiers::NONE);
    click_map(&mut h, [0.0, 250.0], Modifiers::SHIFT);
    click(&mut h, "Properties ›");
    let marked = |h: &Harness<'_, Editor>| {
        let of = |n: &egui_kittest::Node<'_>| n.accesskit_node().label().is_some_and(|l| l.ends_with(", kind"));
        h.query_all_by_role(Role::RadioButton).filter(of).filter(|n| n.accesskit_node().toggled() == Some(Toggled::True)).count()
    };
    assert_eq!(marked(&h), 0);
    let steps = h.state().session().history().undo_steps().count();
    choose(&mut h, "Sea route, kind");
    until_committed(&mut h);
    let map = h.state().session().map().unwrap();
    let classes = map.objects().iter().filter_map(|o| match o.payload() {
        fantasymapcraft_doc::Payload::Line(l) => match l.shape {
            fantasymapcraft_doc::LineShape::Route { class, .. } => Some(class),
            _ => None,
        },
        _ => None,
    });
    let classes: Vec<_> = classes.collect();
    assert_eq!(classes, [fantasymapcraft_doc::RouteClass::SeaRoute; 2], "{}", said(&h));
    assert_eq!((marked(&h), h.state().session().history().undo_steps().count()), (1, steps + 1));
}

/// A locked or hidden thing whose row is pressed in Layers cannot be selected: Properties says that, and what to do, not what was
/// selected before.
#[test]
fn a_locked_or_hidden_thing_chosen_in_layers_says_why_it_cannot_be_changed() {
    let mut m = Machine::new();
    m.size = Vec2::new(1500.0, 1500.0);
    let mut h = m.editor();
    row(&mut h);
    let hill = put(&mut h, "terrain.hill", 0.0, 120.0);
    let other = put(&mut h, "terrain.hill", 90.0, 200.0);
    for (id, name) in [(hill, "Barrow"), (other, "Knoll")] {
        h.state_mut().run("object.rename", json!({ "id": id.raw(), "name": name }));
        until_committed(&mut h);
    }
    h.state_mut().run("object.set_locked", json!({ "ids": [hill.raw()], "locked": true }));
    until_committed(&mut h);
    until_index(&mut h);
    click_map(&mut h, [90.0, 196.0], Modifiers::NONE);
    assert_eq!(selected(&h), [other], "{}", said(&h));
    click(&mut h, "Layers ›");
    for _ in 0..4 {
        let shut = h.query_all_by_role(Role::TreeItem).find(|n| {
            let l = n.accesskit_node().label().unwrap_or_default();
            l.starts_with("Terrain") && n.accesskit_node().data().is_expanded() == Some(false)
        });
        let Some(at) = shut.map(|n| n.rect()) else { break };
        let level = h.query_all_by_role(Role::TreeItem).find(|n| n.rect() == at).and_then(|n| n.accesskit_node().data().level()).unwrap_or(1);
        crate::click_at(&mut h, at.left_center() + Vec2::new(10.0 + 14.0 * (level as f32 - 1.0), 0.0));
        h.run_steps(2);
    }
    click(&mut h, "Barrow, symbol, locked");
    click(&mut h, "Properties, side panel");
    h.run_steps(2);
    assert!(shows(&h, "Barrow is locked. Unlock it in Layers to change it.") && selected(&h).is_empty(), "{}", said(&h));
    click(&mut h, "Layers, side panel");
    h.state_mut().run("layer.set_visible", json!({ "core": "world.terrain", "on": false }));
    until_committed(&mut h);
    h.run_steps(2);
    click(&mut h, "Knoll, symbol, unlocked, hidden");
    click(&mut h, "Properties, side panel");
    h.run_steps(2);
    assert!(shows(&h, "Knoll is in a layer that is hidden. Show the layer in Layers to change it."), "{}", said(&h));
    h.state_mut().run("layer.set_visible", json!({ "core": "world.terrain", "on": true }));
    until_committed(&mut h);
    h.run_steps(2);
    assert!(!shows(&h, "Knoll is in a layer that is hidden. Show the layer in Layers to change it."));
    // With a brush in hand too, until another tool is taken.
    click(&mut h, "Forests brush, tool");
    click(&mut h, "Layers, side panel");
    click(&mut h, "Barrow, symbol, locked");
    click(&mut h, "Properties, side panel");
    h.run_steps(2);
    assert!(shows(&h, "Barrow is locked. Unlock it in Layers to change it."), "{}", said(&h));
    click(&mut h, "Hills brush, tool");
    h.run_steps(2);
    assert!(!shows(&h, "Barrow is locked. Unlock it in Layers to change it."), "{}", said(&h));
}

/// What is done with a layer stays in sight below the list, however many rows are open and however small the window; the active layer's
/// row is the one that is lit as the panel opens.
#[test]
fn what_is_done_with_a_layer_stays_in_sight_below_the_list() {
    let mut m = Machine::new();
    m.size = Vec2::new(900.0, 700.0);
    let mut h = m.editor();
    row(&mut h);
    for i in 0..12 {
        put(&mut h, "terrain.hill", 40.0 * f64::from(i), 120.0);
    }
    tab(&mut h, "Terrain");
    click(&mut h, "Layers ›");
    let lit = |h: &Harness<'_, Editor>| {
        h.query_all_by_role(Role::TreeItem).find(|n| n.accesskit_node().is_selected() == Some(true)).and_then(|n| n.accesskit_node().label())
    };
    assert!(lit(&h).is_some_and(|l| l.starts_with("Terrain, main layer")), "{:?}", lit(&h));
    let foot = |h: &Harness<'_, Editor>| ["+ Layer in Terrain", "Group", "Delete"].map(|b| h.get_by_role_and_label(Role::Button, b).rect());
    let panel = h.get_by_role(Role::Splitter).rect();
    press(&mut h, Modifiers::NONE, Key::ArrowDown);
    for _ in 0..8 {
        press(&mut h, Modifiers::NONE, Key::ArrowRight);
        h.run_steps(2);
    }
    let rows = h.query_all_by_role(Role::TreeItem).filter(|n| n.accesskit_node().label().is_some_and(|l| l.contains(", symbol"))).count();
    assert!(rows >= 10, "{rows} rows: {}", said(&h));
    assert!(foot(&h).iter().all(|r| r.bottom() <= panel.bottom() && r.top() > panel.center().y), "{:?} in {panel:?}", foot(&h));
    tab(&mut h, "Names");
    h.run_steps(2);
    assert!(lit(&h).is_some_and(|l| l.starts_with("Names, main layer")), "{:?}", lit(&h));
}

/// The row that is lit in Layers, what "+ Layer" says and the tab below are of one layer: opening another row by its triangle leaves all
/// three, and choosing a layer in it, or adding one there from the keyboard, takes all three along.
#[test]
fn the_lit_row_the_tab_and_where_a_layer_is_added_are_one_layer() {
    let mut m = Machine::new();
    m.size = Vec2::new(1600.0, 1000.0);
    let mut h = m.editor();
    row(&mut h);
    tab(&mut h, "Terrain");
    click(&mut h, "Layers ›");
    let chosen = |h: &Harness<'_, Editor>| {
        let tab = h
            .query_all_by_role(Role::Tab)
            .find(|n| n.accesskit_node().is_selected() == Some(true) || n.accesskit_node().toggled() == Some(Toggled::True))
            .and_then(|n| n.accesskit_node().label());
        let add = h.query_all_by_role(Role::Button).filter_map(|n| n.accesskit_node().label()).find(|l| l.starts_with("+ Layer in "));
        (tab.unwrap_or_default().split(',').next().unwrap_or_default().to_owned(), add.unwrap_or_default().trim_start_matches("+ Layer in ").to_owned())
    };
    let one = |layer: &str| (layer.to_owned(), layer.to_owned());
    assert_eq!(chosen(&h), one("Terrain"));
    let of = |h: &Harness<'_, Editor>, start: &str| {
        h.query_all_by_role(Role::TreeItem).find(|n| n.accesskit_node().label().is_some_and(|l| l.starts_with(start))).map(|n| n.rect()).unwrap()
    };
    let land = of(&h, "Land, main layer");
    crate::click_at(&mut h, land.left_center() + Vec2::new(10.0, 0.0));
    h.run_steps(2);
    let node = of(&h, "Land, layer, ");
    assert_eq!(chosen(&h), one("Terrain"), "opened only");
    crate::click_at(&mut h, node.center());
    h.run_steps(2);
    assert_eq!(chosen(&h), one("Land"), "{}", said(&h));
    // By keyboard one may stand on another layer's row; what is added goes there, and one goes with it.
    press(&mut h, Modifiers::NONE, Key::Home);
    h.run_steps(2);
    let to = chosen(&h).1;
    assert_ne!(to, "Land");
    click(&mut h, &format!("+ Layer in {to}"));
    until_committed(&mut h);
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(2);
    assert_eq!(chosen(&h), one(&to), "{}", said(&h));
}

/// A tool with something to choose on its bar never has Properties say that it has no settings, on any kind of map; and what is told
/// there follows the bar.
#[test]
fn what_a_tools_bar_has_to_choose_is_told_in_properties() {
    use fantasymapcraft_doc::MapKind;
    let mut asked = 0;
    for kind in [MapKind::World, MapKind::City, MapKind::Battle] {
        let mut m = Machine::new();
        m.size = Vec2::new(1600.0, 1000.0);
        let mut h = m.editor();
        let recipe = h.state().start_recipe(kind);
        h.state_mut().start_map(recipe);
        set_up(&mut h);
        until_committed(&mut h);
        let tabs: Vec<String> =
            h.get_all_by_role(Role::Tab).filter_map(|n| n.accesskit_node().label()).filter_map(|l| l.split(',').next().map(str::to_owned)).collect();
        for layer in tabs {
            tab(&mut h, &layer);
            let tools: Vec<String> = h.query_all_by(|n| n.label().is_some_and(|l| l.ends_with(", tool"))).filter_map(|n| n.accesskit_node().label()).collect();
            for tool in tools {
                press(&mut h, Modifiers::NONE, Key::V);
                if h.query_by_role(Role::Splitter).is_some() {
                    click(&mut h, "Close");
                }
                if h.query_by_label(&tool).is_none_or(|n| n.accesskit_node().is_disabled()) {
                    continue;
                }
                click(&mut h, &tool);
                let end = h.get_by_role(Role::Canvas).rect().top();
                let choices = h.query_all_by_role(Role::RadioButton).filter(|n| n.rect().bottom() <= end).count();
                if h.query_by_role(Role::Splitter).is_some() || choices == 0 {
                    continue;
                }
                click(&mut h, "Properties ›");
                assert!(!shows(&h, "This tool has no settings yet."), "{tool}");
                asked += 1;
                if tool.starts_with("Room") {
                    assert!(shows(&h, "Into: Floors and Walls"), "the bar names both layers a room goes into");
                    // Chosen on the bar, above, it is in Properties, where it can be chosen too.
                    let timber = |h: &Harness<'_, Editor>| {
                        let all = h.get_all_by_role_and_label(Role::RadioButton, "Timber, walls of");
                        all.map(|n| (n.rect().center(), n.accesskit_node().toggled() == Some(Toggled::True))).collect::<Vec<_>>()
                    };
                    let bar = timber(&h).into_iter().map(|t| t.0).min_by(|a, b| a.y.total_cmp(&b.y)).unwrap();
                    crate::click_at(&mut h, bar);
                    h.run_steps(3);
                    assert_eq!(timber(&h).iter().map(|t| t.1).collect::<Vec<_>>(), [true, true]);
                }
                click(&mut h, "Properties ›");
            }
            press(&mut h, Modifiers::NONE, Key::V);
        }
    }
    assert!(asked > 10, "{asked}");
}

/// The switch at the top of the side panel goes from one half to the other: the panel stays open, the map still and what is selected
/// selected; what is chosen in Layers is what Properties is about. By keyboard the arrows do it, and stay on the switch. Search finds both.
#[test]
fn the_side_panels_switch_keeps_the_panel_the_map_and_the_selection() {
    let m = Machine::new();
    let mut h = m.editor();
    row(&mut h);
    let hill = put(&mut h, "terrain.hill", 0.0, 120.0);
    h.state_mut().run("object.rename", json!({ "id": hill.raw(), "name": "Barrow" }));
    until_committed(&mut h);
    until_index(&mut h);
    click_map(&mut h, [20.0, -10.0], Modifiers::NONE);
    let first = selected(&h);
    assert_eq!(first.len(), 1, "{}", said(&h));
    click(&mut h, "Properties ›");
    let before = (canvas_rect(&h), h.state().screen_of([0.0, 0.0]));
    let same = |h: &Harness<'_, Editor>| (canvas_rect(h), h.state().screen_of([0.0, 0.0])) == before;
    choose(&mut h, "Layers, side panel");
    assert!(same(&h) && selected(&h) == first && h.query_by_role(Role::Tree).is_some(), "{}", said(&h));
    let named = |h: &Harness<'_, Editor>| h.query_by_role_and_label(Role::TextInput, "Name").and_then(|n| n.value());
    let item = |h: &Harness<'_, Editor>, name: &str| -> Option<egui::Rect> {
        h.query_all_by_role(Role::TreeItem).find(|n| n.accesskit_node().label().is_some_and(|l| l.starts_with(name))).map(|n| n.rect())
    };
    if item(&h, "Barrow").is_none() {
        // Its layer's row opened.
        h.query_all_by_role(Role::TreeItem).find(|n| n.accesskit_node().label().is_some_and(|l| l.starts_with("Terrain, main"))).unwrap().focus();
        h.run_steps(2);
        press(&mut h, Modifiers::NONE, Key::ArrowDown);
        press(&mut h, Modifiers::NONE, Key::ArrowRight);
    }
    let barrow = item(&h, "Barrow").expect("the hill's row").center();
    click_at(&mut h, barrow);
    h.run_steps(3);
    assert_eq!(selected(&h), [hill], "{}", said(&h));
    choose(&mut h, "Properties, side panel");
    assert_eq!(named(&h).as_deref(), Some("Barrow"));
    assert!(same(&h));
    h.get_by_role_and_label(Role::RadioButton, "Properties, side panel").focus();
    h.run_steps(2);
    for (key, half) in [(Key::ArrowRight, "Layers, side panel"), (Key::ArrowLeft, "Properties, side panel")] {
        press(&mut h, Modifiers::NONE, key);
        h.run_steps(2);
        assert_eq!(focused_label(&h).as_deref(), Some(half));
        assert_eq!(h.get_by_role_and_label(Role::RadioButton, half).accesskit_node().toggled(), Some(Toggled::True));
        assert!(same(&h));
    }
    click(&mut h, "Close");
    press(&mut h, CMD, Key::K);
    h.event(Event::Text("all layers".into()));
    h.run_steps(3);
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(3);
    assert!(h.query_by_role(Role::Tree).is_some(), "{}", said(&h));
}

/// What an object is goes by one word in the panel, in Layers and in what selects all like it.
#[test]
fn a_thing_goes_by_one_word_wherever_it_is_spoken_of() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    for (tool, params) in [
        ("route.draw", json!({ "class": "sea_route", "curve": "straight", "steps": [[-400, 0], [400, 0]] })),
        ("route.draw", json!({ "class": "trail", "curve": "straight", "steps": [[-400, 200], [400, 200]] })),
        ("label.add", json!({ "text": "Popehaven", "style": "names.default", "anchor": { "point": [0, 400] } })),
    ] {
        h.state_mut().run(tool, params);
        until_committed(&mut h);
    }
    h.state_mut().run("land.outline", json!({ "sketch": [[200, -460], [320, -460], [320, -340], [200, -340]], "lake": true, "seed": 1 }));
    until_committed(&mut h);
    until_index(&mut h);
    for (at, word, layer, all) in [
        ([0.0, 0.0], "sea route", "Places", "Select all sea routes"),
        ([0.0, 200.0], "trail", "Places", "Select all trails"),
        ([260.0, -400.0], "lake", "Water", "Select all lakes"),
        ([0.0, 400.0], "name", "Names", "Select all names in the style"),
    ] {
        crate::to_canvas(&mut h);
        click_map(&mut h, at, Modifiers::NONE);
        until_index(&mut h);
        click(&mut h, "Properties ›");
        h.run_steps(3);
        assert!(h.query_all_by(|n| n.value().is_some_and(|v| v.starts_with(&format!("{word} · ")))).next().is_some(), "Properties: {word}");
        assert!(h.query_all_by_label_contains(all).next().is_some(), "{all}");
        click(&mut h, "Layers ›");
        h.run_steps(3);
        // The layers opened down to what is in them.
        for part in [", main layer", ", layer, "] {
            let row = h.query_all_by_role(Role::TreeItem).find(|n| n.accesskit_node().label().is_some_and(|l| l.starts_with(&format!("{layer}{part}"))));
            if let Some(row) = row.filter(|r| r.accesskit_node().data().is_expanded() != Some(true)) {
                row.click();
                h.run_steps(2);
                press(&mut h, Modifiers::NONE, Key::ArrowRight);
                h.run_steps(2);
            }
        }
        let rows: Vec<String> = h.query_all_by_role(Role::TreeItem).filter_map(|n| n.accesskit_node().label()).map(|l| l.to_lowercase()).collect();
        assert!(rows.iter().any(|r| r.contains(&format!(", {word}")) || r.starts_with(&format!("{word}, "))), "Layers: {word}: {rows:?}");
    }
}
