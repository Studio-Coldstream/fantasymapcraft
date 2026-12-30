//! The "Scale bar and frame" sheet of the Finish tab (R5 EX3), by keyboard and accessible names.
use super::*;
use egui::accesskit::Role;
use fantasymapcraft_doc::{FrameStyle, Map};
use fantasymapcraft_geom::GridRect;
use fantasymapcraft_tools::finish::{frame, scale_bar, title};

/// Opens a new World map's Finish tab and its sheet.
fn open(h: &mut Harness<'_, Editor>) {
    new_world(h);
    tab(h, "Finish");
    click(h, "Scale bar and frame, tool");
    h.run_steps(2);
}

/// The map shown, the edits not written yet with it.
fn map<'a>(h: &'a Harness<'_, Editor>) -> &'a Map {
    h.state().session().view().0.unwrap()
}

/// Types `value` in place of what the field called `label` holds.
fn fill_in(h: &mut Harness<'_, Editor>, label: &str, value: &str) {
    h.get_by_role_and_label(Role::TextInput, label).focus();
    h.run_steps(2);
    press(h, CMD, Key::A);
    h.event(Event::Text(value.into()));
    h.run_steps(2);
}

fn value(h: &Harness<'_, Editor>, label: &str) -> String {
    h.get_by_role_and_label(Role::TextInput, label).value().unwrap_or_default()
}

/// The undo steps once every edit is written.
fn undos(h: &mut Harness<'_, Editor>) -> usize {
    until_committed(h);
    h.state().session().history().undo_steps().count()
}

/// What the map measures comes first; then the bar is added, changed and removed, each one undo
/// step, and its fields follow the map, not what was typed.
#[test]
fn a_scale_bar_is_added_changed_and_removed_once_the_map_says_what_it_measures() {
    let m = Machine::new();
    let mut h = m.editor();
    open(&mut h);
    assert!(h.get_by_label("Add a scale bar").accesskit_node().is_disabled(), "not before the map says what it measures");

    // Enter in a field does what its button does.
    fill_in(&mut h, "Unit", "leagues");
    fill_in(&mut h, "The map's width", "620");
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(map(&h).settings().distance.as_ref().unwrap().unit, "leagues");
    assert_eq!(value(&h, "The map's width"), "620");
    assert_eq!(h.state().said(), Some("The map is 620 leagues wide."));

    let before = undos(&mut h);
    click(&mut h, "Add a scale bar");
    let length = scale_bar(map(&h)).expect("a bar").1.length_mu;
    assert_eq!((undos(&mut h), value(&h, "Length in leagues")), (before + 1, "100".to_owned()));
    let focused = |h: &Harness<'_, Editor>, role, name: &str| h.get_by_role_and_label(role, name).is_focused();
    assert!(focused(&h, Role::TextInput, "Length in leagues"), "the keyboard goes on to what replaced the button");
    click(&mut h, "Apply to the scale bar");
    assert_eq!(undos(&mut h), before + 1, "nothing typed, nothing changed");
    assert_ne!(h.state().said(), Some("Scale bar changed."));
    fill_in(&mut h, "Length in leagues", "50");
    fill_in(&mut h, "Boxes", "5");
    click(&mut h, "Apply to the scale bar");
    let bar = scale_bar(map(&h)).unwrap().1;
    assert!(bar.divisions == 5 && (bar.length_mu * 2.0 - length).abs() < 1e-6, "half as long, in one step");
    assert_eq!(undos(&mut h), before + 2);

    // Refused: the map stays, and what was typed is there to put right.
    fill_in(&mut h, "Length in leagues", "far");
    click(&mut h, "Apply to the scale bar");
    assert_eq!((undos(&mut h), value(&h, "Length in leagues")), (before + 2, "far".to_owned()));
    assert_ne!(h.state().said(), Some("Scale bar changed."), "a refusal is not called done");
    press(&mut h, Modifiers::NONE, Key::Escape);
    h.state_mut().run("history.undo", serde_json::json!({}));
    h.run_steps(2);
    assert_eq!((value(&h, "Length in leagues"), value(&h, "Boxes")), ("100".to_owned(), "4".to_owned()), "an undo is shown");

    click(&mut h, "Remove the scale bar");
    assert!(scale_bar(map(&h)).is_none() && focused(&h, Role::Button, "Add a scale bar"));
}

/// What is typed stays while something else of the sheet changes; only it is sent, so a length whose digits do not fit the field is kept to the last one.
#[test]
fn what_is_typed_is_kept_and_only_it_is_sent() {
    let m = Machine::new();
    let mut h = m.editor();
    open(&mut h);
    h.state_mut().run("map.set_distance", serde_json::json!({"unit": "miles", "per_mu": 1.234_567_891_234}));
    h.state_mut().run("finish.scale_bar", serde_json::json!({"distance": 100.123_456_789_123}));
    h.run_steps(2);
    let length = scale_bar(map(&h)).unwrap().1.length_mu;
    fill_in(&mut h, "Boxes", "7");
    click(&mut h, "Apply to the scale bar");
    let bar = scale_bar(map(&h)).unwrap().1;
    assert!(bar.divisions == 7 && bar.length_mu == length);
    let per_mu = |h: &Harness<'_, Editor>| map(h).settings().distance.as_ref().unwrap().per_mu;
    fill_in(&mut h, "Unit", "leagues");
    click(&mut h, "Apply both: the map's width and its unit");
    assert_eq!(per_mu(&h), 1.234_567_891_234);

    fill_in(&mut h, "The map's width", "900");
    h.get_by_role_and_label(Role::RadioButton, "One line, frame").click();
    h.run_steps(2);
    assert!(frame(map(&h)).is_some() && value(&h, "The map's width") == "900", "still there to set");
}

/// Two maps that store the same, so only the change of map empties the fields.
#[test]
fn what_is_typed_goes_with_its_map() {
    let m = Machine::new();
    let mut h = m.editor();
    open(&mut h);
    fill_in(&mut h, "The map's width", "900");
    let first = map(&h).meta().id;
    new_world(&mut h);
    if h.query_by_label("Don't save").is_some() {
        click(&mut h, "Don't save");
        set_up(&mut h);
    }
    assert_ne!(map(&h).meta().id, first, "another map");
    tab(&mut h, "Finish");
    if h.query_by_label("Add a scale bar").is_none() {
        click(&mut h, "Scale bar and frame, tool");
    }
    assert_eq!(value(&h, "The map's width"), "");
}

/// The frame is chosen among its styles and taken away with None; the choice shown is the map's.
#[test]
fn a_frame_is_chosen_moved_in_and_taken_away() {
    let m = Machine::new();
    let mut h = m.editor();
    open(&mut h);
    let style = |h: &Harness<'_, Editor>| frame(map(h)).and_then(|(_, f)| FrameStyle::of(&f.frame));
    let on = |h: &Harness<'_, Editor>, name: &str| {
        h.get_by_role_and_label(Role::RadioButton, name).accesskit_node().toggled() == Some(egui::accesskit::Toggled::True)
    };
    assert!(on(&h, "None, frame") && style(&h).is_none());
    for (name, want) in [("One line, frame", FrameStyle::Plain), ("Double line, frame", FrameStyle::Double), ("Boxes, frame", FrameStyle::Checked)] {
        h.get_by_role_and_label(Role::RadioButton, name).click();
        h.run_steps(2);
        assert!(style(&h) == Some(want) && on(&h, name) && !on(&h, "None, frame"), "{name}");
        assert!(h.state().said().is_some_and(|s| s.contains(name.trim_end_matches(", frame"))), "said");
    }
    // A new frame ends the map; that is taken away, and given back, each one step.
    let ends = |h: &Harness<'_, Editor>| frame(map(h)).unwrap().1.outside.is_some();
    assert!(ends(&h) && on(&h, "Paper only, outside the frame"));
    for (name, want) in [("The map goes on, outside the frame", false), ("Paper only, outside the frame", true)] {
        let before = undos(&mut h);
        h.get_by_role_and_label(Role::RadioButton, name).click();
        h.run_steps(2);
        assert!(ends(&h) == want && on(&h, name) && undos(&mut h) == before + 1, "{name}");
    }
    fill_in(&mut h, "Distance from the edge, in map units", "12.5");
    press(&mut h, Modifiers::NONE, Key::Enter);
    let now = frame(map(&h)).unwrap().1.clone();
    assert!(now.inset_mu == 12.5 && FrameStyle::of(&now.frame) == Some(FrameStyle::Checked), "only its place changes");
    fill_in(&mut h, "Thickness", "250");
    press(&mut h, Modifiers::NONE, Key::Enter);
    let thick = frame(map(&h)).unwrap().1;
    assert!(thick.thickness() == 2.5 && thick.inset_mu == 12.5 && thick.frame == now.frame, "only its thickness changes");
    h.get_by_role_and_label(Role::RadioButton, "None, frame").click();
    h.run_steps(2);
    assert!(on(&h, "None, frame") && frame(map(&h)).is_none());
}

/// A frame's corners are chosen beside its style from one row of pictures, by click and by the arrow keys, each choice one undo step;
/// the stepped ones change with the frame's style. Without a frame there are none to choose.
#[test]
fn a_frames_corners_are_chosen_and_taken_away() {
    let m = Machine::new();
    let mut h = m.editor();
    open(&mut h);
    let (plain, leaves, stepped, double) = ("None at the corners", "Corner ornament", "Stepped corner", "Stepped corner, double");
    assert!(h.query_by_role_and_label(Role::RadioButton, leaves).is_none(), "no frame yet");
    h.get_by_role_and_label(Role::RadioButton, "Double line, frame").click();
    h.run_steps(2);
    let on = |h: &Harness<'_, Editor>| -> Vec<String> {
        let ticked = |n: &egui_kittest::Node<'_>| n.accesskit_node().toggled() == Some(egui::accesskit::Toggled::True);
        let named = h.query_all_by_role(Role::RadioButton).filter(ticked).filter_map(|n| n.accesskit_node().label());
        named.filter(|l| l.contains("orner")).collect()
    };
    let slot = |h: &Harness<'_, Editor>| Some(frame(map(h)).unwrap().1.corners.as_ref()?.slot.as_str().to_owned());
    assert!(on(&h) == [plain] && slot(&h).is_none());
    let before = undos(&mut h);
    h.get_by_role_and_label(Role::RadioButton, plain).focus();
    h.run_steps(2);
    let seed = |h: &Harness<'_, Editor>| frame(map(h)).unwrap().1.corners.as_ref().map(|c| c.variant_seed.0);
    let other = "Stepped corner, double, no. 2";
    let mut seeds = Vec::new();
    for (name, has) in [(leaves, "ornament.corner"), (double, "ornament.corner.stepped.double"), (other, "ornament.corner.stepped.double")] {
        press(&mut h, Modifiers::NONE, Key::ArrowRight);
        h.run_steps(2);
        press(&mut h, Modifiers::NONE, Key::Space);
        h.run_steps(2);
        assert!(slot(&h).as_deref() == Some(has) && on(&h) == [name], "{name}: {:?}", on(&h));
        seeds.push(seed(&h));
    }
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    h.run_steps(2);
    assert!(h.get_by_role_and_label(Role::RadioButton, other).is_focused() && undos(&mut h) == before + 3, "the last one, and no trap: Tab goes on");
    assert_ne!(seeds[1], seeds[2], "another drawing");
    fill_in(&mut h, "Size of the ornaments", "60");
    press(&mut h, Modifiers::NONE, Key::Enter);
    let size = |h: &Harness<'_, Editor>| frame(map(h)).unwrap().1.corners.as_ref().map(fantasymapcraft_doc::finish::FrameCorners::size);
    assert_eq!((size(&h), undos(&mut h)), (Some(0.6), before + 4));
    h.get_by_role_and_label(Role::RadioButton, "One line, frame").click();
    h.run_steps(2);
    assert!(slot(&h).as_deref() == Some("ornament.corner.stepped") && on(&h)[0].starts_with(stepped), "its own for another style: {:?}", on(&h));
    // Another of the leaves' drawings, given by an agent: it stays, and leaves are marked.
    h.state_mut().run("finish.frame", serde_json::json!({"corner_kind": "leaves", "corner_seed": 7}));
    h.run_steps(2);
    let steps = undos(&mut h);
    h.get_by_role_and_label(Role::RadioButton, leaves).click();
    h.run_steps(2);
    let kept = frame(map(&h)).unwrap().1.corners.as_ref().map(|c| c.variant_seed.0);
    assert!(on(&h) == [leaves] && kept == Some(7) && undos(&mut h) == steps, "{kept:?}");
    h.get_by_role_and_label(Role::RadioButton, plain).click();
    h.run_steps(2);
    assert!(slot(&h).is_none() && on(&h) == [plain] && undos(&mut h) == steps + 1);
    assert!(h.query_by_label("Size of the ornaments").is_none());
}

/// The map's title is there to be added, by keyboard; then its words, its border and its style are
/// changed, each one undo step, and it is taken away.
#[test]
fn a_title_box_is_added_changed_and_removed() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Finish");
    click(&mut h, "Title box, tool");
    h.run_steps(2);
    let now = |h: &Harness<'_, Editor>| title(map(h)).map(|(_, t)| t.clone());
    assert_eq!(value(&h, "Title"), "", "a map not named yet has none to offer");
    click(&mut h, "Add a title box");
    assert!(now(&h).is_none());
    assert!(h.state().said().is_some_and(|s| s.contains("Enter a title")));
    h.state_mut().run("map.set_title", serde_json::json!({"title": "Draft"}));
    h.run_steps(2);
    let own = "Draft";
    assert_eq!(value(&h, "Title"), own, "the map's own title, to be changed");
    let before = undos(&mut h);
    fill_in(&mut h, "Title", "Old Marches");
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(now(&h).expect("a box").text, "Old Marches");
    assert_eq!(undos(&mut h), before + 1);
    assert!(h.get_by_role_and_label(Role::Button, "Apply to the title box").is_focused(), "the keyboard goes on to what replaced the button");

    fill_in(&mut h, "Line under it", "in the year 400");
    fill_in(&mut h, "Size of the title box", "150");
    press(&mut h, Modifiers::NONE, Key::Enter);
    let changed = now(&h).unwrap();
    assert!(changed.subtitle.as_deref() == Some("in the year 400") && changed.size == Some(1.5) && changed.text == "Old Marches");
    assert_eq!(undos(&mut h), before + 2, "both in one step");
    // Each scrolled into sight by the keyboard first.
    let choose = |h: &mut Harness<'_, Editor>, name: &str| {
        h.get_by_role_and_label(Role::RadioButton, name).focus();
        h.run_steps(3);
        h.get_by_role_and_label(Role::RadioButton, name).click();
        h.run_steps(2);
    };
    for (choice, of) in [("Banner", "border"), ("Small place", "text style")] {
        choose(&mut h, &format!("{choice}, {of}"));
        assert!(h.state().said().is_some_and(|s| s.contains(choice)), "said");
    }
    let chosen = now(&h).unwrap();
    assert!(chosen.border == fantasymapcraft_doc::TitleBorder::Banner && chosen.style != changed.style);
    // Its lettering: a weight and an outline chosen, colours typed, one of them picked with a slider by keyboard and let go again.
    let steps = undos(&mut h);
    for choice in ["Bold, letters", "Wide, outline"] {
        choose(&mut h, choice);
    }
    for (field, colour) in [("Colour of the letters", "#fff4d8"), ("Colour of the outline", "#402010"), ("Colour of the box", "#e0c8a0")] {
        h.get_by_role_and_label(Role::TextInput, field).focus();
        h.run_steps(2);
        press(&mut h, Modifiers::COMMAND, Key::A);
        h.event(egui::Event::Text(colour.into()));
        h.run_steps(2);
        press(&mut h, Modifiers::NONE, Key::Enter);
        h.run_steps(2);
    }
    let own = now(&h).unwrap();
    assert!(own.weight.is_some() && own.colour == Some([0xff, 0xf4, 0xd8, 255]) && own.panel == Some([0xe0, 0xc8, 0xa0, 255]), "{own:?}");
    assert!(own.outline.is_some_and(|o| o.colour == [0x40, 0x20, 0x10, 255] && o.width > 0.0) && undos(&mut h) == steps + 5, "{own:?}");
    // Whose colour each is, is said, on screen too.
    for field in ["Colour of the outline", "Colour of the box"] {
        let node = h.get_by_role_and_label(Role::TextInput, field).accesskit_node();
        assert!(node.description().is_some_and(|d| d.starts_with("Own colour. ")), "{field}");
    }
    assert!(h.query_all_by_label_contains("Reset Colour of the").count() >= 3);
    for (end, key) in [("kept", Key::Enter), ("put back", Key::Escape)] {
        h.get_by_role_and_label(Role::Button, "Colour of the box").focus();
        h.run_steps(2);
        press(&mut h, Modifiers::NONE, Key::Space);
        h.run_steps(3);
        assert!(h.get_by_role_and_label(Role::Slider, "Red").is_focused(), "the picker opens below its row, with the keyboard");
        press(&mut h, Modifiers::NONE, Key::ArrowLeft);
        press(&mut h, Modifiers::NONE, key);
        h.run_steps(3);
        assert_eq!(now(&h).unwrap().panel, Some([0xdf, 0xc8, 0xa0, 255]), "{end}");
        assert!(h.query_by_role_and_label(Role::Slider, "Red").is_none());
    }
    // Each way back leads to what the style gives: for the outline what a new one has, then none; and one choice of each group is marked.
    click(&mut h, "Reset Colour of the outline: Back to the style's");
    assert!(
        now(&h).unwrap().outline.unwrap().colour != [0x40, 0x20, 0x10, 255] && h.query_by_label("Reset Colour of the outline: Back to the style's").is_none()
    );
    h.state_mut().run("finish.title", serde_json::json!({"outline": 0.12}));
    h.run_steps(2);
    let ticked = |h: &Harness<'_, Editor>| {
        let on = |n: &egui_kittest::Node<'_>| n.accesskit_node().toggled() == Some(egui::accesskit::Toggled::True);
        let mut on: Vec<String> = h
            .query_all_by_role(Role::RadioButton)
            .filter(on)
            .filter_map(|n| n.accesskit_node().label())
            .filter(|l| !l.contains('#') && !l.ends_with("selection shape"))
            .collect();
        on.sort();
        on
    };
    assert_eq!(ticked(&h), ["Banner, border", "Bold, letters", "Own (12 %), outline", "Small place, text style"]);
    choose(&mut h, "As the style (none), outline");
    assert!(now(&h).unwrap().outline.is_none() && ticked(&h)[0] == "As the style (none), outline", "{:?}", ticked(&h));
    click(&mut h, "Reset Colour of the letters: Back to the style's");
    assert!(now(&h).unwrap().colour.is_none());
    click(&mut h, "Remove the title box");
    assert!(now(&h).is_none() && value(&h, "Title") == "Draft");
}

/// A travel grid is chosen by its cells' shape, then sized in the map's unit and numbered, each one
/// step; None takes it away. Only a World map's Finish tab has it.
#[test]
fn a_travel_grid_is_laid_sized_numbered_and_taken_away() {
    let m = Machine::new();
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Finish");
    click(&mut h, "Travel grid, tool");
    h.run_steps(2);
    let now = |h: &Harness<'_, Editor>| map(h).settings().travel_grid;
    assert!(now(&h).is_none() && h.query_by_label("Number the cells").is_none());
    h.state_mut().run("map.set_distance", serde_json::json!({"unit": "miles", "across": 600}));
    h.run_steps(2);
    let before = undos(&mut h);
    h.get_by_role_and_label(Role::RadioButton, "Hexes on a side, cells").click();
    h.run_steps(2);
    assert_eq!(now(&h).expect("a grid").shape, fantasymapcraft_doc::GridShape::HexFlat);
    fill_in(&mut h, "A cell across, in miles", "30");
    press(&mut h, Modifiers::NONE, Key::Enter);
    let sized = now(&h).unwrap();
    assert_eq!(sized.cells_on(map(&h).meta().extent).unwrap().1, 20, "600 miles in cells of 30");
    click(&mut h, "Number the cells");
    assert!(now(&h).unwrap().numbers && now(&h).unwrap().cell_mu == sized.cell_mu);
    assert_eq!(undos(&mut h), before + 3);
    // Moved as soon as a field is left; a step each. The other way stays exactly as it was.
    fill_in(&mut h, "Moved to the right, in miles", "10");
    press(&mut h, Modifiers::NONE, Key::Tab);
    h.run_steps(2);
    let right = now(&h).unwrap().offset_mu.expect("moved");
    assert!(right[0] > 0.0 && right[1] == 0.0);
    fill_in(&mut h, "Moved down, in miles", "7");
    press(&mut h, Modifiers::NONE, Key::Enter);
    h.run_steps(2);
    let both = now(&h).unwrap().offset_mu.unwrap();
    assert!(both[0] == right[0] && both[1] > 0.0 && undos(&mut h) == before + 5);
    // At the frame, once there is one.
    let start = |h: &Harness<'_, Editor>| h.get_by_label("Start at the frame").accesskit_node().is_disabled();
    assert!(start(&h));
    h.state_mut().run("finish.frame", serde_json::json!({"style": "double"}));
    h.run_steps(2);
    assert!(!start(&h));
    click(&mut h, "Start at the frame");
    let framed = now(&h).unwrap().offset_mu.expect("at the frame");
    assert!(framed != both && h.state().said().unwrap().contains("frame"), "{framed:?}");
    h.get_by_role_and_label(Role::RadioButton, "None, cells").click();
    h.run_steps(2);
    assert!(now(&h).is_none() && h.state().said().is_some());
}

/// What is seen outside the frame is one choice of two, one under the other with what each does, at every width; and names the frame cuts
/// are told by name with what to do about it, a few of them and how many more there are.
#[test]
fn what_is_seen_outside_the_frame_is_one_choice_and_cut_names_are_told() {
    let m = Machine::new();
    let mut h = m.editor();
    open(&mut h);
    let left = map(&h).meta().extent.min().to_mu().0.0;
    let add = |h: &mut Harness<'_, Editor>, name: &str, y: f64| {
        h.state_mut().run("label.add", serde_json::json!({ "text": name, "size": 40, "anchor": { "point": [left + 60.0, y] } }));
        until_committed(h);
    };
    add(&mut h, "Westmarch", 0.0);
    h.get_by_role_and_label(Role::RadioButton, "Double line, frame").click();
    h.run_steps(2);
    until_committed(&mut h);
    let said = h.state().said().unwrap().to_owned();
    assert!(said.contains("The frame cuts “Westmarch”.") && said.contains("Move the name inwards, or choose “The map goes on”."), "{said}");
    assert!(!said.contains(|c: char| c.is_ascii_digit()), "no number: {said}");
    for (i, name) in ["Ash", "Birk", "Colm", "Dun"].into_iter().enumerate() {
        add(&mut h, name, 100.0 * (i as f64 + 1.0));
        let last = map(&h).max_id().unwrap().raw();
        h.state_mut().run("object.move", serde_json::json!({ "ids": [last], "move_by": [-50, 0] }));
        until_committed(&mut h);
    }
    h.get_by_role_and_label(Role::RadioButton, "Boxes, frame").click();
    h.run_steps(2);
    until_committed(&mut h);
    let said = h.state().said().unwrap();
    assert!(said.contains(" and 2 more. Move the names inwards") && said.matches('“').count() == 4, "{said}");
    for width in [1600.0, 1280.0, 900.0] {
        h.set_size(egui::Vec2::new(width, 900.0));
        h.run_steps(4);
        let heading = h.get_all_by_label("Outside the frame").find(|n| n.accesskit_node().role() == Role::Label).unwrap().rect();
        let [paper, on] =
            ["Paper only, outside the frame", "The map goes on, outside the frame"].map(|name| h.get_by_role_and_label(Role::RadioButton, name).rect());
        // Its words stand before them, or above them in a narrow panel.
        assert!(heading.right() <= paper.left() || heading.bottom() <= paper.top(), "at {width}: {heading:?} {paper:?}");
        assert!(paper.left() == on.left() && paper.bottom() <= on.top() + 1.0, "at {width}: {paper:?} {on:?}");
        // What the one taken does is said under both, and no other stands between them.
        let does = h.get_by_label("Land, water and names past the frame are hidden.").rect();
        assert!(does.top() >= on.bottom() && on.top() - paper.bottom() < paper.height(), "at {width}: {does:?} {on:?}");
    }
}

/// In a small window nothing in sight in a panel is faded where it scrolls: a choice there would look switched off.
#[test]
fn a_choice_at_a_panels_edge_has_its_full_colour() {
    let mut m = Machine::new();
    m.size = egui::Vec2::new(900.0, 700.0);
    let mut h = m.editor();
    new_world(&mut h);
    tab(&mut h, "Finish");
    click(&mut h, "Scale bar and frame, tool");
    h.get_by_role_and_label(Role::RadioButton, "One line, frame").click();
    h.run_steps(2);
    until_committed(&mut h);
    // Come to by the keyboard they are scrolled into sight.
    h.get_by_role_and_label(Role::RadioButton, "The map goes on, outside the frame").focus();
    h.run_steps(8);
    let both = ["Paper only, outside the frame", "The map goes on, outside the frame"].map(|name| h.get_by_role_and_label(Role::RadioButton, name).rect());
    assert!(both[1].bottom() < h.get_by_role(Role::Canvas).rect().bottom(), "both are in sight: {both:?} beside {:?}", h.get_by_role(Role::Canvas).rect());
    // What is laid over a row and is no text, picture or control: a fade.
    let over = |row: egui::Rect| {
        h.output()
            .shapes
            .iter()
            .any(|s| matches!(&s.shape, egui::Shape::Mesh(m) if m.texture_id == egui::TextureId::default() && m.calc_bounds().intersects(row)))
    };
    assert!(!both.into_iter().any(over), "{both:?}");
}

/// What is read is marked by one box a little outside all that is drawn of it, never along its letters: a title, a scale bar, a key of
/// places, a name, a room's number on its disc.
#[test]
fn what_is_read_is_marked_by_a_box_round_it() {
    use fantasymapcraft_derive::{Budget, CancelToken, NoProgress, Work};
    use fantasymapcraft_doc::Payload;
    use fantasymapcraft_tools::interact::overlay::Geom;
    use fantasymapcraft_tools::interact::select::{HitIndex, Inputs};
    use serde_json::json;
    let name = |text: &str, x: i64, y: i64| ("label.add", json!({"text":text,"style":"names.default","anchor":{"point":[x, y]}}));
    let finished = vec![
        ("map.set_distance", json!({"unit":"miles","across":512.0})),
        ("finish.scale_bar", json!({})),
        ("finish.title", json!({"text":"The Vale","subtitle":"in the year 400"})),
    ];
    let square = json!({"kind":"square","outline":[[100, 120], [140, 120], [140, 160], [100, 160]]});
    let town = vec![("surface.draw", square), ("finish.place_key", json!({"x":-300,"y":-300}))];
    let room = |x: i64| ("battle.room", json!({"corners":[[x, 0], [x + 256, 0], [x + 256, 256], [x, 256]]}));
    let battle = vec![room(-256), room(128), ("battle.number_rooms", json!({}))];
    let scenes = [("World", "Finish", finished), ("World", "Names", vec![name("Cold Fells", 0, 100)]), ("City", "Finish", town), ("Battle", "Notes", battle)];
    for (kind, layer, made) in scenes {
        let mut m = Machine::new();
        // The Battle look's numbers are in a font of its own.
        m.fonts = fantasymapcraft_tools::host_fonts();
        let mut h = m.editor();
        press(&mut h, CMD, Key::N);
        click(&mut h, kind);
        click(&mut h, "Start");
        crate::set_up(&mut h);
        for (tool, params) in made {
            h.state_mut().run(tool, params);
            until_committed(&mut h);
        }
        tab(&mut h, layer);
        press(&mut h, Modifiers::NONE, Key::V);
        until_index(&mut h);
        press(&mut h, CMD, Key::A);
        until_index(&mut h);
        let read: Vec<_> = map(&h).objects().iter().filter(|o| matches!(o.payload(), Payload::Label(_) | Payload::Decoration(_))).map(|o| o.id()).collect();
        assert!(!read.is_empty(), "{kind}: {:?}", h.state().said());
        let marks = h.state().selection_marks();
        let boxes: Vec<_> = marks.iter().filter_map(|o| if let Geom::Box(c) = o.geom { GridRect::bounding(c) } else { None }).collect();
        assert_eq!(boxes.len(), read.len(), "{kind}, {layer}: {} marks, {:?}", marks.len(), h.state().said());
        let cancel = CancelToken::new();
        let inputs = Inputs::of_session(h.state().session()).unwrap();
        let index = HitIndex::build(&inputs, map(&h).meta().extent, &mut Work::new(Budget::default(), &cancel, &NoProgress)).unwrap();
        for (id, drawn) in index.boxes_of(|o| read.contains(&o)) {
            let round = |b: &&GridRect| b.min().x < drawn.min().x && b.min().y < drawn.min().y && b.max().x > drawn.max().x && b.max().y > drawn.max().y;
            assert_eq!(boxes.iter().filter(round).count(), 1, "{kind}: {id:?} at {drawn:?} in {boxes:?}");
        }
    }
}

/// A package's border stands in the row of borders while the package is ticked in Asset packages: the arrow keys take it, and it is said. With
/// the tick off it is offered no more and the list says why, but the box that has it keeps it, through a change of its text too; and so
/// where the package is gone, which the map then lacks, and which another version does not hide.
#[test]
fn a_packages_borders_are_offered_by_its_tick_and_kept_without_it() {
    use fantasymapcraft_testkit::test_pack;
    use std::sync::Arc;
    let m = Machine::higher();
    let mut h = m.editor();
    new_world(&mut h);
    let ours = h.state().session().packs().to_vec();
    crate::packages::add(&m, &mut h, 2);
    let holds = |h: &Harness<'_, Editor>| h.query_all_by_label_contains("2 title borders").next().is_some();
    assert!(holds(&h), "what is added is told");
    click(&mut h, "Add");
    crate::packages::rest(&mut h);
    assert!(holds(&h), "its card counts it");
    let tick = |h: &mut Harness<'_, Editor>| {
        h.state_mut().open_packages();
        crate::packages::rest(h);
        click(h, "Show, Test pack");
        crate::packages::rest(h);
        press(h, Modifiers::NONE, Key::Escape);
        h.run_steps(3);
    };
    press(&mut h, Modifiers::NONE, Key::Escape);
    h.state_mut().run("finish.title", serde_json::json!({"text":"Marches"}));
    until_committed(&mut h);
    tab(&mut h, "Finish");
    click(&mut h, "Title box, tool");
    h.run_steps(3);
    let chosen = |h: &Harness<'_, Editor>, name: &str| {
        h.query_by_role_and_label(Role::RadioButton, name).map(|n| n.accesskit_node().toggled() == Some(egui::accesskit::Toggled::True))
    };
    let offered = "Lined (Test pack), border";
    assert_eq!(chosen(&h, offered), Some(false));
    let before = undos(&mut h);
    h.get_by_role_and_label(Role::RadioButton, "Banner, border").focus();
    h.run_steps(3);
    press(&mut h, Modifiers::NONE, Key::ArrowRight);
    assert!(h.get_by_role_and_label(Role::RadioButton, offered).is_focused() && chosen(&h, offered) == Some(true));
    assert_eq!(undos(&mut h), before + 1);
    let kept = |h: &Harness<'_, Editor>| title(map(h)).unwrap().1.drawn_as.clone();
    let stored = kept(&h);
    assert!(stored.as_ref().is_some_and(|item| item.id.as_str() == "lined"));
    let said = h.state().said().unwrap().to_owned();
    assert!(said.contains("Lined"));
    assert_eq!(h.get_by_label(&said).accesskit_node().live(), egui::accesskit::Live::Polite);

    let not_here = "Not shown here: Test pack.";
    assert!(h.query_all_by_label(not_here).next().is_none());
    tick(&mut h);
    assert_eq!((chosen(&h, offered), chosen(&h, "Lined (Test pack, current), border")), (None, Some(true)));
    assert!(h.query_all_by_label(not_here).next().is_some());
    fill_in(&mut h, "Title", "Lined Marches");
    press(&mut h, Modifiers::NONE, Key::Enter);
    until_committed(&mut h);
    assert_eq!(kept(&h), stored);
    assert!(h.state().lacks().is_none());
    tick(&mut h);

    h.state_mut().set_packs(ours.clone()).unwrap();
    let missing = "lined (Test pack, missing), border";
    assert!(step_until(&mut h, |h| h.state().lacks().is_some()), "the map lacks the package for its border alone");
    h.run_steps(3);
    assert!(h.state().lacks().is_some_and(|l| l.border && l.symbols == 0 && l.names == 0));
    assert!(h.query_all_by_label_contains("Its title box has a border of the program's own.").next().is_some());
    assert_eq!(chosen(&h, missing), Some(true));
    // Another version that nobody let stand in is offered for a new choice, and is not taken for the one that is missing.
    let mut later = ours;
    later.push(Arc::new(test_pack::file(3).unwrap().1));
    h.state_mut().set_packs(later).unwrap();
    h.run_steps(3);
    assert_eq!((chosen(&h, missing), chosen(&h, offered)), (Some(true), Some(false)));
    h.get_by_role_and_label(Role::RadioButton, "One line, border").focus();
    h.run_steps(2);
    press(&mut h, Modifiers::NONE, Key::Space);
    assert!(kept(&h).is_none());
    press(&mut h, CMD, Key::Z);
    assert_eq!(kept(&h), stored);
}
