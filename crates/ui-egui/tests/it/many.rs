//! Changing many at once: every one like it selected in one go, and a mixed choice whose sizes, colours, widths, banks and
//! bridges go to those that have them, each in one undo step.

use egui::accesskit::Role;
use fantasymapcraft_base::ObjectId;
use fantasymapcraft_doc::{LineShape, Payload};

use super::*;

fn run(h: &mut Harness<'_, Editor>, tool: &str, params: serde_json::Value) -> ObjectId {
    h.state_mut().run(tool, params);
    until_committed(h);
    h.state().session().map().unwrap().max_id().unwrap()
}

fn set(h: &Harness<'_, Editor>) -> BTreeSet<ObjectId> {
    selected(h).into_iter().collect()
}

fn steps(h: &Harness<'_, Editor>) -> usize {
    h.state().session().history().undo_steps().count()
}

/// Selects `ids`, the first by a click and the rest with Shift, each at its point.
fn choose(h: &mut Harness<'_, Editor>, at: &[(ObjectId, [f64; 2])]) {
    for (i, (_, p)) in at.iter().enumerate() {
        click_map(h, *p, if i == 0 { Modifiers::NONE } else { Modifiers::SHIFT });
    }
    assert_eq!(set(h), at.iter().map(|(id, _)| *id).collect(), "{}", said(h));
}

struct Scene {
    peaks: [(ObjectId, [f64; 2]); 2],
    town: (ObjectId, [f64; 2]),
    rivers: [(ObjectId, [f64; 2]); 2],
    roads: [(ObjectId, [f64; 2]); 2],
    trail: (ObjectId, [f64; 2]),
    names: [(ObjectId, [f64; 2]); 2],
    water: ObjectId,
}

fn scene(h: &mut Harness<'_, Editor>) -> Scene {
    new_world(h);
    let land = run(h, "land.fill_polygon", serde_json::json!({"rings": [[[-950, -900], [950, -900], [950, 900], [-950, 900]]]}));
    // The land is not what a click is for here.
    run(h, "object.set_locked", serde_json::json!({ "ids": [land.raw()], "locked": true }));
    let line = |h: &mut Harness<'_, Editor>, tool: &str, class: Option<&str>, y: f64| {
        let mut p = serde_json::json!({ "steps": [[-800, y], [-300, y]] });
        if let Some(class) = class {
            p["class"] = class.into();
            p["curve"] = "straight".into();
        } else {
            p["preset"] = serde_json::json!({ "amplitude": 0, "irregularity": 0, "jaggedness": 0, "taper": -1 });
        }
        (run(h, tool, p), [-550.0, y])
    };
    let rivers = [line(h, "river.draw", None, -600.0), line(h, "river.draw", None, -450.0)];
    let roads = [line(h, "route.draw", Some("road"), -300.0), line(h, "route.draw", Some("road"), -150.0)];
    let trail = line(h, "route.draw", Some("trail"), 0.0);
    let peaks = [[100.0, -500.0], [500.0, -500.0]].map(|p| (place_at(h, p[0], p[1], "Fell"), p));
    let town = (run(h, "symbol.place", serde_json::json!({"slot":"settlement.town","x":100,"y":-100,"core":"world.places"})), [100.0, -100.0]);
    let mut name =
        |text: &str, style: &str, p: [f64; 2]| (run(h, "label.add", serde_json::json!({ "text": text, "style": style, "anchor": { "point": p } })), p);
    let names = [name("Popehaven", "names.default", [200.0, 300.0]), name("Fairhithe", "names.default", [200.0, 550.0])];
    let water = name("Silverrun", "names.water", [-600.0, 400.0]).0;
    until_index(h);
    Scene { peaks, town, rivers, roads, trail, names, water }
}

/// One chosen, `A`, the Edit menu or the button in Properties selects every one like it: the same symbol, a river, a road of the
/// same class, a name in the same style; in one layer alone where that is ticked, and a locked one is left out and named.
#[test]
fn every_one_like_it_is_selected_by_key_menu_and_properties() {
    let m = Machine::new();
    let mut h = m.editor();
    let s = scene(&mut h);
    press(&mut h, Modifiers::NONE, Key::A);
    assert!(set(&h).is_empty() && said(&h).contains("Select an object first"), "{}", said(&h));
    let ids = |of: &[(ObjectId, [f64; 2])]| of.iter().map(|(id, _)| *id).collect::<BTreeSet<_>>();
    for (one, all) in
        [(s.peaks[0], ids(&s.peaks)), (s.rivers[1], ids(&s.rivers)), (s.roads[0], ids(&s.roads)), (s.trail, ids(&[s.trail])), (s.names[1], ids(&s.names))]
    {
        choose(&mut h, &[one]);
        press(&mut h, Modifiers::NONE, Key::A);
        assert_eq!(set(&h), all, "{}", said(&h));
        assert!(said(&h).contains(&all.len().to_string()), "{}", said(&h));
    }
    choose(&mut h, &[s.peaks[1]]);
    click(&mut h, "Edit");
    assert!(shows(&h, "Select all in Terrain"));
    click(&mut h, "Select all mountains");
    assert_eq!(set(&h), ids(&s.peaks), "from the menu: {}", said(&h));
    // Of each kind chosen.
    choose(&mut h, &[s.names[0], s.rivers[0]]);
    click(&mut h, "Properties ›");
    click(&mut h, "Select all of these kinds");
    assert_eq!(set(&h), ids(&s.names).union(&ids(&s.rivers)).copied().collect(), "from Properties: {}", said(&h));

    run(&mut h, "object.set_locked", serde_json::json!({ "ids": [s.peaks[1].0.raw()], "locked": true }));
    until_index(&mut h);
    choose(&mut h, &[s.peaks[0]]);
    press(&mut h, Modifiers::NONE, Key::A);
    assert_eq!(set(&h), ids(&s.peaks[..1]));
    assert!(said(&h).contains("locked"), "{}", said(&h));
}

/// Edit, Select none and its key let go of all that is selected, in every layer, and edit nothing; with nothing selected the entry
/// cannot be chosen, and the key says so.
#[test]
fn select_none_lets_go_of_everything() {
    let m = Machine::new();
    let mut h = m.editor();
    let s = scene(&mut h);
    let map = h.state().session().map().unwrap().semantic_hash();
    let entry = |h: &Harness<'_, Editor>| h.get_by_label("Select none").accesskit_node().is_disabled();
    click(&mut h, "Edit");
    assert!(entry(&h), "nothing is selected");
    press(&mut h, Modifiers::NONE, Key::Escape);
    press(&mut h, Modifiers::SHIFT, Key::A);
    assert_eq!(said(&h), "Nothing is selected.");
    choose(&mut h, &[s.peaks[0], s.rivers[0], s.names[0]]);
    assert_eq!(set(&h).len(), 3);
    click(&mut h, "Edit");
    assert!(!entry(&h));
    click(&mut h, "Select none");
    assert!(set(&h).is_empty() && said(&h) == "Selection cleared.", "{}", said(&h));
    choose(&mut h, &[s.peaks[0], s.peaks[1]]);
    press(&mut h, Modifiers::SHIFT, Key::A);
    assert!(set(&h).is_empty(), "{}", said(&h));
    assert!(h.state().session().map().unwrap().semantic_hash() == map && h.state().session().pending().next().is_none());
}

/// A mixed choice is given a size and colours: they go to the symbols and names, and to what has colours, and say to how many.
#[test]
fn a_mixed_choices_size_goes_to_those_that_have_one() {
    let m = Machine::new();
    let mut h = m.editor();
    let s = scene(&mut h);
    choose(&mut h, &[s.peaks[0], s.names[0], s.rivers[0]]);
    click(&mut h, "Properties ›");
    // Each section says for how many it is, in its heading and as a group, folded or not.
    for (group, words) in [
        ("Names", "For 1 of the 3 selected: names."),
        ("Rivers", "For 1 of the 3 selected: rivers."),
        ("Colours", "For 2 of the 3 selected: symbols, roads and rivers."),
        ("Size of each", "For 2 of the 3 selected: symbols and names."),
    ] {
        let node = h.get_by_role_and_label(Role::Group, group);
        assert_eq!(node.accesskit_node().description().as_deref(), Some(words), "{group}");
        let heading = h.get_by_role_and_label(Role::Button, group);
        assert_eq!(heading.accesskit_node().description().as_deref(), Some(words), "{group}");
    }
    // A colour says what it is on; the head has each kind and how many layers, told which; and Delete how many.
    for text in ["1 symbol", "1 river", "Delete 3"] {
        assert!(shows(&h, text), "{text}");
    }
    let colour = h.get_by_role_and_label(Role::TextInput, "Water").accesskit_node().description().unwrap_or_default();
    assert!(colour.starts_with("on 1 river, from the look"), "{colour}");
    let about = h.get_by_label_contains("in 3 layers").accesskit_node();
    let (kinds, layers) = (about.value().unwrap_or_default(), about.description().unwrap_or_default());
    assert!(["1 mountain", "1 river", "1 name"].iter().all(|k| kinds.contains(k)), "{kinds}");
    assert!(["1 mountain · Terrain", "1 river · Water", "1 name · Names"].iter().all(|k| layers.contains(k)), "{layers}");
    let sizes = |h: &Harness<'_, Editor>| {
        let map = h.state().session().map().unwrap();
        let of = |id: ObjectId| match map.object(id).unwrap().payload() {
            Payload::Instance { xform, .. } => f64::from(xform.scale) / f64::from(fantasymapcraft_doc::object::SCALE_ONE),
            Payload::Label(l) => l.overrides.size_scale.unwrap_or(1.0),
            _ => 0.0,
        };
        [of(s.peaks[0].0), of(s.names[0].0)]
    };
    assert_eq!(sizes(&h), [1.0, 1.0]);
    let before = steps(&h);
    h.get_by_role_and_label(Role::SpinButton, "Resize each by").focus();
    h.run_steps(2);
    press(&mut h, CMD, Key::A);
    h.event(Event::Text("200".into()));
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert_eq!(sizes(&h), [2.0, 2.0], "{}", said(&h));
    assert_eq!(steps(&h), before + 1);
    assert!(said(&h).contains('2'), "{}", said(&h));
}

/// Several rivers and roads get one width, one width all along, banks and bridges together, each in one undo step; where they
/// differ the heading says so and no choice is marked, and what one of them has not goes to the others.
#[test]
fn several_rivers_and_roads_are_changed_together() {
    let mut m = Machine::new();
    m.size = egui::Vec2::new(1200.0, 1400.0);
    let mut h = m.editor();
    let s = scene(&mut h);
    run(&mut h, "river.edit", serde_json::json!({ "id": s.rivers[0].0.raw(), "preset": { "mouth_width": 30, "taper": 0.6, "bank": 1.5 } }));
    run(&mut h, "route.edit", serde_json::json!({ "id": s.roads[0].0.raw(), "bridges": [{ "size": 3 }] }));
    until_index(&mut h);
    let all = [s.rivers[0], s.rivers[1], s.roads[0], s.roads[1]];
    choose(&mut h, &all);
    click(&mut h, "Properties ›");
    for noun in ["width of the banks", "bridges"] {
        let of = format!(", {noun}");
        let marked = |n: &egui_kittest::Node<'_>| n.accesskit_node().toggled() == Some(egui::accesskit::Toggled::True);
        let choices: Vec<_> = h.query_all_by_role(Role::RadioButton).filter(|n| n.accesskit_node().label().is_some_and(|l| l.ends_with(&of))).collect();
        assert!(choices.len() > 2 && !choices.iter().any(marked), "{noun}: none is marked");
    }
    assert!(shows(&h, "Width: mixed") && shows(&h, "Banks: mixed") && shows(&h, "Bridges: mixed"));
    let shape = |h: &Harness<'_, Editor>, id: ObjectId| match h.state().session().map().unwrap().object(id).unwrap().payload() {
        Payload::Line(l) => l.clone(),
        _ => panic!("not a line"),
    };
    let presets = |h: &Harness<'_, Editor>| {
        s.rivers.map(|(id, _)| match shape(h, id).shape {
            LineShape::River { preset, .. } => preset,
            LineShape::Route { .. } => panic!("not a river"),
        })
    };
    let bridges = |h: &Harness<'_, Editor>| s.roads.map(|(id, _)| shape(h, id).bridges.and_then(|b| b.size).unwrap_or(1.0));

    let before = steps(&h);
    click(&mut h, "Wide, width of the banks");
    until_committed(&mut h);
    let [a, b] = presets(&h);
    assert!(a.bank_mu == b.bank_mu && a.bank_mu.is_some(), "{}", said(&h));
    assert!(said(&h).contains("2 rivers"), "{}", said(&h));
    click(&mut h, "Larger, bridges");
    until_committed(&mut h);
    assert_eq!(bridges(&h), [2.0, 2.0], "{}", said(&h));
    click(&mut h, "One width all along");
    until_committed(&mut h);
    let [a, b] = presets(&h);
    assert_eq!((a.taper, b.taper), (-1.0, -1.0), "one of the two was not: a click makes both so: {}", said(&h));
    assert_eq!(steps(&h), before + 3, "a step each");

    // The width by the arrow keys, from among theirs: each in percent of what is usual for its kind.
    h.get_by_role_and_label(Role::Slider, "Width").focus();
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    until_committed(&mut h);
    let [a, b] = presets(&h);
    assert_eq!(a.mouth_width_mu, b.mouth_width_mu, "{}", said(&h));
    assert_eq!(steps(&h), before + 4);
    assert!(said(&h).contains("2 rivers and 2 roads"), "{}", said(&h));
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_ne!(presets(&h)[0].mouth_width_mu, presets(&h)[1].mouth_width_mu, "one Undo puts all of them back");
    assert_eq!(steps(&h), before + 3);
    let _ = (s.town, s.water);
}

/// More than one call takes: a wood of over a thousand trees is made smaller as one, and one Undo brings it back.
#[test]
fn more_than_a_thousand_are_changed_and_undone_as_one() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    run(
        &mut h,
        "scatter.fill",
        serde_json::json!({ "polygon": [[[-900, -900], [900, -900], [900, 900], [-900, 900]]], "mix": [{ "slot": "tree.conifer" }], "spacing": 0.8,
            "keep_on_land": false, "avoid": [], "bound": [], "seed": 2 }),
    );
    // The tree nearest the middle: near its edge the sheet may be torn away over a tree, at another place on each map.
    let trees = h.state().session().map().unwrap().objects().iter().filter_map(|o| match o.payload() {
        Payload::Instance { xform, .. } => Some(xform.point().to_mu()),
        _ => None,
    });
    let off = |(x, y): &(fantasymapcraft_base::Mu, fantasymapcraft_base::Mu)| x.0 * x.0 + y.0 * y.0;
    let (x, y) = trees.min_by(|a, b| off(a).total_cmp(&off(b))).unwrap();
    until_index(&mut h);
    click_map(&mut h, [x.0, y.0 - 15.0], Modifiers::NONE);
    until_index(&mut h);
    assert_eq!(set(&h).len(), 1, "a tree is selected: {}", said(&h));
    press(&mut h, Modifiers::NONE, Key::A);
    let n = set(&h).len();
    assert!(n > fantasymapcraft_tools::object::MAX_IDS, "{n}: {}", said(&h));
    let hash = |h: &Harness<'_, Editor>| h.state().session().map().unwrap().semantic_hash();
    let before = hash(&h);
    click(&mut h, "Properties ›");
    h.get_by_role_and_label(Role::SpinButton, "Resize each by").focus();
    h.run_steps(2);
    press(&mut h, CMD, Key::A);
    h.event(Event::Text("50".into()));
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    let small = |h: &Harness<'_, Editor>| {
        let map = h.state().session().map().unwrap();
        let half = |o: &fantasymapcraft_doc::Object| matches!(o.payload(), Payload::Instance { xform, .. } if xform.scale * 2 == fantasymapcraft_doc::object::SCALE_ONE);
        map.objects().iter().filter(|o| half(o)).count()
    };
    assert_eq!(small(&h), n, "{}", said(&h));
    press(&mut h, CMD, Key::Z);
    until_committed(&mut h);
    assert_eq!((small(&h), hash(&h)), (0, before), "{}", said(&h));
}
