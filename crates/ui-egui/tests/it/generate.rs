//! The Generate tool (R5 V8d, E7.4): land proposed on the map, kept as it was shown in one undo
//! step, or discarded with nothing changed.
use super::*;
use egui::accesskit::Role;
use serde_json::json;

pub(crate) fn undos(h: &mut Harness<'_, Editor>) -> usize {
    until_committed(h);
    h.state().session().history().undo_steps().count()
}

fn hash(h: &Harness<'_, Editor>) -> fantasymapcraft_doc::SemanticHash {
    h.state().session().map().unwrap().semantic_hash()
}

/// Steps until the land the settings make is on the canvas; its digests.
pub(crate) fn proposed(h: &mut Harness<'_, Editor>) -> Vec<String> {
    let clock = fantasymapcraft_platform::SystemClock::new();
    let start = fantasymapcraft_base::Clock::now(&clock);
    loop {
        h.step();
        if let Some(land) = h.state().proposed_land()
            && h.state().candidate_drawn()
        {
            return land;
        }
        assert!(fantasymapcraft_base::Clock::now(&clock).saturating_sub(start) < DRAWN_WITHIN, "{:?}", said(h));
        std::thread::yield_now();
    }
}

/// The context bar's Try another (the sheet has one beside the seed too).
fn try_another(h: &mut Harness<'_, Editor>) {
    h.get_all_by_label("Try another").next().unwrap().click();
    h.run_steps(2);
}

#[test]
fn generated_land_is_shown_before_enter_keeps_exactly_it_in_one_step() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    until_committed(&mut h);
    let (before, steps) = (h.state().stored_land(), undos(&mut h));
    to_canvas(&mut h);
    press(&mut h, Modifiers::NONE, Key::G);
    let shown = proposed(&mut h);
    assert!(!shown.is_empty() && said(&h).contains("landmass"), "{}", said(&h));
    assert_eq!((h.state().stored_land(), undos(&mut h)), (before.clone(), steps), "nothing is kept yet");

    // A setting keeps the seed and changes the land; Try another changes the seed.
    let seed = |h: &Harness<'_, Editor>| h.get_by_role_and_label(Role::TextInput, "Seed").value().unwrap();
    let first = seed(&h);
    let share = h.get_by_role_and_label(Role::Slider, "Land share");
    share.focus();
    h.step();
    for _ in 0..5 {
        press(&mut h, Modifiers::NONE, Key::ArrowRight);
    }
    let wider = proposed(&mut h);
    assert!(wider != shown && seed(&h) == first);
    try_another(&mut h);
    let other = proposed(&mut h);
    assert!(other != wider && seed(&h) != first);

    to_canvas(&mut h);
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(undos(&mut h), steps + 1);
    assert_eq!(h.state().stored_land(), other, "what was shown is what was kept");
    assert!(h.state().proposed_land().is_none(), "the tool is put away");
    h.state_mut().undo();
    until_committed(&mut h);
    assert_eq!(h.state().stored_land(), before);
}

#[test]
fn discarded_land_leaves_the_map_as_it_was() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    let (steps, before) = (undos(&mut h), hash(&h));
    for escape in [true, false] {
        click(&mut h, "Generate, tool");
        proposed(&mut h);
        if escape {
            to_canvas(&mut h);
            press(&mut h, Modifiers::NONE, Key::Escape);
        } else {
            // Another tool taken puts it away too.
            press(&mut h, Modifiers::NONE, Key::B);
        }
        h.run_steps(2);
        assert!(!h.state().candidate_drawn() && h.state().proposed_land().is_none());
        assert_eq!((hash(&h), undos(&mut h)), (before, steps));
    }
}

/// Settled land cannot be replaced: the tool says so where it offered to, and that the new land is added.
#[test]
fn settled_land_is_said_to_stay_when_land_is_generated_again() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("world.generate", json!({"seed": 5, "detail": 2}));
    until_committed(&mut h);
    to_canvas(&mut h);
    press(&mut h, Modifiers::NONE, Key::G);
    proposed(&mut h);
    assert!(h.query_by_label("Replace the generated land").is_some() && h.query_by_label_contains("was settled").is_none());
    let land =
        |map: &fantasymapcraft_doc::Map| map.layer(fantasymapcraft_doc::CoreKind::WorldLand).unwrap().nodes.iter().find_map(|n| n.objects().first().copied());
    let land = land(h.state().session().map().unwrap()).unwrap().raw();
    h.state_mut().run("painted.settle", json!({"object": land, "keep_latest": 0}));
    until_committed(&mut h);
    let stored = h.state().stored_land();
    let added = proposed(&mut h);
    assert!(h.query_by_label("Replace the generated land").is_none() && h.query_by_label_contains("was settled").is_some());
    assert!(added.len() == 2 && added.contains(&stored[0]), "{added:?}");
}

/// Generating again: the new land takes the generated land's place and what was painted stays, or,
/// asked for, is added; the map shows which before it is kept, and only what it shows is kept.
#[test]
fn generating_again_shows_and_keeps_the_land_that_was_painted() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("world.generate", json!({"seed": 5, "detail": 2}));
    h.state_mut().run("land.fill_polygon", json!({"rings": [[[-40, -40], [40, -40], [40, 40], [-40, 40]]]}));
    until_committed(&mut h);
    let [generated, painted] = &h.state().stored_land()[..] else { panic!("two lands") };
    let (generated, painted) = (generated.clone(), painted.clone());
    to_canvas(&mut h);
    press(&mut h, Modifiers::NONE, Key::G);
    let replaced = proposed(&mut h);
    assert!(replaced.len() == 2 && replaced.contains(&painted) && !replaced.contains(&generated), "{replaced:?}");
    click(&mut h, "Replace the generated land");
    let added = proposed(&mut h);
    assert!(added.len() == 3 && added.contains(&generated) && added.contains(&painted), "{added:?}");

    // The map changes under the tool: the proposal is made again, on the map as it is now.
    h.state_mut().undo();
    until_committed(&mut h);
    let without = proposed(&mut h);
    assert!(without.len() == 2 && !without.contains(&painted), "{without:?}");
    // Enter as the map changes under it waits for the land on the map as it is then, and keeps that: no land is kept that the map did not show.
    let steps = undos(&mut h);
    to_canvas(&mut h);
    h.state_mut().hold_proposals(true);
    h.state_mut().run("world.generate", json!({"seed": 6, "detail": 2, "replace": true}));
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert!(said(&h).contains("as soon as the map shows it"), "{}", said(&h));
    assert_eq!(undos(&mut h), steps + 1, "only the other edit was made");
    let generated = h.state().stored_land().into_iter().find(|l| !without.contains(l)).unwrap();
    h.state_mut().hold_proposals(false);
    let shown = proposed(&mut h);
    assert_eq!(undos(&mut h), steps + 2);
    let kept = h.state().stored_land();
    assert!(kept == shown && kept.len() == 2 && kept.contains(&generated), "{kept:?}");
}

/// The furthest the proposed land lies left, up, right and down, in map units: objects the map does not have yet.
fn new_land_reaches(h: &Harness<'_, Editor>) -> [f64; 4] {
    let (stored, shown) = (h.state().session().map().unwrap(), h.state().proposed_map().unwrap());
    let mut out = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for object in shown.objects().iter().filter(|o| stored.object(o.id()).is_none()) {
        let fantasymapcraft_doc::Payload::Painted { painted, .. } = object.payload() else { continue };
        let Some(b) = painted.outline.to_region().bounds() else { continue };
        let (min, max) = (b.min().to_mu(), b.max().to_mu());
        out = [out[0].min(min.0.0), out[1].min(min.1.0), out[2].max(max.0.0), out[3].max(max.1.0)];
    }
    assert!(out[0] < out[2], "land is added beside what is there");
    out
}

/// Whether the land shown lies in `points`' box, but for the grid's rounding.
fn lies_in(h: &Harness<'_, Editor>, points: &[[f64; 2]]) -> bool {
    let of =
        |axis: usize, most: bool| points.iter().map(|p| p[axis]).fold(if most { f64::MIN } else { f64::MAX }, |a, b| if most { a.max(b) } else { a.min(b) });
    let [x0, y0, x1, y1] = new_land_reaches(h);
    x0 >= of(0, false) - 0.1 && y0 >= of(1, false) - 0.1 && x1 <= of(0, true) + 0.1 && y1 <= of(1, true) + 0.1
}

/// N-W-17: an area drawn from Generate, by keyboard or by a drag, keeps its land inside it, shown before it is kept;
/// Escape while drawing goes back to Generate, and the next time the tool is taken it is for the whole map again.
#[test]
fn land_is_generated_inside_an_area_drawn_from_the_tool() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("world.generate", json!({"seed": 5, "detail": 2}));
    until_committed(&mut h);
    let steps = undos(&mut h);
    to_canvas(&mut h);
    press(&mut h, Modifiers::NONE, Key::G);
    let whole = proposed(&mut h);

    // By keyboard: the choice, then points at the cursor.
    let draw = |h: &mut Harness<'_, Editor>, choice: &str| {
        h.get_by_label(choice).focus();
        h.step();
        press(h, Modifiers::NONE, Key::Space);
        h.run_steps(2);
        assert!(canvas_focused(h) && said(h).contains("Area for land"), "{}", said(h));
    };
    draw(&mut h, "An area you draw");
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert_eq!(proposed(&mut h), whole, "back in Generate, as it was");
    draw(&mut h, "An area you draw");
    let mut points = Vec::new();
    for (key, times) in [(Key::ArrowLeft, 8), (Key::ArrowUp, 8), (Key::ArrowRight, 16), (Key::ArrowDown, 12)] {
        for _ in 0..times {
            press(&mut h, Modifiers::NONE, key);
        }
        press(&mut h, Modifiers::NONE, Key::Space);
        points = h.state().steps_points().to_vec();
    }
    press(&mut h, Modifiers::NONE, Key::Enter);
    proposed(&mut h);
    assert!(lies_in(&h, &points), "{points:?}: {:?}", new_land_reaches(&h));
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(undos(&mut h), steps + 1);

    // Another tool taken while drawing drops the points, and says so.
    press(&mut h, Modifiers::NONE, Key::G);
    proposed(&mut h);
    draw(&mut h, "An area you draw");
    press(&mut h, Modifiers::NONE, Key::Space);
    press(&mut h, Modifiers::NONE, Key::B);
    assert!(said(&h).contains("not finished"), "{}", said(&h));

    // By a drag, on a map with no other land.
    let mut h = m.editor();
    new_world(&mut h);
    click(&mut h, "Generate, tool");
    draw(&mut h, "An area you draw");
    let path = [[-200.0, -100.0], [-20.0, -120.0], [0.0, 60.0], [-120.0, 90.0], [-210.0, 40.0]];
    drag_map(&mut h, &path, Modifiers::NONE);
    proposed(&mut h);
    assert!(lies_in(&h, &path), "{:?}", new_land_reaches(&h));
    to_canvas(&mut h);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    press(&mut h, Modifiers::NONE, Key::G);
    proposed(&mut h);
    assert!(h.get_by_role_and_label(Role::RadioButton, "The whole map").accesskit_node().toggled() == Some(egui::accesskit::Toggled::True));
}

/// A realm selected when the tool is taken is offered, and the land keeps to it.
#[test]
fn land_is_generated_inside_the_selected_realm() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    // A realm shows on land only.
    h.state_mut().run("land.fill_polygon", json!({"rings": [[[-300, -200], [-20, -200], [-20, 200], [-300, 200]]]}));
    let ring = [[-150.0, -100.0], [50.0, -100.0], [50.0, 80.0], [-150.0, 80.0]];
    h.state_mut().run("realm.draw", json!({"name": "Sarn", "colour": "realm_1", "rings": [ring]}));
    until_committed(&mut h);
    press(&mut h, Modifiers::NONE, Key::V);
    until_index(&mut h);
    tab(&mut h, "Realms");
    click_map(&mut h, [-60.0, 0.0], Modifiers::NONE);
    assert_eq!(h.state().selection().len(), 1, "{}", said(&h));
    tab(&mut h, "Land");
    click(&mut h, "Generate, tool");
    proposed(&mut h);
    click(&mut h, "Inside Sarn");
    proposed(&mut h);
    assert!(lies_in(&h, &ring), "{:?}", new_land_reaches(&h));
    assert!(said(&h).contains("of the area"), "{}", said(&h));
}

/// Whether Generate, taken anew, would replace the land there is; `words`: what its panel says of that.
fn replaces(h: &mut Harness<'_, Editor>, words: &str) -> bool {
    tab(h, "Land");
    click(h, "Generate, tool");
    proposed(h);
    let ticked = h.get_by_role_and_label(Role::CheckBox, "Replace the generated land").accesskit_node().toggled() == Some(egui::accesskit::Toggled::True);
    assert!(h.query_by_label_contains(words).is_some(), "{words}");
    to_canvas(h);
    press(h, Modifiers::NONE, Key::Escape);
    h.run_steps(2);
    ticked
}

/// After a map is opened again nobody can tell whether its generated land was changed by hand: it stays unless that is asked for, and why is said;
/// what was known of the map before it says nothing of this one.
#[test]
fn land_of_a_map_opened_again_is_not_replaced_unasked() {
    let m = Machine::new();
    let mut h = m.editor();
    let view = |h: &Harness<'_, Editor>| h.state().session().drawn_view().1;
    new_world(&mut h);
    h.state_mut().run("world.generate", json!({"seed": 5, "detail": 2}));
    until_committed(&mut h);
    let land = h.state().session().map().unwrap().objects().iter().next().unwrap().id().raw();
    h.state_mut().run("object.move", json!({"ids": [land], "offset": [40, 0]}));
    until_committed(&mut h);
    m.answers.push("maps/a.fmap");
    press(&mut h, CMD, Key::S);
    written(&mut h);
    assert!(h.state_mut().request_quit());
    drop(h);

    let mut h = m.editor();
    new_world(&mut h);
    h.state_mut().run("world.generate", json!({"seed": 6, "detail": 2}));
    until_committed(&mut h);
    let label = |h: &mut Harness<'_, Editor>| {
        h.state_mut().run("label.add", json!({"text": "Vale", "style": "names.default", "anchor": {"point": [0, 0]}}));
        until_committed(h);
    };
    (0..6).for_each(|_| label(&mut h));
    assert!(replaces(&mut h, "takes the place of the land generated last"), "nobody changed it");
    let known = view(&h);
    m.answers.push("maps/b.fmap");
    press(&mut h, CMD, Key::S);
    written(&mut h);
    m.answers.push("maps/a.fmap");
    press(&mut h, CMD, Key::O);
    h.run_steps(2);
    let moved = h.state().stored_land();
    while view(&h).0 < known.0 {
        label(&mut h);
    }
    assert_eq!(view(&h), known, "a view of the same number");
    assert!(!replaces(&mut h, "since the map was opened again"));
    click(&mut h, "Generate, tool");
    assert!(moved.iter().all(|land| proposed(&mut h).contains(land)), "what is there stays");
    click(&mut h, "Replace the generated land");
    assert!(!proposed(&mut h).contains(&moved[0]), "it goes when that is asked for");
}
