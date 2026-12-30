//! The Paper sheet's Wear (D239, mockup 07): each drawn setting a slider and a typed percent, held
//! while they move and sent as one `paper.adjust` step at the release, said in the live region.

use egui::{Event, Key, Modifiers, PointerButton, Pos2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use fantasymapcraft_ui_egui::Editor;

use crate::{Machine, new_world, press, said, tab, tab_to, until_committed};

fn age(h: &Harness<'_, Editor>) -> f64 {
    h.state().session().map().unwrap().paper().unwrap().params.age
}

fn steps(h: &Harness<'_, Editor>) -> usize {
    h.state().session().history().undo_steps().count()
}

fn value_of(h: &Harness<'_, Editor>, label: &str) -> f64 {
    h.query_all_by_label(label).find_map(|n| n.accesskit_node().numeric_value()).unwrap_or_else(|| panic!("{label} has no value"))
}

/// A drag of Age sends nothing while held and one step at the release; the typed percent shows the
/// same and, typed by keyboard, is one more step; undo takes each back; the other settings stay.
#[test]
fn a_wear_slider_sends_one_step() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Paper");
    h.get_by_label_contains("Set paper, tool").click();
    h.run_steps(2);
    let start = age(&h);
    let tint = h.state().session().map().unwrap().paper().unwrap().params.tint;
    let agree = |h: &Harness<'_, Editor>| {
        let now = (age(h) * 100.0).round();
        for control in ["Age of the paper", "Age of the paper in percent"] {
            assert_eq!(value_of(h, control), now, "{control} shows the paper's age");
        }
    };
    agree(&h);

    // A drag towards the right end of the slider.
    let before = steps(&h);
    let rail = h.get_by_label("Age of the paper").rect();
    let (from, to) = (Pos2::new(rail.left() + 2.0, rail.center().y), Pos2::new(rail.right() - 2.0, rail.center().y));
    h.event(Event::PointerMoved(from));
    h.step();
    h.event(Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    for k in 1..=6 {
        h.event(Event::PointerMoved(from + (to - from) * (k as f32 / 6.0)));
        h.step();
        assert!(h.state().pending().is_empty() && age(&h) == start, "nothing is sent while the slider is held");
    }
    h.event(Event::PointerButton { pos: to, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.run_steps(2);
    until_committed(&mut h);
    let dragged = age(&h);
    assert!(dragged > start, "the paper is older: {}", said(&h));
    assert_eq!(steps(&h), before + 1, "one undo step");
    assert!(said(&h).starts_with("Paper age at "), "{}", said(&h));
    agree(&h);

    // The typed percent, by keyboard.
    tab_to(&mut h, "Age of the paper in percent");
    h.event(Event::Text("10".into()));
    h.run_steps(2);
    assert_eq!(age(&h), dragged, "nothing is sent while typing");
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert!((age(&h) - 0.1).abs() < 1e-9, "the paper takes what was typed: {}", said(&h));
    assert_eq!(steps(&h), before + 2, "one more step");
    agree(&h);
    assert_eq!(h.state().session().map().unwrap().paper().unwrap().params.tint, tint, "the other settings stay");
    h.state_mut().undo();
    until_committed(&mut h);
    assert_eq!(age(&h), dragged, "one undo takes the typed percent back");
    agree(&h);
}

/// A held Wear slider belongs to the sheet and the paper it showed: held while Ctrl H puts History
/// in the sheet's place, or while another paper is chosen, it is never sent later.
#[test]
fn a_held_wear_value_is_never_sent_later() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Paper");
    h.get_by_label_contains("Set paper, tool").click();
    h.run_steps(2);
    let start = age(&h);
    let before = steps(&h);
    let hold = |h: &mut Harness<'_, Editor>| {
        let rail = h.get_by_label("Age of the paper").rect();
        let from = Pos2::new(rail.left() + 2.0, rail.center().y);
        h.event(Event::PointerMoved(from));
        h.step();
        h.event(Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
        h.step();
        for k in 1..=4 {
            h.event(Event::PointerMoved(from + egui::vec2(rail.width() * 0.2 * k as f32, 0.0)));
            h.step();
        }
    };
    let release = |h: &mut Harness<'_, Editor>| {
        let pos = h.ctx.pointer_latest_pos().unwrap_or_default();
        h.event(Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
        h.run_steps(3);
        until_committed(h);
    };

    // History takes the sheet's place while the slider is held; the Paper sheet comes back.
    hold(&mut h);
    press(&mut h, Modifiers::COMMAND, Key::H);
    release(&mut h);
    h.get_by_label_contains("Set paper, tool").click();
    h.run_steps(3);
    until_committed(&mut h);
    assert_eq!((age(&h), steps(&h)), (start, before), "nothing was sent: {}", said(&h));
    assert_eq!(value_of(&h, "Age of the paper"), (start * 100.0).round(), "the slider shows the paper's own age");

    // Another paper chosen while the slider is held: its age is its own.
    hold(&mut h);
    h.state_mut().set_paper("plain");
    until_committed(&mut h);
    let plain = age(&h);
    release(&mut h);
    h.run_steps(3);
    until_committed(&mut h);
    assert_eq!((age(&h), steps(&h)), (plain, before + 1), "only the paper change is a step: {}", said(&h));
}

/// Review of #761: Up held on the typed percent makes no step per repeat, nor at its release;
/// text typed for one paper and not yet entered is dropped when another paper is chosen.
#[test]
fn the_typed_percent_holds_its_arrow_keys_and_its_text_stays_with_its_paper() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Paper");
    h.get_by_label_contains("Set paper, tool").click();
    h.run_steps(2);
    let start = age(&h);
    let before = steps(&h);
    tab_to(&mut h, "Age of the paper in percent");
    let up = |pressed: bool, repeat: bool| Event::Key { key: Key::ArrowUp, physical_key: None, pressed, repeat, modifiers: Modifiers::NONE };
    h.event(up(true, false));
    h.step();
    for _ in 0..4 {
        h.event(up(true, true));
        h.step();
        assert!(h.state().pending().is_empty() && age(&h) == start, "nothing is sent while the key is held");
    }
    h.event(up(false, false));
    h.run_steps(2);
    until_committed(&mut h);
    assert!(steps(&h) <= before + 1, "at most one step for the held key: {}", said(&h));
    let before = steps(&h);

    // Text typed but not entered, then another sheet of the same preset, so the same percent
    // shows: Enter sends nothing to it.
    let sheet = |h: &Harness<'_, Editor>| h.state().session().map().unwrap().paper().unwrap().id;
    let (first, preset) = (sheet(&h), h.state().session().map().unwrap().paper().unwrap().preset.id.as_str().to_owned());
    h.event(Event::Text("9".into()));
    h.run_steps(2);
    h.state_mut().set_paper(&preset);
    until_committed(&mut h);
    assert_ne!(sheet(&h), first, "another sheet");
    let plain = age(&h);
    assert_eq!(plain, start, "showing the same percent");
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(2);
    until_committed(&mut h);
    assert_eq!((age(&h), steps(&h)), (plain, before + 1), "only the paper change is a step: {}", said(&h));
}

/// D239 AP5b: the marks' rows send what `paper.adjust` takes: a fold count as whole fold lines and
/// a stains percent as a share, each one step, said, and shown back by both of its controls.
#[test]
fn a_fold_count_and_a_stains_percent_are_sent_as_the_paper_takes_them() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Paper");
    h.get_by_label_contains("Set paper, tool").click();
    h.run_steps(2);
    let params = |h: &Harness<'_, Editor>| h.state().session().map().unwrap().paper().unwrap().params.clone();
    let before = steps(&h);
    let (folds, stains) = (params(&h).folds, params(&h).stains);
    assert!(folds.cols != 3 && stains != 0.4, "the test sets other values: {folds:?}, {stains}");

    tab_to(&mut h, "Folds across the paper as a number");
    h.event(Event::Key { key: Key::A, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::COMMAND });
    h.event(Event::Text("3".into()));
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert_eq!(params(&h).folds.cols, 3, "three fold lines across: {}", said(&h));
    assert_eq!(params(&h).folds.rows, folds.rows, "the folds down stay");
    assert_eq!(said(&h), "Folds across the paper: 3.");
    for control in ["Folds across the paper", "Folds across the paper as a number"] {
        assert_eq!(value_of(&h, control), 3.0, "{control} shows the folds");
    }

    tab_to(&mut h, "Stains on the paper: tide marks and cup rings in percent");
    h.event(Event::Key { key: Key::A, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::COMMAND });
    h.event(Event::Text("40".into()));
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert!((params(&h).stains - 0.4).abs() < 1e-9, "the stains take the share typed: {}", said(&h));
    assert_eq!(said(&h), "Paper stains at 40 %.");
    assert_eq!(steps(&h), before + 2, "one step each");
    assert_eq!(value_of(&h, "Stains on the paper: tide marks and cup rings"), 40.0);
}

/// D240: the Marks row hides the paper's marks and puts them over the map by keyboard, each one
/// `paper.place_marks` step, said; the row shows what the map holds after undo.
#[test]
fn the_marks_row_hides_and_places_the_papers_marks() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Paper");
    h.get_by_label_contains("Set paper, tool").click();
    h.run_steps(2);
    let marks = |h: &Harness<'_, Editor>| {
        let m = h.state().session().map().unwrap().settings().paper_marks.unwrap_or(fantasymapcraft_doc::PaperMarks::DEFAULT);
        (m.over_all, m.visible)
    };
    let checked = |h: &Harness<'_, Editor>, label: &str| h.get_by_label(label).accesskit_node().toggled().map(|t| t == egui::accesskit::Toggled::True);
    assert_eq!(marks(&h), (false, true), "a new map's marks are shown, under the map");
    assert_eq!(checked(&h, "Show the paper's marks"), Some(true));
    let before = steps(&h);

    tab_to(&mut h, "Show the paper's marks");
    press(&mut h, Modifiers::NONE, Key::Space);
    until_committed(&mut h);
    assert_eq!(marks(&h), (false, false), "hidden: {}", said(&h));
    assert_eq!(said(&h), "Paper marks hidden.");
    tab_to(&mut h, "Under the map, marks");
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    until_committed(&mut h);
    assert_eq!(marks(&h), (true, false), "over the map: {}", said(&h));
    assert_eq!(said(&h), "Paper marks over the map.");
    assert_eq!(steps(&h), before + 2, "one step each");
    assert_eq!(checked(&h, "Over the map, marks"), Some(true));

    h.state_mut().undo();
    until_committed(&mut h);
    h.run_steps(2);
    assert_eq!(marks(&h), (false, false));
    assert_eq!((checked(&h, "Under the map, marks"), checked(&h, "Over the map, marks")), (Some(true), Some(false)), "the row shows the map's place");
}

/// D239 RP3b: the Roll rows by keyboard: an edge's box rolls the sheet, the roll's shape is typed
/// (turns as a number, a taper below zero, one end's flare), and the last box lays it flat, each
/// one `paper.roll` step, said; the shape's rows show only while the sheet rolls; undo rolls it
/// back.
#[test]
fn the_roll_rows_roll_an_edge_shape_the_roll_and_lay_it_flat() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Paper");
    h.get_by_label_contains("Set paper, tool").click();
    h.run_steps(2);
    let roll = |h: &Harness<'_, Editor>| h.state().session().map().unwrap().paper().unwrap().surface.clone();
    assert!(roll(&h).is_none(), "a new map's sheet lies flat");
    assert_eq!(h.query_all_by_label("Turns of the roll").count(), 0, "no shape to set on a flat sheet");
    let before = steps(&h);
    let typed = |h: &mut Harness<'_, Editor>, control: &str, text: &str| {
        tab_to(h, control);
        h.event(Event::Key { key: Key::A, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::COMMAND });
        h.event(Event::Text(text.into()));
        h.run_steps(2);
        press(h, Modifiers::NONE, Key::Enter);
        until_committed(h);
    };

    tab_to(&mut h, "Roll the top edge");
    press(&mut h, Modifiers::NONE, Key::Space);
    until_committed(&mut h);
    let rolled = roll(&h).expect("the top edge rolls");
    assert!(said(&h).contains("show the sheet flat"), "where the roll is not drawn is said: {}", said(&h));
    assert!(rolled.edges.top && !rolled.edges.bottom, "{:?}", rolled.edges);
    assert!(said(&h).starts_with("The top edge rolls."), "{}", said(&h));

    typed(&mut h, "Turns of the roll as a number", "1,4");
    assert!((roll(&h).unwrap().turns - 1.4).abs() < 1e-9, "the roll takes the turns typed: {}", said(&h));
    assert!(said(&h).starts_with("Roll turns at 1.4."), "{}", said(&h));
    assert_eq!(value_of(&h, "Turns of the roll"), 14.0, "the slider shows the turns, in tenths");
    typed(&mut h, "Taper of the roll toward one end in percent", "-30");
    assert!((roll(&h).unwrap().taper + 0.3).abs() < 1e-9, "a taper below zero: {}", said(&h));
    assert!(said(&h).starts_with("Roll taper at -30 %."), "{}", said(&h));
    typed(&mut h, "Flare at the last end of the roll in percent", "50");
    let shaped = roll(&h).unwrap();
    assert_eq!(shaped.end_flare, [rolled.end_flare[0], 0.5], "only the last end opens");
    assert_eq!((shaped.edges, shaped.looseness), (rolled.edges, rolled.looseness), "what is not set stays");
    assert_eq!(steps(&h), before + 4, "one step each");

    tab_to(&mut h, "Roll the top edge");
    press(&mut h, Modifiers::NONE, Key::Space);
    until_committed(&mut h);
    h.run_steps(2);
    assert!(roll(&h).is_none(), "the sheet lies flat");
    assert_eq!(said(&h), "The paper lies flat.", "and nothing more to say about the roll");
    assert_eq!(h.query_all_by_label("Turns of the roll").count(), 0, "and the shape's rows are gone");
    h.state_mut().undo();
    until_committed(&mut h);
    h.run_steps(2);
    assert_eq!(roll(&h), Some(shaped), "undo rolls it back as it was");
    assert_eq!(value_of(&h, "Turns of the roll"), 14.0);
}

/// Review of #790: a Roll value held while the sheet comes to lie flat is never sent, not when the
/// sheet rolls again; and one end's flare sent keeps the other end exactly as the sheet holds it.
#[test]
fn a_held_roll_value_dies_with_its_roll_and_a_flare_keeps_the_other_end() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Paper");
    h.get_by_label_contains("Set paper, tool").click();
    h.run_steps(2);
    let roll = |h: &Harness<'_, Editor>| h.state().session().map().unwrap().paper().unwrap().surface.clone();
    // Rolled with an end's flare off a whole percent, as an agent may set it.
    h.state_mut().run("paper.roll", serde_json::json!({"edges":["top"],"turns":1.2,"flare":[0.125, 0.0]}));
    until_committed(&mut h);
    h.run_steps(2);

    // Turns held by the pointer while the roll is undone, let go, then rolled again by its box.
    let rail = h.get_by_label("Turns of the roll").rect();
    let from = Pos2::new(rail.left() + 2.0, rail.center().y);
    h.event(Event::PointerMoved(from));
    h.step();
    h.event(Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.step();
    for k in 1..=4 {
        h.event(Event::PointerMoved(from + egui::vec2(rail.width() * 0.2 * k as f32, 0.0)));
        h.step();
    }
    h.state_mut().undo();
    until_committed(&mut h);
    h.run_steps(2);
    assert!(roll(&h).is_none(), "the sheet lies flat");
    let pos = h.ctx.pointer_latest_pos().unwrap_or_default();
    h.event(Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.run_steps(3);
    let before = steps(&h);
    tab_to(&mut h, "Roll the top edge");
    press(&mut h, Modifiers::NONE, Key::Space);
    until_committed(&mut h);
    h.run_steps(4);
    until_committed(&mut h);
    assert_eq!(steps(&h), before + 1, "only the roll is a step: {}", said(&h));
    assert_eq!(roll(&h).unwrap().turns, 1.0, "a new roll's own turns, not the held ones");

    // The last end's flare typed: the first end stays exactly as it was.
    h.state_mut().run("paper.roll", serde_json::json!({"flare":[0.125, 0.0]}));
    until_committed(&mut h);
    h.run_steps(2);
    tab_to(&mut h, "Flare at the last end of the roll in percent");
    h.event(Event::Key { key: Key::A, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::COMMAND });
    h.event(Event::Text("50".into()));
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert_eq!(roll(&h).unwrap().end_flare, [0.125, 0.5], "the first end kept exactly: {}", said(&h));
}

/// A percent typed and not yet entered is taken when another layer is entered, by its tab or its key, as leaving the field takes it;
/// and both what it did and the layer are said.
#[test]
fn a_typed_percent_is_kept_when_another_layer_is_entered() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    for (typed, by_key) in [(10, false), (20, true)] {
        tab(&mut h, "Paper");
        h.get_by_label_contains("Set paper, tool").click();
        h.run_steps(2);
        let before = steps(&h);
        tab_to(&mut h, "Age of the paper in percent");
        h.event(Event::Key { key: Key::A, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::COMMAND });
        h.event(Event::Text(typed.to_string()));
        h.run_steps(2);
        assert_eq!(steps(&h), before, "nothing is sent while typing");
        if by_key {
            press(&mut h, Modifiers::ALT, Key::Num2);
            h.run_steps(3);
        } else {
            tab(&mut h, "Terrain");
        }
        until_committed(&mut h);
        assert_eq!((age(&h) * 100.0).round(), f64::from(typed), "{}", said(&h));
        assert_eq!(steps(&h), before + 1);
        assert!(said(&h).starts_with("Paper age at ") && said(&h).contains(" Entered "), "{}", said(&h));
        assert!(h.query_by_label("Close").is_none(), "the sheet is closed");
    }
}
